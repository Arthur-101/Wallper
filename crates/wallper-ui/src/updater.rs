//! Lightweight GitHub Releases auto-updater for Wallper.
//!
//! Uses Windows' built-in `curl.exe` (zero extra TLS/HTTP crates) to check
//! `Arthur-101/Wallper`'s latest release, download the NSIS setup executable
//! into `%TEMP%\Wallper\`, and hand off installation cleanly.

use serde::Deserialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const REPO_LATEST_API: &str = "https://api.github.com/repos/Arthur-101/Wallper/releases/latest";
const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone)]
pub struct UpdateInfo {
    pub version: String,
    pub tag: String,
    pub notes: Option<String>,
    pub asset_url: Option<String>,
    pub asset_name: Option<String>,
    pub asset_size: u64,
    pub release_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdatePhase {
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading,
    Installing,
    Error,
}

#[derive(Debug, Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Debug, Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

pub fn current_version() -> &'static str {
    CURRENT_VERSION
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

pub fn is_newer(remote_tag: &str, current: &str) -> bool {
    parse_version(remote_tag) > parse_version(current)
}

/// Checks GitHub Releases for a version newer than `CURRENT_VERSION`.
/// Returns `Ok(Some(info))` if an update exists, `Ok(None)` if already current.
pub fn check_for_update() -> Result<Option<UpdateInfo>, String> {
    let mut cmd = Command::new("curl");
    cmd.args([
        "-fsSL",
        "--max-time",
        "10",
        "-H",
        "Accept: application/vnd.github+json",
        "-H",
        "User-Agent: Wallper-Updater",
        REPO_LATEST_API,
    ])
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let output = cmd
        .output()
        .map_err(|e| format!("Could not run update check: {e}"))?;
    if !output.status.success() {
        return Err("Could not reach GitHub Releases.".to_string());
    }

    let release: GhRelease = serde_json::from_slice(&output.stdout)
        .map_err(|e| format!("Invalid update response: {e}"))?;

    if !is_newer(&release.tag_name, CURRENT_VERSION) {
        return Ok(None);
    }

    let installer = release.assets.iter().find(|a| {
        let lower = a.name.to_lowercase();
        #[cfg(windows)]
        {
            lower.ends_with(".exe") && lower.contains("setup")
        }
        #[cfg(target_os = "macos")]
        {
            lower.ends_with(".dmg")
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            lower.ends_with(".appimage") || lower.ends_with(".tar.gz")
        }
    });

    let notes = release
        .body
        .as_deref()
        .map(|s| {
            s.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && !l.starts_with('#'))
                .take(3)
                .collect::<Vec<_>>()
                .join(" · ")
        })
        .filter(|s| !s.is_empty());

    let version = release
        .tag_name
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_string();

    Ok(Some(UpdateInfo {
        version,
        tag: release.tag_name,
        notes,
        asset_url: installer.map(|a| a.browser_download_url.clone()),
        asset_name: installer.map(|a| a.name.clone()),
        asset_size: installer.map(|a| a.size).unwrap_or(0),
        release_url: if release.html_url.is_empty() {
            "https://github.com/Arthur-101/Wallper/releases/latest".to_string()
        } else {
            release.html_url
        },
    }))
}

fn download_dir() -> PathBuf {
    let dir = std::env::temp_dir().join("Wallper").join("updates");
    let _ = fs::create_dir_all(&dir);
    dir
}

/// Downloads the installer asset to `%TEMP%\Wallper\updates\` and returns its path.
pub fn download_installer(info: &UpdateInfo) -> Result<PathBuf, String> {
    let url = info
        .asset_url
        .as_deref()
        .ok_or_else(|| "Release has no Windows installer asset.".to_string())?;
    let name = info
        .asset_name
        .as_deref()
        .unwrap_or("Wallper-Setup.exe");
    let dest = download_dir().join(name);
    let temp = dest.with_extension("part");

    let mut cmd = Command::new("curl");
    cmd.args([
        "-fsSL",
        "--max-time",
        "120",
        "-H",
        "User-Agent: Wallper-Updater",
        "-o",
        &temp.to_string_lossy(),
        url,
    ])
    .stdout(Stdio::null())
    .stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let status = cmd
        .status()
        .map_err(|e| format!("Failed to start download: {e}"))?;
    if !status.success() {
        let _ = fs::remove_file(&temp);
        return Err("Installer download failed.".to_string());
    }

    if info.asset_size > 0 {
        let got = fs::metadata(&temp).map(|m| m.len()).unwrap_or(0);
        if got < info.asset_size / 2 {
            let _ = fs::remove_file(&temp);
            return Err("Downloaded installer looks incomplete.".to_string());
        }
    }

    if dest.exists() {
        let _ = fs::remove_file(&dest);
    }
    fs::rename(&temp, &dest).map_err(|e| format!("Could not finalize installer: {e}"))?;
    Ok(dest)
}

/// Launches the downloaded installer (NSIS `.exe` on Windows, `.dmg` on macOS).
pub fn launch_installer(installer_path: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(installer_path)
            .spawn()
            .map_err(|e| format!("Could not open disk image: {e}"))?;
        return Ok(());
    }
    #[cfg(not(target_os = "macos"))]
    {
        Command::new(installer_path)
            .spawn()
            .map_err(|e| format!("Could not launch installer: {e}"))?;
        Ok(())
    }
}

/// Opens the release page in the user's default browser as a fallback.
pub fn open_release_page(url: &str) {
    #[cfg(windows)]
    {
        let mut cmd = Command::new("cmd");
        cmd.args(["/C", "start", "", url]);
        cmd.creation_flags(CREATE_NO_WINDOW);
        let _ = cmd.spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open").arg(url).spawn();
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = url;
    }
}
