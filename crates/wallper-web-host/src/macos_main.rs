//! Native macOS `WKWebView` desktop host for HTML/JS web wallpapers (e.g. `lofi-room`).

#![allow(non_camel_case_types, non_snake_case, dead_code)]

use crate::{
    CliArgs, HostAction, load_initial_params_and_camera, map_ws_broadcast, parse_args,
    send_http_param_update,
};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::ffi::{CString, c_char, c_double, c_int, c_long, c_ulong, c_void};
use std::ptr::null_mut;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use wallper_shared::ipc::WsBroadcast;

type Id = *mut c_void;
type Class = *mut c_void;
type Sel = *mut c_void;
type Imp = *const c_void;
type CGWindowLevel = i32;
type CGWindowLevelKey = i32;

const YES: i8 = 1;
const NO: i8 = 0;

const NS_APPLICATION_ACTIVATION_POLICY_ACCESSORY: c_long = 1;
const NS_WINDOW_STYLE_MASK_BORDERLESS: c_ulong = 0;
const NS_WINDOW_STYLE_MASK_TITLED: c_ulong = 1 << 0;
const NS_WINDOW_STYLE_MASK_CLOSABLE: c_ulong = 1 << 1;
const NS_WINDOW_STYLE_MASK_RESIZABLE: c_ulong = 1 << 3;
const NS_BACKING_STORE_BUFFERED: c_ulong = 2;
const NS_WINDOW_COLLECTION_BEHAVIOR_CAN_JOIN_ALL_SPACES: c_ulong = 1 << 0;
const NS_WINDOW_COLLECTION_BEHAVIOR_STATIONARY: c_ulong = 1 << 4;
const NS_WINDOW_COLLECTION_BEHAVIOR_IGNORES_CYCLE: c_ulong = 1 << 6;
const NS_EVENT_MASK_ANY: u64 = u64::MAX;
const K_CG_DESKTOP_WINDOW_LEVEL_KEY: CGWindowLevelKey = 2;
const WK_USER_SCRIPT_INJECTION_TIME_AT_DOCUMENT_START: c_long = 0;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct CGPoint {
    x: c_double,
    y: c_double,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct CGSize {
    width: c_double,
    height: c_double,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct CGRect {
    origin: CGPoint,
    size: CGSize,
}

#[link(name = "objc", kind = "dylib")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> Class;
    fn sel_registerName(name: *const c_char) -> Sel;
    fn objc_msgSend();
    #[cfg(target_arch = "x86_64")]
    fn objc_msgSend_stret();
    fn objc_allocateClassPair(superclass: Class, name: *const c_char, extra_bytes: usize) -> Class;
    fn objc_registerClassPair(cls: Class);
    fn class_addMethod(cls: Class, name: Sel, imp: Imp, types: *const c_char) -> i8;
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(pool: *mut c_void);
}

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

#[link(name = "Foundation", kind = "framework")]
unsafe extern "C" {}

#[link(name = "WebKit", kind = "framework")]
unsafe extern "C" {}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGWindowLevelForKey(key: CGWindowLevelKey) -> CGWindowLevel;
}

#[link(name = "System", kind = "dylib")]
unsafe extern "C" {
    fn kill(pid: c_int, sig: c_int) -> c_int;
}

unsafe fn class(name: &str) -> Class {
    let c = CString::new(name).unwrap();
    unsafe { objc_getClass(c.as_ptr()) }
}

unsafe fn sel(name: &str) -> Sel {
    let c = CString::new(name).unwrap();
    unsafe { sel_registerName(c.as_ptr()) }
}

unsafe fn msg0_id(obj: Id, s: Sel) -> Id {
    let f: unsafe extern "C" fn(Id, Sel) -> Id =
        unsafe { core::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, s) }
}

unsafe fn msg0_void(obj: Id, s: Sel) {
    let f: unsafe extern "C" fn(Id, Sel) =
        unsafe { core::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, s) }
}

