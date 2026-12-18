# Project Tracker (`TRACKER.md`)

**Current Status:** Phase 3 Complete -> Ready for Phase 4 (`Aether` Integration) or User Desktop Acceptance

---

## Milestone Checklist

### Phase 0: Documentation & Baseline Setup
- [x] Architecture & stack alignment with user
- [x] Inspect Aether wallpaper architecture (`E:\Codes\Aether\aether`)
- [x] Create `ALL_MDs/` documentation suite (`AGENTS.md`, `ARCHITECTURE.md`, `DECISIONS.md`, `TRACKER.md`, `WALLPAPER_SPEC.md`, `AETHER_INTEGRATION.md`)
- [x] Verify Rust toolchain target & linker (`rustc 1.97.1` MSVC + Windows SDK `10.0.26100.0`)

### Phase 1: `wallper-core` + Native `wgpu` Engine + Starter 1 (`glass-rain`)
- [x] Initialize Cargo workspace (`wallper-shared`, `wallper-core`)
- [x] Implement `Progman` / `WorkerW` desktop host (Win 10 sibling `WorkerW` & Win 11 `24H2`+ `Progman` child `WorkerW`, delayed `SetParent`, primary monitor DPI sizing)
- [x] Implement non-blocking desktop cursor & click router (read-only behind `SysListView32`)
- [x] Implement `SetWinEventHook` + `DwmGetWindowAttribute(DWMWA_EXTENDED_FRAME_BOUNDS)` `WindowRect[]` tracker
- [x] Implement smart auto-pause (fullscreen/maximized occlusion, session lock, display sleep)
- [x] Implement system tray icon (`Shell_NotifyIconW` + `TaskbarCreated` recovery) & single-instance mutex
- [x] Implement loopback local HTTP (`tiny_http`) + WS (`tungstenite`) IPC server + `%LOCALAPPDATA%\Wallper\state.json` + `install.json`
- [x] Build `wgpu` native wallpaper pipeline with hot-reload (`notify`) & live uniforms (Vulkan preferred with DX12 fallback)
- [x] Build Starter 1 (`wallpapers/glass-rain`):
  - [x] Procedural rainy twilight skyline backdrop + 4-stage frosted bokeh blur (`tex_blur`)
  - [x] Ping-pong `CondensationMap` + cursor trail fog wipe (`Wipe Fog`) + gradual re-condensation
  - [x] Multi-layer refractive droplet simulation (`Precipitation` slider & rain streaks)
  - [x] `Window Collision` (`off`, `behind`, and click-through `Edge Splash Overlay` along exposed window top edges)
- [x] **Phase 1 Gate:** Verified `cargo test --workspace`, release binary (`7.91 MB`), endpoints, and measured active & idle RAM.

### Phase 2: Standalone Rust UI (`wallper-ui` with `iced`)
- [x] Build `wallper-ui` binary connecting to `wallper-core` over localhost IPC (`client.rs`, auto-launches `wallper-core` if offline)
- [x] Dark Fluent-inspired layout: left navigation (`Wallpapers`, `Presets`, `Effects`, `Settings`) with live daemon status & RAM readout
- [x] Wallpaper library cards + hero preview header + Apply / Pause / Stop actions
- [x] Dynamic `controls` renderer from `wallpaper.json` (`slider`, `toggle`, `select` option pills, `color` hex input + curated presets & defaults reset)
- [x] Tray launch (`/ui/open`, `--select <id>`), single-instance focus mutex, and **destroy-on-close** lifecycle (`0 MB` UI residual memory)
- [x] Creator developer utilities (open folder, catalog reload, `+ New Starter` scaffolding for native WGSL & web HTML starters)
- [x] **Phase 2 Gate:** Verified `cargo test --workspace` (`2 passed`), `5.53 MB` release binary, `< 1.8s` launch, **`7.83 MB` Private WS** open (`tiny-skia`), and clean exit (`0 MB`) on close.

