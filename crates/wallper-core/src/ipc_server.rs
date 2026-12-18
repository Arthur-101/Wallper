use crate::media::{CachedMediaState, into_ws_broadcast};
use crate::memory::query_process_tree_memory;
use crate::tray::CoreCommand;
use std::io::Read;
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tiny_http::{Header, Method, Response, Server, StatusCode};
use tungstenite::WebSocket;
use wallper_shared::catalog::{DiscoveredWallpaper, PauseMode, PresetsStore, to_catalog_entries};
use wallper_shared::ipc::{
    ApiResponse, ApplyRequest, CatalogResponse, HealthResponse, InstallInfoFile, MemoryInfo,
    OpenUiRequest, ParamsRequest, RuntimeStateFile, SettingsRequest, WsBroadcast,
};
use wallper_shared::manifest::WallpaperType;
use wallper_shared::paths::{install_file_path, state_file_path, write_json_atomic};

pub struct SharedSnapshot {
    pub wallpapers_dir: PathBuf,
    pub catalog: Vec<DiscoveredWallpaper>,
    pub presets: PresetsStore,
    pub active_id: Option<String>,
    pub active_type: Option<WallpaperType>,
    pub paused: bool,
    pub pause_reason: Option<String>,
    pub window_count: usize,
    pub fps: f32,
    pub target_fps: f32,
    pub pause_mode: PauseMode,
    pub auto_pause_maximized: bool,
    pub static_camera: bool,
    pub web_host_pid: Option<u32>,
    pub latest_media: Option<CachedMediaState>,
}

pub struct IpcServer {
    pub http_port: u16,
    pub ws_port: u16,
    pub snapshot: Arc<RwLock<SharedSnapshot>>,
    ws_clients: Arc<Mutex<Vec<WebSocket<TcpStream>>>>,
}

impl IpcServer {
    pub fn start(
        snapshot: Arc<RwLock<SharedSnapshot>>,
        cmd_tx: Sender<CoreCommand>,
        wake_fn: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let http_server = Server::http("127.0.0.1:17890")
            .or_else(|_| Server::http("127.0.0.1:0"))
            .map_err(|err| format!("Failed to bind local HTTP IPC: {err}"))?;
        let http_port = http_server
            .server_addr()
            .to_ip()
            .map(|a| a.port())
            .ok_or_else(|| "Missing HTTP socket port".to_string())?;

        let ws_listener = TcpListener::bind("127.0.0.1:17891")
            .or_else(|_| TcpListener::bind("127.0.0.1:0"))
            .map_err(|err| format!("Failed to bind local WS IPC: {err}"))?;
        let ws_port = ws_listener
            .local_addr()
            .map_err(|err| format!("Missing WS socket port: {err}"))?
            .port();

        let ws_clients: Arc<Mutex<Vec<WebSocket<TcpStream>>>> = Arc::new(Mutex::new(Vec::new()));
        let wake_arc: Arc<dyn Fn() + Send + Sync> = Arc::new(wake_fn);

        // WebSocket acceptor thread
        let ws_clients_accept = Arc::clone(&ws_clients);
        let snap_ws = Arc::clone(&snapshot);
        std::thread::Builder::new()
            .name("wallper-ws-accept".to_string())
            .spawn(move || {
                for stream in ws_listener.incoming().flatten() {
                    let _ = stream.set_nodelay(true);
                    if let Ok(mut ws) = tungstenite::accept(stream) {
                        if let Ok(snap) = snap_ws.read() {
                            let initial = WsBroadcast::PauseChanged {
                                paused: snap.paused,
                                reason: snap.pause_reason.clone(),
                            };
                            if let Ok(txt) = serde_json::to_string(&initial) {
                                let _ = ws.send(tungstenite::Message::Text(txt.into()));
                            }
                            let cam = WsBroadcast::CameraSettings {
                                static_camera: snap.static_camera,
                            };
                            if let Ok(txt) = serde_json::to_string(&cam) {
                                let _ = ws.send(tungstenite::Message::Text(txt.into()));
                            }
                            if let Some(media) = &snap.latest_media {
                                if let Ok(txt) = serde_json::to_string(&into_ws_broadcast(media)) {
                                    let _ = ws.send(tungstenite::Message::Text(txt.into()));
                                }
                            }
                        }
                        if let Ok(mut list) = ws_clients_accept.lock() {
                            list.push(ws);
                        }
                    }
                }
            })
            .map_err(|err| format!("Failed to spawn WS thread: {err}"))?;

        // HTTP server thread
        let snap_http = Arc::clone(&snapshot);
        std::thread::Builder::new()
            .name("wallper-http-ipc".to_string())
            .spawn(move || {
                for req in http_server.incoming_requests() {
                    handle_http_request(req, &snap_http, &cmd_tx, &*wake_arc);
                }
            })
            .map_err(|err| format!("Failed to spawn HTTP thread: {err}"))?;

        let server = Self {
            http_port,
            ws_port,
            snapshot,
            ws_clients,
        };
        server.write_discovery_files();
        Ok(server)
    }

