//! Native macOS menu-bar `NSStatusItem` tray controller built with typed ObjC calls.

use crate::macos_objc::*;
use crate::tray::CoreCommand;
use std::ffi::{CString, c_void};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::OnceLock;

static TRAY_TX: OnceLock<Sender<CoreCommand>> = OnceLock::new();
static PAUSED_FLAG: AtomicBool = AtomicBool::new(false);

pub struct TrayController {
    status_item: Id,
    pause_item: Id,
    target: Id,
}

impl TrayController {
    pub fn create(tx: Sender<CoreCommand>) -> Result<Self, String> {
        let _ = TRAY_TX.set(tx);
        let (status_item, pause_item, target) = autoreleasepool(|| unsafe {
            let target_cls = ensure_tray_target_class();
            if target_cls.is_null() {
                return (null_mut(), null_mut(), null_mut());
            }
            let target = msg_send_id0(msg_send_id0(target_cls, sel("alloc")), sel("init"));

            let status_bar = msg_send_id0(class("NSStatusBar"), sel("systemStatusBar"));
            let item = msg_send_id_f64(
                status_bar,
                sel("statusItemWithLength:"),
                NS_VARIABLE_STATUS_ITEM_LENGTH,
            );
            if item.is_null() {
                return (null_mut(), null_mut(), target);
            }
            msg_send_id0(item, sel("retain"));

            let button = msg_send_id0(item, sel("button"));
            if !button.is_null() {
                let png = include_bytes!("../../../assets/wallper_tray_32.png");
                let ns_data = msg_send_id_bytes(
                    class("NSData"),
                    sel("dataWithBytes:length:"),
                    png.as_ptr().cast::<c_void>(),
                    png.len() as _,
                );
                let img = if !ns_data.is_null() {
                    msg_send_id_id(
                        msg_send_id0(class("NSImage"), sel("alloc")),
                        sel("initWithData:"),
                        ns_data,
                    )
                } else {
                    null_mut()
                };
                if !img.is_null() {
                    msg_send_void_size(
                        img,
                        sel("setSize:"),
                        CGSize {
                            width: 18.0,
                            height: 18.0,
                        },
                    );
                    msg_send_void_bool(img, sel("setTemplate:"), true);
                    msg_send_void_id(button, sel("setImage:"), img);
                    msg_send_void0(img, sel("release"));
                } else {
                    msg_send_void_id(button, sel("setTitle:"), nsstring("W"));
                }
                msg_send_void_id(
                    button,
                    sel("setToolTip:"),
                    nsstring("Wallper — Interactive Wallpaper Engine"),
                );
            }

            let menu = msg_send_id0(msg_send_id0(class("NSMenu"), sel("alloc")), sel("init"));
            let empty = nsstring("");

            let open_item = make_menu_item("Open Wallper", sel("wallperOpenUi:"), empty, target);
            let pause_item = make_menu_item("Pause Wallpaper", sel("wallperTogglePause:"), empty, target);
            let stop_item = make_menu_item("Stop Live Wallpaper", sel("wallperStop:"), empty, target);
            let sep = msg_send_id0(class("NSMenuItem"), sel("separatorItem"));
            let quit_item = make_menu_item("Quit Wallper", sel("wallperQuit:"), empty, target);

            msg_send_void_id(menu, sel("addItem:"), open_item);
            msg_send_void_id(menu, sel("addItem:"), pause_item);
            msg_send_void_id(menu, sel("addItem:"), stop_item);
            msg_send_void_id(menu, sel("addItem:"), sep);
            msg_send_void_id(menu, sel("addItem:"), quit_item);
            msg_send_void_id(item, sel("setMenu:"), menu);

            // Keep `pause_item` alive for label updates.
            msg_send_id0(pause_item, sel("retain"));

            (item, pause_item, target)
        });

        if status_item.is_null() {
            return Err("Failed to create macOS menu bar NSStatusItem".to_string());
        }

        Ok(Self {
            status_item,
            pause_item,
            target,
        })
    }

