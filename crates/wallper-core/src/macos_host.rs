//! macOS native desktop wallpaper window host (`NSWindow` at `kCGDesktopWindowLevel`),
//! monitor metrics, single-instance lockfile, and AppKit event pumping.

use crate::macos_objc::*;
use raw_window_handle::{
    AppKitDisplayHandle, AppKitWindowHandle, DisplayHandle, HandleError, HasDisplayHandle,
    HasWindowHandle, RawDisplayHandle, RawWindowHandle, WindowHandle,
};
use std::fs::{File, OpenOptions};
use std::os::unix::io::AsRawFd;
use std::ptr::{NonNull, null_mut};

pub struct SingleInstanceGuard {
    _file: File,
}

pub fn acquire_single_instance() -> Result<SingleInstanceGuard, ()> {
    let dir = wallper_shared::paths::local_data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let lock_path = dir.join("wallper-core.lock");
    let file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(&lock_path)
        .map_err(|_| ())?;
    let rc = unsafe { flock(file.as_raw_fd(), LOCK_EX | LOCK_NB) };
    if rc != 0 {
        return Err(());
    }
    Ok(SingleInstanceGuard { _file: file })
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
    pub backing_scale_x100: u32,
}

impl MonitorMetrics {
    pub fn backing_scale(&self) -> f64 {
        (self.backing_scale_x100 as f64 / 100.0).max(1.0)
    }

    pub fn drawable_size(&self) -> (u32, u32) {
        let s = self.backing_scale();
        (
            ((self.bounds.width as f64) * s).round().max(1.0) as u32,
            ((self.bounds.height as f64) * s).round().max(1.0) as u32,
        )
    }
}

pub fn primary_monitor_metrics() -> MonitorMetrics {
    autoreleasepool(|| unsafe {
        let display_id = CGMainDisplayID();
        let cg_bounds = CGDisplayBounds(display_id);
        let bounds = PixelRect {
            x: cg_bounds.origin.x.round() as i32,
            y: cg_bounds.origin.y.round() as i32,
            width: cg_bounds.size.width.round().max(1.0) as u32,
            height: cg_bounds.size.height.round().max(1.0) as u32,
        };

        let mut work_area = bounds;
        let mut backing_scale = 1.0f64;

        let main_screen = msg_send_id0(class("NSScreen"), sel("mainScreen"));
        if !main_screen.is_null() {
            let scale = msg_send_f64_0(main_screen, sel("backingScaleFactor"));
            if scale >= 1.0 {
                backing_scale = scale;
            }
            let vis = msg_send_rect0(main_screen, sel("visibleFrame"));
            let full = msg_send_rect0(main_screen, sel("frame"));
            if full.size.height > 0.0 && vis.size.width > 0.0 && vis.size.height > 0.0 {
                // Convert AppKit bottom-left origin to top-left origin matching CGDisplayBounds.
                let top_y = (full.origin.y + full.size.height) - (vis.origin.y + vis.size.height);
                work_area = PixelRect {
                    x: (vis.origin.x - full.origin.x).round() as i32 + bounds.x,
                    y: top_y.round() as i32 + bounds.y,
                    width: vis.size.width.round().max(1.0) as u32,
                    height: vis.size.height.round().max(1.0) as u32,
                };
            }
        }

        MonitorMetrics {
            bounds,
            work_area,
            backing_scale_x100: (backing_scale * 100.0).round() as u32,
        }
    })
}

/// Initializes `NSApplication` as an accessory (menu-bar agent) app with no Dock icon.
pub fn init_nsapp() {
    autoreleasepool(|| unsafe {
        let app = shared_nsapp();
        if !app.is_null() {
            msg_send_void_long(
                app,
                sel("setActivationPolicy:"),
                NS_APPLICATION_ACTIVATION_POLICY_ACCESSORY,
            );
            msg_send_void0(app, sel("finishLaunching"));
        }
    });
}

/// Drains pending AppKit / Cocoa events without blocking the frame loop.
pub fn pump_appkit_events() {
    autoreleasepool(|| unsafe {
        let app = shared_nsapp();
        if app.is_null() {
            return;
        }
        let distant_past = msg_send_id0(class("NSDate"), sel("distantPast"));
        let mode = nsstring("kCFRunLoopDefaultMode");
        loop {
            let ev = msg_send_next_event(
                app,
                sel("nextEventMatchingMask:untilDate:inMode:dequeue:"),
                NS_EVENT_MASK_ANY,
                distant_past,
                mode,
                true,
            );
            if ev.is_null() {
                break;
            }
            msg_send_void_id(app, sel("sendEvent:"), ev);
        }
        msg_send_void0(app, sel("updateWindows"));
    });
}

pub struct DesktopHostWindow {
    ns_window: Id,
    ns_view: Id,
    pub metrics: MonitorMetrics,
    visible: bool,
}