### Phase 3: `wallper-web-host` (WebView2) + Starter 2 (`lofi-room`)
- [x] Build slim `wallper-web-host.exe` (Edge WebView2, `Progman`/`WorkerW` parenting, minimal Chromium flags, local `https://wallper.local/` virtual host)
- [x] Inject `window.wallper` JS bridge (`mouse`, `click`, `params`, `media`, `staticCamera`, `audio`, `onPause`/`onResume`, `setParam`)
- [x] Implement lifecycle management in `wallper-core` (spawn only on web wallpaper; terminate cleanly on native/stop)
- [x] Implement `TrySuspend` + working-set trim (`K32EmptyWorkingSet` across process + `msedgewebview2.exe` tree with `PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA`)
- [x] Add lightweight WASAPI loopback FFT audio band feed + Windows WinRT `GlobalSystemMediaTransportControls` media title/artist/album-art feed
- [x] Build Starter 2 (`wallpapers/lofi-room`):
  - [x] Full-screen zero-dependency WebGL2 interior perspective (`scene.js`): Linear-space PBR + GGX/Fresnel reflections + ACES Filmic tone mapping + contact AO shadows, rounded 5-star caster desk chair, matte oak bookcase, chamfered desk & keycaps, framed art with matting, wool rug, wood slats, glass panes, 3-style botanical foliage, and `1024x768` panoramic harbor cityscape
  - [x] Distinct 3D light directions & finite ranges per source (`Auto (Time of Day)`, `Daylight`, `Golden Sunset`, `Rainy Evening`, `Midnight Moon`, plus `Off (Dark)`), darkening cleanly when all lights are off while keeping balanced bounce fill on the right bookcase
  - [x] Depth-sorted 3D ray-AABB hit testing matching visible object bounds: clickable curtains (cloth panels only, no hover highlight), desk lamp, under-shelf LED strip (cycles 9 shades/colors smoothly: Match Mood, Warm Amber, Sunset Peach, Rose Glow, Violet Neon, Ice Cyan, Sage Mint, Warm White, Off), coffee mug, and monitor screen (no hover tooltip clutter)
  - [x] Global Settings & per-wallpaper `Stop Camera (Static)` lock (`static_camera`) + live `Curated Presets` (`Auto`, `Daylight`, `Golden Sunset`, `Rainy Evening`, `Midnight Moon`, `Lights Out`) + wrapped option pills (`ControlKind::Select`) & responsive desktop context-menu handling
  - [x] Fixed `wallper-core` WinRT `GlobalSystemMediaTransportControlsSessionManager::RequestAsync` crash (`0xc0000005` on factory unload) by pinning process MTA (`CoIncrementMTAUsage`) and holding single standby `MediaSessionService`
- [x] **Phase 3 Verification:** Captured all lighting/curtain/chair/monitor/multi-color LED/dark visual states (`preview.jpg` generated), measured WebView2 tree active trimmed WS (`70.9 MB` WS / `232.1 MB` Commit), and verified workspace unit tests.

### Native 3D Scene Engine (`NativeScene`): Starter 3 (`lakeside-cabin`)
- [x] Replaced flat 2D backdrop approach with a pure Rust + `wgpu` real-time **Native 3D Scene Engine** (`crates/wallper-core/src/scene3d/`: `math.rs`, `textures.rs`, `world.rs`, `mod.rs`) wired into `NativeRenderer` (`WallpaperType::NativeScene`) + honoring global & per-wallpaper `static_camera`
- [x] Built procedural `256x256x8` PBR `Texture2DArray`, cached `1024x1024` PCF shadow map, `1/3`-res Early-Z planar lake reflection pass, procedural sky dome + cycled Sun/Moon shapes (`Auto` per atmosphere + desktop click / `sky_body_shape` selector across `Crescent Moon`, `Half Moon`, `Gibbous Moon`, `Full Moon`, `Golden Sun`, `Morning Sun`), multi-ridge distant mountain haze, ~132 3D conical alpha-cutout pines (`LOD`, zero trunk bleed-through), log cabin w/ porch & windows, campfire ring w/ flames/embers, stronger chimney curl smoke, wooden dock w/ lantern/chairs/fishing rods/sleeping dog, watertight rowboat w/ duckboard floorboards, oar & stern transom, far shoreline lamp post with warm light pool & glint, and transparent shallow pebble bed w/ 12 analytical 3D circular wave rings & 3D skipping-stone physics
- [x] Darker `Midnight Moon` atmosphere lighting, double-click campfire toggle (`Enable Double-Click for Fire` / `double_click_fire`), and Early-Z / throttled-shadow / reduced-water-mesh optimizations for lower integrated GPU load
- [x] Fixed `window_tracker.rs` `EVENT_OBJECT_LOCATIONCHANGE` flood & added `85 ms` `EnumWindows` debounce for lag-free desktop mouse movement and UI responsiveness
- [x] Verified multi-angle/lighting GPU renders (`Midnight Moon v2`, `Morning Mist`, `Sunset Dusk` preview), release workspace tests, and full release build (`wallper-core.exe`, `wallper-ui.exe`, `wallper-web-host.exe`)

