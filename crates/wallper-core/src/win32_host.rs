use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawDisplayHandle,
    RawWindowHandle, Win32WindowHandle, WindowHandle, WindowsDisplayHandle,
};
use std::num::NonZeroIsize;
use std::ptr::{null, null_mut};
use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, InvalidateRect, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MapWindowPoints,
    MonitorFromPoint, RedrawWindow, RDW_ALLCHILDREN, RDW_INVALIDATE, RDW_UPDATENOW,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, EnumWindows, FindWindowExW, FindWindowW,
    GetClassNameW, GetSystemMetrics, IsWindow, RegisterClassExW, SM_CXSCREEN, SM_CYSCREEN,
    SMTO_NORMAL, SW_SHOWNA, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_SHOWWINDOW, SendMessageTimeoutW, SetWindowPos, ShowWindow, WNDCLASSEXW, WS_CHILD,
    WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    WS_VISIBLE,
};

pub fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn class_name_of(hwnd: HWND) -> String {
    if hwnd.is_null() {
        return String::new();
    }
    let mut buf = [0u16; 128];
    let len = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    if len <= 0 {
        String::new()
    } else {
        String::from_utf16_lossy(&buf[..len as usize])
    }
}

pub fn enable_dpi_awareness() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

pub struct SingleInstanceGuard {
    handle: HANDLE,
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        unsafe {
            if !self.handle.is_null() {
                windows_sys::Win32::Foundation::CloseHandle(self.handle);
            }
        }
    }
}

