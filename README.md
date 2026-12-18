# Wallper v1.0.0

Ultra-lightweight Windows live interactive wallpaper engine & studio written in Rust (`wgpu` DX12/Vulkan, `iced` UI, optional Edge WebView2 host for web scenes).

## Built-in Wallpapers

| Name | ID | Type | Highlights |
| :--- | :--- | :--- | :--- |
| Zenith Cloud Smoke | `cloud-smoke` | Native Shader | Overhead cloud fluid smoke that splits and merges with the cursor, plus time-of-day `Auto (Day / Night)`. |
| Cozy Lakeside Cabin 3D | `lakeside-cabin` | Native Scene | Real-time 3D lakeside cabin with planar reflections, skipping stones, double-click campfire, and sun/moon shape cycling. |
| Glass Rain Skyline | `glass-rain` | Native Shader | Refractive rainy skyline with wipeable condensation fog and window-edge droplet interaction. |
| Cozy Lo-Fi Study Room | `lofi-room` | Web Scene | Interactive full-screen 3D study room with clickable lamps, multi-color shelf LED, curtains, monitor clock/media, and auto day/night. |

## Key Features

- **Tiny footprint:** under 15 MB native RAM, destroy-on-close UI (`0 MB` when closed).
- **Performance controls:** configurable 1–60 FPS and smart auto-pause (`Keep Always Active`, `Pause on Maximized`, `Pause on Any Window`).
- **Start with Windows:** optional autostart via `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
- **Studio & hot-reload:** live shader hot-reload and `+ New Starter` wallpaper creator.
- **Aether Integration:** `Wallper` sub-tab inside Aether's Wallpaper tab.

## Portable Install & Usage

1. Extract the release zip and run `Install.ps1` from the extracted folder (optional `-DesktopShortcut`, `-AutoStart`).
2. Launch `wallper-ui.exe`.
3. To uninstall, run `Uninstall.ps1` (optional `-RemoveData`).
4. v1.0.0 targets the primary monitor.
5. `lofi-room` requires the Evergreen WebView2 Runtime (preinstalled on current Windows 11).

## Building from Source

Requires MSVC Build Tools and the Windows SDK.

```powershell
cargo build --release --workspace
```

Architecture and design docs live under `ALL_MDs/`.

## License

MIT — see [LICENSE](LICENSE).
