use std::fs;
use std::path::{Path, PathBuf};
use wallper_shared::manifest::WallpaperType;

pub fn create_starter_wallpaper(
    wallpapers_dir: &Path,
    raw_name: &str,
    kind: WallpaperType,
) -> Result<(String, PathBuf), String> {
    let trimmed = raw_name.trim();
    if trimmed.is_empty() {
        return Err("Enter a wallpaper name first.".to_string());
    }
    let id = slugify(trimmed);
    if id.is_empty() {
        return Err("Name must contain letters or digits.".to_string());
    }

    let dir = wallpapers_dir.join(&id);
    if dir.exists() {
        return Err(format!("Folder wallpapers/{id} already exists."));
    }
    fs::create_dir_all(&dir).map_err(|e| format!("Failed creating {}: {e}", dir.display()))?;

    let (type_str, entry, entry_body) = match kind {
        WallpaperType::NativeShader | WallpaperType::NativeScene => (
            "native-shader",
            "shader.wgsl",
            STARTER_WGSL,
        ),
        WallpaperType::Web => ("web", "index.html", STARTER_HTML),
    };

    let manifest = serde_json::json!({
        "schema_version": 1,
        "id": id,
        "name": trimmed,
        "author": "Custom",
        "version": "0.1.0",
        "description": "Custom interactive wallpaper created with Wallper.",
        "type": type_str,
        "entry": entry,
        "preview": "preview.png",
        "capabilities": {
            "mouse_move": true,
            "mouse_click": true,
            "window_rects": false,
            "edge_overlay": false,
            "audio_fft": false,
            "time_of_day": false
        },
        "controls": [
            {
                "id": "speed",
                "label": "Animation Speed",
                "kind": "slider",
                "default": 0.5,
                "min": 0.0,
                "max": 2.0,
                "step": 0.05
            },
            {
                "id": "glow",
                "label": "Cursor Glow",
                "kind": "slider",
                "default": 0.75,
                "min": 0.0,
                "max": 1.0,
                "step": 0.01
            }
        ]
    });

    let manifest_bytes = serde_json::to_vec_pretty(&manifest)
        .map_err(|e| format!("Failed serializing manifest: {e}"))?;
    fs::write(dir.join("wallpaper.json"), manifest_bytes)
        .map_err(|e| format!("Failed writing wallpaper.json: {e}"))?;
    fs::write(dir.join(entry), entry_body)
        .map_err(|e| format!("Failed writing {entry}: {e}"))?;
    write_starter_preview_png(&dir.join("preview.png"))
        .map_err(|e| format!("Failed writing preview.png: {e}"))?;

    Ok((id, dir))
}

fn slugify(s: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in s.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

/// Writes a valid 160x90 gradient PNG without pulling an image encoder dependency.
fn write_starter_preview_png(path: &Path) -> std::io::Result<()> {
    const W: u32 = 160;
    const H: u32 = 90;
    let stride = 1 + (W as usize) * 3;
    let mut raw = Vec::with_capacity(stride * (H as usize));

    for y in 0..H {
        raw.push(0); // filter type 0
        let ty = y as f32 / (H - 1) as f32;
        for x in 0..W {
            let tx = x as f32 / (W - 1) as f32;
            let glow = (-((tx - 0.52).powi(2) + (ty - 0.45).powi(2)) * 9.0).exp();
            let r = (18.0 + tx * 28.0 + glow * 54.0).min(255.0) as u8;
            let g = (24.0 + (1.0 - ty) * 36.0 + glow * 105.0).min(255.0) as u8;
            let b = (42.0 + tx * 55.0 + glow * 155.0).min(255.0) as u8;
            raw.extend_from_slice(&[r, g, b]);
        }
    }

    // Minimal valid zlib stream using uncompressed DEFLATE blocks (max 65535 per block)
    let mut zlib = Vec::with_capacity(raw.len() + 64);
    zlib.extend_from_slice(&[0x78, 0x01]); // CMF/FLG (no compression)
    let mut offset = 0usize;
    while offset < raw.len() {
        let chunk_len = (raw.len() - offset).min(65535);
        let is_final = if offset + chunk_len == raw.len() { 1u8 } else { 0u8 };
        zlib.push(is_final);
        let len_u16 = chunk_len as u16;
        let nlen_u16 = !len_u16;
        zlib.extend_from_slice(&len_u16.to_le_bytes());
        zlib.extend_from_slice(&nlen_u16.to_le_bytes());
        zlib.extend_from_slice(&raw[offset..offset + chunk_len]);
        offset += chunk_len;
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut png = Vec::with_capacity(zlib.len() + 64);
    png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&W.to_be_bytes());
    ihdr.extend_from_slice(&H.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]); // 8-bit RGB
    push_png_chunk(&mut png, b"IHDR", &ihdr);
    push_png_chunk(&mut png, b"IDAT", &zlib);
    push_png_chunk(&mut png, b"IEND", &[]);

    fs::write(path, png)
}

fn push_png_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(tag);
    out.extend_from_slice(data);
    let mut crc = 0xFFFF_FFFFu32;
    for &b in tag.iter().chain(data.iter()) {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if (crc & 1) != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    out.extend_from_slice(&(!crc).to_be_bytes());
}

