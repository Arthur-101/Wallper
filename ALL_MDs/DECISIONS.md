# Architecture Decision Records (`DECISIONS.md`)

Log of major architectural and product decisions for **Wallper**.

---

## ADR-001: Split Process Architecture (Core + On-Demand Web Host + Destroy-on-Close UI)
- **Date:** 2026-12-09
- **Status:** Accepted
- **Context:** The user wants both lightweight native shaders and rich web (Three.js/HTML) interactive wallpapers, while keeping idle RAM **below 80 MB** and interactive RAM around **100 MB or lower**.
- **Decision:** Split Wallper into `wallper-core.exe` (always-on Rust daemon + native `wgpu` renderer), `wallper-web-host.exe` (slim Edge WebView2 spawned *only* for web wallpapers and terminated when unused), and `wallper-ui.exe` (spawned on demand and destroyed on close to tray).
- **Consequences:**
  - Native wallpapers and idle states never pay Chromium/WebView2 memory overhead (~15–45 MB).
  - Closing the UI immediately reclaims 100% of UI memory (`0 MB`).
  - Switching between native and web wallpapers must cleanly coordinate desktop `WorkerW` ownership in `wallper-core`.

---

## ADR-002: Pure Rust (`iced` + `wgpu`) for Wallper's Standalone UI
- **Date:** 2026-12-09
- **Status:** Accepted
- **Context:** Wallper does not need to visually replicate Aether's React/Tauri frontend and prioritizes low RAM and clean single-toolchain Rust builds (`rustc` + `cargo` are already installed; `cmake`/`cl` are absent from PATH).
- **Decision:** Build `wallper-ui` in pure Rust using `iced` (backed by `wgpu`, MIT licensed) rather than Electron or Tauri/WebView2.
- **Consequences:**
  - Shares `wgpu` knowledge/dependencies with `wallper-core`.
  - Avoids spawning a second WebView2 instance just to browse wallpapers or adjust sliders.
  - Supports a dark Fluent-inspired sidebar (`Wallpapers`, `Presets`, `Effects`, `Settings`), rounded preview cards, and responsive custom parameter sliders.

---

## ADR-003: Dual Wallpaper Engine Behind One Unified `wallpaper.json` Spec
- **Date:** 2026-12-09
- **Status:** Accepted
- **Context:** Wallpapers will be authored directly by us in both styles: GPU shader/physics worlds (low RAM, high visual fidelity) and web/Three.js interactive rooms/scenes.
- **Decision:** Define one unified `wallpaper.json` package manifest supporting `"native-shader"`, `"native-scene"`, and `"web"` entry points, declarative `controls` schemas (sliders, toggles, colors), and hot-reload on file save.
- **Consequences:**
  - `wallper-ui` and Aether treat native and web wallpapers uniformly in catalogs and previews.
  - Controls defined in `wallpaper.json` dynamically generate UI sliders and feed live updates to either GPU uniform buffers or `window.wallper.params`.

---

## ADR-004: Primary Monitor First (Monitor-Parameterized Design)
- **Date:** 2026-12-09
- **Status:** Accepted
- **Context:** Multi-monitor support introduces independent per-screen render surfaces, occlusion checks, and span modes that can complicate initial bring-up.
- **Decision:** Target the **primary monitor** first for Phase 1–4 bring-up, while storing display rects/IDs cleanly in internal structs so multi-monitor can be added later without redesigning IPC or manifests.
- **Consequences:**
  - Faster, rock-solid `Progman`/`WorkerW` and DPI bring-up in Phase 1.
  - Minimal memory footprint (one swapchain / one WebView2 surface).

---

## ADR-005: Loose Local Bridge with Aether (`E:\Codes\Aether\aether`)
- **Date:** 2026-12-09
- **Status:** Accepted
- **Context:** Aether uses a Tauri v2 + React 19 frontend (`WallpaperTab.tsx`) talking to a Python FastAPI daemon (`WS_PORT = 8765`, `wallpaper_service.py`, `wallpaper_events.py`).
- **Decision:** Link Aether via `%LOCALAPPDATA%\Wallper\state.json` + local HTTP/WebSocket IPC (`127.0.0.1:<port>`), adding a 3rd `Wallper` sub-tab pill inside Aether's `WallpaperTab.tsx`. Aether auto-launches `wallper-core` on apply if needed, and notifies Wallper to `/stop` whenever a static image is applied from `Recent` or `My folder`.
- **Consequences:**
  - Zero hard dependency: Wallper works standalone without Aether, and Aether stays responsive even when Wallper isn't running.
  - Prevents static wallpapers from being hidden behind an active `WorkerW` interactive surface.

---

## ADR-006: Starter Showcase Wallpapers
- **Date:** 2026-12-09
- **Status:** Accepted
- **Context:** Each engine needs an expressive, real-world interactive starter wallpaper to prove input, physics, rendering, and memory targets.
- **Decision:**
  1. **Native Starter (`glass-rain`):** *Window-Aware Rain & Condensation* — refracting droplet physics, cursor-wiped fog condensation map (`Wipe Fog`), `Precipitation` & parameter sliders, plus `Window Collision` (`Behind Windows` shader rect awareness + optional click-through `Edge Splash Overlay` along top window borders).
  2. **Web Starter (`lofi-room`):** *Full-Screen Interactive Lo-Fi Study Room* — full-bleed Three.js interior (not a floating cutaway block) with clickable curtains (lighting shift), clickable desk lamp, live clock + WASAPI audio waveform on the desk monitor, hovering coffee steam, ambient dust motes, and day/night/rain moods.
