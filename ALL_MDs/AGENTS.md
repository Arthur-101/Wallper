# Wallper — Agent Guide (`AGENTS.md`)

Wallper is a lightweight Windows 10/11 interactive wallpaper engine and studio built to run both **custom native GPU wallpapers** and **interactive web (HTML/Canvas/Three.js) wallpapers**, with standalone controls and direct integration into [Aether](file:///E:/Codes/Aether/aether).

---

## Core Goals & Hard Constraints

1. **Memory Budget (Non-Negotiable):**
   - **Idle / Paused / Desktop Covered:** **< 80 MB** total working set across all Wallper processes (target `< 25 MB` for native/paused).
   - **Active Interactive:**
     - Native (`wgpu` shader/scene): target **~15–45 MB** total.
     - Web (`wallper-web-host` WebView2): target **~80–110 MB** active, dropping **< 80 MB** via suspension/trim when idle or covered.
   - **UI Overhead When Closed:** **0 MB** — closing `wallper-ui` destroys the UI process/window and returns to tray-only mode in `wallper-core`.
2. **Scope (Current):**
   - **OS:** Windows 10 / Windows 11 (including Win 11 `24H2`+ `Progman`/`WorkerW` hierarchy).
   - **Display:** Primary monitor first (keep monitor bounds/IDs parameterized so multi-monitor can expand cleanly later).
   - **UI:** Pure native Rust (`iced` + `wgpu`) standalone interface; does not need to clone Aether's styling.
   - **Dual Engine Support:** Both native (`wgpu` WGSL/scene) and web (`WebView2` HTML/JS/Three.js) interactive wallpapers share one package format (`wallpaper.json`).
   - **Aether Link:** Shows up as a 3rd sub-tab inside Aether's Wallpaper tab (`WallpaperTab.tsx`), with clean static-vs-interactive handoff.

---

## Target Repository Layout

```text
Wallper/
├── ALL_MDs/                    # Project specs, ADRs, architecture & tracking
│   ├── AGENTS.md               # This guide
│   ├── ARCHITECTURE.md         # Process split, Win32 hosting, input & IPC
│   ├── DECISIONS.md            # Architecture Decision Records (ADRs)
│   ├── TRACKER.md              # Phase checklist, milestones & RAM benchmarks
│   ├── WALLPAPER_SPEC.md       # wallpaper.json, shader uniforms & window.wallper API
│   └── AETHER_INTEGRATION.md   # Contract with E:\Codes\Aether\aether
├── Cargo.toml                  # Rust workspace root (planned)
├── crates/
│   ├── wallper-shared/         # Manifest, IPC payloads, state discovery, config (planned)
│   ├── wallper-core/           # Tray daemon, Progman/WorkerW host, wgpu renderer, IPC (planned)
│   ├── wallper-ui/             # Standalone Rust (iced) gallery & live customizer (planned)
│   └── wallper-web-host/       # Slim on-demand WebView2 desktop host (planned)
└── wallpapers/                 # Built-in & user interactive wallpapers (planned)
    ├── glass-rain/             # Starter 1 (Native): Window-Aware Rain & Condensation
    └── lofi-room/              # Starter 2 (Web): Full-Screen Interactive Lo-Fi Study Room
```

---

## Engineering Rules for Agents

1. **Read Docs First:** Before modifying architecture, IPC schemas, or Aether integration, read `DECISIONS.md`, `ARCHITECTURE.md`, and `WALLPAPER_SPEC.md`, and keep `TRACKER.md` updated as milestones move.
2. **Respect the Process Boundary:**
   - **Never** embed WebView2 inside `wallper-core` or `wallper-ui`. `wallper-web-host` must remain a separate, spawn-on-demand process that is terminated whenever a native or static wallpaper is active.
   - **Never** keep `wallper-ui` running hidden in RAM after window close; destroy the UI process and relaunch on demand from tray/IPC.
3. **Win32 & Safety Discipline:**
   - Always isolate `unsafe` Win32/COM wrappers in dedicated modules (`win32_host`, `desktop_input`, `window_tracker`, `auto_pause`).
   - Handle both classic Windows `WorkerW` spawning (`Progman` `0x052C`) and Windows 11 `24H2`+ `Progman` child hierarchies cleanly.
   - Never leave orphaned `WorkerW` child windows or dangling hooks (`SetWinEventHook`, `WH_MOUSE_LL`) on exit or crash recovery.
4. **Zero-Waste Idle Behavior:**
   - Stop GPU frame submission (`0 FPS`) when the primary monitor is occluded by a fullscreen/maximized window, when the session is locked, or when display sleeps.
   - For active Web wallpapers, emit `pause` to `window.wallper`, call `TrySuspendAsync()`, and trim working set on idle/occlusion.
5. **Dual-Side Aether Hygiene:**
   - Wallper must function **100% standalone** even if Aether is not installed or not running.
   - Any changes to Aether (`E:\Codes\Aether\aether`) must only touch its Wallpaper integration surface (`WallpaperTab.tsx`, `types/ipc.ts`, `wallpaper_service.py`, `wallpaper_events.py`) and preserve all existing `Recent` and `My folder` behavior.
6. **Verify RAM Empirically:**
   - Every phase that changes runtime behavior must be benchmarked (`PrivateWorkingSet` / `WorkingSet64` across all Wallper child processes) and recorded in `TRACKER.md`. Never guess memory numbers.

---

## Document Map

| File | Purpose |
| :--- | :--- |
| [ARCHITECTURE.md](file:///E:/Codes/Wallper/ALL_MDs/ARCHITECTURE.md) | Process topology, Win32 desktop parenting, cursor/window-collision routing, auto-pause, IPC |
| [DECISIONS.md](file:///E:/Codes/Wallper/ALL_MDs/DECISIONS.md) | Numbered Architecture Decision Records (ADRs) |
| [TRACKER.md](file:///E:/Codes/Wallper/ALL_MDs/TRACKER.md) | Build phases, task checklists, open questions, and RAM benchmark log |
| [WALLPAPER_SPEC.md](file:///E:/Codes/Wallper/ALL_MDs/WALLPAPER_SPEC.md) | Package format (`wallpaper.json`), controls schema, shader buffers, `window.wallper` JS API |
| [AETHER_INTEGRATION.md](file:///E:/Codes/Wallper/ALL_MDs/AETHER_INTEGRATION.md) | Exact integration protocol with `E:\Codes\Aether\aether` |