### Native Shader Engine (`NativeShader`): Starter 4 (`cloud-smoke` — Zenith Cloud Smoke)
- [x] Built ultra-light overhead sky canopy viewed straight from below (`wallpapers/cloud-smoke/wallpaper.json`, `shader.wgsl`) with 6 sky atmospheres (`Sapphire Day Sky`, `Golden Hour Sky`, `Twilight & Stars`, `Midnight Smoke`, balanced pastel `Rose & Lavender Sky`, plus time-of-day `Auto (Day / Night)`) and Quick Mood Presets in `wallper-ui`
- [x] Wired Windows `GetLocalTime` local hour (`0.0..24.0`) into `GlobalsUniform.prev_mouse[3]` (`_pad0 = 1` validity flag) in `wallper-core` `renderer.rs` & `render_preview.rs` (`--hour`), enabling smooth continuous `Midnight -> Dawn -> Day -> Sunset -> Twilight -> Night` auto cycling in `cloud-smoke`
- [x] Pre-baked seamless tileable 5-octave cumulus seed, wispy smoke detail & curl potential fields into `tex_sharp` (`fs_backdrop` run once on load) so `fs_main` & `fs_condensation` execute with zero per-frame procedural FBM loops for low Intel UHD load
- [x] Implemented true ripple-free `640x360` `Rgba16Float` RK2 midpoint smoke advection + potential-flow cursor cylinder collision (`fs_condensation`) without UV-lens distortion: stationary/moving cursor deflects & splits real cloud density `rho` into curling eddies while holding Left-Click + drag herds and merges clouds back together
- [x] Reduced background PC lag across `wallper-ui` (removed 2s `EmptyWorkingSet` page-fault thrashing on `SnapshotLoaded`), `desktop_input.rs` (`140 ms` stationary cursor Win32 hit-test cache), and `window_tracker.rs` (`1200 ms` fallback interval + stack UTF-16 `"Wallper"` title check), rebuilt cleanly into release binaries
- [x] Verified GPU renders (`preview.jpg`, `smoke_auto_day.jpg`, `smoke_auto_sunset.jpg`, `smoke_auto_night.jpg`, `smoke_rose_lavender_v2.jpg`), `render_preview` WGSL validation, and `loads_cloud_smoke_manifest_and_validates_controls` unit test

### Phase 4: Aether Integration (`E:\Codes\Aether\aether`) & End-to-End Polish
- [ ] Extend `build_wallpaper_state()` in Aether (`wallpaper_service.py`) to include Wallper catalog & active status
- [ ] Wire `wallpaper_events.py` to apply/auto-launch Wallper items, open Wallper UI, and `/stop` Wallper when static wallpaper is applied
- [ ] Add 3rd sub-tab pill (`Wallper`) and action controls inside `WallpaperTab.tsx` + update `types/ipc.ts`
- [ ] End-to-end verification: Aether -> Wallper switch, Wallper -> Aether static switch, auto-pause during fullscreen apps, reboot/exit cleanup
- [ ] Finalize README, creator quickstart guide, and RAM benchmark report

---

## RAM & Performance Benchmark Log

> Measure total `WorkingSet` / `PrivateMemory` across **all** Wallper processes (`wallper-core.exe`, `wallper-ui.exe`, `wallper-web-host.exe`, and any child `msedgewebview2.exe` processes).

| Milestone / Scenario | Target | Measured RAM (Total) | CPU / GPU (Idle) | Notes | Date |
| :--- | :--- | :--- | :--- | :--- | :--- |
| Native `glass-rain` Active (`DX12`, `6.0 FPS`) | < 80 MB | `3.27 MB` Private WS (`7.02 MB` WS / `127.69 MB` Commit) | `6.0 FPS` active | Intel UHD Graphics 1080p in `Progman` (`behind_defview=true`); configurable `3–30 FPS` | 2026-12-10 |
| Native Auto-Paused / Stopped | < 80 MB | `0.57 – 0.83 MB` Private WS (`2.11 – 2.51 MB` WS) | `0.0 FPS` (~0% GPU) | Verified on `fullscreen_or_maximized` and `/stop` | 2026-12-10 |
| `wallper-ui` Open (Rust `iced` + `tiny-skia`) | < 80 MB | `8.46 MB` Private (`22.94 MB` WS) | Instant load | Exits cleanly (`0 MB` UI RAM) on close | 2026-12-10 |
| Web `lofi-room` Active (Windowed WebView2, trimmed) | ~100 MB or less | `70.9 MB` WS (`232.1 MB` Commit across 7 procs; untrimmed 3s: `441.2 MB` WS / `239.0 MB` Commit) | ~30 FPS WebGL2 | Includes `wallper-web-host.exe` (`1.2 MB` WS) + 6 Chromium/WebView2 child procs (`144 MB` GPU commit) | 2026-12-11 |
| Web `lofi-room` Idle / Suspended (`TrySuspend`) | < 80 MB | _Pending desktop test_ | ~0% | `TrySuspend` + tree trim implemented; live desktop occlusion test runs outside sandbox UIPI | — |

---

## Open Decisions / Things to Watch
1. **MSVC vs GNU Rust Target:** Check `rustc -vV` on Phase 1 start (`cl.exe` was not on global PATH, though VS linker may still be present or `x86_64-pc-windows-gnu` may be active).
2. **Edge Splash Overlay vs Fullscreen Games:** Confirm exclusive-fullscreen and borderless-fullscreen apps never get covered by the optional Edge Splash Overlay (hide immediately on foreground fullscreen detection).
3. **Aether Customizer Handoff:** Decide whether Aether's 3rd sub-tab only switches presets/wallpapers + has an `"Open in Wallper"` button, keeping detailed sliders exclusively in `wallper-ui`. (Current decision: yes, per Q4 alignment.)
