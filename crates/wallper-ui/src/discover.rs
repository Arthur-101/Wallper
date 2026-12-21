//! Remote wallpaper pack catalog, preview caching, install, and delete.
//!
//! Fetches `catalog.json` from `Arthur-101/wallper-packs`, caches preview
//! images in `%LOCALAPPDATA%\Wallper\cache\previews\`, verifies SHA-256 on
//! download, and extracts into `%LOCALAPPDATA%\Wallper\wallpapers\<id>\`.
//! Zero extra crates: uses Windows built-in `curl.exe`, `certutil.exe`, and
//! `tar.exe` / PowerShell `Expand-Archive`.

use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use wallper_shared::manifest::WallpaperType;
use wallper_shared::paths::{downloaded_wallpapers_dir, preview_cache_dir};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const CATALOG_URLS: &[&str] = &[
    "https://raw.githubusercontent.com/Arthur-101/wallper-packs/main/catalog.json",
    "https://cdn.jsdelivr.net/gh/Arthur-101/wallper-packs@main/catalog.json",
];

fn catalog_cache_path() -> PathBuf {
    preview_cache_dir()
        .parent()
        .map(|p| p.join("catalog.json"))
        .unwrap_or_else(|| PathBuf::from("catalog.json"))
}

fn parse_catalog(bytes: &[u8]) -> Result<Vec<RemoteWallpaper>, String> {
    let text = String::from_utf8_lossy(bytes);
    let cleaned = text.trim_start_matches('\u{feff}');
    let catalog: PackCatalog =
        serde_json::from_str(cleaned).map_err(|e| format!("Invalid catalog JSON: {e}"))?;
    let mut list: Vec<RemoteWallpaper> = catalog
        .wallpapers
        .into_iter()
        .filter(|w| is_safe_id(&w.id))
        .collect();
    list.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(list)
}

/// Loads any previously cached catalog immediately from disk.
pub fn load_cached_catalog() -> Option<Vec<RemoteWallpaper>> {
    let bytes = fs::read(catalog_cache_path()).ok()?;
    parse_catalog(&bytes).ok().filter(|l| !l.is_empty())
}

/// Returns already-cached preview files without touching the network.
pub fn load_cached_previews(items: &[RemoteWallpaper]) -> HashMap<String, PathBuf> {
    let mut map = HashMap::new();
    for item in items {
        let dest = cached_preview_path(item);
        if dest.is_file() {
            map.insert(item.id.clone(), dest);
        }
    }
    map
}

fn jsdelivr_mirror(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://raw.githubusercontent.com/")?;
    let mut parts = rest.splitn(4, '/');
    let owner = parts.next()?;
    let repo = parts.next()?;
    let branch = parts.next()?;
    let path = parts.next()?;
    Some(format!(
        "https://cdn.jsdelivr.net/gh/{owner}/{repo}@{branch}/{path}"
    ))
}

#[derive(Debug, Clone, Deserialize)]
pub struct PackCatalog {
    #[serde(default)]
    pub wallpapers: Vec<RemoteWallpaper>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RemoteWallpaper {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    #[serde(rename = "type", default = "default_wp_type")]
    pub wallpaper_type: WallpaperType,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub bundled: bool,
    #[serde(default)]
    pub preview_url: String,
    #[serde(default)]
    pub download_url: String,
}

fn default_wp_type() -> WallpaperType {
    WallpaperType::NativeShader
}

fn is_safe_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
        && !id.contains("..")
}

