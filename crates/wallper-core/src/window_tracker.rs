use crate::win32_host::{MonitorMetrics, PixelRect, class_name_of};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EVENT_OBJECT_CREATE, EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE, EVENT_OBJECT_LOCATIONCHANGE,
    EVENT_OBJECT_SHOW, EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND,
    EVENT_SYSTEM_MINIMIZESTART, EnumWindows, GWL_EXSTYLE, GWL_STYLE, GetWindowLongW,
    GetWindowTextW, IsIconic, IsWindowVisible, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
    WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_VISIBLE,
};

pub const MAX_TRACKED_WINDOWS: usize = 16;

static WINDOWS_DIRTY: AtomicBool = AtomicBool::new(true);
static WINDOWS_URGENT: AtomicBool = AtomicBool::new(true);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackedWindow {
    pub hwnd: isize,
    pub uv_rect: [f32; 4], // x, y, w, h in [0..1]
    pub px_rect: [i32; 4], // x, y, w, h in physical pixels relative to primary monitor
}

pub struct WindowTracker {
    hooks: Vec<HWINEVENTHOOK>,
    last_refresh: Instant,
    pub windows: Vec<TrackedWindow>,
    pub primary_occluded: bool,
    pub has_open_window: bool,
    pub generation: u64,
}

impl WindowTracker {
    pub fn new() -> Self {
        let mut hooks = Vec::new();
        unsafe {
            let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
            let h1 = SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_MINIMIZEEND,
                null_mut(),
                Some(win_event_cb),
                0,
                0,
                flags,
            );
            if !h1.is_null() {
                hooks.push(h1);
            }
            let h2 = SetWinEventHook(
                EVENT_OBJECT_CREATE,
                EVENT_OBJECT_HIDE,
                null_mut(),
                Some(win_event_cb),
                0,
                0,
                flags,
            );
            if !h2.is_null() {
                hooks.push(h2);
            }
            let h3 = SetWinEventHook(
                EVENT_OBJECT_LOCATIONCHANGE,
                EVENT_OBJECT_LOCATIONCHANGE,
                null_mut(),
                Some(win_event_cb),
                0,
                0,
                flags,
            );
            if !h3.is_null() {
                hooks.push(h3);
            }
        }

        Self {
            hooks,
            last_refresh: Instant::now() - Duration::from_secs(10),
            windows: Vec::new(),
            primary_occluded: false,
            has_open_window: false,
            generation: 0,
        }
    }

    pub fn mark_dirty(&self) {
        WINDOWS_DIRTY.store(true, Ordering::Relaxed);
        WINDOWS_URGENT.store(true, Ordering::Relaxed);
    }

    pub fn refresh_if_needed(&mut self, metrics: MonitorMetrics, excluded_hwnds: &[HWND]) -> bool {
        let elapsed = self.last_refresh.elapsed();
        let periodic = elapsed >= Duration::from_millis(1200);
        let urgent = WINDOWS_URGENT.load(Ordering::Acquire);
        let dirty = WINDOWS_DIRTY.load(Ordering::Acquire);
        // Debounce frequent move/location bursts so EnumWindows + DWM queries never stall the UI/mouse thread.
        if !periodic && !urgent && (!dirty || elapsed < Duration::from_millis(85)) {
            return false;
        }
        WINDOWS_URGENT.store(false, Ordering::Release);
        WINDOWS_DIRTY.store(false, Ordering::Release);

        self.last_refresh = Instant::now();
        let mut ctx = EnumContext {
            monitor: metrics.bounds,
            work: metrics.work_area,
            excluded: excluded_hwnds,
            collected: Vec::with_capacity(MAX_TRACKED_WINDOWS),
            occluded: false,
            has_open_window: false,
        };

        unsafe {
            EnumWindows(Some(enum_windows_cb), (&mut ctx as *mut EnumContext) as LPARAM);
        }

        let changed = self.windows != ctx.collected
            || self.primary_occluded != ctx.occluded
            || self.has_open_window != ctx.has_open_window;
        self.windows = ctx.collected;
        self.primary_occluded = ctx.occluded;
        self.has_open_window = ctx.has_open_window;
        if changed {
            self.generation = self.generation.wrapping_add(1);
        }
        changed
    }
}

impl Drop for WindowTracker {
    fn drop(&mut self) {
        unsafe {
            for hook in self.hooks.drain(..) {
                let _ = UnhookWinEvent(hook);
            }
        }
    }
}

