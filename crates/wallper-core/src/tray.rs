#[cfg(windows)]
use crate::auto_pause::{WTS_SESSION_LOCK, WTS_SESSION_UNLOCK};
#[cfg(windows)]
use crate::win32_host::to_wide;
use std::collections::BTreeMap;
use std::path::PathBuf;
#[cfg(windows)]
use std::ptr::{null, null_mut};
#[cfg(windows)]
use std::sync::OnceLock;
use std::sync::mpsc::Sender;
use wallper_shared::catalog::PauseMode;
use wallper_shared::manifest::ParamValue;
#[cfg(windows)]
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
#[cfg(windows)]
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
#[cfg(windows)]
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
};
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIcon, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon,
    DestroyMenu, DestroyWindow, GetCursorPos, MF_SEPARATOR, MF_STRING, PostMessageW, PostQuitMessage,
    RegisterClassExW, RegisterWindowMessageW, SetForegroundWindow, TPM_BOTTOMALIGN, TPM_LEFTALIGN,
    TrackPopupMenu, WM_APP, WM_COMMAND, WM_DESTROY, WM_DISPLAYCHANGE, WM_LBUTTONDBLCLK,
    WM_LBUTTONUP, WM_NULL, WM_POWERBROADCAST, WM_RBUTTONUP, WM_WTSSESSION_CHANGE, WNDCLASSEXW,
    WS_POPUP,
};

#[cfg(windows)]
pub const WM_APP_TRAY: u32 = WM_APP + 1;
#[cfg(windows)]
pub const WM_APP_WAKE: u32 = WM_APP + 2;

#[cfg(windows)]
const CMD_OPEN_UI: usize = 1001;
#[cfg(windows)]
const CMD_TOGGLE_PAUSE: usize = 1002;
#[cfg(windows)]
const CMD_STOP_WALLPAPER: usize = 1003;
#[cfg(windows)]
const CMD_QUIT: usize = 1004;

#[cfg(windows)]
const PBT_APMSUSPEND: usize = 0x0004;
#[cfg(windows)]
const PBT_APMRESUMEAUTOMATIC: usize = 0x0012;
#[cfg(windows)]
const PBT_APMRESUMESUSPEND: usize = 0x0007;

#[derive(Debug)]
pub enum CoreCommand {
    ApplyWallpaper {
        id: String,
        reply: Option<Sender<Result<String, String>>>,
    },
    StopWallpaper {
        reply: Option<Sender<Result<String, String>>>,
    },
    UpdateParams {
        id: String,
        params: BTreeMap<String, ParamValue>,
        reply: Option<Sender<Result<String, String>>>,
    },
    SetManualPause {
        paused: bool,
        reply: Option<Sender<Result<String, String>>>,
    },
    UpdateSettings {
        target_fps: Option<f32>,
        pause_mode: Option<PauseMode>,
        auto_pause_maximized: Option<bool>,
        static_camera: Option<bool>,
        reply: Option<Sender<Result<String, String>>>,
    },
    ToggleManualPause,
    OpenUi {
        select_id: Option<String>,
    },
    RefreshCatalog,
    HotReloadPaths(Vec<PathBuf>),
    SessionLocked(bool),
    DisplaySleeping(bool),
    DisplayChanged,
    Quit,
}

#[cfg(windows)]
pub use win32_tray::TrayController;

#[cfg(windows)]
mod win32_tray {
    use super::*;