unsafe fn msg_void_bool(obj: Id, s: Sel, v: bool) {
    let f: unsafe extern "C" fn(Id, Sel, i8) =
        unsafe { core::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, s, if v { YES } else { NO }) }
}

unsafe fn msg_void_long(obj: Id, s: Sel, v: c_long) {
    let f: unsafe extern "C" fn(Id, Sel, c_long) =
        unsafe { core::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, s, v) }
}

unsafe fn msg_void_ulong(obj: Id, s: Sel, v: c_ulong) {
    let f: unsafe extern "C" fn(Id, Sel, c_ulong) =
        unsafe { core::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, s, v) }
}

unsafe fn msg_void_id(obj: Id, s: Sel, a: Id) {
    let f: unsafe extern "C" fn(Id, Sel, Id) =
        unsafe { core::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, s, a) }
}

unsafe fn msg_void_id_id(obj: Id, s: Sel, a: Id, b: Id) {
    let f: unsafe extern "C" fn(Id, Sel, Id, Id) =
        unsafe { core::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, s, a, b) }
}

unsafe fn msg_id_id(obj: Id, s: Sel, a: Id) -> Id {
    let f: unsafe extern "C" fn(Id, Sel, Id) -> Id =
        unsafe { core::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, s, a) }
}

unsafe fn msg_id_id_id(obj: Id, s: Sel, a: Id, b: Id) -> Id {
    let f: unsafe extern "C" fn(Id, Sel, Id, Id) -> Id =
        unsafe { core::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, s, a, b) }
}

unsafe fn msg_id_utf8(obj: Id, s: Sel, utf8: *const c_char) -> Id {
    let f: unsafe extern "C" fn(Id, Sel, *const c_char) -> Id =
        unsafe { core::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, s, utf8) }
}

unsafe fn msg_rect0(obj: Id, s: Sel) -> CGRect {
    #[cfg(target_arch = "x86_64")]
    {
        let f: unsafe extern "C" fn(*mut CGRect, Id, Sel) =
            unsafe { core::mem::transmute(objc_msgSend_stret as *const ()) };
        let mut out = CGRect::default();
        unsafe { f(&mut out, obj, s) };
        out
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        let f: unsafe extern "C" fn(Id, Sel) -> CGRect =
            unsafe { core::mem::transmute(objc_msgSend as *const ()) };
        unsafe { f(obj, s) }
    }
}

unsafe fn msg_init_window(
    obj: Id,
    s: Sel,
    rect: CGRect,
    style: c_ulong,
    backing: c_ulong,
    defer: bool,
) -> Id {
    let f: unsafe extern "C" fn(Id, Sel, CGRect, c_ulong, c_ulong, i8) -> Id =
        unsafe { core::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, s, rect, style, backing, if defer { YES } else { NO }) }
}

unsafe fn msg_init_webview(obj: Id, s: Sel, rect: CGRect, cfg: Id) -> Id {
    let f: unsafe extern "C" fn(Id, Sel, CGRect, Id) -> Id =
        unsafe { core::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, s, rect, cfg) }
}

unsafe fn msg_init_user_script(
    obj: Id,
    s: Sel,
    source: Id,
    injection_time: c_long,
    main_frame_only: bool,
) -> Id {
    let f: unsafe extern "C" fn(Id, Sel, Id, c_long, i8) -> Id =
        unsafe { core::mem::transmute(objc_msgSend as *const ()) };
    unsafe {
        f(
            obj,
            s,
            source,
            injection_time,
            if main_frame_only { YES } else { NO },
        )
    }
}

unsafe fn msg_void_rect_bool(obj: Id, s: Sel, rect: CGRect, display: bool) {
    let f: unsafe extern "C" fn(Id, Sel, CGRect, i8) =
        unsafe { core::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, s, rect, if display { YES } else { NO }) }
}

unsafe fn msg_next_event(app: Id, s: Sel, mask: u64, until: Id, mode: Id, dequeue: bool) -> Id {
    let f: unsafe extern "C" fn(Id, Sel, u64, Id, Id, i8) -> Id =
        unsafe { core::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(app, s, mask, until, mode, if dequeue { YES } else { NO }) }
}

