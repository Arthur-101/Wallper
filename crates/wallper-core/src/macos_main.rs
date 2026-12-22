//! Native macOS daemon loop for `wallper-core`.

use crate::auto_pause::AutoPauseController;
use crate::desktop_input::DesktopInputTracker;
use crate::hot_reload::HotReloadWatcher;
use crate::ipc_server::{IpcServer, SharedSnapshot, forward_cli_to_running_instance};
use crate::log_diag;
use crate::macos_host::{
    DesktopHostWindow, acquire_single_instance, init_nsapp, primary_monitor_metrics,
    pump_appkit_events,
};
use crate::macos_tray::TrayController;
use crate::renderer::NativeRenderer;
use crate::tray::CoreCommand;
use crate::web_host::WebHostManager;
use crate::window_tracker::WindowTracker;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};
use wallper_shared::catalog::{
    DiscoveredWallpaper, PauseMode, PresetsStore, scan_all_wallpapers, to_catalog_entries,
};
use wallper_shared::ipc::WsBroadcast;
use wallper_shared::manifest::{ParamValue, WallpaperType};
use wallper_shared::paths::resolve_wallpapers_dir;

struct CliOptions {
    apply_id: Option<String>,
    stop: bool,
    always_active: bool,
    headless_seconds: Option<f32>,
}

struct LoopControls {
    target_fps: f32,
    always_active: bool,
    force_render_frames: u8,
    immediate_redraw: bool,
}

fn parse_cli() -> CliOptions {
    let mut args = std::env::args().skip(1);
    let mut opts = CliOptions {
        apply_id: None,
        stop: false,
        always_active: false,
        headless_seconds: None,
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--apply" => opts.apply_id = args.next(),
            "--stop" => opts.stop = true,
            "--always-active" => opts.always_active = true,
            "--duration" => {
                opts.headless_seconds = args.next().and_then(|s| s.parse::<f32>().ok());
            }
            _ => {}
        }
    }
    opts
}

pub fn run() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let log_path = wallper_shared::paths::local_data_dir().join("last_error.log");
        if let Some(parent) = log_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let msg = format!("PANIC: {info}\n");
        let _ = std::fs::write(&log_path, &msg);
        log_diag(&msg);
        default_hook(info);
    }));

    let cli = parse_cli();

    let _instance_guard = match acquire_single_instance() {
        Ok(guard) => guard,
        Err(()) => {
            let _ = forward_cli_to_running_instance(cli.apply_id.as_deref(), cli.stop);
            return;
        }
    };

    if cli.stop {
        return;
    }

    init_nsapp();

    if let Err(err) = run_daemon(cli) {
        let log_path = wallper_shared::paths::local_data_dir().join("last_error.log");
        if let Some(parent) = log_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&log_path, &err);
        eprintln!("Wallper core fatal error: {err}");
        std::process::exit(1);
    }
}