pub fn acquire_single_instance() -> Result<SingleInstanceGuard, ()> {
    let name = to_wide("Local\\WallperCoreInstanceMutex");
    unsafe {
        let handle = CreateMutexW(null(), 0, name.as_ptr());
        if handle.is_null() {
            return Err(());
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            windows_sys::Win32::Foundation::CloseHandle(handle);
            return Err(());
        }
        Ok(SingleInstanceGuard { handle })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonitorMetrics {
    pub bounds: PixelRect,
    pub work_area: PixelRect,
}

pub fn primary_monitor_metrics() -> MonitorMetrics {
    unsafe {
        let hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        if !hmon.is_null() {
            let mut info: MONITORINFO = core::mem::zeroed();
            info.cbSize = core::mem::size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(hmon, &mut info) != 0 {
                let bounds = rect_to_pixel_rect(info.rcMonitor);
                let work_area = rect_to_pixel_rect(info.rcWork);
                return MonitorMetrics { bounds, work_area };
            }
        }
        let w = GetSystemMetrics(SM_CXSCREEN).max(1) as u32;
        let h = GetSystemMetrics(SM_CYSCREEN).max(1) as u32;
        let bounds = PixelRect {
            x: 0,
            y: 0,
            width: w,
            height: h,
        };
        MonitorMetrics {
            bounds,
            work_area: bounds,
        }
    }
}

fn rect_to_pixel_rect(r: RECT) -> PixelRect {
    PixelRect {
        x: r.left,
        y: r.top,
        width: (r.right - r.left).max(1) as u32,
        height: (r.bottom - r.top).max(1) as u32,
    }
}

#[derive(Debug, Clone, Copy)]
pub struct DesktopLayerHandles {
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
    let state = unsafe { &mut *(lparam as *mut DefViewSearch) };
    let cls = to_wide("SHELLDLL_DefView");
    let defview = unsafe { FindWindowExW(hwnd, null_mut(), cls.as_ptr(), null()) };
    if !defview.is_null() {
        state.defview = defview;
        state.host_top = hwnd;
        return 0;
    }
    1
}

/// Locates the desktop wallpaper host window:
/// - Win 10 / Win 11 <=23H2: top-level `WorkerW` sibling right behind `SHELLDLL_DefView`'s parent.
/// - Win 11 24H2+: `Progman` itself is `worker_parent` (`WS_EX_NOREDIRECTIONBITMAP`), placing
///   Wallper directly behind `SHELLDLL_DefView` and in front of `Progman`'s static `WorkerW` child.
pub fn discover_desktop_layer() -> Option<DesktopLayerHandles> {
    unsafe {
        let progman_cls = to_wide("Progman");
        let progman = FindWindowW(progman_cls.as_ptr(), null());
        if progman.is_null() {
            return None;
        }

        // Ask Progman to ensure the desktop WorkerW layer exists (classic + 24H2+).
        let mut _res = 0usize;
        let _ = SendMessageTimeoutW(progman, 0x052C, 0x000D, 0x0001, SMTO_NORMAL, 500, &mut _res);
        let _ = SendMessageTimeoutW(progman, 0x052C, 0, 0, SMTO_NORMAL, 500, &mut _res);

        let mut search = DefViewSearch {
            defview: null_mut(),
            host_top: null_mut(),
        };
        EnumWindows(Some(find_defview_proc), (&mut search as *mut DefViewSearch) as LPARAM);

        let worker_cls = to_wide("WorkerW");
        if !search.host_top.is_null() && search.host_top != progman {
            // Classic Win 10 / early Win 11: WorkerW sibling right behind host_top.
            let sibling_worker = FindWindowExW(null_mut(), search.host_top, worker_cls.as_ptr(), null());
            if !sibling_worker.is_null() {
                return Some(DesktopLayerHandles {
                    progman,
                    defview: search.defview,
                    worker_parent: sibling_worker,
                    bg_worker: null_mut(),
                    place_behind_defview: false,
                });
            }
        }

        // Win 11 24H2+: SHELLDLL_DefView and static wallpaper WorkerW are both children of Progman.
        // Parent directly to Progman right behind SHELLDLL_DefView and push WorkerW behind us.
        let defview_cls = to_wide("SHELLDLL_DefView");
        let progman_defview = if !search.defview.is_null() {
            search.defview
        } else {
            FindWindowExW(progman, null_mut(), defview_cls.as_ptr(), null())
        };
        let child_worker = FindWindowExW(progman, null_mut(), worker_cls.as_ptr(), null());

        Some(DesktopLayerHandles {
            progman,
            defview: progman_defview,
            worker_parent: progman,
            bg_worker: child_worker,
            place_behind_defview: !progman_defview.is_null(),
        })
    }
}

pub struct DesktopHostWindow {
    hwnd: HWND,
    hinstance: isize,
    pub layer: DesktopLayerHandles,
    pub metrics: MonitorMetrics,
}

impl DesktopHostWindow {
    /// Creates a child surface window inside `Progman` (Win 11 24H2+ behind `SHELLDLL_DefView` and
    /// above `WorkerW`) or sibling `WorkerW` (Win 10 / 23H2). Creating as `WS_CHILD` from the start
    /// allows DX12 flip-model swapchains to composite cleanly into Windows 11 24H2 DWM.
    pub fn create() -> Result<Self, String> {
        let layer = discover_desktop_layer()
            .ok_or_else(|| "Could not find Windows Progman desktop host".to_string())?;
        let metrics = primary_monitor_metrics();

        unsafe {
            let hinstance = GetModuleHandleW(null());
            let class_name = to_wide("WallperDesktopHostWnd");

            let wc = WNDCLASSEXW {
                cbSize: core::mem::size_of::<WNDCLASSEXW>() as u32,
                style: 0,
                lpfnWndProc: Some(host_wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinstance,
                hIcon: null_mut(),
                hCursor: null_mut(),
                hbrBackground: null_mut(),
                lpszMenuName: null(),
                lpszClassName: class_name.as_ptr(),
                hIconSm: null_mut(),
            };
            RegisterClassExW(&wc);

            let mut pt = POINT {
                x: metrics.bounds.x,
                y: metrics.bounds.y,
            };
            MapWindowPoints(null_mut(), layer.worker_parent, &mut pt, 1);

            let title = to_wide("Wallper Desktop Surface");
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | WS_CLIPCHILDREN,
                pt.x,
                pt.y,
                metrics.bounds.width as i32,
                metrics.bounds.height as i32,
                layer.worker_parent,
                null_mut(),
                hinstance,
                null(),
            );

            if hwnd.is_null() {
                return Err("CreateWindowExW failed for desktop host".to_string());
            }

            let mut host = Self {
                hwnd,
                hinstance: hinstance as isize,
                layer,
                metrics,
            };
            host.sync_position();
            Ok(host)
        }
    }

    pub fn attach_to_desktop(&mut self) {
        self.sync_position();
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub fn sync_position(&mut self) {
        self.metrics = primary_monitor_metrics();
        unsafe {
            if IsWindow(self.layer.worker_parent) == 0 {
                if let Some(fresh) = discover_desktop_layer() {
                    self.layer = fresh;
                }
            }
            let mut pt = POINT {
                x: self.metrics.bounds.x,
                y: self.metrics.bounds.y,
            };
            MapWindowPoints(null_mut(), self.layer.worker_parent, &mut pt, 1);

            let insert_after = if self.layer.place_behind_defview && !self.layer.defview.is_null() {
                self.layer.defview
            } else {
                null_mut()
            };

            SetWindowPos(
                self.hwnd,
                insert_after,
                pt.x,
                pt.y,
                self.metrics.bounds.width as i32,
                self.metrics.bounds.height as i32,
                SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_FRAMECHANGED,
            );
            if !self.layer.bg_worker.is_null() && IsWindow(self.layer.bg_worker) != 0 {
                SetWindowPos(
                    self.layer.bg_worker,
                    self.hwnd,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    }

    pub fn set_visible(&self, visible: bool) {
        unsafe {
            ShowWindow(
                self.hwnd,
                if visible {
                    SW_SHOWNA
                } else {
                    windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE
                },
            );
            if !visible {
                refresh_desktop_surface(self.layer);
            }
        }
    }
}

impl Drop for DesktopHostWindow {
    fn drop(&mut self) {
        unsafe {
            if !self.hwnd.is_null() {
                DestroyWindow(self.hwnd);
                self.hwnd = null_mut();
            }
            refresh_desktop_surface(self.layer);
        }
    }
}

unsafe fn refresh_desktop_surface(layer: DesktopLayerHandles) {
    unsafe {
        let _ = InvalidateRect(layer.worker_parent, null(), 1);
        let _ = RedrawWindow(
            layer.progman,
            null(),
            null_mut(),
            RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW,
        );
    }
}

unsafe extern "system" fn host_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: windows_sys::Win32::Foundation::WPARAM,
    lparam: LPARAM,
) -> windows_sys::Win32::Foundation::LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

impl HasWindowHandle for DesktopHostWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let raw_hwnd = NonZeroIsize::new(self.hwnd as isize).ok_or(HandleError::Unavailable)?;
        let mut handle = Win32WindowHandle::new(raw_hwnd);
        handle.hinstance = NonZeroIsize::new(self.hinstance);
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Win32(handle)) })
    }
}

impl HasDisplayHandle for DesktopHostWindow {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(unsafe { DisplayHandle::borrow_raw(RawDisplayHandle::Windows(WindowsDisplayHandle::new())) })
    }
}