unsafe fn msg_data_with_json(cls_obj: Id, s: Sel, obj: Id, opts: c_ulong, err: *mut Id) -> Id {
    let f: unsafe extern "C" fn(Id, Sel, Id, c_ulong, *mut Id) -> Id =
        unsafe { core::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(cls_obj, s, obj, opts, err) }
}

unsafe fn msg_bytes(obj: Id, s: Sel) -> *const u8 {
    let f: unsafe extern "C" fn(Id, Sel) -> *const u8 =
        unsafe { core::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, s) }
}

unsafe fn msg_len(obj: Id, s: Sel) -> c_ulong {
    let f: unsafe extern "C" fn(Id, Sel) -> c_ulong =
        unsafe { core::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, s) }
}

unsafe fn nsstring(text: &str) -> Id {
    let c = CString::new(text).unwrap_or_else(|_| CString::new("").unwrap());
    unsafe { msg_id_utf8(class("NSString"), sel("stringWithUTF8String:"), c.as_ptr()) }
}

/// Primary display (`[NSScreen screens][0]`), not the focus-following `mainScreen`.
unsafe fn primary_screen() -> Id {
    unsafe {
        let screens = msg0_id(class("NSScreen"), sel("screens"));
        if !screens.is_null() {
            let first = msg0_id(screens, sel("firstObject"));
            if !first.is_null() {
                return first;
            }
        }
        msg0_id(class("NSScreen"), sel("mainScreen"))
    }
}

fn autoreleasepool<R>(f: impl FnOnce() -> R) -> R {
    let pool = unsafe { objc_autoreleasePoolPush() };
    let out = f();
    unsafe { objc_autoreleasePoolPop(pool) };
    out
}

fn is_pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return true;
    }
    unsafe { kill(pid as c_int, 0) == 0 }
}

struct BridgeContext {
    http_port: u16,
    wallpaper_id: String,
}

static BRIDGE_CTX: OnceLock<BridgeContext> = OnceLock::new();

unsafe fn ensure_message_handler_class() -> Class {
    let existing = unsafe { class("WallperWebMsgHandler") };
    if !existing.is_null() {
        return existing;
    }
    let super_cls = unsafe { class("NSObject") };
    let name = CString::new("WallperWebMsgHandler").unwrap();
    let cls = unsafe { objc_allocateClassPair(super_cls, name.as_ptr(), 0) };
    if cls.is_null() {
        return null_mut();
    }
    let sig = CString::new("v@:@@").unwrap();
    unsafe {
        class_addMethod(
            cls,
            sel("userContentController:didReceiveScriptMessage:"),
            did_receive_script_message as *const c_void,
            sig.as_ptr(),
        );
        objc_registerClassPair(cls);
    }
    cls
}

extern "C" fn did_receive_script_message(_this: Id, _cmd: Sel, _ucc: Id, message: Id) {
    let Some(ctx) = BRIDGE_CTX.get() else {
        return;
    };
    autoreleasepool(|| unsafe {
        if message.is_null() {
            return;
        }
        let body = msg0_id(message, sel("body"));
        if body.is_null() {
            return;
        }
        let mut err: Id = null_mut();
        let data = msg_data_with_json(
            class("NSJSONSerialization"),
            sel("dataWithJSONObject:options:error:"),
            body,
            0,
            &mut err,
        );
        if data.is_null() {
            return;
        }
        let ptr = msg_bytes(data, sel("bytes"));
        let len = msg_len(data, sel("length")) as usize;
        if ptr.is_null() || len == 0 {
            return;
        }
        let slice = core::slice::from_raw_parts(ptr, len);
        if let Ok(val) = serde_json::from_slice::<Value>(slice) {
            if val.get("type").and_then(|t| t.as_str()) == Some("set_param") {
                if let (Some(k), Some(v)) = (
                    val.get("key").and_then(|x| x.as_str()),
                    val.get("value").cloned(),
                ) {
                    send_http_param_update(ctx.http_port, ctx.wallpaper_id.clone(), k.to_string(), v);
                }
            }
        }
    });
}

