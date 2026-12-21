use crate::ipc::CatalogEntry;
use crate::manifest::{
    ParamValue, WallpaperManifest, load_manifest, merge_params,
};
use crate::paths::{downloaded_wallpapers_dir, presets_file_path, write_json_atomic};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct DiscoveredWallpaper {
    pub manifest: WallpaperManifest,
    pub dir_path: PathBuf,
    pub entry_path: PathBuf,
    pub preview_path: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PauseMode {
    AlwaysActive,
    #[default]
    Maximized,
    AnyWindow,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PresetsStore {
    pub last_active_id: Option<String>,
    pub target_fps: f32,
    pub pause_mode: PauseMode,
    pub auto_pause_maximized: bool,
    #[serde(default)]
    pub static_camera: bool,
    pub params_by_id: HashMap<String, BTreeMap<String, ParamValue>>,
}

impl Default for PresetsStore {
    fn default() -> Self {
        Self {
            last_active_id: None,
            target_fps: 15.0,
            pause_mode: PauseMode::Maximized,
            auto_pause_maximized: true,
            static_camera: false,
            params_by_id: HashMap::new(),
        }
    }
}

impl PresetsStore {
    pub fn load() -> Self {
        let path = presets_file_path();
        let mut store: Self = match std::fs::read_to_string(&path) {
            Ok(raw) => serde_json::from_str(raw.trim_start_matches('\u{feff}')).unwrap_or_default(),
            Err(_) => Self::default(),
        };
        store.target_fps = store.target_fps.clamp(1.0, 60.0);
        if !store.auto_pause_maximized && store.pause_mode == PauseMode::Maximized {
            store.pause_mode = PauseMode::AlwaysActive;
        }
        store
    }

    pub fn save(&self) -> std::io::Result<()> {
        write_json_atomic(&presets_file_path(), self)
    }

    pub fn effective_params(&self, manifest: &WallpaperManifest) -> BTreeMap<String, ParamValue> {
        merge_params(manifest, self.params_by_id.get(&manifest.id))
    }
}

pub fn scan_wallpapers(root: &Path) -> Vec<DiscoveredWallpaper> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };

    let mut discovered = Vec::new();
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let manifest_path = dir.join("wallpaper.json");
        if !manifest_path.is_file() {
            continue;
        }
        let Ok(manifest) = load_manifest(&manifest_path) else {
            continue;
        };
        let entry_path = dir.join(&manifest.entry);
        let preview_path = dir.join(&manifest.preview);
        discovered.push(DiscoveredWallpaper {
            manifest,
            dir_path: dir,
            entry_path,
            preview_path,
        });
    }

    discovered.sort_by(|a, b| a.manifest.name.cmp(&b.manifest.name));
    discovered
}

/// Scans both the primary bundled/user wallpapers folder and the downloaded
/// packs directory (`%LOCALAPPDATA%\Wallper\wallpapers`). Downloaded packs with
/// the same `id` win so pack updates override bundled copies seamlessly.
pub fn scan_all_wallpapers(primary_root: &Path) -> Vec<DiscoveredWallpaper> {
    let mut by_id: BTreeMap<String, DiscoveredWallpaper> = BTreeMap::new();
    for item in scan_wallpapers(primary_root) {
        by_id.insert(item.manifest.id.clone(), item);
    }
    let dl_root = downloaded_wallpapers_dir();
    if dl_root.is_dir() && dl_root != primary_root {
        for item in scan_wallpapers(&dl_root) {
            by_id.insert(item.manifest.id.clone(), item);
        }
    }
    let mut list: Vec<DiscoveredWallpaper> = by_id.into_values().collect();
    list.sort_by(|a, b| a.manifest.name.cmp(&b.manifest.name));
    list
}

pub fn to_catalog_entries(
    wallpapers: &[DiscoveredWallpaper],
    active_id: Option<&str>,
    presets: &PresetsStore,
) -> Vec<CatalogEntry> {
    wallpapers
        .iter()
        .map(|w| CatalogEntry {
            active_params: presets.effective_params(&w.manifest),
            is_current: active_id == Some(w.manifest.id.as_str()),
            manifest: w.manifest.clone(),
            dir_path: w.dir_path.to_string_lossy().into_owned(),
            entry_path: w.entry_path.to_string_lossy().into_owned(),
            preview_path: w.preview_path.to_string_lossy().into_owned(),
        })
        .collect()
}