    pub fn build_state_file(&self) -> RuntimeStateFile {
        let snap = self.snapshot.read().unwrap();
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        RuntimeStateFile {
            version: 1,
            pid: std::process::id(),
            http_port: self.http_port,
            ws_port: self.ws_port,
            active_id: snap.active_id.clone(),
            active_type: snap.active_type,
            paused: snap.paused,
            pause_reason: snap.pause_reason.clone(),
            wallpapers_dir: snap.wallpapers_dir.to_string_lossy().into_owned(),
            updated_unix_ms: now_ms,
        }
    }

    pub fn write_discovery_files(&self) {
        let state = self.build_state_file();
        let _ = write_json_atomic(&state_file_path(), &state);

        let exe_path = std::env::current_exe()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let ui_exe = std::env::current_exe().ok().and_then(|p| {
            let cand = p.with_file_name("wallper-ui.exe");
            cand.is_file().then(|| cand.to_string_lossy().into_owned())
        });
        let web_host_exe = std::env::current_exe().ok().and_then(|p| {
            let cand = p.with_file_name("wallper-web-host.exe");
            cand.is_file().then(|| cand.to_string_lossy().into_owned())
        });

        let install = InstallInfoFile {
            version: 1,
            core_exe: exe_path,
            ui_exe,
            web_host_exe,
            wallpapers_dir: state.wallpapers_dir,
        };
        let _ = write_json_atomic(&install_file_path(), &install);
    }

    pub fn broadcast(&self, event: &WsBroadcast) {
        broadcast_to_clients(&self.ws_clients, event);
    }

    pub fn clone_ws_broadcaster(&self) -> Arc<dyn Fn(&WsBroadcast) + Send + Sync> {
        let clients = Arc::clone(&self.ws_clients);
        Arc::new(move |ev: &WsBroadcast| broadcast_to_clients(&clients, ev))
    }
}

fn broadcast_to_clients(
    ws_clients: &Arc<Mutex<Vec<WebSocket<TcpStream>>>>,
    event: &WsBroadcast,
) {
    let Ok(json) = serde_json::to_string(event) else {
        return;
    };
    let Ok(mut clients) = ws_clients.lock() else {
        return;
    };
    clients.retain_mut(|ws| {
        ws.send(tungstenite::Message::Text(json.clone().into()))
            .is_ok()
    });
}

