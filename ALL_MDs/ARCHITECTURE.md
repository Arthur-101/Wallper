# System Architecture (`ARCHITECTURE.md`)

## 1. Process Topology & Memory Strategy

Wallper isolates always-on background duties from heavy runtimes so idle memory stays well below **80 MB** and active interactive usage remains **~20–45 MB** (native) or **~80–110 MB** (web).

```text
                  ┌────────────────────────────────────┐
                  │ wallper-core.exe (Always On, Tray) │
                  │  • Local IPC (127.0.0.1 + state)   │
                  │  • Progman/WorkerW Desktop Host    │
                  │  • Desktop Input & Window Tracker  │
                  │  • Smart Auto-Pause Controller     │
                  │  • wgpu Native Wallpaper Renderer  │
                  │  • Optional Edge-Drip Overlay      │
                  └──────┬──────────────────────┬──────┘
                         │                      │
         spawn on demand │                      │ spawn ONLY for web wallpapers
         kill on close   ▼                      ▼ kill when switching away
              ┌───────────────────┐   ┌───────────────────────────┐
              │ wallper-ui.exe    │   │ wallper-web-host.exe      │
              │ (Rust + iced)     │   │ (Slim Edge WebView2)      │
              │ Gallery, Presets, │   │ Fullscreen behind icons,  │
              │ Live Sliders      │   │ window.wallper bridge,    │
              │ ► 0 MB when closed│   │ TrySuspendAsync on idle   │
              └───────────────────┘   └───────────────────────────┘
```

### Runtime Lifecycle Rules
* **Startup / Static / Paused:** Only `wallper-core.exe` runs (or exits/parks if completely stopped from Aether).
* **Native Wallpaper Active:** `wallper-core.exe` renders directly to the `WorkerW`/`Progman` surface via `wgpu` (DX12/Vulkan). `wallper-web-host.exe` does **not** exist.
* **Web Wallpaper Active:** `wallper-core.exe` pauses its `wgpu` surface, spawns `wallper-web-host.exe` parented to the desktop host, and streams cursor/click/param/audio events over local IPC.
* **Wallper UI Opened:** Tray click, CLI launch, or Aether `"Customize"` launches `wallper-ui.exe`. Closing the UI terminates `wallper-ui.exe` completely (`0 MB` residual RAM).

---

## 2. Windows Desktop Parenting (`Progman` / `WorkerW`)

### Target Window Discovery (Win 10 & Win 11 `24H2`+)
1. Locate `Progman` (`FindWindowW("Progman", None)`).
2. Send `0x052C` (`SendMessageTimeoutW`) with `wParam = 0xD, lParam = 0x1` (and fallback `0, 0`) to ensure the desktop worker layer exists.
3. Inspect the hierarchy to support both Windows versions:
   - **Classic Win 10 / Early Win 11:** Find the top-level window containing `SHELLDLL_DefView`, then locate the sibling `WorkerW` behind it (`GW_HWNDNEXT`).
   - **Windows 11 `24H2`+ Raised Desktop / Child `WorkerW`:** Check child `WorkerW` windows inside `Progman` directly beneath `SHELLDLL_DefView` (without `WS_EX_NOREDIRECTIONBITMAP` mismatch or z-order inversion).
4. Set the wallpaper host window as a borderless child (`WS_CHILD | WS_VISIBLE`) sized to the **primary monitor** (`0, 0, width, height` in physical pixels, DPI-aware `PER_MONITOR_AWARE_V2`).
5. On clean shutdown or switching to a static wallpaper: detach/destroy the child surface and invalidate desktop (`SystemParametersInfoW` refresh if needed) so Windows restores the static desktop immediately.

---

## 3. Interactive Input Behind Desktop Icons

Because `SHELLDLL_DefView` (`SysListView32`) sits above the wallpaper and intercepts desktop pointer messages, interactivity is routed safely by `wallper-core`:

1. **Cursor Position & Hover:**
   - Sample cursor coordinates (or low-overhead mouse hook `WH_MOUSE_LL` / Raw Input) only while the desktop is not fully covered.
   - Check whether the cursor is over exposed desktop (`WindowFromPoint` resolves to `Progman`, `WorkerW`, `SHELLDLL_DefView`, or `SysListView32`, OR an unoccluded region behind transparent/non-covering UI depending on mode).