    pub fn set_paused_menu_state(&self, paused: bool) {
        let prev = PAUSED_FLAG.swap(paused, Ordering::Relaxed);
        if prev != paused && !self.pause_item.is_null() {
            autoreleasepool(|| unsafe {
                let label = if paused {
                    "Resume Wallpaper"
                } else {
                    "Pause Wallpaper"
                };
                msg_send_void_id(self.pause_item, sel("setTitle:"), nsstring(label));
            });
        }
    }
}

impl Drop for TrayController {
    fn drop(&mut self) {
        autoreleasepool(|| unsafe {
            if !self.status_item.is_null() {
                let status_bar = msg_send_id0(class("NSStatusBar"), sel("systemStatusBar"));
                msg_send_void_id(status_bar, sel("removeStatusItem:"), self.status_item);
                msg_send_void0(self.status_item, sel("release"));
                self.status_item = null_mut();
            }
            if !self.pause_item.is_null() {
                msg_send_void0(self.pause_item, sel("release"));
                self.pause_item = null_mut();
            }
            if !self.target.is_null() {
                msg_send_void0(self.target, sel("release"));
                self.target = null_mut();
            }
        });
    }
}

unsafe fn make_menu_item(title: &str, action: Sel, key_equiv: Id, target: Id) -> Id {
    let alloc = unsafe { msg_send_id0(class("NSMenuItem"), sel("alloc")) };
    let item = unsafe {
        msg_send_init_menu_item(
            alloc,
            sel("initWithTitle:action:keyEquivalent:"),
            nsstring(title),
            action,
            key_equiv,
        )
    };
    unsafe { msg_send_void_id(item, sel("setTarget:"), target) };
    item
}

unsafe fn ensure_tray_target_class() -> Class {
    let existing = unsafe { class("WallperTrayTarget") };
    if !existing.is_null() {
        return existing;
    }
    let super_cls = unsafe { class("NSObject") };
    let name = CString::new("WallperTrayTarget").unwrap();
    let cls = unsafe { objc_allocateClassPair(super_cls, name.as_ptr(), 0) };
    if cls.is_null() {
        return null_mut();
    }
    let sig = CString::new("v@:@").unwrap();
    unsafe {
        class_addMethod(
            cls,
            sel("wallperOpenUi:"),
            tray_open_ui as *const c_void,
            sig.as_ptr(),
        );
        class_addMethod(
            cls,
            sel("wallperTogglePause:"),
            tray_toggle_pause as *const c_void,
            sig.as_ptr(),
        );
        class_addMethod(
            cls,
            sel("wallperStop:"),
            tray_stop as *const c_void,
            sig.as_ptr(),
        );
        class_addMethod(
            cls,
            sel("wallperQuit:"),
            tray_quit as *const c_void,
            sig.as_ptr(),
        );
        objc_registerClassPair(cls);
    }
    cls
}

extern "C" fn tray_open_ui(_this: Id, _cmd: Sel, _sender: Id) {
    if let Some(tx) = TRAY_TX.get() {
        let _ = tx.send(CoreCommand::OpenUi { select_id: None });
    }
}

extern "C" fn tray_toggle_pause(_this: Id, _cmd: Sel, _sender: Id) {
    if let Some(tx) = TRAY_TX.get() {
        let _ = tx.send(CoreCommand::ToggleManualPause);
    }
}

extern "C" fn tray_stop(_this: Id, _cmd: Sel, _sender: Id) {
    if let Some(tx) = TRAY_TX.get() {
        let _ = tx.send(CoreCommand::StopWallpaper { reply: None });
    }
}

extern "C" fn tray_quit(_this: Id, _cmd: Sel, _sender: Id) {
    if let Some(tx) = TRAY_TX.get() {
        let _ = tx.send(CoreCommand::Quit);
    }
}