fn handle_http_request(
    mut req: tiny_http::Request,
    snapshot: &Arc<RwLock<SharedSnapshot>>,
    cmd_tx: &Sender<CoreCommand>,
    wake_fn: &dyn Fn(),
) {
    let url = req.url().split('?').next().unwrap_or("/");
    let method = req.method().clone();

    match (method, url) {
        (Method::Get, "/health") => {
            let snap = snapshot.read().unwrap();
            let mem = query_process_tree_memory(snap.web_host_pid);
            let resp = HealthResponse {
                ok: true,
                pid: std::process::id(),
                active_id: snap.active_id.clone(),
                active_type: snap.active_type,
                paused: snap.paused,
                pause_reason: snap.pause_reason.clone(),
                memory: MemoryInfo {
                    working_set_mb: mem.working_set_mb,
                    private_working_set_mb: mem.private_working_set_mb,
                    private_bytes_mb: mem.private_bytes_mb,
                },
                window_count: snap.window_count,
                fps: snap.fps,
                target_fps: snap.target_fps,
                pause_mode: snap.pause_mode,
                auto_pause_maximized: snap.auto_pause_maximized,
                static_camera: snap.static_camera,
            };
            respond_json(req, 200, &resp);
        }
        (Method::Get, "/wallpapers") => {
            let snap = snapshot.read().unwrap();
            let items = to_catalog_entries(&snap.catalog, snap.active_id.as_deref(), &snap.presets);
            let resp = CatalogResponse {
                ok: true,
                active_id: snap.active_id.clone(),
                paused: snap.paused,
                wallpapers_dir: snap.wallpapers_dir.to_string_lossy().into_owned(),
                items,
            };
            respond_json(req, 200, &resp);
        }
        (Method::Get, path) if path.starts_with("/preview/") => {
            let id = path.trim_start_matches("/preview/");
            let preview_path = {
                let snap = snapshot.read().unwrap();
                snap.catalog
                    .iter()
                    .find(|w| w.manifest.id == id)
                    .map(|w| w.preview_path.clone())
            };
            if let Some(p) = preview_path {
                if let Ok(bytes) = std::fs::read(&p) {
                    let mime = match p.extension().and_then(|e| e.to_str()) {
                        Some("png") => "image/png",
                        Some("webp") => "image/webp",
                        _ => "image/jpeg",
                    };
                    let mut resp = Response::from_data(bytes);
                    if let Ok(hdr) = Header::from_bytes("Content-Type", mime) {
                        resp.add_header(hdr);
                    }
                    let _ = req.respond(resp);
                    return;
                }
            }
            respond_json(
                req,
                404,
                &ApiResponse {
                    ok: false,
                    message: "Preview not found".to_string(),
                    active_id: None,
                },
            );
        }
        (Method::Post, "/apply") => {
            let Some(body) = read_json_body::<ApplyRequest>(&mut req) else {
                respond_bad_json(req);
                return;
            };
            dispatch_sync(req, cmd_tx, wake_fn, |reply| CoreCommand::ApplyWallpaper {
                id: body.id,
                reply: Some(reply),
            });
        }
        (Method::Post, "/stop") => {
            dispatch_sync(req, cmd_tx, wake_fn, |reply| CoreCommand::StopWallpaper {
                reply: Some(reply),
            });
        }
        (Method::Post, "/params") => {
            let Some(body) = read_json_body::<ParamsRequest>(&mut req) else {
                respond_bad_json(req);
                return;
            };
            dispatch_sync(req, cmd_tx, wake_fn, |reply| CoreCommand::UpdateParams {
                id: body.id,
                params: body.params,
                reply: Some(reply),
            });
        }
        (Method::Post, "/pause") => {
            dispatch_sync(req, cmd_tx, wake_fn, |reply| CoreCommand::SetManualPause {
                paused: true,
                reply: Some(reply),
            });
        }
        (Method::Post, "/resume") => {
            dispatch_sync(req, cmd_tx, wake_fn, |reply| CoreCommand::SetManualPause {
                paused: false,
                reply: Some(reply),
            });
        }
        (Method::Post, "/settings") => {
            let Some(body) = read_json_body::<SettingsRequest>(&mut req) else {
                respond_bad_json(req);
                return;
            };
            dispatch_sync(req, cmd_tx, wake_fn, |reply| CoreCommand::UpdateSettings {
                target_fps: body.target_fps,
                pause_mode: body.pause_mode,
                auto_pause_maximized: body.auto_pause_maximized,
                static_camera: body.static_camera,
                reply: Some(reply),
            });
        }
        (Method::Post, "/reload") => {
            let _ = cmd_tx.send(CoreCommand::RefreshCatalog);
            wake_fn();
            respond_json(
                req,
                200,
                &ApiResponse {
                    ok: true,
                    message: "Catalog refresh requested".to_string(),
                    active_id: None,
                },
            );
        }
        (Method::Post, "/ui/open") => {
            let body =
                read_json_body::<OpenUiRequest>(&mut req).unwrap_or(OpenUiRequest { select_id: None });
            let _ = cmd_tx.send(CoreCommand::OpenUi {
                select_id: body.select_id,
            });
            wake_fn();
            respond_json(
                req,
                200,
                &ApiResponse {
                    ok: true,
                    message: "Opening Wallper UI".to_string(),
                    active_id: None,
                },
            );
        }
        _ => {
            respond_json(
                req,
                404,
                &ApiResponse {
                    ok: false,
                    message: "Unknown endpoint".to_string(),
                    active_id: None,
                },
            );
        }
    }
}