- **Consequences:**
  - Immediately exercises desktop-behind-icons hover/click routing, `WindowRect` tracking, audio loopback FFT, and `TrySuspendAsync()` idle memory behavior.

---

## ADR-007: Prefer DX12 Backend + `Progman` Child Z-Order (Win 11 24H2+) + `6 FPS` Default Pacing
- **Date:** 2026-12-09 (Revised 2026-12-10)
- **Status:** Accepted
- **Context:**
  - Real-desktop `PrintWindow(Progman, 2)` verification on Windows 11 (`24H2`+ with `WS_EX_NOREDIRECTIONBITMAP` `Progman`) proved two critical facts:
    1. Creating `WallperDesktopHostWnd` as `WS_POPUP` and reparenting into `Progman`'s child `WorkerW` left `Vulkan` swapchains uncomposited on Intel UHD Graphics 770 (the static system wallpaper remained visible). Creating the surface window directly as `WS_CHILD` parented to `Progman` behind `SHELLDLL_DefView` (with `WorkerW` pushed behind Wallper) and using **`wgpu::Backends::DX12`** composited reliably onto the live desktop.
    2. Continuous `60 FPS` 1080p full-screen shader rendering + `UpdateLayeredWindow` (`8.3 MB` DIB) overlay updates stressed the iGPU and DWM; pacing the render loop cleanly to **`3–8 FPS`** (default **`6.0 FPS`**, user-configurable in Settings up to `30 FPS`) and using `MemoryHints::MemoryUsage` + post-warmup `EmptyWorkingSet` trimming keeps desktop responsiveness effortless and active Private Working Set under **`4–8 MB`**.
- **Decision:** Prefer `wgpu::Backends::DX12` by default (with `VULKAN` fallback / `--vulkan` override), create `WallperDesktopHostWnd` as `WS_CHILD` inside `Progman` between `SHELLDLL_DefView` and `WorkerW` (or classic sibling `WorkerW` on Win 10/23H2), default target framerate to **`6.0 FPS`** (`3–30 FPS` configurable), and default `glass-rain` `window_collision` to `"behind"`.
- **Consequences:** Reliable live wallpaper visibility on Windows 11 `24H2`+, minimal iGPU/DWM load, `~3.27 MB` active Private Working Set (`7.02 MB` Working Set), and `0.57–0.83 MB` idle/paused Private Working Set.

---

## ADR-008: Use `iced` `tiny-skia` Renderer for `wallper-ui` Instead of `wgpu`
- **Date:** 2026-12-09
- **Status:** Accepted
- **Context:** Benchmarking `wallper-ui` with `iced`'s `wgpu` (DX12) renderer showed `124.23 MB` Private Working Set (`211.54 MB` Working Set, `245.51 MB` Commit) and ~3s startup latency for a mostly static settings/gallery window.
- **Decision:** Build `wallper-ui` with `iced` `tiny-skia` (`image-without-codecs`, `tokio`, `crisp`) while keeping `wgpu` exclusively in `wallper-core` for desktop shader rendering.
- **Consequences:** Drops `wallper-ui` open Private Working Set to **`7.83 MB`** (`23.47 MB` Working Set, `9.10 MB` Commit), halves the binary to `5.53 MB`, opens in `< 1.8s`, and drops to `0 MB` on close. Combined `wallper-core` + open `wallper-ui` stays around `~66 MB` Private Working Set.



---

## ADR-009: Zero-CDN Custom WebGL2 Engine for `lofi-room` + WinRT Media Session + Tree Trimming
- **Date:** 2026-12-11
- **Status:** Accepted
- **Context:** Offline packaging and tight memory bounds make CDN-loaded Three.js fragile and heavier than needed for a focused 3D room, while Windows WebView2 spawns multiple subprocesses (`GPU`, `Renderer`, `Browser`, `Network`) whose working sets fail `K32EmptyWorkingSet` unless opened with `PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA`.
- **Decision:** Build Starter 2 (`lofi-room`) as a self-contained WebGL2 engine (`wallpapers/lofi-room/scene.js`) with virtual host serving (`https://wallper.local/`), explicit 3D positional light directions/ranges (Sunlight, Rain Sky, Moonlight, Lamp, Shelf LED), WinRT GSMTC album art streaming (`crates/wallper-core/src/media.rs`), global & per-wallpaper `static_camera` lock, and full process-tree working-set trimming (`crates/wallper-web-host/src/process_trim.rs`).
- **Consequences:** Works 100% offline with zero external scripts, drops WebView2 post-trim Working Set from `441.2 MB` down to `70.9 MB` (`232.1 MB` Private Commit due to Chromium multi-process GPU/V8 overhead), and keeps native `glass-rain` untouched at `< 10 MB`.
