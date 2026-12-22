#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(windows)]
mod desktop_surface;
#[cfg(windows)]
mod process_trim;
#[cfg(target_os = "macos")]
mod macos_main;

#[cfg(windows)]
use desktop_surface::{WebHostWindow, enable_dpi_awareness, to_wide};
#[cfg(windows)]
use process_trim::{is_pid_alive, trim_process_tree_working_set};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::io::Write;
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
#[cfg(windows)]
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;
#[cfg(windows)]
use std::time::Instant;
use wallper_shared::catalog::PresetsStore;
use wallper_shared::ipc::WsBroadcast;
use wallper_shared::manifest::WallpaperManifest;
#[cfg(windows)]
use webview2_com::{
    CoreWebView2EnvironmentOptions, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, TrySuspendCompletedHandler,
    WebMessageReceivedEventHandler, take_pwstr,
    Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_ALLOW, CreateCoreWebView2EnvironmentWithOptions,
        ICoreWebView2, ICoreWebView2_3, ICoreWebView2Controller, ICoreWebView2Environment,
        ICoreWebView2EnvironmentOptions,
    },
};
#[cfg(windows)]
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, RECT, WPARAM},
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx},
        UI::WindowsAndMessaging::{
            DispatchMessageW, GetMessageW, KillTimer, MSG, PostMessageW, PostQuitMessage,
            SetTimer, TranslateMessage, WM_APP, WM_TIMER,
        },
    },
    core::{HSTRING, Interface, PCWSTR, PWSTR},
};

#[cfg(windows)]
const WM_APP_HOST_EVENT: u32 = WM_APP + 10;
#[cfg(windows)]
const WM_APP_TRIM_WS: u32 = WM_APP + 11;
#[cfg(windows)]
const TIMER_TICK_ID: usize = 1;

struct CliArgs {
    id: String,
    dir: PathBuf,
    entry: String,
    http_port: u16,
    ws_port: u16,
    parent_pid: u32,
    windowed: bool,
}

fn parse_args() -> Result<CliArgs, String> {
    let mut args = std::env::args().skip(1);
    let mut id = None;
    let mut dir = None;
    let mut entry = "index.html".to_string();
    let mut http_port = 17890u16;
    let mut ws_port = 17891u16;
    let mut parent_pid = 0u32;
    let mut windowed = false;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--id" => id = args.next(),
            "--dir" => dir = args.next().map(PathBuf::from),
            "--entry" => {
                if let Some(v) = args.next() {
                    entry = v;
                }
            }
            "--http-port" => {
                if let Some(p) = args.next().and_then(|s| s.parse::<u16>().ok()) {
                    http_port = p;
                }
            }
            "--ws-port" => {
                if let Some(p) = args.next().and_then(|s| s.parse::<u16>().ok()) {
                    ws_port = p;
                }
            }
            "--parent-pid" => {
                if let Some(p) = args.next().and_then(|s| s.parse::<u32>().ok()) {
                    parent_pid = p;
                }
            }
            "--windowed" => windowed = true,
            _ => {}
        }
    }

    let id = id.ok_or_else(|| "Missing --id argument".to_string())?;
    let dir = dir.ok_or_else(|| "Missing --dir argument".to_string())?;
    Ok(CliArgs {
        id,
        dir,
        entry,
        http_port,
        ws_port,
        parent_pid,
        windowed,
    })
}

enum HostAction {
    JsEvent(String),
    Pause { paused: bool, reason: Option<String> },
    Reload,
    Quit,
}

fn load_initial_params_and_camera(dir: &PathBuf) -> (String, bool) {
    let presets = PresetsStore::load();
    let static_camera = presets.static_camera;
    let manifest_path = dir.join("wallpaper.json");
    if let Ok(raw) = std::fs::read_to_string(&manifest_path) {
        if let Ok(manifest) = serde_json::from_str::<WallpaperManifest>(&raw) {
            let params = presets.effective_params(&manifest);
            if let Ok(json) = serde_json::to_string(&params) {
                return (json, static_camera);
            }
        }
    }
    ("{}".to_string(), static_camera)
}