fn dispatch_sync(
    req: tiny_http::Request,
    cmd_tx: &Sender<CoreCommand>,
    wake_fn: &dyn Fn(),
    make_cmd: impl FnOnce(Sender<Result<String, String>>) -> CoreCommand,
) {
    let (reply_tx, reply_rx) = mpsc::channel();
    if cmd_tx.send(make_cmd(reply_tx)).is_err() {
        respond_json(
            req,
            500,
            &ApiResponse {
                ok: false,
                message: "Core daemon shut down".to_string(),
                active_id: None,
            },
        );
        return;
    }
    wake_fn();
    match reply_rx.recv_timeout(Duration::from_secs(5)) {
        Ok(Ok(msg)) => respond_json(
            req,
            200,
            &ApiResponse {
                ok: true,
                message: msg,
                active_id: None,
            },
        ),
        Ok(Err(err)) => respond_json(
            req,
            400,
            &ApiResponse {
                ok: false,
                message: err,
                active_id: None,
            },
        ),
        Err(_) => respond_json(
            req,
            504,
            &ApiResponse {
                ok: false,
                message: "Timed out waiting for daemon".to_string(),
                active_id: None,
            },
        ),
    }
}

fn read_json_body<T: serde::de::DeserializeOwned>(req: &mut tiny_http::Request) -> Option<T> {
    let mut buf = String::new();
    req.as_reader().take(256 * 1024).read_to_string(&mut buf).ok()?;
    if buf.trim().is_empty() {
        return serde_json::from_str("{}").ok();
    }
    serde_json::from_str(&buf).ok()
}

fn respond_bad_json(req: tiny_http::Request) {
    respond_json(
        req,
        400,
        &ApiResponse {
            ok: false,
            message: "Invalid JSON payload".to_string(),
            active_id: None,
        },
    );
}

fn respond_json<T: serde::Serialize>(req: tiny_http::Request, status: u16, value: &T) {
    let json = serde_json::to_vec(value).unwrap_or_else(|_| b"{}".to_vec());
    let mut resp = Response::from_data(json).with_status_code(StatusCode(status));
    if let Ok(hdr) = Header::from_bytes("Content-Type", "application/json") {
        resp.add_header(hdr);
    }
    let _ = req.respond(resp);
}

/// Sends a command to an already-running instance via `%LOCALAPPDATA%\Wallper\state.json`.
pub fn forward_cli_to_running_instance(apply_id: Option<&str>, stop: bool) -> Result<(), String> {
    let raw = std::fs::read_to_string(state_file_path())
        .map_err(|_| "Existing instance is running without discovery file".to_string())?;
    let state: RuntimeStateFile =
        serde_json::from_str(&raw).map_err(|err| format!("Invalid discovery file: {err}"))?;

    let (path, body) = if stop {
        ("/stop".to_string(), "{}".to_string())
    } else if let Some(id) = apply_id {
        (
            "/apply".to_string(),
            serde_json::json!({ "id": id }).to_string(),
        )
    } else {
        ("/ui/open".to_string(), "{}".to_string())
    };

    let mut stream = TcpStream::connect(("127.0.0.1", state.http_port))
        .map_err(|err| format!("Could not connect to running Wallper core: {err}"))?;
    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        state.http_port,
        body.len()
    );
    use std::io::Write;
    stream
        .write_all(req.as_bytes())
        .map_err(|err| format!("Failed sending IPC request: {err}"))?;
    Ok(())
}