fn start_ws_listener_macos(
    ws_port: u16,
    wallpaper_id: String,
    queue: Arc<Mutex<VecDeque<HostAction>>>,
) {
    if ws_port == 0 {
        return;
    }
    let url = format!("ws://127.0.0.1:{ws_port}");
    std::thread::Builder::new()
        .name("wallper-web-ws".to_string())
        .spawn(move || loop {
            match tungstenite::connect(&url) {
                Ok((mut socket, _)) => loop {
                    match socket.read() {
                        Ok(tungstenite::Message::Text(txt)) => {
                            if let Ok(ev) = serde_json::from_str::<WsBroadcast>(&txt) {
                                if let Some(act) = map_ws_broadcast(ev, &wallpaper_id) {
                                    let is_quit = matches!(act, HostAction::Quit);
                                    if let Ok(mut q) = queue.lock() {
                                        if q.len() > 64 {
                                            q.pop_front();
                                        }
                                        q.push_back(act);
                                    }
                                    if is_quit {
                                        return;
                                    }
                                }
                            }
                        }
                        Ok(tungstenite::Message::Close(_)) | Err(_) => break,
                        _ => {}
                    }
                },
                Err(_) => std::thread::sleep(Duration::from_millis(400)),
            }
            std::thread::sleep(Duration::from_millis(250));
        })
        .ok();
}

