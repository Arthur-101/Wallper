use std::ptr::null_mut;
use windows::{
    core::{BOOL, PCWSTR},
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::{
            GetMonitorInfoW, MapWindowPoints, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
            MonitorFromPoint, RedrawWindow, RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE,
            RDW_UPDATENOW,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::{
                DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
            },
            WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DestroyWindow, EnumWindows, FindWindowExW,
                FindWindowW, GetClassNameW, GetSystemMetrics, HTTRANSPARENT, MA_NOACTIVATE,
                RegisterClassExW, SM_CXSCREEN, SM_CYSCREEN, SMTO_NORMAL, SW_HIDE, SW_SHOWNA,
                SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
                SWP_SHOWWINDOW, SendMessageTimeoutW, SetWindowPos, ShowWindow, WM_MOUSEACTIVATE,
                WM_NCHITTEST, WNDCLASSEXW, WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS,
                WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_POPUP, WS_VISIBLE,
            },
        },
    },
};

pub fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn enable_dpi_awareness() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

#[derive(Debug, Clone, Copy)]
pub struct PixelRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

pub fn primary_monitor_bounds() -> PixelRect {
    unsafe {
        let hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        if !hmon.0.is_null() {
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(hmon, &mut info).as_bool() {
                let r = info.rcMonitor;
                return PixelRect {
                    x: r.left,
                    y: r.top,
                    width: (r.right - r.left).max(1) as u32,
                    height: (r.bottom - r.top).max(1) as u32,
                };
            }
        }
        PixelRect {
            x: 0,
            y: 0,
            width: GetSystemMetrics(SM_CXSCREEN).max(1) as u32,
            height: GetSystemMetrics(SM_CYSCREEN).max(1) as u32,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct DesktopLayer {
    pub progman: HWND,
    pub defview: HWND,
    pub worker_parent: HWND,
    pub bg_worker: HWND,
    pub place_behind_defview: bool,
}

struct DefViewSearch {
    defview: HWND,
    host_top: HWND,
}

unsafe extern "system" fn find_defview_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let state = unsafe { &mut *(lparam.0 as *mut DefViewSearch) };
    let cls = to_wide("SHELLDLL_DefView");
    let defview = unsafe { FindWindowExW(Some(hwnd), None, PCWSTR(cls.as_ptr()), PCWSTR::null()) };
    if let Ok(dv) = defview {
        if !dv.is_invalid() && !dv.0.is_null() {
            state.defview = dv;
            state.host_top = hwnd;
            return BOOL(0);
        }
    }
    BOOL(1)
}

fn class_name_of(hwnd: HWND) -> String {
    if hwnd.0.is_null() {
        return String::new();
    }
    let mut buf = [0u16; 128];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    if len <= 0 {
        String::new()
    } else {
        String::from_utf16_lossy(&buf[..len as usize])
    }
}

pub fn discover_desktop_layer() -> Option<DesktopLayer> {
    unsafe {
        let progman_cls = to_wide("Progman");
        let progman = FindWindowW(PCWSTR(progman_cls.as_ptr()), PCWSTR::null()).ok()?;
        if progman.0.is_null() {
            return None;
        }

        let mut res: usize = 0;
        let _ = SendMessageTimeoutW(
            progman,
            0x052C,
            WPARAM(0x0D),
            LPARAM(0x01),
            SMTO_NORMAL,
            250,
            Some(&mut res),
        );

        let mut search = DefViewSearch {
            defview: HWND::default(),
            host_top: HWND::default(),
        };
        let _ = EnumWindows(Some(find_defview_proc), LPARAM((&mut search as *mut DefViewSearch) as isize));

        if !search.defview.0.is_null() && search.host_top == progman {
            let worker_cls = to_wide("WorkerW");
            let bg_worker = FindWindowExW(
                Some(progman),
                None,
                PCWSTR(worker_cls.as_ptr()),
                PCWSTR::null(),
            )
            .unwrap_or_default();
            return Some(DesktopLayer {
                progman,
                defview: search.defview,
                worker_parent: progman,
                bg_worker,
                place_behind_defview: true,
            });
        }

        let worker_cls = to_wide("WorkerW");
        let target = if !search.host_top.0.is_null() {
            FindWindowExW(
                None,
                Some(search.host_top),
                PCWSTR(worker_cls.as_ptr()),
                PCWSTR::null(),
            )
            .ok()
            .filter(|w| !w.0.is_null())
            .unwrap_or(progman)
        } else {
            progman
        };

        Some(DesktopLayer {
            progman,
            defview: search.defview,
            worker_parent: target,
            bg_worker: HWND::default(),
            place_behind_defview: class_name_of(target) == "Progman" && !search.defview.0.is_null(),
        })
    }
}

pub struct WebHostWindow {
    pub hwnd: HWND,
    pub layer: Option<DesktopLayer>,
    pub bounds: PixelRect,
}

impl WebHostWindow {
    pub fn create(windowed: bool) -> Result<Self, String> {
        let bounds = if windowed {
            PixelRect {
                x: 120,
                y: 80,
                width: 1280,
                height: 720,
            }
        } else {
            primary_monitor_bounds()
        };
        let layer = if windowed {
            None
        } else {
            Some(
                discover_desktop_layer()
                    .ok_or_else(|| "Could not locate Progman/WorkerW desktop host".to_string())?,
            )
        };

        unsafe {
            let hinst = GetModuleHandleW(PCWSTR::null())
                .map_err(|e| format!("GetModuleHandleW failed: {e}"))?;
            let cls_name = to_wide("WallperWebHostWnd");
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(host_wnd_proc),
                hInstance: hinst.into(),
                lpszClassName: PCWSTR(cls_name.as_ptr()),
                ..Default::default()
            };
            RegisterClassExW(&wc);

            let title = to_wide("Wallper Web Desktop Host");
            let hwnd = if let Some(layer) = layer {
                let mut pt = POINT {
                    x: bounds.x,
                    y: bounds.y,
                };
                let _ = MapWindowPoints(
                    None,
                    Some(layer.worker_parent),
                    std::slice::from_mut(&mut pt),
                );
                CreateWindowExW(
                    WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
                    PCWSTR(cls_name.as_ptr()),
                    PCWSTR(title.as_ptr()),
                    WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | WS_CLIPCHILDREN,
                    pt.x,
                    pt.y,
                    bounds.width as i32,
                    bounds.height as i32,
                    Some(layer.worker_parent),
                    None,
                    Some(hinst.into()),
                    None,
                )
            } else {
                CreateWindowExW(
                    WS_EX_TOOLWINDOW,
                    PCWSTR(cls_name.as_ptr()),
                    PCWSTR(title.as_ptr()),
                    WS_POPUP | WS_VISIBLE,
                    bounds.x,
                    bounds.y,
                    bounds.width as i32,
                    bounds.height as i32,
                    None,
                    None,
                    Some(hinst.into()),
                    None,
                )
            }
            .map_err(|e| format!("CreateWindowExW failed: {e}"))?;

            let mut host = Self {
                hwnd,
                layer,
                bounds,
            };
            host.sync_position();
            Ok(host)
        }
    }

    pub fn sync_position(&mut self) {
        if let Some(layer) = self.layer {
            self.bounds = primary_monitor_bounds();
            unsafe {
                let mut pt = POINT {
                    x: self.bounds.x,
                    y: self.bounds.y,
                };
                let _ = MapWindowPoints(
                    None,
                    Some(layer.worker_parent),
                    std::slice::from_mut(&mut pt),
                );
                let insert_after = if layer.place_behind_defview && !layer.defview.0.is_null() {
                    Some(layer.defview)
                } else {
                    None
                };
                let flags = SWP_NOACTIVATE
                    | SWP_SHOWWINDOW
                    | SWP_FRAMECHANGED
                    | if insert_after.is_some() {
                        Default::default()
                    } else {
                        SWP_NOZORDER
                    };
                let _ = SetWindowPos(
                    self.hwnd,
                    insert_after,
                    pt.x,
                    pt.y,
                    self.bounds.width as i32,
                    self.bounds.height as i32,
                    flags,
                );
                if !layer.bg_worker.0.is_null() {
                    let _ = SetWindowPos(
                        layer.bg_worker,
                        Some(self.hwnd),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                }
            }
        }
    }

    pub fn set_visible(&self, visible: bool) {
        unsafe {
            let _ = ShowWindow(self.hwnd, if visible { SW_SHOWNA } else { SW_HIDE });
            if !visible {
                if let Some(layer) = self.layer {
                    let _ = RedrawWindow(
                        Some(layer.progman),
                        None::<*const RECT>,
                        None,
                        RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_UPDATENOW,
                    );
                }
            }
        }
    }
}

impl Drop for WebHostWindow {
    fn drop(&mut self) {
        self.set_visible(false);
        unsafe {
            if !self.hwnd.0.is_null() {
                let _ = DestroyWindow(self.hwnd);
                self.hwnd = HWND(null_mut());
            }
        }
    }
}

unsafe extern "system" fn host_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
