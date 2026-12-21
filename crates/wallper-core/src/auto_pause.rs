use wallper_shared::catalog::PauseMode;
#[cfg(windows)]
use windows_sys::Win32::Foundation::HWND;
#[cfg(windows)]
use windows_sys::Win32::System::RemoteDesktop::{
    NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
};

#[cfg(windows)]
pub const WTS_SESSION_LOCK: usize = 7;
#[cfg(windows)]
pub const WTS_SESSION_UNLOCK: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PauseSnapshot {
    pub paused: bool,
    pub reason: Option<String>,
}

pub struct AutoPauseController {
    #[cfg(windows)]
    registered_hwnd: Option<HWND>,
    pub manual_paused: bool,
    pub session_locked: bool,
    pub display_off: bool,
    pub pause_mode: PauseMode,
    pub occlusion_override: bool,
}

impl AutoPauseController {
    pub fn new() -> Self {
        Self {
            #[cfg(windows)]
            registered_hwnd: None,
            manual_paused: false,
            session_locked: false,
            display_off: false,
            pause_mode: PauseMode::Maximized,
            occlusion_override: false,
        }
    }

    #[cfg(windows)]
    pub fn attach_session_notifications(&mut self, hwnd: HWND) {
        unsafe {
            if WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) != 0 {
                self.registered_hwnd = Some(hwnd);
            }
        }
    }

    pub fn evaluate(&mut self, primary_occluded: bool, has_open_window: bool) -> PauseSnapshot {
        let condition_met = match self.pause_mode {
            PauseMode::AlwaysActive => false,
            PauseMode::Maximized => primary_occluded,
            PauseMode::AnyWindow => has_open_window,
        };
        if !condition_met {
            self.occlusion_override = false;
        }
        if self.manual_paused {
            return PauseSnapshot {
                paused: true,
                reason: Some("manual".to_string()),
            };
        }
        if self.session_locked {
            return PauseSnapshot {
                paused: true,
                reason: Some("session_locked".to_string()),
            };
        }
        if self.display_off {
            return PauseSnapshot {
                paused: true,
                reason: Some("display_off".to_string()),
            };
        }
        if condition_met && !self.occlusion_override {
            let reason = match self.pause_mode {
                PauseMode::Maximized => "fullscreen_or_maximized",
                PauseMode::AnyWindow => "window_open",
                PauseMode::AlwaysActive => unreachable!(),
            };
            return PauseSnapshot {
                paused: true,
                reason: Some(reason.to_string()),
            };
        }
        PauseSnapshot {
            paused: false,
            reason: None,
        }
    }
}

impl Drop for AutoPauseController {
    fn drop(&mut self) {
        #[cfg(windows)]
        if let Some(hwnd) = self.registered_hwnd.take() {
            unsafe {
                let _ = WTSUnRegisterSessionNotification(hwnd);
            }
        }
    }
}