fn pump_appkit_events() {
    autoreleasepool(|| unsafe {
        let app = msg0_id(class("NSApplication"), sel("sharedApplication"));
        if app.is_null() {
            return;
        }
        let distant_past = msg0_id(class("NSDate"), sel("distantPast"));
        let mode = nsstring("kCFRunLoopDefaultMode");
        loop {
            let ev = msg_next_event(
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
            msg_void_id(app, sel("sendEvent:"), ev);
        }
        msg0_void(app, sel("updateWindows"));
    });
}

fn eval_js(webview: Id, script: &str) {
    autoreleasepool(|| unsafe {
        msg_void_id_id(
            webview,
            sel("evaluateJavaScript:completionHandler:"),
            nsstring(script),
            null_mut(),
        );
    });
}

pub fn run_web_host() -> Result<(), String> {
    let cli: CliArgs = parse_args()?;
    let _ = BRIDGE_CTX.set(BridgeContext {
        http_port: cli.http_port,
        wallpaper_id: cli.id.clone(),
    });

    let (init_params, init_static_camera) = load_initial_params_and_camera(&cli.dir);
    let id_lit = serde_json::to_string(&cli.id).unwrap_or_else(|_| "\"\"".to_string());
    let bridge_script = include_str!("bridge.js")
        .replace("__WALLPER_INIT_ID__", &id_lit)
        .replace("__WALLPER_INIT_PARAMS__", &init_params)
        .replace(
            "__WALLPER_INIT_STATIC_CAMERA__",
            if init_static_camera { "true" } else { "false" },
        );

    let (window, webview, handler) = autoreleasepool(|| unsafe {
        let app = msg0_id(class("NSApplication"), sel("sharedApplication"));
        msg_void_long(
            app,
            sel("setActivationPolicy:"),
            NS_APPLICATION_ACTIVATION_POLICY_ACCESSORY,
        );
        msg0_void(app, sel("finishLaunching"));

        let main_screen = primary_screen();
        let full_frame = if !main_screen.is_null() {
            msg_rect0(main_screen, sel("frame"))
        } else {
            CGRect {
                origin: CGPoint { x: 0.0, y: 0.0 },
                size: CGSize {
                    width: 1440.0,
                    height: 900.0,
                },
            }
        };

        let win_frame = if cli.windowed {
            CGRect {
                origin: CGPoint { x: 80.0, y: 80.0 },
                size: CGSize {
                    width: 1280.0,
                    height: 720.0,
                },
            }
        } else {
            full_frame
        };
        let style = if cli.windowed {
            NS_WINDOW_STYLE_MASK_TITLED
                | NS_WINDOW_STYLE_MASK_CLOSABLE
                | NS_WINDOW_STYLE_MASK_RESIZABLE
        } else {
            NS_WINDOW_STYLE_MASK_BORDERLESS
        };

        let win = msg_init_window(
            msg0_id(class("NSWindow"), sel("alloc")),
            sel("initWithContentRect:styleMask:backing:defer:"),
            win_frame,
            style,
            NS_BACKING_STORE_BUFFERED,
            false,
        );
        if win.is_null() {
            return (null_mut(), null_mut(), null_mut());
        }

        if !cli.windowed {
            let level = CGWindowLevelForKey(K_CG_DESKTOP_WINDOW_LEVEL_KEY);
            msg_void_long(win, sel("setLevel:"), level as _);
            msg_void_ulong(
                win,
                sel("setCollectionBehavior:"),
                NS_WINDOW_COLLECTION_BEHAVIOR_CAN_JOIN_ALL_SPACES
                    | NS_WINDOW_COLLECTION_BEHAVIOR_STATIONARY
                    | NS_WINDOW_COLLECTION_BEHAVIOR_IGNORES_CYCLE,
            );
            msg_void_bool(win, sel("setIgnoresMouseEvents:"), true);
            msg_void_bool(win, sel("setHasShadow:"), false);
        }
        msg_void_bool(win, sel("setOpaque:"), true);
        msg_void_bool(win, sel("setReleasedWhenClosed:"), false);
        msg_void_bool(win, sel("setHidesOnDeactivate:"), false);
        msg_void_id(win, sel("setTitle:"), nsstring("Wallper Web Desktop"));

        let cfg = msg0_id(
            msg0_id(class("WKWebViewConfiguration"), sel("alloc")),
            sel("init"),
        );
        let ucc = msg0_id(cfg, sel("userContentController"));
        let script = msg_init_user_script(
            msg0_id(class("WKUserScript"), sel("alloc")),
            sel("initWithSource:injectionTime:forMainFrameOnly:"),
            nsstring(&bridge_script),
            WK_USER_SCRIPT_INJECTION_TIME_AT_DOCUMENT_START,
            true,
        );
        msg_void_id(ucc, sel("addUserScript:"), script);

        let handler_cls = ensure_message_handler_class();
        let handler = if !handler_cls.is_null() {
            let h = msg0_id(msg0_id(handler_cls, sel("alloc")), sel("init"));
            msg_void_id_id(
                ucc,
                sel("addScriptMessageHandler:name:"),
                h,
                nsstring("wallper"),
            );
            h
        } else {
            null_mut()
        };

        let view_frame = CGRect {
            origin: CGPoint { x: 0.0, y: 0.0 },
            size: win_frame.size,
        };
        let webview = msg_init_webview(
            msg0_id(class("WKWebView"), sel("alloc")),
            sel("initWithFrame:configuration:"),
            view_frame,
            cfg,
        );
        if webview.is_null() {
            msg0_void(win, sel("close"));
            return (null_mut(), null_mut(), handler);
        }

        let clean_entry = cli.entry.trim_start_matches('/').replace('\\', "/");
        let entry_path = cli.dir.join(&clean_entry);
        let entry_url = msg_id_id(
            class("NSURL"),
            sel("fileURLWithPath:"),
            nsstring(&entry_path.to_string_lossy()),
        );
        let dir_url = msg_id_id(
            class("NSURL"),
            sel("fileURLWithPath:"),
            nsstring(&cli.dir.to_string_lossy()),
        );
        let _ = msg_id_id_id(
            webview,
            sel("loadFileURL:allowingReadAccessToURL:"),
            entry_url,
            dir_url,
        );

        msg_void_id(win, sel("setContentView:"), webview);
        if cli.windowed {
            msg_void_id(win, sel("makeKeyAndOrderFront:"), null_mut());
        } else {
            msg_void_id(win, sel("orderBack:"), null_mut());
        }

        msg0_void(script, sel("release"));
        msg0_void(cfg, sel("release"));

        (win, webview, handler)
    });

    if window.is_null() || webview.is_null() {
        return Err("Failed to initialize macOS WKWebView desktop host".to_string());
    }

    let queue: Arc<Mutex<VecDeque<HostAction>>> = Arc::new(Mutex::new(VecDeque::with_capacity(64)));
    start_ws_listener_macos(cli.ws_port, cli.id.clone(), Arc::clone(&queue));

    let mut parent_check = Instant::now();
    let mut display_check = Instant::now();
    let mut is_paused = false;

    loop {
        pump_appkit_events();

        // Follow resolution / scaling / primary-display changes.
        if !cli.windowed && !is_paused && display_check.elapsed() >= Duration::from_secs(2) {
            display_check = Instant::now();
            autoreleasepool(|| unsafe {
                let screen = primary_screen();
                if !screen.is_null() {
                    let want = msg_rect0(screen, sel("frame"));
                    let have = msg_rect0(window, sel("frame"));
                    if (want.origin.x - have.origin.x).abs() > 0.5
                        || (want.origin.y - have.origin.y).abs() > 0.5
                        || (want.size.width - have.size.width).abs() > 0.5
                        || (want.size.height - have.size.height).abs() > 0.5
                    {
                        msg_void_rect_bool(window, sel("setFrame:display:"), want, true);
                    }
                }
            });
        }

        if cli.parent_pid > 0 && parent_check.elapsed() >= Duration::from_secs(1) {
            parent_check = Instant::now();
            if !is_pid_alive(cli.parent_pid) {
                break;
            }
        }

        let pending: Vec<HostAction> = if let Ok(mut q) = queue.lock() {
            q.drain(..).collect()
        } else {
            Vec::new()
        };

        let mut should_quit = false;
        for action in pending {
            match action {
                HostAction::JsEvent(json_payload) => {
                    if !is_paused {
                        let js = format!("window.__wallperHostReceive && window.__wallperHostReceive({json_payload});");
                        eval_js(webview, &js);
                    }
                }
                HostAction::Pause { paused, reason } => {
                    is_paused = paused;
                    let payload = json!({
                        "type": "pause",
                        "paused": paused,
                        "reason": reason
                    })
                    .to_string();
                    let js = format!("window.__wallperHostReceive && window.__wallperHostReceive({payload});");
                    eval_js(webview, &js);

                    autoreleasepool(|| unsafe {
                        if paused {
                            let full_occluded = matches!(
                                reason.as_deref(),
                                Some("fullscreen_or_maximized")
                                    | Some("workstation_locked")
                                    | Some("display_off")
                            );
                            if full_occluded && !cli.windowed {
                                msg_void_id(window, sel("orderOut:"), null_mut());
                            }
                        } else if !cli.windowed {
                            let main_screen = primary_screen();
                            if !main_screen.is_null() {
                                let frame = msg_rect0(main_screen, sel("frame"));
                                msg_void_rect_bool(window, sel("setFrame:display:"), frame, true);
                            }
                            msg_void_id(window, sel("orderBack:"), null_mut());
                        }
                    });
                }
                HostAction::Reload => {
                    autoreleasepool(|| unsafe {
                        msg0_void(webview, sel("reload"));
                    });
                }
                HostAction::Quit => {
                    should_quit = true;
                    break;
                }
            }
        }

        if should_quit {
            break;
        }

        std::thread::sleep(Duration::from_millis(16));
    }

    autoreleasepool(|| unsafe {
        msg_void_id(window, sel("orderOut:"), null_mut());
        msg0_void(window, sel("close"));
        msg0_void(webview, sel("release"));
        msg0_void(window, sel("release"));
        if !handler.is_null() {
            msg0_void(handler, sel("release"));
        }
    });

    Ok(())
}