fn parse_version(raw: &str) -> (u64, u64, u64) {
    let cleaned = raw.trim().trim_start_matches(['v', 'V']);
    let mut parts = cleaned
        .split(['.', '-', '+'])
        .filter_map(|p| p.parse::<u64>().ok());
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

pub fn is_newer_version(remote: &str, local: &str) -> bool {
    parse_version(remote) > parse_version(local)
}

pub fn is_downloaded_pack(id: &str) -> bool {
    is_safe_id(id) && downloaded_wallpapers_dir().join(id).join("wallpaper.json").is_file()
}

pub fn format_bytes(bytes: u64) -> String {
    if bytes >= 1_048_576 {
        format!("{:.1} MB", bytes as f64 / 1_048_576.0)
    } else if bytes >= 1024 {
        format!("{} KB", (bytes as f64 / 1024.0).round().max(1.0) as u64)
    } else {
        format!("{bytes} B")
    }
}

fn hidden_cmd(program: &str) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

/// Downloads the remote catalog JSON (trying GitHub raw, then jsDelivr CDN),
/// caches it locally, and returns all listed packs. Falls back to the cached
/// catalog if offline or DNS times out.
pub fn fetch_remote_catalog() -> Result<Vec<RemoteWallpaper>, String> {
    for url in CATALOG_URLS {
        let output = hidden_cmd("curl")
            .args([
                "-fsSL",
                "--connect-timeout",
                "5",
                "--max-time",
                "10",
                "-H",
                "User-Agent: Wallper-Discover",
                url,
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output();
        if let Ok(out) = output {
            if out.status.success() {
                if let Ok(list) = parse_catalog(&out.stdout) {
                    let cache = catalog_cache_path();
                    if let Some(parent) = cache.parent() {
                        let _ = fs::create_dir_all(parent);
                    }
                    let _ = fs::write(&cache, &out.stdout);
                    return Ok(list);
                }
            }
        }
    }

    if let Some(cached) = load_cached_catalog() {
        return Ok(cached);
    }
    Err("Could not reach wallper-packs catalog. Check your internet connection or try Refresh.".to_string())
}

fn cached_preview_path(item: &RemoteWallpaper) -> PathBuf {
    let ext = item
        .preview_url
        .rsplit('.')
        .next()
        .map(|s| s.to_lowercase())
        .filter(|e| matches!(e.as_str(), "jpg" | "jpeg" | "png" | "webp"))
        .unwrap_or_else(|| "jpg".to_string());
    preview_cache_dir().join(format!("{}.{ext}", item.id))
}

/// Downloads any missing preview thumbnails into the local cache and returns
/// the `id -> local_path` map.
pub fn cache_previews(items: &[RemoteWallpaper]) -> HashMap<String, PathBuf> {
    let dir = preview_cache_dir();
    let _ = fs::create_dir_all(&dir);
    let mut map = HashMap::new();
    for item in items {
        let dest = cached_preview_path(item);
        if dest.is_file() {
            map.insert(item.id.clone(), dest);
            continue;
        }
        if item.preview_url.is_empty() {
            continue;
        }
        let tmp = dest.with_extension("part");
        let mut urls = vec![item.preview_url.clone()];
        if let Some(mirror) = jsdelivr_mirror(&item.preview_url) {
            urls.push(mirror);
        }
        let mut downloaded = false;
        for url in urls {
            let ok = hidden_cmd("curl")
                .args([
                    "-fsSL",
                    "--connect-timeout",
                    "4",
                    "--max-time",
                    "8",
                    "-H",
                    "User-Agent: Wallper-Discover",
                    "-o",
                    &tmp.to_string_lossy(),
                    &url,
                ])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if ok && tmp.is_file() {
                let _ = fs::rename(&tmp, &dest);
                if dest.is_file() {
                    map.insert(item.id.clone(), dest.clone());
                    downloaded = true;
                    break;
                }
            }
        }
        if !downloaded {
            let _ = fs::remove_file(&tmp);
        }
    }
    map
}

#[cfg(windows)]
fn sha256_file(path: &Path) -> Result<String, String> {
    let output = hidden_cmd("certutil")
        .args(["-hashfile", &path.to_string_lossy(), "SHA256"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| format!("Could not hash download: {e}"))?;
    if !output.status.success() {
        return Err("SHA-256 verification command failed.".to_string());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let hash = text
        .lines()
        .nth(1)
        .map(|l| l.replace(' ', "").trim().to_lowercase())
        .unwrap_or_default();
    if hash.len() != 64 {
        return Err("Could not parse SHA-256 digest.".to_string());
    }
    Ok(hash)
}

#[cfg(not(windows))]
fn sha256_file(path: &Path) -> Result<String, String> {
    let output = hidden_cmd("shasum")
        .args(["-a", "256", &path.to_string_lossy()])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| format!("Could not hash download: {e}"))?;
    if !output.status.success() {
        return Err("SHA-256 verification command failed.".to_string());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let hash = text
        .split_whitespace()
        .next()
        .map(|s| s.trim().to_lowercase())
        .unwrap_or_default();
    if hash.len() != 64 {
        return Err("Could not parse SHA-256 digest.".to_string());
    }
    Ok(hash)
}

/// Downloads, SHA-256 verifies, and installs a pack into
/// `%LOCALAPPDATA%\Wallper\wallpapers\<id>\`.
pub fn install_pack(item: &RemoteWallpaper) -> Result<PathBuf, String> {
    if !is_safe_id(&item.id) {
        return Err("Invalid wallpaper pack id.".to_string());
    }
    if item.download_url.is_empty() {
        return Err("Pack has no download URL.".to_string());
    }

    let dl_temp_dir = std::env::temp_dir().join("Wallper").join("packs");
    let _ = fs::create_dir_all(&dl_temp_dir);
    let zip_path = dl_temp_dir.join(format!("{}-{}.zip", item.id, item.version));

    let ok = hidden_cmd("curl")
        .args([
            "-fsSL",
            "--max-time",
            "120",
            "-H",
            "User-Agent: Wallper-Discover",
            "-o",
            &zip_path.to_string_lossy(),
            &item.download_url,
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("Download failed: {e}"))?;

    if !ok.success() || !zip_path.is_file() {
        let _ = fs::remove_file(&zip_path);
        return Err(format!("Could not download '{}'.", item.name));
    }

    let expected = item.sha256.trim().to_lowercase();
    if expected.len() == 64 {
        let actual = sha256_file(&zip_path)?;
        if actual != expected {
            let _ = fs::remove_file(&zip_path);
            return Err("Downloaded pack failed SHA-256 check.".to_string());
        }
    }

    let root = downloaded_wallpapers_dir();
    fs::create_dir_all(&root).map_err(|e| format!("Could not create wallpapers dir: {e}"))?;
    let staging = root.join(format!("{}.tmp", item.id));
    let target = root.join(&item.id);
    if staging.exists() {
        let _ = fs::remove_dir_all(&staging);
    }
    fs::create_dir_all(&staging).map_err(|e| format!("Could not create staging dir: {e}"))?;

    // Windows 10/11 ships bsdtar (`tar.exe`) which extracts .zip cleanly and fast.
    let extract = hidden_cmd("tar")
        .args([
            "-xf",
            &zip_path.to_string_lossy(),
            "-C",
            &staging.to_string_lossy(),
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("Failed extracting pack: {e}"))?;
    let _ = fs::remove_file(&zip_path);

    if !extract.success() {
        let _ = fs::remove_dir_all(&staging);
        return Err(format!("Failed extracting '{}'.", item.name));
    }

    // Reject archives missing wallpaper.json so broken packs never pollute Library.
    if !staging.join("wallpaper.json").is_file() {
        let _ = fs::remove_dir_all(&staging);
        return Err(format!("Pack '{}' is missing wallpaper.json.", item.name));
    }

    if target.exists() {
        fs::remove_dir_all(&target).map_err(|e| format!("Could not replace old pack: {e}"))?;
    }
    fs::rename(&staging, &target).map_err(|e| format!("Could not finalize pack install: {e}"))?;
    Ok(target)
}

/// Deletes a downloaded pack from `%LOCALAPPDATA%\Wallper\wallpapers\<id>\`.
pub fn delete_pack(id: &str) -> Result<(), String> {
    if !is_safe_id(id) {
        return Err("Invalid wallpaper pack id.".to_string());
    }
    let root = downloaded_wallpapers_dir();
    let target = root.join(id);
    if !target.starts_with(&root) || target == root {
        return Err("Refusing to delete outside downloaded wallpapers directory.".to_string());
    }
    if target.exists() {
        fs::remove_dir_all(&target).map_err(|e| format!("Could not delete pack: {e}"))?;
    }
    Ok(())
}