    static CONTROLLER_TX: OnceLock<Sender<CoreCommand>> = OnceLock::new();
static TASKBAR_CREATED_MSG: OnceLock<u32> = OnceLock::new();
static TRAY_ICON_HANDLE: OnceLock<isize> = OnceLock::new();
static PAUSED_FLAG: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub struct TrayController {
    hwnd: HWND,
    hicon: windows_sys::Win32::UI::WindowsAndMessaging::HICON,
}

impl TrayController {
    pub fn create(tx: Sender<CoreCommand>) -> Result<Self, String> {
        let _ = CONTROLLER_TX.set(tx);
        unsafe {
            let hinstance = GetModuleHandleW(null());
            let taskbar_msg_name = to_wide("TaskbarCreated");
            let taskbar_created_msg = RegisterWindowMessageW(taskbar_msg_name.as_ptr());
            let _ = TASKBAR_CREATED_MSG.set(taskbar_created_msg);

            let class_name = to_wide("WallperControllerWnd");
            let wc = WNDCLASSEXW {
                cbSize: core::mem::size_of::<WNDCLASSEXW>() as u32,
                style: 0,
                lpfnWndProc: Some(controller_wnd_proc),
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

            let title = to_wide("Wallper Controller");
            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                hinstance,
                null(),
            );
            if hwnd.is_null() {
                return Err("Failed to create Wallper controller window".to_string());
            }

            let hicon = create_wallper_tray_icon(hinstance);
            let _ = TRAY_ICON_HANDLE.set(hicon as isize);
            add_tray_icon(hwnd, hicon);

            Ok(Self { hwnd, hicon })
        }
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub fn set_paused_menu_state(&self, paused: bool) {
        PAUSED_FLAG.store(paused, std::sync::atomic::Ordering::Relaxed);
    }
}

impl Drop for TrayController {
    fn drop(&mut self) {
        unsafe {
            if !self.hwnd.is_null() {
                let mut nid: NOTIFYICONDATAW = core::mem::zeroed();
                nid.cbSize = core::mem::size_of::<NOTIFYICONDATAW>() as u32;
                nid.hWnd = self.hwnd;
                nid.uID = 1;
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                DestroyWindow(self.hwnd);
                self.hwnd = null_mut();
            }
            if !self.hicon.is_null() {
                DestroyIcon(self.hicon);
                self.hicon = null_mut();
            }
        }
    }
}

unsafe fn add_tray_icon(
    hwnd: HWND,
    hicon: windows_sys::Win32::UI::WindowsAndMessaging::HICON,
) {
    unsafe {
        let mut nid: NOTIFYICONDATAW = core::mem::zeroed();
        nid.cbSize = core::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_APP_TRAY;
        nid.hIcon = hicon;

        let tip = to_wide("Wallper — Interactive Wallpaper Engine");
        let len = tip.len().min(nid.szTip.len());
        nid.szTip[..len].copy_from_slice(&tip[..len]);

        let _ = Shell_NotifyIconW(NIM_ADD, &nid);
    }
}

/// Builds the crisp 32x32 desktop-wave & interactive-pulse tray icon from `assets/wallper_tray_32.png`.
unsafe fn create_wallper_tray_icon(
    hinstance: windows_sys::Win32::Foundation::HINSTANCE,
) -> windows_sys::Win32::UI::WindowsAndMessaging::HICON {
    const W: usize = 32;
    const H: usize = 32;
    const PNG_BYTES: &[u8] = include_bytes!("../../../assets/wallper_tray_32.png");

    let mut and_mask = [0xFFu8; (W / 8) * H];
    let mut xor_bits = [0u8; W * H * 4]; // BGRA

    if let Ok(decoded) = image::load_from_memory(PNG_BYTES) {
        let rgba = decoded.to_rgba8();
        for y in 0..H {
            for x in 0..W {
                let p = rgba.get_pixel(x as u32, y as u32).0;
                let idx = (y * W + x) * 4;
                xor_bits[idx] = p[2]; // B
                xor_bits[idx + 1] = p[1]; // G
                xor_bits[idx + 2] = p[0]; // R
                xor_bits[idx + 3] = p[3]; // A
                if p[3] >= 24 {
                    let bit_byte = y * (W / 8) + (x / 8);
                    let bit_mask = 1u8 << (7 - (x % 8));
                    and_mask[bit_byte] &= !bit_mask;
                }
            }
        }
    }

    unsafe {
        CreateIcon(
            hinstance,
            W as i32,
            H as i32,
            1,
            32,
            and_mask.as_ptr(),
            xor_bits.as_ptr(),
        )
    }
}

unsafe extern "system" fn controller_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if let Some(&tb_msg) = TASKBAR_CREATED_MSG.get() {
        if msg == tb_msg && tb_msg != 0 {
            if let Some(&icon_ptr) = TRAY_ICON_HANDLE.get() {
                unsafe { add_tray_icon(hwnd, icon_ptr as _) };
            }
            return 0;
        }
    }