fn run_daemon(cli: CliOptions) -> Result<(), String> {
    let _ = std::fs::remove_file(wallper_shared::paths::local_data_dir().join("core.log"));
    let wallpapers_dir = resolve_wallpapers_dir();
    let catalog = scan_all_wallpapers(&wallpapers_dir);
    let presets = PresetsStore::load();
    log_diag(&format!(
        "boot (macOS): wallpapers_dir={} count={}",
        wallpapers_dir.display(),
        catalog.len()
    ));

    let target_fps = presets.target_fps.clamp(1.0, 60.0);
    let pause_mode = if cli.always_active {
        PauseMode::AlwaysActive
    } else {
        presets.pause_mode
    };
    let auto_pause_maximized = pause_mode != PauseMode::AlwaysActive;
    let static_camera = presets.static_camera;

    let snapshot = Arc::new(RwLock::new(SharedSnapshot {
        wallpapers_dir: wallpapers_dir.clone(),
        catalog,
        presets,
        active_id: None,
        active_type: None,
        paused: false,
        pause_reason: None,
        window_count: 0,
        fps: 0.0,
        target_fps,
        pause_mode,
        auto_pause_maximized,
        static_camera,
        web_host_pid: None,
        latest_media: None,
    }));

    let (cmd_tx, cmd_rx) = mpsc::channel::<CoreCommand>();
    let tray = TrayController::create(cmd_tx.clone())?;
    let wake_fn = || {};

    let mut auto_pause = AutoPauseController::new();
    auto_pause.pause_mode = pause_mode;

    let mut window_tracker = WindowTracker::new();
    let mut input_tracker = DesktopInputTracker::new();
    let mut desktop_host = DesktopHostWindow::create()?;
    let mut renderer = NativeRenderer::new(&desktop_host, false)?;
    renderer.set_static_camera(static_camera);
    desktop_host.attach_to_desktop();
    let mut web_host = WebHostManager::new();

    let ipc = IpcServer::start(Arc::clone(&snapshot), cmd_tx.clone(), wake_fn)?;
    log_diag(&format!(
        "ipc started http={} ws={} target_fps={target_fps}",
        ipc.http_port, ipc.ws_port
    ));
    let _watcher = HotReloadWatcher::start(&wallpapers_dir, cmd_tx.clone(), wake_fn)?;

    let initial_id = cli.apply_id.or_else(|| {
        let snap = snapshot.read().unwrap();
        snap.presets
            .last_active_id
            .clone()
            .filter(|id| snap.catalog.iter().any(|w| &w.manifest.id == id))
            .or_else(|| {
                snap.catalog
                    .iter()
                    .find(|w| w.manifest.id == "glass-rain")
                    .or_else(|| snap.catalog.first())
                    .map(|w| w.manifest.id.clone())
            })
    });

    if let Some(id) = initial_id {
        log_diag(&format!("activating initial wallpaper: {id}"));
        if let Err(err) = activate_wallpaper(
            &id,
            &snapshot,
            &mut desktop_host,
            &mut renderer,
            &mut web_host,
            &ipc,
        ) {
            log_diag(&format!("initial activation warning: {err}"));
            eprintln!("Initial wallpaper activation warning: {err}");
        }
    } else {
        desktop_host.set_visible(false);
    }

    let started_at = Instant::now();
    let mut last_render_at = Instant::now() - Duration::from_millis(200);
    let mut last_state_write = Instant::now();
    let mut prev_paused = false;
    let mut prev_reason: Option<String> = None;
    let mut fps_accum_frames = 0u32;
    let mut fps_accum_time = 0.0f32;
    let mut last_hot_reload: Option<(Instant, Vec<PathBuf>)> = None;
    let mut last_display_check = Instant::now();
    let mut last_web_pointer_at = Instant::now();
    let mut prev_web_uv = [0.5f32, 0.5f32];
    let mut prev_web_down = false;
    let mut prev_web_hover = false;
    let mut prev_web_clicks = 0u32;
    let mut controls = LoopControls {
        target_fps,
        always_active: cli.always_active,
        force_render_frames: 2,
        immediate_redraw: true,
    };

    'main_loop: loop {
        if let Some(limit) = cli.headless_seconds {
            if started_at.elapsed().as_secs_f32() >= limit {
                break 'main_loop;
            }
        }

        pump_appkit_events();

        // macOS has no WM_DISPLAYCHANGE equivalent here; poll cheaply for
        // resolution / Retina scale / primary-display changes.
        if last_display_check.elapsed() >= Duration::from_secs(2) {
            last_display_check = Instant::now();
            if primary_monitor_metrics() != desktop_host.metrics {
                let _ = cmd_tx.send(CoreCommand::DisplayChanged);
            }
        }

        if drain_commands(
            &cmd_rx,
            &snapshot,
            &mut desktop_host,
            &mut renderer,
            &mut web_host,
            &mut auto_pause,
            &mut window_tracker,
            &ipc,
            &mut last_hot_reload,
            &mut controls,
        ) {
            break 'main_loop;
        }

        if let Some((at, paths)) = last_hot_reload.take() {
            if at.elapsed() >= Duration::from_millis(120) {
                handle_hot_reload(&paths, &snapshot, &mut renderer, &ipc);
                controls.force_render_frames = controls.force_render_frames.max(2);
                controls.immediate_redraw = true;
            } else {
                last_hot_reload = Some((at, paths));
            }
        }

        window_tracker.refresh_if_needed(desktop_host.metrics);

        let (active_id, active_type) = {
            let snap = snapshot.read().unwrap();
            (snap.active_id.clone(), snap.active_type)
        };

        let pause_state =
            auto_pause.evaluate(window_tracker.primary_occluded, window_tracker.has_open_window);
        let has_live_native = active_id.is_some() && active_type != Some(WallpaperType::Web);
        let has_live_web = active_id.is_some() && active_type == Some(WallpaperType::Web);
        let force_frame = controls.force_render_frames > 0 && has_live_native;
        let effective_paused = (pause_state.paused && !force_frame) || active_id.is_none();

        tray.set_paused_menu_state(pause_state.paused);

        if pause_state.paused != prev_paused || pause_state.reason != prev_reason {
            {
                let mut snap = snapshot.write().unwrap();
                snap.paused = pause_state.paused;
                snap.pause_reason = pause_state.reason.clone();
                if pause_state.paused && !force_frame {
                    snap.fps = 0.0;
                }
            }
            ipc.write_discovery_files();
            ipc.broadcast(&WsBroadcast::PauseChanged {
                paused: pause_state.paused,
                reason: pause_state.reason.clone(),
            });
            prev_paused = pause_state.paused;
            prev_reason = pause_state.reason.clone();
        }

        let frame_interval = Duration::from_secs_f32(1.0 / controls.target_fps.clamp(1.0, 60.0));

        if !effective_paused && has_live_native {
            let due = controls.immediate_redraw
                || force_frame
                || last_render_at.elapsed() >= frame_interval;

            if due {
                let now = Instant::now();
                let dt = now.duration_since(last_render_at).as_secs_f32().min(0.45);
                last_render_at = now;
                controls.immediate_redraw = false;
                if controls.force_render_frames > 0 {
                    controls.force_render_frames -= 1;
                }

                let pointer =
                    input_tracker.sample(desktop_host.metrics.bounds, &window_tracker.windows);
                if let Err(err) = renderer.render_frame(dt, pointer, &window_tracker.windows) {
                    log_diag(&format!("render error: {err}"));
                    eprintln!("Render error: {err}");
                }

                fps_accum_frames += 1;
                fps_accum_time += dt;
                if fps_accum_time >= 1.25 {
                    let current_fps =
                        (fps_accum_frames as f32 / fps_accum_time * 10.0).round() / 10.0;
                    fps_accum_frames = 0;
                    fps_accum_time = 0.0;
                    let mut snap = snapshot.write().unwrap();
                    snap.fps = current_fps;
                    snap.window_count = window_tracker.windows.len();
                }

                if pause_state.paused && controls.force_render_frames == 0 {
                    if let Ok(mut snap) = snapshot.write() {
                        snap.fps = 0.0;
                    }
                }
            } else {
                input_tracker.record_substep(desktop_host.metrics.bounds, &window_tracker.windows);
                let remaining = frame_interval.saturating_sub(last_render_at.elapsed());
                std::thread::sleep(remaining.min(Duration::from_millis(20)));
            }
        } else if has_live_web && !pause_state.paused {
            if last_web_pointer_at.elapsed() >= Duration::from_millis(33) {
                last_web_pointer_at = Instant::now();
                let pointer =
                    input_tracker.sample(desktop_host.metrics.bounds, &window_tracker.windows);
                let moved = (pointer.mouse_uv[0] - prev_web_uv[0]).abs() > 0.0008
                    || (pointer.mouse_uv[1] - prev_web_uv[1]).abs() > 0.0008;
                if moved
                    || pointer.left_down != prev_web_down
                    || pointer.hovering_desktop != prev_web_hover
                {
                    ipc.broadcast(&WsBroadcast::PointerState {
                        x: pointer.mouse_uv[0],
                        y: pointer.mouse_uv[1],
                        down: pointer.left_down,
                        hovering_desktop: pointer.hovering_desktop,
                    });
                    prev_web_uv = pointer.mouse_uv;
                    prev_web_down = pointer.left_down;
                    prev_web_hover = pointer.hovering_desktop;
                }
                if pointer.click_count != prev_web_clicks {
                    prev_web_clicks = pointer.click_count;
                    ipc.broadcast(&WsBroadcast::DesktopClick {
                        x: pointer.last_click_uv[0],
                        y: pointer.last_click_uv[1],
                        button: "left".to_string(),
                    });
                }
            }
            if last_state_write.elapsed() >= Duration::from_secs(4) {
                let mut snap = snapshot.write().unwrap();
                snap.window_count = window_tracker.windows.len();
                snap.web_host_pid = web_host.pid();
                drop(snap);
                ipc.write_discovery_files();
                last_state_write = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(12));
        } else {
            let mut snap = snapshot.write().unwrap();
            snap.window_count = window_tracker.windows.len();
            if last_state_write.elapsed() >= Duration::from_secs(4) {
                drop(snap);
                ipc.write_discovery_files();
                last_state_write = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    web_host.stop(&ipc);
    desktop_host.set_visible(false);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn drain_commands(
    rx: &Receiver<CoreCommand>,
    snapshot: &Arc<RwLock<SharedSnapshot>>,
    desktop_host: &mut DesktopHostWindow,
    renderer: &mut NativeRenderer,
    web_host: &mut WebHostManager,
    auto_pause: &mut AutoPauseController,
    window_tracker: &mut WindowTracker,
    ipc: &IpcServer,
    pending_reload: &mut Option<(Instant, Vec<PathBuf>)>,
    controls: &mut LoopControls,
) -> bool {
    while let Ok(cmd) = rx.try_recv() {
        match cmd {
            CoreCommand::ApplyWallpaper { id, reply } => {
                let res = activate_wallpaper(&id, snapshot, desktop_host, renderer, web_host, ipc);
                if res.is_ok() {
                    controls.force_render_frames = controls.force_render_frames.max(2);
                    controls.immediate_redraw = true;
                }
                if let Some(tx) = reply {
                    let _ = tx.send(res);
                }
            }
            CoreCommand::StopWallpaper { reply } => {
                web_host.stop(ipc);
                {
                    let mut snap = snapshot.write().unwrap();
                    snap.active_id = None;
                    snap.active_type = None;
                    snap.fps = 0.0;
                    snap.web_host_pid = None;
                }
                desktop_host.set_visible(false);
                ipc.write_discovery_files();
                ipc.broadcast(&WsBroadcast::StateChanged(ipc.build_state_file()));
                if let Some(tx) = reply {
                    let _ = tx.send(Ok("Live wallpaper stopped".to_string()));
                }
            }
            CoreCommand::UpdateParams { id, params, reply } => {
                let res = apply_wallpaper_params(&id, params, snapshot, renderer, ipc);
                if res.is_ok() {
                    controls.force_render_frames = controls.force_render_frames.max(2);
                    controls.immediate_redraw = true;
                }
                if let Some(tx) = reply {
                    let _ = tx.send(res);
                }
            }
            CoreCommand::SetManualPause { paused, reply } => {
                auto_pause.manual_paused = paused;
                if !paused {
                    auto_pause.occlusion_override = true;
                    controls.force_render_frames = controls.force_render_frames.max(2);
                    controls.immediate_redraw = true;
                } else {
                    auto_pause.occlusion_override = false;
                }
                if let Some(tx) = reply {
                    let _ = tx.send(Ok(if paused {
                        "Paused".to_string()
                    } else {
                        "Resumed".to_string()
                    }));
                }
            }
            CoreCommand::UpdateSettings {
                target_fps,
                pause_mode,
                auto_pause_maximized,
                static_camera,
                reply,
            } => {
                let mut broadcast_static_camera = None;
                {
                    let mut snap = snapshot.write().unwrap();
                    if let Some(fps) = target_fps {
                        let clamped = fps.clamp(1.0, 60.0);
                        controls.target_fps = clamped;
                        snap.target_fps = clamped;
                        snap.presets.target_fps = clamped;
                    }
                    let next_mode = if let Some(mode) = pause_mode {
                        Some(mode)
                    } else if let Some(ap) = auto_pause_maximized {
                        Some(if ap {
                            PauseMode::Maximized
                        } else {
                            PauseMode::AlwaysActive
                        })
                    } else {
                        None
                    };
                    if let Some(mode) = next_mode {
                        let effective_mode = if controls.always_active {
                            PauseMode::AlwaysActive
                        } else {
                            mode
                        };
                        auto_pause.pause_mode = effective_mode;
                        auto_pause.occlusion_override = false;
                        snap.pause_mode = effective_mode;
                        snap.auto_pause_maximized = effective_mode != PauseMode::AlwaysActive;
                        snap.presets.pause_mode = mode;
                        snap.presets.auto_pause_maximized = mode != PauseMode::AlwaysActive;
                    }
                    if let Some(locked) = static_camera {
                        snap.static_camera = locked;
                        snap.presets.static_camera = locked;
                        renderer.set_static_camera(locked);
                        broadcast_static_camera = Some(locked);
                    }
                    let _ = snap.presets.save();
                }
                if let Some(static_camera) = broadcast_static_camera {
                    ipc.broadcast(&WsBroadcast::CameraSettings { static_camera });
                }
                controls.force_render_frames = controls.force_render_frames.max(2);
                controls.immediate_redraw = true;
                ipc.write_discovery_files();
                if let Some(tx) = reply {
                    let _ = tx.send(Ok("Settings updated".to_string()));
                }
            }
            CoreCommand::ToggleManualPause => {
                let currently_paused = auto_pause
                    .evaluate(window_tracker.primary_occluded, window_tracker.has_open_window)
                    .paused;
                if currently_paused {
                    auto_pause.manual_paused = false;
                    auto_pause.occlusion_override = true;
                    controls.force_render_frames = controls.force_render_frames.max(2);
                    controls.immediate_redraw = true;
                } else {
                    auto_pause.manual_paused = true;
                    auto_pause.occlusion_override = false;
                }
            }
            CoreCommand::OpenUi { select_id } => {
                let fallback = snapshot.read().ok().and_then(|s| s.active_id.clone());
                launch_wallper_ui(select_id.as_deref().or(fallback.as_deref()));
            }
            CoreCommand::RefreshCatalog => refresh_catalog(snapshot, ipc),
            CoreCommand::HotReloadPaths(paths) => {
                let entry = pending_reload.get_or_insert_with(|| (Instant::now(), Vec::new()));
                entry.0 = Instant::now();
                entry.1.extend(paths);
            }
            CoreCommand::SessionLocked(locked) => auto_pause.session_locked = locked,
            CoreCommand::DisplaySleeping(sleeping) => auto_pause.display_off = sleeping,
            CoreCommand::DisplayChanged => {
                desktop_host.sync_position();
                let (w, h) = desktop_host.drawable_size();
                renderer.resize(w, h);
                window_tracker.mark_dirty();
                controls.force_render_frames = controls.force_render_frames.max(2);
                controls.immediate_redraw = true;
            }
            CoreCommand::Quit => return true,
        }
    }
    false
}

fn activate_wallpaper(
    id: &str,
    snapshot: &Arc<RwLock<SharedSnapshot>>,
    desktop_host: &mut DesktopHostWindow,
    renderer: &mut NativeRenderer,
    web_host: &mut WebHostManager,
    ipc: &IpcServer,
) -> Result<String, String> {
    let target = {
        let mut snap = snapshot.write().unwrap();
        let dir = snap.wallpapers_dir.clone();
        snap.catalog = scan_all_wallpapers(&dir);
        let found = snap
            .catalog
            .iter()
            .find(|w| w.manifest.id == id)
            .cloned()
            .ok_or_else(|| format!("Wallpaper '{id}' not found"))?;
        let params = snap.presets.effective_params(&found.manifest);
        (found, params)
    };

    let (item, params) = target;
    match item.manifest.wallpaper_type {
        WallpaperType::NativeShader | WallpaperType::NativeScene => {
            web_host.stop(ipc);
            desktop_host.sync_position();
            desktop_host.set_visible(true);
            renderer.load_wallpaper(&item.manifest, &item.dir_path, &item.entry_path, &params)?;
            {
                let mut snap = snapshot.write().unwrap();
                snap.active_id = Some(item.manifest.id.clone());
                snap.active_type = Some(item.manifest.wallpaper_type);
                snap.web_host_pid = None;
                snap.presets.last_active_id = Some(item.manifest.id.clone());
                let _ = snap.presets.save();
            }
            ipc.write_discovery_files();
            ipc.broadcast(&WsBroadcast::StateChanged(ipc.build_state_file()));
            Ok(format!("Applied '{}'", item.manifest.name))
        }
        WallpaperType::Web => {
            desktop_host.set_visible(false);
            web_host.start(
                &item.manifest.id,
                &item.dir_path,
                &item.manifest.entry,
                ipc.http_port,
                ipc.ws_port,
                ipc,
            )?;
            let web_pid = web_host.pid();
            {
                let mut snap = snapshot.write().unwrap();
                snap.active_id = Some(item.manifest.id.clone());
                snap.active_type = Some(WallpaperType::Web);
                snap.web_host_pid = web_pid;
                snap.presets.last_active_id = Some(item.manifest.id.clone());
                let _ = snap.presets.save();
            }
            ipc.write_discovery_files();
            ipc.broadcast(&WsBroadcast::StateChanged(ipc.build_state_file()));
            Ok(format!("Applied '{}'", item.manifest.name))
        }
    }
}

fn apply_wallpaper_params(
    id: &str,
    updates: BTreeMap<String, ParamValue>,
    snapshot: &Arc<RwLock<SharedSnapshot>>,
    renderer: &mut NativeRenderer,
    ipc: &IpcServer,
) -> Result<String, String> {
    let (manifest, effective, is_active) = {
        let mut snap = snapshot.write().unwrap();
        let item = snap
            .catalog
            .iter()
            .find(|w| w.manifest.id == id)
            .cloned()
            .ok_or_else(|| format!("Wallpaper '{id}' not found"))?;
        let entry = snap.presets.params_by_id.entry(id.to_string()).or_default();
        for (k, v) in updates {
            entry.insert(k, v);
        }
        let effective = snap.presets.effective_params(&item.manifest);
        snap.presets
            .params_by_id
            .insert(id.to_string(), effective.clone());
        let _ = snap.presets.save();
        let is_active = snap.active_id.as_deref() == Some(id);
        (item.manifest, effective, is_active)
    };

    if is_active && manifest.wallpaper_type != WallpaperType::Web {
        renderer.apply_params(&manifest, &effective);
    }

    ipc.broadcast(&WsBroadcast::ParamsUpdated {
        id: id.to_string(),
        params: effective,
    });
    Ok("Parameters updated".to_string())
}

fn refresh_catalog(snapshot: &Arc<RwLock<SharedSnapshot>>, ipc: &IpcServer) {
    let mut snap = snapshot.write().unwrap();
    let dir = snap.wallpapers_dir.clone();
    snap.catalog = scan_all_wallpapers(&dir);
    let _ = to_catalog_entries(&snap.catalog, snap.active_id.as_deref(), &snap.presets);
    drop(snap);
    ipc.write_discovery_files();
    ipc.broadcast(&WsBroadcast::StateChanged(ipc.build_state_file()));
}

fn handle_hot_reload(
    paths: &[PathBuf],
    snapshot: &Arc<RwLock<SharedSnapshot>>,
    renderer: &mut NativeRenderer,
    ipc: &IpcServer,
) {
    refresh_catalog(snapshot, ipc);
    let active: Option<(DiscoveredWallpaper, BTreeMap<String, ParamValue>)> = {
        let snap = snapshot.read().unwrap();
        snap.active_id.as_ref().and_then(|id| {
            snap.catalog
                .iter()
                .find(|w| &w.manifest.id == id)
                .map(|w| (w.clone(), snap.presets.effective_params(&w.manifest)))
        })
    };

    if let Some((item, params)) = active {
        let touches_active = paths.iter().any(|p| p.starts_with(&item.dir_path));
        if touches_active {
            if item.manifest.wallpaper_type == WallpaperType::Web {
                ipc.broadcast(&WsBroadcast::HotReloaded {
                    id: item.manifest.id,
                    ok: true,
                    message: "Web scene hot-reloaded".to_string(),
                });
            } else {
                match renderer.load_wallpaper(&item.manifest, &item.dir_path, &item.entry_path, &params) {
                    Ok(()) => ipc.broadcast(&WsBroadcast::HotReloaded {
                        id: item.manifest.id,
                        ok: true,
                        message: "Shader hot-reloaded".to_string(),
                    }),
                    Err(err) => ipc.broadcast(&WsBroadcast::HotReloaded {
                        id: item.manifest.id,
                        ok: false,
                        message: err,
                    }),
                }
            }
        }
    }
}

fn launch_wallper_ui(select_id: Option<&str>) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let ui_exe = exe.with_file_name("wallper-ui");
    if ui_exe.is_file() {
        let mut cmd = Command::new(ui_exe);
        if let Some(id) = select_id {
            cmd.args(["--select", id]);
        }
        if let Err(err) = cmd.spawn() {
            log_diag(&format!("failed spawning wallper-ui: {err}"));
        }
    } else {
        log_diag(&format!("wallper-ui not found at {}", ui_exe.display()));
    }
}
