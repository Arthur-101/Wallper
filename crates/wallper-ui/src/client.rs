use serde::Serialize;
use serde::de::DeserializeOwned;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::process::Command;
use std::time::Duration;
use wallper_shared::catalog::{PauseMode, PresetsStore, scan_all_wallpapers, to_catalog_entries};
use wallper_shared::ipc::{
    ApiResponse, ApplyRequest, CatalogResponse, HealthResponse, ParamsRequest, RuntimeStateFile,
    SettingsRequest,
};
use wallper_shared::manifest::ParamValue;
use wallper_shared::paths::{resolve_wallpapers_dir, state_file_path};

#[derive(Debug, Clone)]
pub struct DaemonSnapshot {
    pub connected: bool,
    pub health: Option<HealthResponse>,
    pub catalog: CatalogResponse,
}

fn discovery_http_port() -> u16 {
    if let Ok(raw) = std::fs::read_to_string(state_file_path()) {
        if let Ok(state) = serde_json::from_str::<RuntimeStateFile>(&raw) {
            if state.http_port > 0 {
                return state.http_port;
            }
        }
    }
    17890
}

pub fn ensure_core_running() -> bool {
    if get_json::<HealthResponse>("/health", Duration::from_millis(250)).is_ok() {
        return true;
    }

    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    #[cfg(windows)]
    let core_exe = exe.with_file_name("wallper-core.exe");
    #[cfg(not(windows))]
    let core_exe = exe.with_file_name("wallper-core");
    if !core_exe.is_file() {
        return false;
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = Command::new(core_exe).creation_flags(CREATE_NO_WINDOW).spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new(core_exe).spawn();
    }

    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(150));
        if get_json::<HealthResponse>("/health", Duration::from_millis(250)).is_ok() {
            return true;
        }
    }
    false
}

pub fn offline_snapshot() -> DaemonSnapshot {
    let dir = resolve_wallpapers_dir();
    let discovered = scan_all_wallpapers(&dir);
    let presets = PresetsStore::load();
    let items = to_catalog_entries(&discovered, presets.last_active_id.as_deref(), &presets);
    DaemonSnapshot {
        connected: false,
        health: None,
        catalog: CatalogResponse {
            ok: true,
            active_id: presets.last_active_id,
            paused: false,
            wallpapers_dir: dir.to_string_lossy().into_owned(),
            items,
        },
    }
}

pub fn fetch_snapshot() -> DaemonSnapshot {
    let health = get_json::<HealthResponse>("/health", Duration::from_millis(600)).ok();
    match get_json::<CatalogResponse>("/wallpapers", Duration::from_millis(800)) {
        Ok(catalog) => DaemonSnapshot {
            connected: true,
            health,
            catalog,
        },
        Err(_) => offline_snapshot(),
    }
}

pub fn apply_wallpaper(id: &str) -> Result<ApiResponse, String> {
    ensure_core_running();
    post_json(
        "/apply",
        &ApplyRequest { id: id.to_string() },
        Duration::from_secs(4),
    )
}

pub fn stop_wallpaper() -> Result<ApiResponse, String> {
    post_json("/stop", &serde_json::json!({}), Duration::from_secs(3))
}

pub fn set_paused(paused: bool) -> Result<ApiResponse, String> {
    let path = if paused { "/pause" } else { "/resume" };
    post_json(path, &serde_json::json!({}), Duration::from_secs(3))
}

pub fn update_params(
    id: &str,
    params: BTreeMap<String, ParamValue>,
) -> Result<ApiResponse, String> {
    post_json(
        "/params",
        &ParamsRequest {
            id: id.to_string(),
            params,
        },
        Duration::from_secs(2),
    )
}

pub fn reload_catalog() -> Result<ApiResponse, String> {
    post_json("/reload", &serde_json::json!({}), Duration::from_secs(2))
}

pub fn update_settings(
    target_fps: Option<f32>,
    pause_mode: Option<PauseMode>,
    static_camera: Option<bool>,
) -> Result<ApiResponse, String> {
    post_json(
        "/settings",
        &SettingsRequest {
            target_fps,
            pause_mode,
            auto_pause_maximized: pause_mode.map(|m| m != PauseMode::AlwaysActive),
            static_camera,
        },
        Duration::from_secs(2),
    )
}

fn get_json<T: DeserializeOwned>(path: &str, timeout: Duration) -> Result<T, String> {
    send_http("GET", path, None, timeout)
}

fn post_json<B: Serialize, T: DeserializeOwned>(
    path: &str,
    body: &B,
    timeout: Duration,
) -> Result<T, String> {
    let json = serde_json::to_string(body).map_err(|e| format!("JSON encode error: {e}"))?;
    send_http("POST", path, Some(&json), timeout)
}

fn send_http<T: DeserializeOwned>(
    method: &str,
    path: &str,
    body: Option<&str>,
    timeout: Duration,
) -> Result<T, String> {
    let port = discovery_http_port();
    let addr: SocketAddr = ([127, 0, 0, 1], port).into();
    let connect_timeout = timeout.min(Duration::from_millis(250));
    let mut stream = TcpStream::connect_timeout(&addr, connect_timeout)
        .map_err(|e| format!("wallper-core offline ({e})"))?;
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));

    let payload = body.unwrap_or("");
    let req = if body.is_some() {
        format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
            payload.len()
        )
    } else {
        format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
        )
    };

    stream
        .write_all(req.as_bytes())
        .map_err(|e| format!("IPC write failed: {e}"))?;

    let mut raw = Vec::new();
    stream
        .read_to_end(&mut raw)
        .map_err(|e| format!("IPC read failed: {e}"))?;

    let text = String::from_utf8_lossy(&raw);
    let Some((head, resp_body)) = text.split_once("\r\n\r\n") else {
        return Err("Malformed HTTP response from wallper-core".to_string());
    };
    let status_code = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .unwrap_or(500);

    if status_code >= 400 {
        if let Ok(err_resp) = serde_json::from_str::<ApiResponse>(resp_body) {
            return Err(err_resp.message);
        }
        return Err(format!("HTTP {status_code}: {resp_body}"));
    }

    serde_json::from_str(resp_body).map_err(|e| format!("Invalid IPC JSON: {e}"))
}