    match msg {
        WM_APP_TRAY => {
            let event = (lparam as u32) & 0xFFFF;
            if event == WM_LBUTTONDBLCLK || event == WM_LBUTTONUP {
                if let Some(tx) = CONTROLLER_TX.get() {
                    let _ = tx.send(CoreCommand::OpenUi { select_id: None });
                }
            } else if event == WM_RBUTTONUP {
                unsafe { show_context_menu(hwnd) };
            }
            0
        }
        WM_COMMAND => {
            let cmd = wparam & 0xFFFF;
            if let Some(tx) = CONTROLLER_TX.get() {
                match cmd {
                    CMD_OPEN_UI => {
                        let _ = tx.send(CoreCommand::OpenUi { select_id: None });
                    }
                    CMD_TOGGLE_PAUSE => {
                        let _ = tx.send(CoreCommand::ToggleManualPause);
                    }
                    CMD_STOP_WALLPAPER => {
                        let _ = tx.send(CoreCommand::StopWallpaper { reply: None });
                    }
                    CMD_QUIT => {
                        let _ = tx.send(CoreCommand::Quit);
                        unsafe { PostQuitMessage(0) };
                    }
                    _ => {}
                }
            }
            0
        }
        WM_WTSSESSION_CHANGE => {
            if let Some(tx) = CONTROLLER_TX.get() {
                if wparam == WTS_SESSION_LOCK {
                    let _ = tx.send(CoreCommand::SessionLocked(true));
                } else if wparam == WTS_SESSION_UNLOCK {
                    let _ = tx.send(CoreCommand::SessionLocked(false));
                }
            }
            0
        }
        WM_POWERBROADCAST => {
            if let Some(tx) = CONTROLLER_TX.get() {
                if wparam == PBT_APMSUSPEND {
                    let _ = tx.send(CoreCommand::DisplaySleeping(true));
                } else if wparam == PBT_APMRESUMEAUTOMATIC || wparam == PBT_APMRESUMESUSPEND {
                    let _ = tx.send(CoreCommand::DisplaySleeping(false));
                }
            }
            1
        }
        WM_DISPLAYCHANGE => {
            if let Some(tx) = CONTROLLER_TX.get() {
                let _ = tx.send(CoreCommand::DisplayChanged);
            }
            0
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

unsafe fn show_context_menu(hwnd: HWND) {
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        let paused = PAUSED_FLAG.load(std::sync::atomic::Ordering::Relaxed);
        let open_lbl = to_wide("Open Wallper");
        let pause_lbl = to_wide(if paused {
            "Resume Wallpaper"
        } else {
            "Pause Wallpaper"
        });
        let stop_lbl = to_wide("Stop Live Wallpaper");
        let quit_lbl = to_wide("Quit Wallper");

        let _ = AppendMenuW(menu, MF_STRING, CMD_OPEN_UI, open_lbl.as_ptr());
        let _ = AppendMenuW(menu, MF_STRING, CMD_TOGGLE_PAUSE, pause_lbl.as_ptr());
        let _ = AppendMenuW(menu, MF_STRING, CMD_STOP_WALLPAPER, stop_lbl.as_ptr());
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, null());
        let _ = AppendMenuW(menu, MF_STRING, CMD_QUIT, quit_lbl.as_ptr());

        let mut pt = POINT { x: 0, y: 0 };
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let _ = TrackPopupMenu(
            menu,
            TPM_LEFTALIGN | TPM_BOTTOMALIGN,
            pt.x,
            pt.y,
            0,
            hwnd,
            null(),
        );
        let _ = PostMessageW(hwnd, WM_NULL, 0, 0);
        let _ = DestroyMenu(menu);
    }
}
}
