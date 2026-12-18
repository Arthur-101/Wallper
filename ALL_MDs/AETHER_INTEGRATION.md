# Aether Integration Spec (`AETHER_INTEGRATION.md`)

Defines how **Wallper** (`E:\Codes\Wallper`) links cleanly with **Aether** (`E:\Codes\Aether\aether`) while remaining 100% standalone.

---

## 1. Verified Aether Architecture Touchpoints

Observed in `E:\Codes\Aether\aether`:
* **Backend Daemon:** Python FastAPI + WebSocket server on `WS_PORT = 8765` ([main.py](file:///E:/Codes/Aether/aether/backend/main.py)).
* **Wallpaper WebSocket Handlers:** `GET_WALLPAPER_STATE`, `SET_WALLPAPER`, `CLEAR_WALLPAPER_HISTORY`, broadcasting `WALLPAPER_STATE` and `WALLPAPER_APPLIED` ([wallpaper_events.py](file:///E:/Codes/Aether/aether/backend/wallpaper_events.py)).
* **Wallpaper Service:** `build_wallpaper_state()`, `apply_wallpaper()`, `clear_history()`, JPEG thumbnail data-URI caching ([wallpaper_service.py](file:///E:/Codes/Aether/aether/backend/wallpaper_service.py)).
* **Desktop Wallpaper OS Hook:** `get_desktop_wallpaper()` and `set_desktop_wallpaper()` via `SystemParametersInfoW` ([system_controls.py](file:///E:/Codes/Aether/aether/backend/os_hooks/system_controls.py)).
* **Frontend Tab UI:** `WallpaperFilter = 'recent' | 'folder'` with coverflow strip ([WallpaperTab.tsx](file:///E:/Codes/Aether/aether/frontend/src/components/Island/WallpaperTab.tsx)) and IPC types `WallpaperItem`, `WallpaperState` ([ipc.ts](file:///E:/Codes/Aether/aether/frontend/src/types/ipc.ts)).

---

## 2. Linking Mechanism (No Tight Coupling)

### Discovery & State Sync
1. **Installation Discovery:**
   - Wallper registers its install/executable path and catalog path in `%LOCALAPPDATA%\Wallper\install.json` (or Aether checks configurable `wallper.exe` / `%LOCALAPPDATA%\Wallper\state.json`).
   - While running, `wallper-core.exe` keeps `%LOCALAPPDATA%\Wallper\state.json` updated with `pid`, `port`, `active_id`, `paused`, and `wallpapers_dir`.
2. **Reading Wallper Catalog in Aether (`wallpaper_service.py`):**
   - If `wallper-core` is reachable on `127.0.0.1:<port>`, Aether fetches `GET /wallpapers` to get live items + `is_current` status.
   - If `wallper-core` is **not** running, Aether still falls back to scanning `wallpapers_dir` (`wallpaper.json` + `preview.jpg`) directly so the 3rd sub-tab works offline/cold without requiring Wallper to stay running beforehand!
   - Thumbnails reuse Aether's existing JPEG data-URI pattern (so Aether's WebView never needs raw filesystem protocol access).

---

## 3. UI Integration in Aether (`WallpaperTab.tsx`)

* **3rd Sub-tab Pill:** Expand `WallpaperFilter` from `'recent' | 'folder'` to `'recent' | 'folder' | 'wallper'`.
* **Sub-tab Content:** Reuses the exact same coverflow carousel and preview circle, displaying Wallper items with a subtle badge (e.g., `Native` / `Web` / `Interactive`).
* **Actions in `Wallper` Sub-tab:**
  * **Apply:** Sends apply request (`SET_WALLPER_WALLPAPER` or `SET_WALLPAPER` with `source: 'wallper'`).
    * If `wallper-core.exe` is running -> calls `POST /apply { id }`.
    * If `wallper-core.exe` is not running -> spawns `wallper-core.exe --apply <id>` detached in tray mode.
  * **Stop Live Wallpaper:** Shown when a Wallper wallpaper is active (restores static Windows desktop via `POST /stop`).
  * **Customize / Open Wallper:** Secondary icon button that triggers `POST /ui/open` (or launches `wallper-ui.exe --select <id>`) so the user can jump straight to interactive sliders, presets, and studio tools.

---

## 4. Critical Handoff Rule: Static vs. Interactive Wallpapers

Because a `WorkerW`-parented interactive wallpaper sits above Windows' painted static desktop image (below icons):
* **Switching `Wallper -> Recent/My folder` (Static):**
  * Inside Aether's `apply_wallpaper(path)`, **before or immediately after** `set_desktop_wallpaper(path)` succeeds, Aether checks if `wallper-core` is active and sends `POST /stop` so the interactive layer detaches cleanly and the static picture becomes visible.
* **Switching `Recent/My folder -> Wallper` (Interactive):**
  * `wallper-core` attaches to `WorkerW` and starts rendering the selected interactive wallpaper; Windows' underlying static wallpaper remains untouched for clean fallback when Wallper stops.

---

## 5. Graceful Fallback Matrix

| State | Aether Behavior |
| :--- | :--- |
| Wallper installed & running | Full live catalog, instant apply/stop, `"Customize"` opens `wallper-ui` |
| Wallper installed, not running | Catalog still shown from disk; clicking Apply auto-starts `wallper-core` |
| Wallper not installed / path missing | Sub-tab shows clean empty state explaining where to install/point Wallper |
| Wallper crashes or exits unexpectedly | Aether catches connection error cleanly without affecting `Recent` / `My folder` |
