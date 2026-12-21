use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

const APP_DIR_NAME: &str = "Wallper";

/// Returns the per-user application data directory:
/// - Windows: `%LOCALAPPDATA%\Wallper`
/// - macOS:   `~/Library/Application Support/Wallper`
/// - Other:   `$XDG_DATA_HOME/Wallper` or `~/.local/share/Wallper`
pub fn local_data_dir() -> PathBuf {
    #[cfg(windows)]
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("USERPROFILE")
                .map(|home| PathBuf::from(home).join("AppData").join("Local"))
        })
        .unwrap_or_else(|| PathBuf::from("."));

    #[cfg(target_os = "macos")]
    let base = std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join("Library").join("Application Support"))
        .unwrap_or_else(|| PathBuf::from("."));

    #[cfg(not(any(windows, target_os = "macos")))]
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local").join("share"))
        })
        .unwrap_or_else(|| PathBuf::from("."));

    base.join(APP_DIR_NAME)
}

pub fn ensure_local_data_dir() -> std::io::Result<PathBuf> {
    let dir = local_data_dir();
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

pub fn state_file_path() -> PathBuf {
    local_data_dir().join("state.json")
}

pub fn install_file_path() -> PathBuf {
    local_data_dir().join("install.json")
}

pub fn presets_file_path() -> PathBuf {
    local_data_dir().join("presets.json")
}

/// Directory where optional downloaded wallpaper packs are extracted.
pub fn downloaded_wallpapers_dir() -> PathBuf {
    local_data_dir().join("wallpapers")
}

/// Cache directory for remote Discover preview thumbnails.
pub fn preview_cache_dir() -> PathBuf {
    local_data_dir().join("cache").join("previews")
}

/// Resolves the active wallpapers directory relative to the running binary or workspace.
pub fn resolve_wallpapers_dir() -> PathBuf {
    if let Ok(explicit) = std::env::var("WALLPER_WALLPAPERS_DIR") {
        let p = PathBuf::from(explicit);
        if p.is_dir() {
            return p;
        }
    }

    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        #[cfg(target_os = "macos")]
        if let Some(macos_dir) = exe.parent() {
            if let Some(contents_dir) = macos_dir.parent() {
                candidates.push(contents_dir.join("Resources").join("wallpapers"));
            }
        }
        let mut cursor = exe.parent().map(Path::to_path_buf);
        for _ in 0..5 {
            if let Some(dir) = cursor {
                candidates.push(dir.join("wallpapers"));
                cursor = dir.parent().map(Path::to_path_buf);
            } else {
                break;
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("wallpapers"));
    }

    for candidate in &candidates {
        if candidate.is_dir() {
            return candidate.clone();
        }
    }

    candidates
        .into_iter()
        .next()
        .unwrap_or_else(|| PathBuf::from("wallpapers"))
}

/// Atomically writes a JSON file via a sibling `.tmp` file.
pub fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    let data = serde_json::to_vec_pretty(value)
        .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))?;
    fs::write(&tmp, data)?;
    fs::rename(&tmp, path)
}