#[cfg(windows)]
fn udf_dir_path() -> PathBuf {
    wallper_shared::paths::local_data_dir().join("webview2_udf")
}

fn send_http_param_update(http_port: u16, id: String, key: String, val: Value) {
    if http_port == 0 {
        return;
    }
    std::thread::spawn(move || {
        let body = json!({
            "id": id,
            "params": { key: val }
        })
        .to_string();
        let addr: SocketAddr = ([127, 0, 0, 1], http_port).into();
        if let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(300)) {
            let _ = stream.set_write_timeout(Some(Duration::from_millis(400)));
            let req = format!(
                "POST /params HTTP/1.1\r\nHost: 127.0.0.1:{http_port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(req.as_bytes());
        }
    });
}

#[cfg(windows)]
fn start_ws_listener(
    ws_port: u16,
    wallpaper_id: String,
    hwnd: isize,
    queue: Arc<Mutex<VecDeque<HostAction>>>,
) {
    if ws_port == 0 {
        return;
    }
    let url = format!("ws://127.0.0.1:{ws_port}");
    std::thread::Builder::new()
        .name("wallper-web-ws".to_string())
        .spawn(move || {
            loop {
                match tungstenite::connect(&url) {
                    Ok((mut socket, _)) => loop {
                        match socket.read() {
                            Ok(tungstenite::Message::Text(txt)) => {
                                if let Ok(ev) = serde_json::from_str::<WsBroadcast>(&txt) {
                                    let mapped = map_ws_broadcast(ev, &wallpaper_id);
                                    if let Some(act) = mapped {
                                        let is_quit = matches!(act, HostAction::Quit);
                                        if let Ok(mut q) = queue.lock() {
                                            if q.len() > 64 {
                                                q.pop_front();
                                            }
                                            q.push_back(act);
                                        }
                                        unsafe {
                                            let _ = PostMessageW(
                                                Some(HWND(hwnd as *mut core::ffi::c_void)),
                                                WM_APP_HOST_EVENT,
                                                WPARAM(0),
                                                LPARAM(0),
                                            );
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
                    Err(_) => {
                        std::thread::sleep(Duration::from_millis(400));
                    }
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        })
        .ok();
}

fn map_ws_broadcast(ev: WsBroadcast, wallpaper_id: &str) -> Option<HostAction> {
    match ev {
        WsBroadcast::PointerState {
            x,
            y,
            down,
            hovering_desktop,
        } => Some(HostAction::JsEvent(
            json!({
                "type": "pointer",
                "x": x,
                "y": y,
                "down": down,
                "hoveringDesktop": hovering_desktop
            })
            .to_string(),
        )),
        WsBroadcast::DesktopClick { x, y, button } => Some(HostAction::JsEvent(
            json!({
                "type": "click",
                "x": x,
                "y": y,
                "button": button
            })
            .to_string(),
        )),
        WsBroadcast::ParamsUpdated { id, params } if id == wallpaper_id => {
            Some(HostAction::JsEvent(
                json!({
                    "type": "params",
                    "params": params
                })
                .to_string(),
            ))
        }
        WsBroadcast::AudioSpectrum {
            rms,
            bass,
            mid,
            treble,
            bins,
        } => Some(HostAction::JsEvent(
            json!({
                "type": "audio",
                "rms": rms,
                "bass": bass,
                "mid": mid,
                "treble": treble,
                "bins": bins
            })
            .to_string(),
        )),
        WsBroadcast::MediaInfo {
            title,
            artist,
            playing,
            cover_data_url,
        } => Some(HostAction::JsEvent(
            json!({
                "type": "media",
                "title": title,
                "artist": artist,
                "playing": playing,
                "coverDataUrl": cover_data_url
            })
            .to_string(),
        )),
        WsBroadcast::CameraSettings { static_camera } => Some(HostAction::JsEvent(
            json!({
                "type": "camera_setting",
                "staticCamera": static_camera
            })
            .to_string(),
        )),
        WsBroadcast::PauseChanged { paused, reason } => Some(HostAction::Pause { paused, reason }),
        WsBroadcast::HotReloaded { id, ok: true, .. } if id == wallpaper_id => {
            Some(HostAction::Reload)
        }
        WsBroadcast::ControlShutdown => Some(HostAction::Quit),
        _ => None,
    }
}

#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
fn create_webview2(
    host_hwnd: HWND,
    bounds: desktop_surface::PixelRect,
    wallpaper_id: &str,
    wallpaper_dir: &PathBuf,
    entry: &str,
    init_params_json: &str,
    init_static_camera: bool,
    http_port: u16,
) -> Result<(ICoreWebView2Controller, ICoreWebView2), String> {
    let udf = udf_dir_path();
    let _ = std::fs::create_dir_all(&udf);

    let env_opts = CoreWebView2EnvironmentOptions::default();
    unsafe {
        env_opts
            .set_additional_browser_arguments(
                "--autoplay-policy=no-user-gesture-required \
                 --disable-backgrounding-occluded-windows \
                 --disable-extensions \
                 --disable-features=Translate,msWebOOUI,msPdfOOUI,CalculateNativeWinOcclusion \
                 --disable-component-update \
                 --disable-sync \
                 --disk-cache-size=1048576 \
                 --media-cache-size=1048576 \
                 --no-first-run \
                 --mute-audio \
                 --renderer-process-limit=1 \
                 --enable-gpu-rasterization \
                 --js-flags=--max-old-space-size=96"
                    .to_string(),
            );
    }
    let env_opts_iface: ICoreWebView2EnvironmentOptions = env_opts.into();

    let udf_wide = to_wide(&udf.to_string_lossy());
    let environment: ICoreWebView2Environment = {
        let (tx, rx) = mpsc::channel();
        CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
            Box::new(move |handler| unsafe {
                CreateCoreWebView2EnvironmentWithOptions(
                    PCWSTR::null(),
                    PCWSTR(udf_wide.as_ptr()),
                    &env_opts_iface,
                    &handler,
                )
                .map_err(webview2_com::Error::WindowsError)
            }),
            Box::new(move |hr, env| {
                hr?;
                let _ = tx.send(env);
                Ok(())
            }),
        )
        .map_err(|e| format!("WebView2 environment wait failed: {e:?}"))?;

        rx.recv()
            .map_err(|e| format!("WebView2 environment channel closed: {e}"))?
            .ok_or_else(|| "WebView2 environment returned null".to_string())?
    };

    let controller: ICoreWebView2Controller = {
        let (tx, rx) = mpsc::channel();
        CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
            Box::new(move |handler| unsafe {
                environment
                    .CreateCoreWebView2Controller(host_hwnd, &handler)
                    .map_err(webview2_com::Error::WindowsError)
            }),
            Box::new(move |hr, ctrl| {
                hr?;
                let _ = tx.send(ctrl);
                Ok(())
            }),
        )
        .map_err(|e| format!("WebView2 controller wait failed: {e:?}"))?;

        rx.recv()
            .map_err(|e| format!("WebView2 controller channel closed: {e}"))?
            .ok_or_else(|| "WebView2 controller returned null".to_string())?
    };

    unsafe {
        let _ = controller.SetBounds(RECT {
            left: 0,
            top: 0,
            right: bounds.width as i32,
            bottom: bounds.height as i32,
        });
        let _ = controller.SetIsVisible(true);

        let webview = controller
            .CoreWebView2()
            .map_err(|e| format!("CoreWebView2 handle failed: {e}"))?;

        if let Ok(settings) = webview.Settings() {
            let _ = settings.SetAreDefaultContextMenusEnabled(false);
            let _ = settings.SetAreDevToolsEnabled(false);
            let _ = settings.SetIsStatusBarEnabled(false);
            let _ = settings.SetIsZoomControlEnabled(false);
        }

        if let Ok(wv3) = webview.cast::<ICoreWebView2_3>() {
            let host_w = to_wide("wallper.local");
            let dir_w = to_wide(&wallpaper_dir.to_string_lossy());
            let _ = wv3.SetVirtualHostNameToFolderMapping(
                PCWSTR(host_w.as_ptr()),
                PCWSTR(dir_w.as_ptr()),
                COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_ALLOW,
            );
        }

        let id_lit = serde_json::to_string(wallpaper_id).unwrap_or_else(|_| "\"\"".to_string());
        let bridge_template = include_str!("bridge.js");
        let bridge_script = bridge_template
            .replace("__WALLPER_INIT_ID__", &id_lit)
            .replace("__WALLPER_INIT_PARAMS__", init_params_json)
            .replace(
                "__WALLPER_INIT_STATIC_CAMERA__",
                if init_static_camera { "true" } else { "false" },
            );
        let bridge_wide = to_wide(&bridge_script);
        let _ = webview.AddScriptToExecuteOnDocumentCreated(PCWSTR(bridge_wide.as_ptr()), None);

        let wid = wallpaper_id.to_string();
        let mut token = 0i64;
        let _ = webview.add_WebMessageReceived(
            &WebMessageReceivedEventHandler::create(Box::new(move |_wv, args| {
                if let Some(args) = args {
                    let mut raw = PWSTR::null();
                    if args.WebMessageAsJson(&mut raw).is_ok() {
                        let json_str = take_pwstr(raw);
                        if let Ok(val) = serde_json::from_str::<Value>(&json_str) {
                            if val.get("type").and_then(|t| t.as_str()) == Some("set_param") {
                                if let (Some(k), Some(v)) = (
                                    val.get("key").and_then(|x| x.as_str()),
                                    val.get("value").cloned(),
                                ) {
                                    send_http_param_update(
                                        http_port,
                                        wid.clone(),
                                        k.to_string(),
                                        v,
                                    );
                                }
                            }
                        }
                    }
                }
                Ok(())
            })),
            &mut token,
        );

        let clean_entry = entry.trim_start_matches('/').replace('\\', "/");
        let nav_url = HSTRING::from(format!("https://wallper.local/{clean_entry}"));
        webview
            .Navigate(&nav_url)
            .map_err(|e| format!("WebView2 Navigate failed: {e}"))?;

        Ok((controller, webview))
    }
}

#[cfg(windows)]
fn run_web_host() -> Result<(), String> {
    enable_dpi_awareness();
    let cli = parse_args()?;
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .map_err(|e| format!("CoInitializeEx failed: {e}"))?;
    }

    let mut host_window = WebHostWindow::create(cli.windowed)?;
    let (init_params, init_static_camera) = load_initial_params_and_camera(&cli.dir);
    let (controller, webview) = create_webview2(
        host_window.hwnd,
        host_window.bounds,
        &cli.id,
        &cli.dir,
        &cli.entry,
        &init_params,
        init_static_camera,
        cli.http_port,
    )?;

    let queue: Arc<Mutex<VecDeque<HostAction>>> = Arc::new(Mutex::new(VecDeque::with_capacity(64)));
    start_ws_listener(
        cli.ws_port,
        cli.id.clone(),
        host_window.hwnd.0 as isize,
        Arc::clone(&queue),
    );

    unsafe {
        let _ = SetTimer(Some(host_window.hwnd), TIMER_TICK_ID, 350, None);
    }

    let mut suspend_deadline: Option<Instant> = None;
    let mut is_suspended = false;
    let mut last_trim = Instant::now() - Duration::from_secs(16);
    let mut parent_check = Instant::now();

    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);

            if msg.message == WM_APP_TRIM_WS {
                trim_process_tree_working_set();
                continue;
            }

            if msg.message == WM_TIMER && msg.wParam.0 == TIMER_TICK_ID {
                if cli.parent_pid > 0 && parent_check.elapsed() >= Duration::from_secs(1) {
                    parent_check = Instant::now();
                    if !is_pid_alive(cli.parent_pid) {
                        PostQuitMessage(0);
                        break;
                    }
                }

                if let Some(deadline) = suspend_deadline {
                    if !is_suspended && Instant::now() >= deadline {
                        is_suspended = true;
                        let _ = controller.SetIsVisible(false);
                        if let Ok(wv3) = webview.cast::<ICoreWebView2_3>() {
                            let hwnd_raw = host_window.hwnd.0 as isize;
                            let _ = wv3.TrySuspend(&TrySuspendCompletedHandler::create(Box::new(
                                move |_hr, _ok| {
                                    let _ = PostMessageW(
                                        Some(HWND(hwnd_raw as *mut core::ffi::c_void)),
                                        WM_APP_TRIM_WS,
                                        WPARAM(0),
                                        LPARAM(0),
                                    );
                                    Ok(())
                                },
                            )));
                        } else {
                            trim_process_tree_working_set();
                        }
                    }
                } else if last_trim.elapsed() >= Duration::from_secs(20) {
                    last_trim = Instant::now();
                    trim_process_tree_working_set();
                }
            }

            if msg.message == WM_APP_HOST_EVENT {
                let pending: Vec<HostAction> = if let Ok(mut q) = queue.lock() {
                    q.drain(..).collect()
                } else {
                    Vec::new()
                };

                for action in pending {
                    match action {
                        HostAction::JsEvent(json_payload) => {
                            if !is_suspended {
                                let w = to_wide(&json_payload);
                                let _ = webview.PostWebMessageAsJson(PCWSTR(w.as_ptr()));
                            }
                        }
                        HostAction::Pause { paused, reason } => {
                            let msg_json = json!({
                                "type": "pause",
                                "paused": paused,
                                "reason": reason
                            })
                            .to_string();
                            let w = to_wide(&msg_json);
                            let _ = webview.PostWebMessageAsJson(PCWSTR(w.as_ptr()));

                            if paused {
                                let full_occluded = matches!(
                                    reason.as_deref(),
                                    Some("fullscreen_or_maximized")
                                        | Some("workstation_locked")
                                        | Some("display_off")
                                );
                                if full_occluded {
                                    suspend_deadline =
                                        Some(Instant::now() + Duration::from_millis(1800));
                                } else {
                                    trim_process_tree_working_set();
                                }
                            } else {
                                suspend_deadline = None;
                                if is_suspended {
                                    is_suspended = false;
                                    if let Ok(wv3) = webview.cast::<ICoreWebView2_3>() {
                                        let _ = wv3.Resume();
                                    }
                                    let _ = controller.SetIsVisible(true);
                                    host_window.sync_position();
                                }
                                let _ = controller.SetBounds(RECT {
                                    left: 0,
                                    top: 0,
                                    right: host_window.bounds.width as i32,
                                    bottom: host_window.bounds.height as i32,
                                });
                            }
                        }
                        HostAction::Reload => {
                            let _ = webview.Reload();
                        }
                        HostAction::Quit => {
                            let _ = KillTimer(Some(host_window.hwnd), TIMER_TICK_ID);
                            let _ = controller.Close();
                            host_window.set_visible(false);
                            PostQuitMessage(0);
                            return Ok(());
                        }
                    }
                }
            }
        }
        let _ = KillTimer(Some(host_window.hwnd), TIMER_TICK_ID);
        let _ = controller.Close();
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn run_web_host() -> Result<(), String> {
    macos_main::run_web_host()
}

#[cfg(not(any(windows, target_os = "macos")))]
fn run_web_host() -> Result<(), String> {
    Err("wallper-web-host is currently supported on Windows and macOS.".to_string())
}

fn main() {
    if let Err(err) = run_web_host() {
        let log_path = wallper_shared::paths::local_data_dir().join("web_host_error.log");
        if let Some(parent) = log_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&log_path, &err);
        eprintln!("wallper-web-host error: {err}");
        std::process::exit(1);
    }
}