unsafe extern "system" fn win_event_cb(
    _hook: HWINEVENTHOOK,
    event: u32,
    _hwnd: HWND,
    id_object: i32,
    _id_child: i32,
    _event_thread: u32,
    _event_time: u32,
) {
    // Only top-level window objects matter (OBJID_WINDOW == 0).
    if id_object == 0 {
        match event {
            EVENT_SYSTEM_FOREGROUND
            | EVENT_SYSTEM_MINIMIZESTART
            | EVENT_SYSTEM_MINIMIZEEND
            | EVENT_OBJECT_CREATE
            | EVENT_OBJECT_DESTROY
            | EVENT_OBJECT_SHOW
            | EVENT_OBJECT_HIDE => {
                WINDOWS_URGENT.store(true, Ordering::Relaxed);
                WINDOWS_DIRTY.store(true, Ordering::Relaxed);
            }
            EVENT_OBJECT_LOCATIONCHANGE => {
                WINDOWS_DIRTY.store(true, Ordering::Relaxed);
            }
            _ => {}
        }
    }
}

struct EnumContext<'a> {
    monitor: PixelRect,
    work: PixelRect,
    excluded: &'a [HWND],
    collected: Vec<TrackedWindow>,
    occluded: bool,
    has_open_window: bool,
}

fn is_wallper_title(hwnd: HWND) -> bool {
    const PREFIX: [u16; 7] = [87, 97, 108, 108, 112, 101, 114]; // "Wallper"
    let mut buf = [0u16; 16];
    let len = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    len >= PREFIX.len() as i32 && buf[..PREFIX.len()] == PREFIX
}

unsafe extern "system" fn enum_windows_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = unsafe { &mut *(lparam as *mut EnumContext<'_>) };
    if ctx.excluded.contains(&hwnd) {
        return 1;
    }

    unsafe {
        if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
            return 1;
        }

        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        if (style & WS_VISIBLE) == 0 {
            return 1;
        }

        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        // Ignore tool windows, floating widgets (e.g. Aether pills/widgets), and HUD overlays
        if (ex_style & WS_EX_TOOLWINDOW) != 0 {
            return 1;
        }
        // Ignore click-through transparent overlays
        if (ex_style & WS_EX_LAYERED) != 0 && (ex_style & WS_EX_TRANSPARENT) != 0 {
            return 1;
        }

        let mut cloaked: u32 = 0;
        let hr_cloak = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED as u32,
            (&mut cloaked as *mut u32).cast(),
            core::mem::size_of::<u32>() as u32,
        );
        if hr_cloak == 0 && cloaked != 0 {
            return 1;
        }

        let cls = class_name_of(hwnd);
        if matches!(
            cls.as_str(),
            "Progman"
                | "WorkerW"
                | "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "Windows.UI.Core.CoreWindow"
                | "EdgeUiInputTopWndClass"
                | "DummyDWMListenerWindow"
                | "#32768"
                | "SysShadow"
                | "Xaml_WindowedPopupClass"
                | "TopLevelWindowForOverflowXamlIsland"
                | "Microsoft.UI.Content.PopupWindowSiteBridge"
        ) {
            return 1;
        }

        let mut rect: RECT = core::mem::zeroed();
        let hr_rect = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            (&mut rect as *mut RECT).cast(),
            core::mem::size_of::<RECT>() as u32,
        );
        if hr_rect != 0 {
            return 1;
        }

        let left = rect.left.max(ctx.monitor.x);
        let top = rect.top.max(ctx.monitor.y);
        let right = rect.right.min(ctx.monitor.x + ctx.monitor.width as i32);
        let bottom = rect.bottom.min(ctx.monitor.y + ctx.monitor.height as i32);
        let w = right - left;
        let h = bottom - top;

        if w < 80 || h < 48 {
            return 1;
        }

        let is_wallper_ui = is_wallper_title(hwnd);

        if !is_wallper_ui {
            ctx.has_open_window = true;
            // Check if window completely covers the work area or full screen (maximized / fullscreen).
            let work_area = (ctx.work.width as f64) * (ctx.work.height as f64);
            let win_area = (w as f64) * (h as f64);
            if work_area > 0.0 && (win_area / work_area) >= 0.96 {
                ctx.occluded = true;
            }
        }

        if ctx.collected.len() < MAX_TRACKED_WINDOWS {
            let mw = ctx.monitor.width.max(1) as f32;
            let mh = ctx.monitor.height.max(1) as f32;
            let rel_x = left - ctx.monitor.x;
            let rel_y = top - ctx.monitor.y;
            ctx.collected.push(TrackedWindow {
                hwnd: hwnd as isize,
                uv_rect: [
                    rel_x as f32 / mw,
                    rel_y as f32 / mh,
                    w as f32 / mw,
                    h as f32 / mh,
                ],
                px_rect: [rel_x, rel_y, w, h],
            });
        }
    }

    1
}
