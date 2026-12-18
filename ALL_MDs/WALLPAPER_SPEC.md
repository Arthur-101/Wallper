# Wallpaper Package Specification (`WALLPAPER_SPEC.md`)

All wallpapers—both built-in and custom user-authored—live under `wallpapers/<id>/` and share one manifest schema (`wallpaper.json`).

---

## 1. Directory Structure

```text
wallpapers/
└── my-wallpaper/
    ├── wallpaper.json      # Required metadata, engine type, and controls schema
    ├── preview.jpg         # Required thumbnail (recommended 16:9, e.g. 640x360)
    ├── shader.wgsl         # Entry for native-shader (or index.html for web)
    └── assets/             # Optional textures, city backdrop, models, etc.
```

---

## 2. `wallpaper.json` Schema (v1)

```json
{
  "schema_version": 1,
  "id": "glass-rain",
  "name": "Window-Aware Rain & Condensation",
  "author": "Wallper",
  "version": "0.1.0",
  "description": "Frosted glass condensation wiped by your cursor with window-aware raindrops.",
  "type": "native-shader",
  "entry": "shader.wgsl",
  "preview": "preview.jpg",
  "capabilities": {
    "mouse_move": true,
    "mouse_click": true,
    "window_rects": true,
    "edge_overlay": true,
    "audio_fft": false,
    "time_of_day": false
  },
  "controls": [
    {
      "id": "precipitation",
      "label": "Precipitation",
      "kind": "slider",
      "default": 0.72,
      "min": 0.0,
      "max": 1.0,
      "step": 0.01
    },
    {
      "id": "window_collision",
      "label": "Window Collision",
      "kind": "select",
      "default": "edge_overlay",
      "options": [
        { "value": "off", "label": "Off" },
        { "value": "behind", "label": "Behind Windows" },
        { "value": "edge_overlay", "label": "Edge Splash Overlay" }
      ]
    },
    {
      "id": "cursor_wipe",
      "label": "Cursor Trail: Wipe Fog",
      "kind": "slider",
      "default": 0.65,
      "min": 0.0,
      "max": 1.0,
      "step": 0.01
    }
  ]
}
```

### Supported `type` Values
| Type | Host Process | Entry File |
| :--- | :--- | :--- |
| `"native-shader"` | `wallper-core.exe` (`wgpu`) | `.wgsl` shader pipeline + optional backdrop image in manifest |
| `"native-scene"` | `wallper-core.exe` (`wgpu`) | `scene.json` (layered parallax sprites, particles, custom shaders) |
| `"web"` | `wallper-web-host.exe` (WebView2) | `index.html` (pure HTML5 / Canvas 2D / WebGL / Three.js) |

### Supported `controls` Kinds
- `slider`: `{ id, label, kind: "slider", default, min, max, step }`
- `toggle`: `{ id, label, kind: "toggle", default: bool }`
- `color`: `{ id, label, kind: "color", default: "#rrggbb" }`
- `select`: `{ id, label, kind: "select", default, options: [{ value, label }] }`

---

## 3. Native Shader Contract (`wgpu` / WGSL)

`wallper-core` provides standard GPU bindings for `native-shader` wallpapers:

* **Uniform Buffer (`Globals`):**
  * `resolution: vec2<f32>` (physical pixels)
  * `time: f32`, `dt: f32`
  * `mouse: vec4<f32>` (`xy` normalized `[0..1]`, `z` = button down `0/1`, `w` = desktop hovered `0/1`)
  * `last_click: vec4<f32>` (`xy` normalized `[0..1]`, `z` = age in seconds, `w` = click count)
  * `window_count: u32`, `audio_rms: f32`
* **Storage Buffer (`WindowRect[]`):**
  * Active visible windows on the primary monitor in normalized/pixel bounds (`x, y, width, height, flags`).
* **Persistent State Textures (when enabled by manifest/preset):**
  * `CondensationMap` / trail buffer (`R8`/`RGBA16F` ping-pong render target updated on GPU each frame from cursor motion + re-condensation decay).
* **Custom Params Buffer:**
  * Packed `vec4<f32>` slots mapped cleanly in declaration order from `wallpaper.json` `controls` (plus color RGB unpacking).
* **Hot Reload:** File watcher monitors `shader.wgsl` and `wallpaper.json` and recompiles pipelines safely without crashing (retaining previous valid pipeline if a WGSL syntax error occurs while editing).

---

## 4. Web Wallpaper Contract (`window.wallper`)

`wallper-web-host` injects `window.wallper` before document scripts execute:

```ts
interface WallperBridge {
  readonly id: string;
  readonly params: Record<string, number | boolean | string>;

  // Normalized [0..1] desktop pointer state (works behind desktop icons)
  readonly mouse: {
    x: number;
    y: number;
    down: boolean;
    hoveringDesktop: boolean;
  };

  onMouseMove(cb: (mouse: { x: number; y: number; hoveringDesktop: boolean }) => void): () => void;
  onClick(cb: (click: { x: number; y: number; button: 'left' | 'right' }) => void): () => void;
  onParamsChange(cb: (params: Record<string, number | boolean | string>) => void): () => void;
  onAudio(cb: (fft: { rms: number; bass: number; mid: number; treble: number; bins: number[] }) => void): () => void;
  onPause(cb: (paused: boolean, reason: string | null) => void): () => void;
}
```

### Authoring Guidelines for Web Wallpapers (Memory Discipline)
1. **Always honor `wallper.onPause`:** Stop `requestAnimationFrame` immediately when `paused === true`.
2. **Avoid heavy app frameworks:** Author in vanilla JS + Three.js/WebGL2/Canvas 2D rather than shipping React/large runtime bundles inside the wallpaper.
3. **Keep textures compact:** Prefer procedural textures, KTX2/WebP, or Canvas-generated patterns rather than uncompressed 4K PNGs so active RAM stays near/below **~100 MB**.
4. **Coordinate system:** `window.wallper.mouse` uses normalized `[0..1]` screen coordinates (`(0,0)` top-left, `(1,1)` bottom-right) so raycasting (`(x * 2 - 1, -(y * 2 - 1))`) works out of the box even while desktop icons sit above the WebView.