impl DesktopHostWindow {
    pub fn create() -> Result<Self, String> {
        let metrics = primary_monitor_metrics();
        let (ns_window, ns_view) = autoreleasepool(|| unsafe {
            let main_screen = msg_send_id0(class("NSScreen"), sel("mainScreen"));
            let frame = if !main_screen.is_null() {
                msg_send_rect0(main_screen, sel("frame"))
            } else {
                CGRect {
                    origin: CGPoint { x: 0.0, y: 0.0 },
                    size: CGSize {
                        width: metrics.bounds.width as f64,
                        height: metrics.bounds.height as f64,
                    },
                }
            };

            let win_alloc = msg_send_id0(class("NSWindow"), sel("alloc"));
            let win = msg_send_init_window(
                win_alloc,
                sel("initWithContentRect:styleMask:backing:defer:"),
                frame,
                NS_WINDOW_STYLE_MASK_BORDERLESS,
                NS_BACKING_STORE_BUFFERED,
                false,
            );
            if win.is_null() {
                return (null_mut(), null_mut());
            }

            let level = CGWindowLevelForKey(K_CG_DESKTOP_WINDOW_LEVEL_KEY);
            msg_send_void_long(win, sel("setLevel:"), level as _);
            msg_send_void_ulong(
                win,
                sel("setCollectionBehavior:"),
                NS_WINDOW_COLLECTION_BEHAVIOR_CAN_JOIN_ALL_SPACES
                    | NS_WINDOW_COLLECTION_BEHAVIOR_STATIONARY
                    | NS_WINDOW_COLLECTION_BEHAVIOR_IGNORES_CYCLE,
            );
            msg_send_void_bool(win, sel("setIgnoresMouseEvents:"), true);
            msg_send_void_bool(win, sel("setOpaque:"), true);
            msg_send_void_bool(win, sel("setHasShadow:"), false);
            msg_send_void_bool(win, sel("setReleasedWhenClosed:"), false);
            msg_send_void_bool(win, sel("setHidesOnDeactivate:"), false);
            msg_send_void_id(win, sel("setTitle:"), nsstring("Wallper Desktop"));

            let view_bounds = CGRect {
                origin: CGPoint { x: 0.0, y: 0.0 },
                size: frame.size,
            };
            let view_alloc = msg_send_id0(class("NSView"), sel("alloc"));
            let view = msg_send_init_view(view_alloc, sel("initWithFrame:"), view_bounds);
            if view.is_null() {
                msg_send_void0(win, sel("close"));
                return (null_mut(), null_mut());
            }
            // Enable layer backing so wgpu-hal's Metal backend creates/attaches a CAMetalLayer.
            msg_send_void_bool(view, sel("setWantsLayer:"), true);
            let scale = metrics.backing_scale();
            let layer = msg_send_id0(view, sel("layer"));
            if !layer.is_null() {
                msg_send_void_f64(layer, sel("setContentsScale:"), scale);
            }
            msg_send_void_id(win, sel("setContentView:"), view);
            (win, view)
        });

        if ns_window.is_null() || ns_view.is_null() {
            return Err("Failed to create macOS desktop NSWindow".to_string());
        }

        Ok(Self {
            ns_window,
            ns_view,
            metrics,
            visible: false,
        })
    }

    pub fn attach_to_desktop(&mut self) {
        self.sync_position();
        self.set_visible(true);
    }

    pub fn sync_position(&mut self) {
        self.metrics = primary_monitor_metrics();
        autoreleasepool(|| unsafe {
            let main_screen = msg_send_id0(class("NSScreen"), sel("mainScreen"));
            if main_screen.is_null() {
                return;
            }
            let frame = msg_send_rect0(main_screen, sel("frame"));
            msg_send_void_rect_bool(self.ns_window, sel("setFrame:display:"), frame, true);
            let level = CGWindowLevelForKey(K_CG_DESKTOP_WINDOW_LEVEL_KEY);
            msg_send_void_long(self.ns_window, sel("setLevel:"), level as _);
            let layer = msg_send_id0(self.ns_view, sel("layer"));
            if !layer.is_null() {
                msg_send_void_f64(layer, sel("setContentsScale:"), self.metrics.backing_scale());
            }
        });
    }

    pub fn set_visible(&mut self, visible: bool) {
        if self.visible == visible {
            return;
        }
        autoreleasepool(|| unsafe {
            if visible {
                msg_send_void_id(self.ns_window, sel("orderBack:"), null_mut());
            } else {
                msg_send_void_id(self.ns_window, sel("orderOut:"), null_mut());
            }
        });
        self.visible = visible;
    }

    pub fn drawable_size(&self) -> (u32, u32) {
        self.metrics.drawable_size()
    }
}

impl Drop for DesktopHostWindow {
    fn drop(&mut self) {
        autoreleasepool(|| unsafe {
            if !self.ns_window.is_null() {
                msg_send_void_id(self.ns_window, sel("orderOut:"), null_mut());
                msg_send_void0(self.ns_window, sel("close"));
                msg_send_void0(self.ns_window, sel("release"));
                self.ns_window = null_mut();
            }
            if !self.ns_view.is_null() {
                msg_send_void0(self.ns_view, sel("release"));
                self.ns_view = null_mut();
            }
        });
    }
}

impl HasWindowHandle for DesktopHostWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let view = NonNull::new(self.ns_view).ok_or(HandleError::Unavailable)?;
        let handle = AppKitWindowHandle::new(view);
        // SAFETY: `ns_view` remains valid for the lifetime of `DesktopHostWindow`.
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::AppKit(handle)) })
    }
}

impl HasDisplayHandle for DesktopHostWindow {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        let handle = AppKitDisplayHandle::new();
        Ok(unsafe { DisplayHandle::borrow_raw(RawDisplayHandle::AppKit(handle)) })
    }
}