fn adler32(data: &[u8]) -> u32 {
    let mut s1 = 1u32;
    let mut s2 = 0u32;
    for &b in data {
        s1 = (s1 + b as u32) % 65521;
        s2 = (s2 + s1) % 65521;
    }
    (s2 << 16) | s1
}

const STARTER_WGSL: &str = r#"struct WindowRect {
    rect: vec4<f32>,
    px_rect: vec4<f32>,
};

struct Globals {
    resolution: vec2<f32>,
    time: f32,
    dt: f32,
    mouse: vec4<f32>,
    prev_mouse: vec4<f32>,
    last_click: vec4<f32>,
    params: array<vec4<f32>, 4>,
    window_count: u32,
    has_backdrop: u32,
    _pad0: u32,
    _pad1: u32,
    windows: array<WindowRect, 16>,
};

@group(0) @binding(0) var<uniform> u: Globals;

struct VertexOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VertexOut {
    let x = f32(i32(vid & 1u) * 4 - 1);
    let y = f32(i32((vid >> 1u) & 1u) * 4 - 1);
    var out: VertexOut;
    out.pos = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = vec2<f32>((x + 1.0) * 0.5, (1.0 - y) * 0.5);
    return out;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let uv = in.uv;
    let aspect = u.resolution.x / max(u.resolution.y, 1.0);
    let speed = u.params[0].x;
    let glow = u.params[0].y;
    let t = u.time * (0.4 + speed);

    let wave = sin(uv.x * 5.0 + t) * cos(uv.y * 3.5 - t * 0.7) * 0.5 + 0.5;
    var col = mix(vec3<f32>(0.05, 0.08, 0.14), vec3<f32>(0.11, 0.24, 0.42), wave);

    if (u.mouse.w > 0.5) {
        let d = length((uv - u.mouse.xy) * vec2<f32>(aspect, 1.0));
        col += vec3<f32>(0.24, 0.62, 1.0) * exp(-d * 6.0) * glow;
    }
    return vec4<f32>(col, 1.0);
}
"#;

const STARTER_HTML: &str = r#"<!doctype html>
<html>
<head>
  <meta charset="utf-8" />
  <style>
    html, body, canvas { margin: 0; width: 100%; height: 100%; overflow: hidden; background: #0d121b; }
  </style>
</head>
<body>
  <canvas id="c"></canvas>
  <script>
    const canvas = document.getElementById('c');
    const ctx = canvas.getContext('2d');
    let paused = false;
    const resize = () => { canvas.width = innerWidth; canvas.height = innerHeight; };
    addEventListener('resize', resize);
    resize();

    if (window.wallper) {
      window.wallper.onPause((p) => { paused = p; if (!p) requestAnimationFrame(loop); });
    }

    function loop(ts) {
      if (paused) return;
      const w = canvas.width, h = canvas.height;
      ctx.fillStyle = 'rgba(13, 18, 27, 0.25)';
      ctx.fillRect(0, 0, w, h);
      const m = window.wallper ? window.wallper.mouse : { x: 0.5, y: 0.5 };
      const speed = (window.wallper && window.wallper.params.speed) || 0.5;
      const glow = (window.wallper && window.wallper.params.glow) || 0.75;
      const r = 120 + Math.sin(ts * 0.002 * speed) * 35;
      const grad = ctx.createRadialGradient(m.x * w, m.y * h, 4, m.x * w, m.y * h, r);
      grad.addColorStop(0, `rgba(90, 175, 255, ${0.45 * glow})`);
      grad.addColorStop(1, 'rgba(90, 175, 255, 0)');
      ctx.fillStyle = grad;
      ctx.fillRect(0, 0, w, h);
      requestAnimationFrame(loop);
    }
    requestAnimationFrame(loop);
  </script>
</body>
</html>
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use wallper_shared::manifest::load_manifest;

    #[test]
    fn creates_valid_native_and_web_starters() {
        let base = std::env::temp_dir().join(format!("wallper-scaffold-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();

        let (native_id, native_dir) =
            create_starter_wallpaper(&base, "Aurora Glow!", WallpaperType::NativeShader).unwrap();
        assert_eq!(native_id, "aurora-glow");
        let nm = load_manifest(&native_dir.join("wallpaper.json")).unwrap();
        assert_eq!(nm.wallpaper_type, WallpaperType::NativeShader);
        assert!(native_dir.join("shader.wgsl").is_file());
        let png = fs::read(native_dir.join("preview.png")).unwrap();
        assert_eq!(&png[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);

        let (web_id, web_dir) =
            create_starter_wallpaper(&base, "Cozy Widget", WallpaperType::Web).unwrap();
        assert_eq!(web_id, "cozy-widget");
        let wm = load_manifest(&web_dir.join("wallpaper.json")).unwrap();
        assert_eq!(wm.wallpaper_type, WallpaperType::Web);
        assert!(web_dir.join("index.html").is_file());

        let _ = fs::remove_dir_all(&base);
    }
}