2. **Safe Click Detection (No Interference with Desktop Icons):**
   - Distinguish clicks on empty desktop space vs. clicks on desktop icons (`ListView_HitTest` / item bounding check or `LVM_HITTEST` read via non-intrusive inspection, or passing non-consumed clicks cleanly without blocking icon drag/double-click).
   - **Golden Rule:** Never block, delay, or swallow native Windows mouse events. Interaction events are observed read-only and forwarded asynchronously into the active renderer (`u_mouse`/`u_click` uniforms for native, `window.wallper` events for web).

---

## 4. Window-Aware Collision & Optional Edge-Drip Overlay

Designed specifically to power **Window-Aware Rain & Condensation** (and any future window-reactive wallpapers):

1. **Zero-Polling Window Rect Tracking:**
   - Subscribe via `SetWinEventHook` (`EVENT_OBJECT_LOCATIONCHANGE`, `EVENT_SYSTEM_FOREGROUND`, `EVENT_SYSTEM_MINIMIZESTART/END`, `EVENT_OBJECT_CREATE/DESTROY`) + initial `EnumWindows` snapshot.
   - Filter to visible, non-minimized, non-cloaked (`DWMWA_CLOAKED == 0`), non-tool top-level windows on the primary monitor.
   - Query true visual frame bounds with `DwmGetWindowAttribute(..., DWMWA_EXTENDED_FRAME_BOUNDS)` (excludes invisible Win10/11 drop-shadow margins).
   - Upload sorted `WindowRect[]` array (capped, e.g., top 16 visible windows in z-order) to the GPU uniform/storage buffer only when rects change.
2. **Two Collision Modes (User-Configurable):**
   - **`Behind Windows` (Default / Lowest Overhead):** `WindowRect[]` feeds the `wgpu` shader on `WorkerW` so condensation, droplets, and light halos react around open window borders without any extra overlay window.
   - **`Edge Splash Overlay` (Optional Toggle):** Spawns a tiny transparent click-through overlay (`WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`) synchronized with `WindowRect[]` top borders so droplets visually hit, pool, and drip down from the top edges of open app windows. Automatically hides when any fullscreen window is active.

---

## 5. Smart Auto-Pause & Idle Trimming

To keep idle CPU/GPU near **0%** and RAM **< 80 MB**:
* **Pause Triggers:**
  * Primary monitor covered by a fullscreen or maximized opaque window.
  * Workstation locked (`WTSRegisterSessionNotification` -> `WTS_SESSION_LOCK`).
  * Display powered off / sleep (`GUID_CONSOLE_DISPLAY_STATE`).
  * Optional "Pause on battery" setting.
* **Pause Actions:**
  * **Native (`wgpu`):** Halt frame loop (`Wait` on event channel), freeze simulation clock (`dt = 0`).
  * **Web (`WebView2`):** Send `wallper:pause` JS event (stops `requestAnimationFrame`), wait briefly (e.g., 2–5s grace to avoid flicker during Alt+Tab), call `ICoreWebView2_13::TrySuspendAsync()`, and optionally call `EmptyWorkingSet` / `SetProcessWorkingSetSizeEx`.

---

## 6. Local IPC & State Discovery

All components (`wallper-core`, `wallper-ui`, `wallper-web-host`, and `Aether`) communicate over localhost:

* **Discovery File:** `%LOCALAPPDATA%\Wallper\state.json` (atomically replaced via temp-file rename):
  ```json
  {
    "version": 1,
    "pid": 12345,
    "port": 17890,
    "active_id": "glass-rain",
    "active_type": "native-shader",
    "paused": false,
    "pause_reason": null,
    "wallpapers_dir": "E:\\Codes\\Wallper\\wallpapers"
  }
  ```
* **Local Control Server (`127.0.0.1:<port>`, bound to loopback only):**
  * `GET /health` -> daemon status, memory stats, active wallpaper.
  * `GET /wallpapers` -> scanned `wallpaper.json` catalog + thumbnail paths + active state.
  * `POST /apply` `{ "id": "glass-rain" }` -> switches wallpaper (spawns/kills `wallper-web-host` as needed).
  * `POST /stop` -> stops live wallpaper and clears desktop layer (used by Aether when applying static wallpapers, or tray `"Pause/Stop"`).
  * `POST /params` `{ "id": "glass-rain", "params": { ... } }` -> live-updates wallpaper uniforms / `window.wallper` params without reload, and persists user preset.
  * `POST /ui/open` `{ "select_id": "..." }` -> opens `wallper-ui.exe` (spawns if closed, focuses if open).
  * `WS /ws` -> live stream for `wallper-ui`, `wallper-web-host`, and optional Aether telemetry sync.
