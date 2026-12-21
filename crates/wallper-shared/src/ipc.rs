use crate::catalog::PauseMode;
use crate::manifest::{ParamValue, WallpaperManifest, WallpaperType};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeStateFile {
    pub version: u32,
    pub pid: u32,
    pub http_port: u16,
    pub ws_port: u16,
    pub active_id: Option<String>,
    pub active_type: Option<WallpaperType>,
    pub paused: bool,
    pub pause_reason: Option<String>,
    pub wallpapers_dir: String,
    pub updated_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstallInfoFile {
    pub version: u32,
    pub core_exe: String,
    pub ui_exe: Option<String>,
    pub web_host_exe: Option<String>,
    pub wallpapers_dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryInfo {
    pub working_set_mb: f64,
    pub private_working_set_mb: f64,
    pub private_bytes_mb: f64,
}

fn default_target_fps() -> f32 {
    15.0
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HealthResponse {
    pub ok: bool,
    pub pid: u32,
    pub active_id: Option<String>,
    pub active_type: Option<WallpaperType>,
    pub paused: bool,
    pub pause_reason: Option<String>,
    pub memory: MemoryInfo,
    pub window_count: usize,
    pub fps: f32,
    #[serde(default = "default_target_fps")]
    pub target_fps: f32,
    #[serde(default)]
    pub pause_mode: PauseMode,
    #[serde(default = "default_true")]
    pub auto_pause_maximized: bool,
    #[serde(default)]
    pub static_camera: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogEntry {
    pub manifest: WallpaperManifest,
    pub dir_path: String,
    pub entry_path: String,
    pub preview_path: String,
    pub is_current: bool,
    pub active_params: BTreeMap<String, ParamValue>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogResponse {
    pub ok: bool,
    pub active_id: Option<String>,
    pub paused: bool,
    pub wallpapers_dir: String,
    pub items: Vec<CatalogEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApplyRequest {
    pub id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParamsRequest {
    pub id: String,
    pub params: BTreeMap<String, ParamValue>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettingsRequest {
    #[serde(default)]
    pub target_fps: Option<f32>,
    #[serde(default)]
    pub pause_mode: Option<PauseMode>,
    #[serde(default)]
    pub auto_pause_maximized: Option<bool>,
    #[serde(default)]
    pub static_camera: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenUiRequest {
    #[serde(default)]
    pub select_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiResponse {
    pub ok: bool,
    pub message: String,
    #[serde(default)]
    pub active_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", content = "payload", rename_all = "snake_case")]
pub enum WsBroadcast {
    StateChanged(RuntimeStateFile),
    ParamsUpdated {
        id: String,
        params: BTreeMap<String, ParamValue>,
    },
    PauseChanged {
        paused: bool,
        reason: Option<String>,
    },
    HotReloaded {
        id: String,
        ok: bool,
        message: String,
    },
    PointerState {
        x: f32,
        y: f32,
        down: bool,
        hovering_desktop: bool,
    },
    DesktopClick {
        x: f32,
        y: f32,
        button: String,
    },
    AudioSpectrum {
        rms: f32,
        bass: f32,
        mid: f32,
        treble: f32,
        bins: [f32; 16],
    },
    MediaInfo {
        title: String,
        artist: String,
        playing: bool,
        cover_data_url: Option<String>,
    },
    CameraSettings {
        static_camera: bool,
    },
    ControlShutdown,
}
