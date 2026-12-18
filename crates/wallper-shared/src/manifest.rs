use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WallpaperType {
    NativeShader,
    NativeScene,
    Web,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Capabilities {
    pub mouse_move: bool,
    pub mouse_click: bool,
    pub window_rects: bool,
    pub edge_overlay: bool,
    pub audio_fft: bool,
    pub time_of_day: bool,
    pub media_info: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlKind {
    Slider,
    Toggle,
    Color,
    Select,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ControlOption {
    pub value: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ControlDef {
    pub id: String,
    pub label: String,
    pub kind: ControlKind,
    pub default: serde_json::Value,
    #[serde(default)]
    pub min: Option<f32>,
    #[serde(default)]
    pub max: Option<f32>,
    #[serde(default)]
    pub step: Option<f32>,
    #[serde(default)]
    pub options: Vec<ControlOption>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WallpaperManifest {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(rename = "type")]
    pub wallpaper_type: WallpaperType,
    pub entry: String,
    #[serde(default = "default_preview")]
    pub preview: String,
    #[serde(default)]
    pub backdrop: Option<String>,
    #[serde(default)]
    pub capabilities: Capabilities,
    #[serde(default)]
    pub controls: Vec<ControlDef>,
}

fn default_schema_version() -> u32 {
    1
}

fn default_preview() -> String {
    "preview.jpg".to_string()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ParamValue {
    Bool(bool),
    Float(f32),
    Text(String),
}

impl ParamValue {
    pub fn as_f32(&self) -> Option<f32> {
        match self {
            ParamValue::Float(v) => Some(*v),
            ParamValue::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
            ParamValue::Text(_) => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            ParamValue::Bool(b) => Some(*b),
            ParamValue::Float(v) => Some(*v >= 0.5),
            ParamValue::Text(s) => match s.as_str() {
                "true" | "1" | "on" => Some(true),
                "false" | "0" | "off" => Some(false),
                _ => None,
            },
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            ParamValue::Text(s) => Some(s.as_str()),
            _ => None,
        }
    }
}

pub fn load_manifest(path: &Path) -> Result<WallpaperManifest, String> {
    let raw = std::fs::read_to_string(path)
        .map_err(|err| format!("failed to read {}: {err}", path.display()))?;
    let manifest: WallpaperManifest = serde_json::from_str(&raw)
        .map_err(|err| format!("invalid manifest {}: {err}", path.display()))?;
    if manifest.id.trim().is_empty() {
        return Err(format!("manifest {} has empty id", path.display()));
    }
    Ok(manifest)
}

pub fn default_params(manifest: &WallpaperManifest) -> BTreeMap<String, ParamValue> {
    let mut out = BTreeMap::new();
    for ctrl in &manifest.controls {
        out.insert(ctrl.id.clone(), coerce_param_value(ctrl, &ctrl.default));
    }
    out
}

pub fn merge_params(
    manifest: &WallpaperManifest,
    overrides: Option<&BTreeMap<String, ParamValue>>,
) -> BTreeMap<String, ParamValue> {
    let mut out = default_params(manifest);
    if let Some(ov) = overrides {
        for ctrl in &manifest.controls {
            if let Some(val) = ov.get(&ctrl.id) {
                if let Ok(json_val) = serde_json::to_value(val) {
                    out.insert(ctrl.id.clone(), coerce_param_value(ctrl, &json_val));
                }
            }
        }
    }
    out
}

fn coerce_param_value(ctrl: &ControlDef, val: &serde_json::Value) -> ParamValue {
    match ctrl.kind {
        ControlKind::Slider => {
            let raw = val.as_f64().unwrap_or_else(|| ctrl.default.as_f64().unwrap_or(0.0)) as f32;
            let min = ctrl.min.unwrap_or(0.0);
            let max = ctrl.max.unwrap_or(1.0);
            ParamValue::Float(raw.clamp(min, max))
        }
        ControlKind::Toggle => {
            let raw = val
                .as_bool()
                .or_else(|| val.as_f64().map(|v| v >= 0.5))
                .unwrap_or_else(|| ctrl.default.as_bool().unwrap_or(false));
            ParamValue::Bool(raw)
        }
        ControlKind::Color => {
            let s = val
                .as_str()
                .or_else(|| ctrl.default.as_str())
                .unwrap_or("#4ea1ff")
                .to_string();
            ParamValue::Text(s)
        }
        ControlKind::Select => {
            let candidate = if let Some(s) = val.as_str() {
                s
            } else if val.as_bool() == Some(false)
                && ctrl.options.iter().any(|opt| opt.value == "off")
            {
                "off"
            } else {
                ctrl.default.as_str().unwrap_or("")
            };
            if ctrl.options.is_empty()
                || ctrl.options.iter().any(|opt| opt.value == candidate)
            {
                ParamValue::Text(candidate.to_string())
            } else {
                ParamValue::Text(
                    ctrl.options
                        .first()
                        .map(|o| o.value.clone())
                        .unwrap_or_default(),
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn loads_glass_rain_manifest_and_clamps_params() {
        let manifest_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("wallpapers")
            .join("glass-rain")
            .join("wallpaper.json");
        let manifest = load_manifest(&manifest_path).expect("glass-rain manifest must parse");
        assert_eq!(manifest.id, "glass-rain");
        assert_eq!(manifest.wallpaper_type, WallpaperType::NativeShader);

        let mut overrides = BTreeMap::new();
        overrides.insert("precipitation".to_string(), ParamValue::Float(4.2));
        overrides.insert("window_droplet_interact".to_string(), ParamValue::Bool(false));
        let merged = merge_params(&manifest, Some(&overrides));
        assert_eq!(merged.get("precipitation"), Some(&ParamValue::Float(1.0)));
        assert_eq!(
            merged.get("window_droplet_interact"),
            Some(&ParamValue::Bool(false))
        );
        assert_eq!(
            merged.get("window_top_pooling"),
            Some(&ParamValue::Bool(false))
        );
        assert_eq!(
            merged.get("window_pool_amount"),
            Some(&ParamValue::Float(0.70))
        );
    }

    #[test]
    fn loads_lofi_room_manifest_and_validates_controls() {
        let manifest_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("wallpapers")
            .join("lofi-room")
            .join("wallpaper.json");
        let manifest = load_manifest(&manifest_path).expect("lofi-room manifest must parse");
        assert_eq!(manifest.id, "lofi-room");
        assert_eq!(manifest.wallpaper_type, WallpaperType::Web);

        let mut overrides = BTreeMap::new();
        overrides.insert("mood".to_string(), ParamValue::Text("day".to_string()));
        overrides.insert("shelf_led".to_string(), ParamValue::Text("ice_cyan".to_string()));
        let merged = merge_params(&manifest, Some(&overrides));
        assert_eq!(merged.get("mood"), Some(&ParamValue::Text("day".to_string())));
        assert_eq!(
            merged.get("shelf_led"),
            Some(&ParamValue::Text("ice_cyan".to_string()))
        );

        overrides.insert("shelf_led".to_string(), ParamValue::Bool(false));
        let merged_legacy_off = merge_params(&manifest, Some(&overrides));
        assert_eq!(
            merged_legacy_off.get("shelf_led"),
            Some(&ParamValue::Text("off".to_string()))
        );

        overrides.insert("mood".to_string(), ParamValue::Text("auto".to_string()));
        let merged_auto = merge_params(&manifest, Some(&overrides));
        assert_eq!(
            merged_auto.get("mood"),
            Some(&ParamValue::Text("auto".to_string()))
        );
    }

    #[test]
    fn loads_lakeside_cabin_manifest_and_validates_controls() {
        let manifest_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("wallpapers")
            .join("lakeside-cabin")
            .join("wallpaper.json");
        let manifest = load_manifest(&manifest_path).expect("lakeside-cabin manifest must parse");
        assert_eq!(manifest.id, "lakeside-cabin");
        assert_eq!(manifest.wallpaper_type, WallpaperType::NativeScene);
        assert_eq!(manifest.backdrop, None);

        let mut overrides = BTreeMap::new();
        overrides.insert(
            "atmosphere".to_string(),
            ParamValue::Text("midnight_starlight".to_string()),
        );
        overrides.insert("water_ripples".to_string(), ParamValue::Float(3.5));
        overrides.insert("skip_stones".to_string(), ParamValue::Bool(true));
        overrides.insert("parallax_strength".to_string(), ParamValue::Float(0.9));
        let merged = merge_params(&manifest, Some(&overrides));
        assert_eq!(
            merged.get("atmosphere"),
            Some(&ParamValue::Text("midnight_starlight".to_string()))
        );
        assert_eq!(merged.get("water_ripples"), Some(&ParamValue::Float(1.0)));
        assert_eq!(merged.get("skip_stones"), Some(&ParamValue::Bool(true)));
        assert_eq!(merged.get("parallax_strength"), Some(&ParamValue::Float(0.9)));
        assert_eq!(merged.get("double_click_fire"), Some(&ParamValue::Bool(true)));
        assert_eq!(
            merged.get("sky_body_shape"),
            Some(&ParamValue::Text("auto".to_string()))
        );
    }

    #[test]
    fn loads_cloud_smoke_manifest_and_validates_controls() {
        let manifest_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("wallpapers")
            .join("cloud-smoke")
            .join("wallpaper.json");
        let manifest = load_manifest(&manifest_path).expect("cloud-smoke manifest must parse");
        assert_eq!(manifest.id, "cloud-smoke");
        assert_eq!(manifest.wallpaper_type, WallpaperType::NativeShader);
        assert_eq!(manifest.backdrop, None);

        let mut overrides = BTreeMap::new();
        overrides.insert(
            "atmosphere".to_string(),
            ParamValue::Text("twilight_stars".to_string()),
        );
        overrides.insert("cloud_density".to_string(), ParamValue::Float(1.8));
        overrides.insert("collision_size".to_string(), ParamValue::Float(0.02));
        let merged = merge_params(&manifest, Some(&overrides));
        assert_eq!(
            merged.get("atmosphere"),
            Some(&ParamValue::Text("twilight_stars".to_string()))
        );
        assert_eq!(merged.get("cloud_density"), Some(&ParamValue::Float(1.0)));
        assert_eq!(merged.get("collision_size"), Some(&ParamValue::Float(0.15)));

        let mut auto_override = BTreeMap::new();
        auto_override.insert(
            "atmosphere".to_string(),
            ParamValue::Text("auto".to_string()),
        );
        let auto_merged = merge_params(&manifest, Some(&auto_override));
        assert_eq!(
            auto_merged.get("atmosphere"),
            Some(&ParamValue::Text("auto".to_string()))
        );
        assert!(manifest.capabilities.time_of_day);
    }
}

