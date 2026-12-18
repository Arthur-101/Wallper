#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod client;
mod scaffold;
mod style;

use client::{
    DaemonSnapshot, apply_wallpaper, ensure_core_running, fetch_snapshot, offline_snapshot,
    reload_catalog, set_paused, stop_wallpaper, update_params, update_settings,
};
use iced::widget::{
    Space, button, column, container, image, row, scrollable, slider, text, text_input, toggler,
};
use iced::{Alignment, ContentFit, Element, Fill, Subscription, Task, time};
use scaffold::create_starter_wallpaper;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};
use wallper_shared::catalog::PauseMode;
use wallper_shared::ipc::CatalogEntry;
use wallper_shared::manifest::{ControlKind, ParamValue, WallpaperType, default_params};
use wallper_shared::paths::local_data_dir;

const WINDOW_TITLE: &str = "Wallper — Interactive Wallpaper Studio";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NavTab {
    Wallpapers,
    Presets,
    Effects,
    Settings,
}

#[derive(Debug, Clone)]
enum Message {
    Tick,
    BootCompleted(DaemonSnapshot),
    SnapshotLoaded(DaemonSnapshot),
    SelectTab(NavTab),
    SelectWallpaper(String),
    OpenEffects(String),
    ApplyClicked(String),
    StopClicked,
    TogglePauseClicked,
    ReloadClicked,
    ActionFinished(Result<String, String>),
    ParamsSynced(u64, Result<String, String>),
    SettingsUpdated(Result<String, String>),
    SliderChanged(String, f32),
    SliderReleased,
    ToggleChanged(String, bool),
    SelectChanged(String, String),
    ColorChanged(String, String),
    TargetFpsChanged(f32),
    TargetFpsReleased,
    StepFps(f32),
    SetTargetFpsPreset(f32),
    PauseModeChanged(PauseMode),
    StaticCameraChanged(bool),
    AutoStartToggled(bool),
    ResetDefaults,
    ApplyPreset(Vec<(String, ParamValue)>),
    ToggleCreator,
    CreatorNameChanged(String),
    CreatorTypeChanged(WallpaperType),
    CreateWallpaperSubmit,
    OpenFolder(PathBuf),
}

struct WallperUi {
    tab: NavTab,
    snapshot: Option<DaemonSnapshot>,
    selected_id: Option<String>,
    editing_params: BTreeMap<String, ParamValue>,
    edit_generation: u64,
    last_user_edit: Instant,
    pending_param_sync: bool,
    last_param_push: Instant,
    sync_in_flight: bool,
    target_fps: f32,
    pause_mode: PauseMode,
    static_camera: bool,
    autostart_enabled: bool,
    pending_fps_sync: bool,
    last_settings_edit: Instant,
    status_banner: String,
    status_is_error: bool,
    show_creator: bool,
    creator_name: String,
    creator_type: WallpaperType,
}

#[cfg(windows)]
fn trim_working_set() {
    unsafe {
        let proc = windows_sys::Win32::System::Threading::GetCurrentProcess();
        let _ = windows_sys::Win32::System::ProcessStatus::EmptyWorkingSet(proc);
    }
}

#[cfg(not(windows))]
fn trim_working_set() {}

async fn run_blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = iced::futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.await.expect("ipc worker dropped")
}

fn parse_select_arg() -> Option<String> {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--select" {
            return args.next();
        }
    }
    None
}

#[cfg(windows)]
fn focus_existing_ui_if_running() -> bool {
    use std::ptr::null;
    use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SW_RESTORE, SetForegroundWindow, ShowWindow,
    };

    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    unsafe {
        let mutex_name = wide("Local\\WallperUiInstanceMutex");
        let handle = CreateMutexW(null(), 0, mutex_name.as_ptr());
        if !handle.is_null() && GetLastError() == ERROR_ALREADY_EXISTS {
            windows_sys::Win32::Foundation::CloseHandle(handle);
            let title = wide(WINDOW_TITLE);
            let hwnd = FindWindowW(null(), title.as_ptr());
            if !hwnd.is_null() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetForegroundWindow(hwnd);
            }
            return true;
        }
        // Keep handle open for the process lifetime intentionally.
        let _ = handle;
    }
    false
}

#[cfg(not(windows))]
fn focus_existing_ui_if_running() -> bool {
    false
}

fn load_window_icon() -> Option<iced::window::Icon> {
    let bytes = include_bytes!("../../../assets/wallper_64.png");
    let decoded = ::image::load_from_memory(bytes).ok()?.to_rgba8();
    let (w, h) = decoded.dimensions();
    iced::window::icon::from_rgba(decoded.into_raw(), w, h).ok()
}

fn main() -> iced::Result {
    if focus_existing_ui_if_running() {
        return Ok(());
    }

    iced::application(boot, update, view)
        .title(|_: &WallperUi| WINDOW_TITLE.to_string())
        .theme(|_: &WallperUi| style::app_theme())
        .window(iced::window::Settings {
            size: iced::Size::new(940.0, 640.0),
            position: iced::window::Position::Centered,
            icon: load_window_icon(),
            ..Default::default()
        })
        .exit_on_close_request(true)
        .subscription(subscription)
        .run()
}

fn boot() -> (WallperUi, Task<Message>) {
    let preselect = parse_select_arg();
    let initial_tab = if preselect.is_some() {
        NavTab::Effects
    } else {
        NavTab::Wallpapers
    };

    let initial_snap = offline_snapshot();
    let selected_id = preselect
        .or_else(|| initial_snap.catalog.active_id.clone())
        .or_else(|| {
            initial_snap
                .catalog
                .items
                .first()
                .map(|i| i.manifest.id.clone())
        });
    let editing_params = selected_entry_from(&initial_snap, selected_id.as_deref())
        .map(|e| e.active_params.clone())
        .unwrap_or_default();

    let state = WallperUi {
        tab: initial_tab,
        snapshot: Some(initial_snap),
        selected_id,
        editing_params,
        edit_generation: 0,
        last_user_edit: Instant::now() - Duration::from_secs(10),
        pending_param_sync: false,
        last_param_push: Instant::now() - Duration::from_secs(1),
        sync_in_flight: false,
        target_fps: 6.0,
        pause_mode: PauseMode::Maximized,
        static_camera: false,
        autostart_enabled: autostart::is_autostart_enabled(),
        pending_fps_sync: false,
        last_settings_edit: Instant::now() - Duration::from_secs(10),
        status_banner: "Connecting to wallper-core...".to_string(),
        status_is_error: false,
        show_creator: false,
        creator_name: String::new(),
        creator_type: WallpaperType::NativeShader,
    };

    let task = Task::perform(
        run_blocking(|| {
            let _ = ensure_core_running();
            fetch_snapshot()
        }),
        Message::BootCompleted,
    );

    (state, task)
}

fn subscription(state: &WallperUi) -> Subscription<Message> {
    let interval = if state.pending_param_sync || state.pending_fps_sync {
        Duration::from_millis(60)
    } else {
        Duration::from_secs(2)
    };
    time::every(interval).map(|_| Message::Tick)
}

fn apply_snapshot_to_ui(state: &mut WallperUi, snap: DaemonSnapshot) {
    let connected = snap.connected;
    let active_id = snap.catalog.active_id.clone();

    if state.selected_id.is_none()
        || !snap
            .catalog
            .items
            .iter()
            .any(|i| Some(&i.manifest.id) == state.selected_id.as_ref())
    {
        state.selected_id = active_id
            .clone()
            .or_else(|| snap.catalog.items.first().map(|i| i.manifest.id.clone()));
    }

    let recently_edited = state.last_user_edit.elapsed() < Duration::from_millis(2200);
    if !state.pending_param_sync && !state.sync_in_flight && !recently_edited {
        if let Some(entry) = selected_entry_from(&snap, state.selected_id.as_deref()) {
            state.editing_params = entry.active_params.clone();
        }
    }

    if !state.pending_fps_sync && state.last_settings_edit.elapsed() >= Duration::from_millis(2200) {
        if let Some(h) = &snap.health {
            state.target_fps = h.target_fps.clamp(1.0, 60.0);
            state.pause_mode = h.pause_mode;
            state.static_camera = h.static_camera;
        }
    }

    if state.status_banner == "Connecting to wallper-core..." {
        state.status_banner = if connected {
            "Connected to wallper-core".to_string()
        } else {
            "Offline catalog preview (core not running)".to_string()
        };
        state.status_is_error = false;
    }
    state.snapshot = Some(snap);
}

fn update(state: &mut WallperUi, message: Message) -> Task<Message> {
    match message {
        Message::BootCompleted(snap) => {
            apply_snapshot_to_ui(state, snap);
            trim_working_set();
            Task::none()
        }
        Message::SnapshotLoaded(snap) => {
            apply_snapshot_to_ui(state, snap);
            Task::none()
        }
        Message::Tick => {
            if state.pending_param_sync && !state.sync_in_flight {
                if state.last_param_push.elapsed() >= Duration::from_millis(50) {
                    return flush_params(state);
                }
                return Task::none();
            }
            if state.pending_fps_sync && state.last_settings_edit.elapsed() >= Duration::from_millis(90) {
                return flush_settings(state);
            }
            if !state.sync_in_flight && !state.pending_param_sync {
                return Task::perform(run_blocking(fetch_snapshot), Message::SnapshotLoaded);
            }
            Task::none()
        }
        Message::SelectTab(tab) => {
            state.tab = tab;
            trim_working_set();
            Task::none()
        }
        Message::SelectWallpaper(id) => {
            state.selected_id = Some(id.clone());
            state.pending_param_sync = false;
            state.edit_generation = state.edit_generation.wrapping_add(1);
            if let Some(entry) = state
                .snapshot
                .as_ref()
                .and_then(|s| selected_entry_from(s, Some(&id)))
            {
                state.editing_params = entry.active_params.clone();
            }
            Task::none()
        }
        Message::OpenEffects(id) => {
            state.selected_id = Some(id.clone());
            state.tab = NavTab::Effects;
            state.pending_param_sync = false;
            state.edit_generation = state.edit_generation.wrapping_add(1);
            if let Some(entry) = state
                .snapshot
                .as_ref()
                .and_then(|s| selected_entry_from(s, Some(&id)))
            {
                state.editing_params = entry.active_params.clone();
            }
            Task::none()
        }
        Message::ApplyClicked(id) => {
            state.selected_id = Some(id.clone());
            state.status_banner = format!("Applying '{id}'...");
            state.status_is_error = false;
            Task::perform(
                run_blocking(move || apply_wallpaper(&id).map(|r| r.message)),
                Message::ActionFinished,
            )
        }
        Message::StopClicked => {
            state.status_banner = "Stopping live wallpaper...".to_string();
            state.status_is_error = false;
            Task::perform(
                run_blocking(|| stop_wallpaper().map(|r| r.message)),
                Message::ActionFinished,
            )
        }
        Message::TogglePauseClicked => {
            let currently_paused = state
                .snapshot
                .as_ref()
                .and_then(|s| s.health.as_ref())
                .map(|h| h.paused)
                .unwrap_or(false);
            let next_pause = !currently_paused;
            Task::perform(
                run_blocking(move || set_paused(next_pause).map(|r| r.message)),
                Message::ActionFinished,
            )
        }
        Message::ReloadClicked => {
            state.status_banner = "Reloading wallpapers...".to_string();
            state.status_is_error = false;
            Task::perform(
                run_blocking(|| reload_catalog().map(|r| r.message)),
                Message::ActionFinished,
            )
        }
        Message::ActionFinished(res) => {
            state.sync_in_flight = false;
            match res {
                Ok(msg) => {
                    state.status_banner = msg;
                    state.status_is_error = false;
                }
                Err(err) => {
                    state.status_banner = err;
                    state.status_is_error = true;
                }
            }
            trim_working_set();
            Task::perform(run_blocking(fetch_snapshot), Message::SnapshotLoaded)
        }
        Message::ParamsSynced(gen_id, res) => {
            if gen_id >= state.edit_generation || !state.pending_param_sync {
                state.sync_in_flight = false;
            }
            match res {
                Ok(msg) => {
                    state.status_banner = msg;
                    state.status_is_error = false;
                }
                Err(err) => {
                    state.status_banner = err;
                    state.status_is_error = true;
                }
            }
            if state.pending_param_sync && !state.sync_in_flight {
                return flush_params(state);
            }
            Task::none()
        }
        Message::SettingsUpdated(res) => {
            match res {
                Ok(msg) => {
                    state.status_banner = msg;
                    state.status_is_error = false;
                }
                Err(err) => {
                    state.status_banner = err;
                    state.status_is_error = true;
                }
            }
            Task::perform(run_blocking(fetch_snapshot), Message::SnapshotLoaded)
        }
        Message::SliderChanged(key, val) => {
            state.editing_params.insert(key, ParamValue::Float(val));
            state.edit_generation = state.edit_generation.wrapping_add(1);
            state.last_user_edit = Instant::now();
            state.pending_param_sync = true;
            if !state.sync_in_flight && state.last_param_push.elapsed() >= Duration::from_millis(55)
            {
                return flush_params(state);
            }
            Task::none()
        }
        Message::SliderReleased => {
            if state.pending_param_sync && !state.sync_in_flight {
                return flush_params(state);
            }
            Task::none()
        }
        Message::ToggleChanged(key, val) => {
            state.editing_params.insert(key, ParamValue::Bool(val));
            state.edit_generation = state.edit_generation.wrapping_add(1);
            state.last_user_edit = Instant::now();
            state.pending_param_sync = true;
            flush_params(state)
        }
        Message::SelectChanged(key, val) => {
            state.editing_params.insert(key, ParamValue::Text(val));
            state.edit_generation = state.edit_generation.wrapping_add(1);
            state.last_user_edit = Instant::now();
            state.pending_param_sync = true;
            flush_params(state)
        }
        Message::ColorChanged(key, val) => {
            state.editing_params.insert(key, ParamValue::Text(val));
            state.edit_generation = state.edit_generation.wrapping_add(1);
            state.last_user_edit = Instant::now();
            state.pending_param_sync = true;
            flush_params(state)
        }
        Message::TargetFpsChanged(fps) => {
            state.target_fps = fps.round().clamp(1.0, 60.0);
            state.last_settings_edit = Instant::now();
            state.pending_fps_sync = true;
            Task::none()
        }
        Message::TargetFpsReleased => flush_settings(state),
        Message::StepFps(delta) => {
            state.target_fps = (state.target_fps + delta).round().clamp(1.0, 60.0);
            flush_settings(state)
        }
        Message::SetTargetFpsPreset(fps) => {
            state.target_fps = fps.round().clamp(1.0, 60.0);
            flush_settings(state)
        }
        Message::PauseModeChanged(mode) => {
            state.pause_mode = mode;
            state.last_settings_edit = Instant::now();
            state.pending_fps_sync = false;
            let fps = state.target_fps;
            let cam = state.static_camera;
            Task::perform(
                run_blocking(move || {
                    update_settings(Some(fps), Some(mode), Some(cam)).map(|r| r.message)
                }),
                Message::SettingsUpdated,
            )
        }
        Message::StaticCameraChanged(locked) => {
            state.static_camera = locked;
            state.last_settings_edit = Instant::now();
            let fps = state.target_fps;
            let mode = state.pause_mode;
            Task::perform(
                run_blocking(move || {
                    update_settings(Some(fps), Some(mode), Some(locked)).map(|r| r.message)
                }),
                Message::SettingsUpdated,
            )
        }
        Message::AutoStartToggled(enabled) => {
            match autostart::set_autostart_enabled(enabled) {
                Ok(()) => {
                    state.autostart_enabled = enabled;
                    state.status_banner = if enabled {
                        "Wallper will start automatically on Windows login".to_string()
                    } else {
                        "Auto-start on Windows login disabled".to_string()
                    };
                    state.status_is_error = false;
                }
                Err(err) => {
                    state.autostart_enabled = autostart::is_autostart_enabled();
                    state.status_banner = err;
                    state.status_is_error = true;
                }
            }
            Task::none()
        }
        Message::ResetDefaults => {
            if let Some(entry) = selected_entry(state) {
                state.editing_params = default_params(&entry.manifest);
                state.edit_generation = state.edit_generation.wrapping_add(1);
                state.last_user_edit = Instant::now();
                state.pending_param_sync = true;
                return flush_params(state);
            }
            Task::none()
        }
        Message::ApplyPreset(pairs) => {
            for (k, v) in pairs {
                state.editing_params.insert(k, v);
            }
            state.edit_generation = state.edit_generation.wrapping_add(1);
            state.last_user_edit = Instant::now();
            state.pending_param_sync = true;
            flush_params(state)
        }
        Message::ToggleCreator => {
            state.show_creator = !state.show_creator;
            Task::none()
        }
        Message::CreatorNameChanged(name) => {
            state.creator_name = name;
            Task::none()
        }
        Message::CreatorTypeChanged(kind) => {
            state.creator_type = kind;
            Task::none()
        }
        Message::CreateWallpaperSubmit => {
            let Some(dir) = state
                .snapshot
                .as_ref()
                .map(|s| PathBuf::from(&s.catalog.wallpapers_dir))
            else {
                return Task::none();
            };
            match create_starter_wallpaper(&dir, &state.creator_name, state.creator_type) {
                Ok((new_id, created_dir)) => {
                    state.creator_name.clear();
                    state.show_creator = false;
                    state.selected_id = Some(new_id.clone());
                    state.tab = NavTab::Effects;
                    state.status_banner =
                        format!("Created starter in {}", created_dir.display());
                    state.status_is_error = false;
                    return Task::perform(
                        run_blocking(|| {
                            let _ = reload_catalog();
                            fetch_snapshot()
                        }),
                        Message::SnapshotLoaded,
                    );
                }
                Err(err) => {
                    state.status_banner = err;
                    state.status_is_error = true;
                }
            }
            Task::none()
        }
        Message::OpenFolder(path) => {
            let _ = Command::new("explorer").arg(path).spawn();
            Task::none()
        }
    }
}

fn flush_params(state: &mut WallperUi) -> Task<Message> {
    let Some(id) = state.selected_id.clone() else {
        state.pending_param_sync = false;
        return Task::none();
    };
    state.pending_param_sync = false;
    state.sync_in_flight = true;
    state.last_param_push = Instant::now();
    let gen_id = state.edit_generation;
    let params = state.editing_params.clone();
    Task::perform(
        run_blocking(move || update_params(&id, params).map(|r| r.message)),
        move |res| Message::ParamsSynced(gen_id, res),
    )
}

fn flush_settings(state: &mut WallperUi) -> Task<Message> {
    state.pending_fps_sync = false;
    state.last_settings_edit = Instant::now();
    let fps = state.target_fps;
    Task::perform(
        run_blocking(move || update_settings(Some(fps), None, None).map(|r| r.message)),
        Message::SettingsUpdated,
    )
}

fn selected_entry_from<'a>(
    snap: &'a DaemonSnapshot,
    selected_id: Option<&str>,
) -> Option<&'a CatalogEntry> {
    selected_id
        .and_then(|id| snap.catalog.items.iter().find(|i| i.manifest.id == id))
        .or_else(|| snap.catalog.items.first())
}

fn selected_entry(state: &WallperUi) -> Option<&CatalogEntry> {
    state
        .snapshot
        .as_ref()
        .and_then(|s| selected_entry_from(s, state.selected_id.as_deref()))
}

fn view(state: &WallperUi) -> Element<'_, Message> {
    let sidebar = view_sidebar(state);
    let body = match state.tab {
        NavTab::Wallpapers => view_wallpapers_tab(state),
        NavTab::Presets => view_presets_tab(state),
        NavTab::Effects => view_effects_tab(state),
        NavTab::Settings => view_settings_tab(state),
    };

    let main_pane = container(
        column![
            container(body).width(Fill).height(Fill),
            view_status_bar(state),
        ]
        .spacing(10)
        .height(Fill),
    )
    .width(Fill)
    .height(Fill)
    .padding(22)
    .style(style::main_surface);

    row![sidebar, main_pane].height(Fill).width(Fill).into()
}

fn view_sidebar(state: &WallperUi) -> Element<'_, Message> {
    let health = state.snapshot.as_ref().and_then(|s| s.health.as_ref());
    let (status_label, status_color) = match health {
        Some(h) if h.active_id.is_none() => ("Stopped", style::TEXT_MUTED),
        Some(h) if h.paused && h.pause_reason.as_deref() == Some("window_open") => {
            ("Paused · Win", style::AMBER)
        }
        Some(h) if h.paused && h.pause_reason.as_deref() == Some("fullscreen_or_maximized") => {
            ("Paused · Max", style::AMBER)
        }
        Some(h) if h.paused => ("Paused", style::AMBER),
        Some(_) => ("Active", style::EMERALD),
        None => ("Offline", style::TEXT_MUTED),
    };
    let mem_label = health
        .map(|h| {
            if h.paused {
                format!("{:.1} MB · 0 FPS", h.memory.private_working_set_mb)
            } else {
                format!("{:.1} MB · {:.0} FPS", h.memory.private_working_set_mb, h.fps)
            }
        })
        .unwrap_or_else(|| "-- MB".to_string());

    let brand = column![
        row![
            text("Wallper").size(20).color(style::TEXT_PRIMARY),
            Space::new().width(Fill),
            container(
                row![
                    container(Space::new().width(7).height(7))
                        .style(style::pill_badge(status_color, status_color)),
                    text(status_label).size(11).color(style::TEXT_SECONDARY),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding([3, 8])
            .style(style::pill_badge(style::BG_CARD, style::TEXT_SECONDARY)),
        ]
        .align_y(Alignment::Center),
        text(format!("Live Wallpaper Engine · {mem_label}"))
            .size(11)
            .color(style::TEXT_MUTED),
    ]
    .spacing(4);

    let nav_item = |label: &'static str, tab: NavTab| -> Element<'_, Message> {
        let selected = state.tab == tab;
        button(
            row![text(label).size(14)]
                .padding([4, 6])
                .align_y(Alignment::Center),
        )
        .width(Fill)
        .style(style::nav_button(selected))
        .on_press(Message::SelectTab(tab))
        .into()
    };

    let fps_quick = container(
        column![
            row![
                text("Frame Rate").size(11).color(style::TEXT_MUTED),
                Space::new().width(Fill),
                text(format!("{:.0} FPS", state.target_fps))
                    .size(12)
                    .color(style::ACCENT_HOVER),
            ]
            .align_y(Alignment::Center),
            row![
                button(text("−").size(13))
                    .width(Fill)
                    .style(style::secondary_button)
                    .on_press(Message::StepFps(-1.0)),
                button(text("+").size(13))
                    .width(Fill)
                    .style(style::secondary_button)
                    .on_press(Message::StepFps(1.0)),
            ]
            .spacing(6),
            text("Window Mode").size(11).color(style::TEXT_MUTED),
            row![
                button(text("Keep").size(11))
                    .width(Fill)
                    .style(style::option_pill(state.pause_mode == PauseMode::AlwaysActive))
                    .on_press(Message::PauseModeChanged(PauseMode::AlwaysActive)),
                button(text("Max").size(11))
                    .width(Fill)
                    .style(style::option_pill(state.pause_mode == PauseMode::Maximized))
                    .on_press(Message::PauseModeChanged(PauseMode::Maximized)),
                button(text("Any").size(11))
                    .width(Fill)
                    .style(style::option_pill(state.pause_mode == PauseMode::AnyWindow))
                    .on_press(Message::PauseModeChanged(PauseMode::AnyWindow)),
            ]
            .spacing(4),
        ]
        .spacing(6),
    )
    .padding(10)
    .width(Fill)
    .style(style::main_surface);

    let controls_box = if let Some(h) = health {
        let pause_text = if h.paused { "Resume" } else { "Pause" };
        row![
            button(text(pause_text).size(12))
                .width(Fill)
                .style(style::secondary_button)
                .on_press(Message::TogglePauseClicked),
            button(text("Stop").size(12))
                .style(style::danger_button)
                .on_press(Message::StopClicked),
        ]
        .spacing(8)
    } else {
        row![]
    };

    container(
        column![
            brand,
            Space::new().height(10),
            nav_item("Wallpapers", NavTab::Wallpapers),
            nav_item("Presets", NavTab::Presets),
            nav_item("Effects", NavTab::Effects),
            Space::new().height(Fill),
            fps_quick,
            controls_box,
            nav_item("Settings", NavTab::Settings),
        ]
        .spacing(6)
        .height(Fill),
    )
    .width(215)
    .height(Fill)
    .padding(16)
    .style(style::sidebar_surface)
    .into()
}

fn view_wallpapers_tab(state: &WallperUi) -> Element<'_, Message> {
    let header = row![
        column![
            text("Wallpapers").size(24).color(style::TEXT_PRIMARY),
            text("Interactive native GPU shaders and full-screen web scenes")
                .size(12)
                .color(style::TEXT_SECONDARY),
        ]
        .spacing(3),
        Space::new().width(Fill),
        button(text(if state.show_creator { "Cancel" } else { "+ New Starter" }).size(12))
            .style(style::secondary_button)
            .on_press(Message::ToggleCreator),
        button(text("Reload").size(12))
            .style(style::secondary_button)
            .on_press(Message::ReloadClicked),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let mut content = column![header].spacing(14);

    if state.show_creator {
        let is_native = state.creator_type != WallpaperType::Web;
        let creator_card = container(
            column![
                text("Create Custom Wallpaper Starter")
                    .size(14)
                    .color(style::TEXT_PRIMARY),
                row![
                    text_input("e.g. Neon Rain or Cozy Desk", &state.creator_name)
                        .on_input(Message::CreatorNameChanged)
                        .on_submit(Message::CreateWallpaperSubmit)
                        .padding(8)
                        .style(style::dark_input)
                        .width(Fill),
                    button(text("Native Shader").size(12))
                        .style(style::option_pill(is_native))
                        .on_press(Message::CreatorTypeChanged(WallpaperType::NativeShader)),
                    button(text("Web Scene").size(12))
                        .style(style::option_pill(!is_native))
                        .on_press(Message::CreatorTypeChanged(WallpaperType::Web)),
                    button(text("Create").size(12))
                        .style(style::primary_button)
                        .on_press(Message::CreateWallpaperSubmit),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            ]
            .spacing(10),
        )
        .padding(14)
        .width(Fill)
        .style(style::card_surface);
        content = content.push(creator_card);
    }

    let items: Vec<&CatalogEntry> = state
        .snapshot
        .as_ref()
        .map(|s| s.catalog.items.iter().collect())
        .unwrap_or_default();

    if items.is_empty() {
        content = content.push(
            container(
                text("No wallpapers discovered yet. Click '+ New Starter' to create one.")
                    .size(13)
                    .color(style::TEXT_SECONDARY),
            )
            .padding(24)
            .width(Fill)
            .style(style::card_surface),
        );
    } else {
        let mut grid = column![].spacing(12);
        for chunk in items.chunks(2) {
            let mut row_items = row![].spacing(12);
            for entry in chunk {
                row_items = row_items.push(view_wallpaper_card(
                    entry,
                    state.selected_id.as_deref() == Some(entry.manifest.id.as_str()),
                ));
            }
            if chunk.len() == 1 {
                row_items = row_items.push(Space::new().width(Fill));
            }
            grid = grid.push(row_items);
        }
        content = content.push(scrollable(grid).height(Fill));
    }

    content.height(Fill).into()
}

fn view_wallpaper_card(entry: &CatalogEntry, selected: bool) -> Element<'_, Message> {
    let type_badge = match entry.manifest.wallpaper_type {
        WallpaperType::NativeShader => "Native Shader",
        WallpaperType::NativeScene => "Native Scene",
        WallpaperType::Web => "Web Scene",
    };

    let preview: Element<'_, Message> = if PathBuf::from(&entry.preview_path).is_file() {
        image(image::Handle::from_path(&entry.preview_path))
            .width(Fill)
            .height(150)
            .content_fit(ContentFit::Cover)
            .border_radius(8)
            .into()
    } else {
        container(text("No preview").size(12).color(style::TEXT_MUTED))
            .width(Fill)
            .height(150)
            .center_x(Fill)
            .center_y(150)
            .style(style::main_surface)
            .into()
    };

    let status_pill = if entry.is_current {
        container(text("Active").size(10).color(style::EMERALD))
            .padding([3, 8])
            .style(style::pill_badge(
                iced::Color::from_rgba(0.133, 0.773, 0.369, 0.14),
                style::EMERALD,
            ))
    } else {
        container(text(type_badge).size(10).color(style::TEXT_SECONDARY))
            .padding([3, 8])
            .style(style::pill_badge(style::BG_CARD_ALT, style::TEXT_SECONDARY))
    };

    let id_apply = entry.manifest.id.clone();
    let id_edit = entry.manifest.id.clone();
    let id_sel = entry.manifest.id.clone();

    let action_btn = if entry.is_current {
        button(text("Stop").size(12))
            .style(style::danger_button)
            .on_press(Message::StopClicked)
    } else {
        button(text("Apply").size(12))
            .style(style::primary_button)
            .on_press(Message::ApplyClicked(id_apply))
    };

    let select_btn = button(
        column![
            preview,
            row![
                column![
                    text(&entry.manifest.name).size(15).color(style::TEXT_PRIMARY),
                    text(type_badge).size(11).color(style::TEXT_MUTED),
                ]
                .spacing(2)
                .width(Fill),
                status_pill,
            ]
            .align_y(Alignment::Center),
            text(&entry.manifest.description)
                .size(11)
                .color(style::TEXT_SECONDARY),
        ]
        .spacing(10),
    )
    .padding(0)
    .style(|_, _| button::Style {
        text_color: style::TEXT_PRIMARY,
        ..button::Style::default()
    })
    .on_press(Message::SelectWallpaper(id_sel))
    .width(Fill);

    container(
        column![
            select_btn,
            row![
                action_btn,
                button(text("Effects").size(12))
                    .style(style::secondary_button)
                    .on_press(Message::OpenEffects(id_edit)),
                Space::new().width(Fill),
                button(text("Folder").size(11))
                    .style(style::secondary_button)
                    .on_press(Message::OpenFolder(PathBuf::from(&entry.dir_path))),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        ]
        .spacing(10),
    )
    .padding(12)
    .width(Fill)
    .style(if selected || entry.is_current {
        style::active_card_surface
    } else {
        style::card_surface
    })
    .into()
}

fn view_presets_tab(state: &WallperUi) -> Element<'_, Message> {
    let Some(entry) = selected_entry(state) else {
        return container(text("No wallpaper selected.").size(14).color(style::TEXT_SECONDARY))
            .into();
    };

    let hero = view_hero_card(state, entry);
    let mut controls_col = column![].spacing(10);

    // Quick curated presets for built-in showcase wallpapers
    let quick_presets: Vec<(&str, Vec<(String, ParamValue)>)> = match entry.manifest.id.as_str() {
        "glass-rain" => vec![
            (
                "Heavy Storm",
                vec![
                    ("precipitation".to_string(), ParamValue::Float(0.95)),
                    ("window_droplet_interact".to_string(), ParamValue::Bool(true)),
                    ("window_top_pooling".to_string(), ParamValue::Bool(true)),
                    ("window_pool_amount".to_string(), ParamValue::Float(0.90)),
                    ("cursor_wipe".to_string(), ParamValue::Float(0.80)),
                    ("recondense_speed".to_string(), ParamValue::Float(0.32)),
                    ("frost_intensity".to_string(), ParamValue::Float(0.82)),
                ],
            ),
            (
                "Light Drizzle",
                vec![
                    ("precipitation".to_string(), ParamValue::Float(0.40)),
                    ("window_droplet_interact".to_string(), ParamValue::Bool(true)),
                    ("window_top_pooling".to_string(), ParamValue::Bool(false)),
                    ("window_pool_amount".to_string(), ParamValue::Float(0.55)),
                    ("cursor_wipe".to_string(), ParamValue::Float(0.75)),
                    ("recondense_speed".to_string(), ParamValue::Float(0.18)),
                    ("frost_intensity".to_string(), ParamValue::Float(0.60)),
                ],
            ),
            (
                "Crystal Clear",
                vec![
                    ("precipitation".to_string(), ParamValue::Float(0.18)),
                    ("window_droplet_interact".to_string(), ParamValue::Bool(false)),
                    ("window_top_pooling".to_string(), ParamValue::Bool(false)),
                    ("window_pool_amount".to_string(), ParamValue::Float(0.25)),
                    ("cursor_wipe".to_string(), ParamValue::Float(0.85)),
                    ("recondense_speed".to_string(), ParamValue::Float(0.06)),
                    ("frost_intensity".to_string(), ParamValue::Float(0.24)),
                ],
            ),
        ],
        "lofi-room" => vec![
            (
                "Auto (Time)",
                vec![
                    ("mood".to_string(), ParamValue::Text("auto".to_string())),
                    ("curtains_open".to_string(), ParamValue::Bool(true)),
                    ("desk_lamp".to_string(), ParamValue::Bool(true)),
                    ("shelf_led".to_string(), ParamValue::Text("auto".to_string())),
                    ("screen_display".to_string(), ParamValue::Text("clock_and_music".to_string())),
                    ("cozy_glow".to_string(), ParamValue::Float(0.82)),
                ],
            ),
            (
                "Daylight",
                vec![
                    ("mood".to_string(), ParamValue::Text("day".to_string())),
                    ("curtains_open".to_string(), ParamValue::Bool(true)),
                    ("desk_lamp".to_string(), ParamValue::Bool(false)),
                    ("shelf_led".to_string(), ParamValue::Text("off".to_string())),
                    ("screen_display".to_string(), ParamValue::Text("clock_and_music".to_string())),
                    ("cozy_glow".to_string(), ParamValue::Float(0.85)),
                ],
            ),
            (
                "Golden Sunset",
                vec![
                    ("mood".to_string(), ParamValue::Text("golden_hour".to_string())),
                    ("curtains_open".to_string(), ParamValue::Bool(true)),
                    ("desk_lamp".to_string(), ParamValue::Bool(true)),
                    ("shelf_led".to_string(), ParamValue::Text("auto".to_string())),
                    ("screen_display".to_string(), ParamValue::Text("clock_and_music".to_string())),
                    ("cozy_glow".to_string(), ParamValue::Float(0.82)),
                ],
            ),
            (
                "Rainy Evening",
                vec![
                    ("mood".to_string(), ParamValue::Text("rainy_twilight".to_string())),
                    ("curtains_open".to_string(), ParamValue::Bool(true)),
                    ("desk_lamp".to_string(), ParamValue::Bool(true)),
                    ("shelf_led".to_string(), ParamValue::Text("auto".to_string())),
                    ("screen_display".to_string(), ParamValue::Text("clock_and_music".to_string())),
                    ("cozy_glow".to_string(), ParamValue::Float(0.75)),
                ],
            ),
            (
                "Midnight Moon",
                vec![
                    ("mood".to_string(), ParamValue::Text("midnight_neon".to_string())),
                    ("curtains_open".to_string(), ParamValue::Bool(true)),
                    ("desk_lamp".to_string(), ParamValue::Bool(true)),
                    ("shelf_led".to_string(), ParamValue::Text("auto".to_string())),
                    ("screen_display".to_string(), ParamValue::Text("clock_and_music".to_string())),
                    ("cozy_glow".to_string(), ParamValue::Float(0.88)),
                ],
            ),
            (
                "Lights Out",
                vec![
                    ("mood".to_string(), ParamValue::Text("off".to_string())),
                    ("curtains_open".to_string(), ParamValue::Bool(false)),
                    ("desk_lamp".to_string(), ParamValue::Bool(false)),
                    ("shelf_led".to_string(), ParamValue::Text("off".to_string())),
                    ("screen_display".to_string(), ParamValue::Text("off".to_string())),
                ],
            ),
        ],
        "lakeside-cabin" => vec![
            (
                "Sunset Dusk",
                vec![
                    ("atmosphere".to_string(), ParamValue::Text("sunset_twilight".to_string())),
                    ("sky_body_shape".to_string(), ParamValue::Text("auto".to_string())),
                    ("water_ripples".to_string(), ParamValue::Float(0.78)),
                    ("skip_stones".to_string(), ParamValue::Bool(true)),
                    ("campfire_intensity".to_string(), ParamValue::Float(0.85)),
                    ("fireflies".to_string(), ParamValue::Float(0.70)),
                    ("cabin_lights".to_string(), ParamValue::Bool(true)),
                    ("dock_lantern".to_string(), ParamValue::Bool(true)),
                ],
            ),
            (
                "Midnight Moon",
                vec![
                    ("atmosphere".to_string(), ParamValue::Text("midnight_starlight".to_string())),
                    ("sky_body_shape".to_string(), ParamValue::Text("auto".to_string())),
                    ("water_ripples".to_string(), ParamValue::Float(0.85)),
                    ("skip_stones".to_string(), ParamValue::Bool(true)),
                    ("campfire_intensity".to_string(), ParamValue::Float(0.95)),
                    ("fireflies".to_string(), ParamValue::Float(0.92)),
                    ("cabin_lights".to_string(), ParamValue::Bool(true)),
                    ("dock_lantern".to_string(), ParamValue::Bool(true)),
                ],
            ),
            (
                "Golden Firelight",
                vec![
                    ("atmosphere".to_string(), ParamValue::Text("amber_glow".to_string())),
                    ("sky_body_shape".to_string(), ParamValue::Text("auto".to_string())),
                    ("water_ripples".to_string(), ParamValue::Float(0.72)),
                    ("campfire_intensity".to_string(), ParamValue::Float(1.0)),
                    ("fireflies".to_string(), ParamValue::Float(0.85)),
                    ("cabin_lights".to_string(), ParamValue::Bool(true)),
                    ("dock_lantern".to_string(), ParamValue::Bool(true)),
                ],
            ),
            (
                "Morning Mist",
                vec![
                    ("atmosphere".to_string(), ParamValue::Text("morning_mist".to_string())),
                    ("sky_body_shape".to_string(), ParamValue::Text("auto".to_string())),
                    ("water_ripples".to_string(), ParamValue::Float(0.65)),
                    ("campfire_intensity".to_string(), ParamValue::Float(0.25)),
                    ("chimney_smoke".to_string(), ParamValue::Float(0.90)),
                    ("fireflies".to_string(), ParamValue::Float(0.15)),
                    ("cabin_lights".to_string(), ParamValue::Bool(false)),
                    ("dock_lantern".to_string(), ParamValue::Bool(false)),
                ],
            ),
        ],
        "cloud-smoke" => vec![
            (
                "Auto (Day / Night)",
                vec![
                    ("atmosphere".to_string(), ParamValue::Text("auto".to_string())),
                    ("cloud_density".to_string(), ParamValue::Float(0.74)),
                    ("wind_speed".to_string(), ParamValue::Float(0.36)),
                    ("split_force".to_string(), ParamValue::Float(0.78)),
                    ("merge_cohesion".to_string(), ParamValue::Float(0.64)),
                    ("sunbeams".to_string(), ParamValue::Float(0.68)),
                ],
            ),
            (
                "Golden Hour Sky",
                vec![
                    ("atmosphere".to_string(), ParamValue::Text("sunset_glow".to_string())),
                    ("cloud_density".to_string(), ParamValue::Float(0.76)),
                    ("wind_speed".to_string(), ParamValue::Float(0.36)),
                    ("split_force".to_string(), ParamValue::Float(0.78)),
                    ("merge_cohesion".to_string(), ParamValue::Float(0.64)),
                    ("sunbeams".to_string(), ParamValue::Float(0.75)),
                ],
            ),
            (
                "Sapphire Day Sky",
                vec![
                    ("atmosphere".to_string(), ParamValue::Text("crisp_day".to_string())),
                    ("cloud_density".to_string(), ParamValue::Float(0.70)),
                    ("wind_speed".to_string(), ParamValue::Float(0.42)),
                    ("split_force".to_string(), ParamValue::Float(0.82)),
                    ("merge_cohesion".to_string(), ParamValue::Float(0.60)),
                    ("sunbeams".to_string(), ParamValue::Float(0.65)),
                ],
            ),
            (
                "Twilight & Stars",
                vec![
                    ("atmosphere".to_string(), ParamValue::Text("twilight_stars".to_string())),
                    ("cloud_density".to_string(), ParamValue::Float(0.68)),
                    ("wind_speed".to_string(), ParamValue::Float(0.30)),
                    ("split_force".to_string(), ParamValue::Float(0.85)),
                    ("merge_cohesion".to_string(), ParamValue::Float(0.58)),
                    ("sunbeams".to_string(), ParamValue::Float(0.72)),
                ],
            ),
            (
                "Midnight Smoke",
                vec![
                    ("atmosphere".to_string(), ParamValue::Text("moonlit_night".to_string())),
                    ("cloud_density".to_string(), ParamValue::Float(0.78)),
                    ("wind_speed".to_string(), ParamValue::Float(0.44)),
                    ("split_force".to_string(), ParamValue::Float(0.80)),
                    ("merge_cohesion".to_string(), ParamValue::Float(0.68)),
                    ("sunbeams".to_string(), ParamValue::Float(0.60)),
                ],
            ),
            (
                "Rose & Lavender Sky",
                vec![
                    ("atmosphere".to_string(), ParamValue::Text("pastel_aurora".to_string())),
                    ("cloud_density".to_string(), ParamValue::Float(0.72)),
                    ("wind_speed".to_string(), ParamValue::Float(0.34)),
                    ("split_force".to_string(), ParamValue::Float(0.76)),
                    ("merge_cohesion".to_string(), ParamValue::Float(0.66)),
                    ("sunbeams".to_string(), ParamValue::Float(0.74)),
                ],
            ),
        ],
        _ => Vec::new(),
    };

    if !quick_presets.is_empty() {
        let mut preset_row = row![].spacing(8);
        for (label, vals) in quick_presets {
            preset_row = preset_row.push(
                button(text(label).size(12))
                    .style(style::secondary_button)
                    .on_press(Message::ApplyPreset(vals)),
            );
        }
        preset_row = preset_row.push(Space::new().width(Fill)).push(
            button(text("Reset").size(12))
                .style(style::secondary_button)
                .on_press(Message::ResetDefaults),
        );

        controls_col = controls_col.push(
            container(
                column![
                    text("Quick Mood Presets").size(13).color(style::TEXT_SECONDARY),
                    preset_row,
                ]
                .spacing(8),
            )
            .padding(14)
            .width(Fill)
            .style(style::card_surface),
        );
    }

    for ctrl in entry.manifest.controls.iter().take(5) {
        controls_col = controls_col.push(view_control_row(state, ctrl));
    }

    column![
        text("Presets").size(24).color(style::TEXT_PRIMARY),
        hero,
        scrollable(controls_col).height(Fill),
    ]
    .spacing(12)
    .height(Fill)
    .into()
}

fn view_effects_tab(state: &WallperUi) -> Element<'_, Message> {
    let Some(entry) = selected_entry(state) else {
        return container(text("No wallpaper selected.").size(14).color(style::TEXT_SECONDARY))
            .into();
    };

    let hero = view_hero_card(state, entry);
    let mut list = column![].spacing(10);

    if entry.manifest.controls.is_empty() {
        list = list.push(
            container(
                text("This wallpaper does not expose configurable controls.")
                    .size(13)
                    .color(style::TEXT_SECONDARY),
            )
            .padding(16)
            .width(Fill)
            .style(style::card_surface),
        );
    } else {
        for ctrl in &entry.manifest.controls {
            list = list.push(view_control_row(state, ctrl));
        }
    }

    column![
        row![
            text("Effects & Controls").size(24).color(style::TEXT_PRIMARY),
            Space::new().width(Fill),
            button(text("Reset Defaults").size(12))
                .style(style::secondary_button)
                .on_press(Message::ResetDefaults),
        ]
        .align_y(Alignment::Center),
        hero,
        scrollable(list).height(Fill),
    ]
    .spacing(12)
    .height(Fill)
    .into()
}

fn view_hero_card<'a>(state: &'a WallperUi, entry: &'a CatalogEntry) -> Element<'a, Message> {
    let preview: Element<'a, Message> = if PathBuf::from(&entry.preview_path).is_file() {
        image(image::Handle::from_path(&entry.preview_path))
            .width(260)
            .height(146)
            .content_fit(ContentFit::Cover)
            .border_radius(8)
            .into()
    } else {
        container(text("Preview").size(12).color(style::TEXT_MUTED))
            .width(260)
            .height(146)
            .center_x(260)
            .center_y(146)
            .style(style::main_surface)
            .into()
    };

    let is_paused = state
        .snapshot
        .as_ref()
        .and_then(|s| s.health.as_ref())
        .map(|h| h.paused)
        .unwrap_or(false);
    let dot_col = if entry.is_current {
        if is_paused {
            style::AMBER
        } else {
            style::EMERALD
        }
    } else {
        style::TEXT_MUTED
    };

    let apply_btn = if entry.is_current {
        button(text("Stop Live").size(12))
            .style(style::danger_button)
            .on_press(Message::StopClicked)
    } else {
        button(text("Apply to Desktop").size(12))
            .style(style::primary_button)
            .on_press(Message::ApplyClicked(entry.manifest.id.clone()))
    };

    container(
        row![
            preview,
            column![
                row![
                    text(&entry.manifest.name).size(18).color(style::TEXT_PRIMARY),
                    Space::new().width(Fill),
                    container(Space::new().width(10).height(10))
                        .style(style::pill_badge(dot_col, dot_col)),
                ]
                .align_y(Alignment::Center),
                text(&entry.manifest.description)
                    .size(12)
                    .color(style::TEXT_SECONDARY),
                Space::new().height(Fill),
                row![
                    apply_btn,
                    button(text("All Wallpapers").size(12))
                        .style(style::secondary_button)
                        .on_press(Message::SelectTab(NavTab::Wallpapers)),
                    button(text("Open Folder").size(12))
                        .style(style::secondary_button)
                        .on_press(Message::OpenFolder(PathBuf::from(&entry.dir_path))),
                ]
                .spacing(8),
            ]
            .spacing(8)
            .width(Fill)
            .height(146),
        ]
        .spacing(16)
        .align_y(Alignment::Center),
    )
    .padding(14)
    .width(Fill)
    .style(style::card_surface)
    .into()
}

fn view_control_row<'a>(
    state: &'a WallperUi,
    ctrl: &'a wallper_shared::manifest::ControlDef,
) -> Element<'a, Message> {
    let current = state.editing_params.get(&ctrl.id);

    let body: Element<'a, Message> = match ctrl.kind {
        ControlKind::Slider => {
            let min = ctrl.min.unwrap_or(0.0);
            let max = ctrl.max.unwrap_or(1.0);
            let step = ctrl.step.unwrap_or(0.01);
            let val = current
                .and_then(|v| v.as_f32())
                .unwrap_or_else(|| ctrl.default.as_f64().unwrap_or(0.5) as f32)
                .clamp(min, max);
            let key = ctrl.id.clone();
            let val_text = format!("{:.2}", val);

            column![
                row![
                    text(&ctrl.label).size(14).color(style::TEXT_PRIMARY),
                    Space::new().width(Fill),
                    text(val_text).size(13).color(style::ACCENT_HOVER),
                ]
                .align_y(Alignment::Center),
                slider(min..=max, val, move |v| Message::SliderChanged(key.clone(), v))
                    .step(step)
                    .on_release(Message::SliderReleased)
                    .style(style::fluent_slider),
            ]
            .spacing(8)
            .into()
        }
        ControlKind::Toggle => {
            let val = current
                .and_then(|v| v.as_bool())
                .unwrap_or_else(|| ctrl.default.as_bool().unwrap_or(false));
            let key = ctrl.id.clone();

            row![
                text(&ctrl.label).size(14).color(style::TEXT_PRIMARY),
                Space::new().width(Fill),
                toggler(val)
                    .label(if val { "ON" } else { "OFF" })
                    .on_toggle(move |b| Message::ToggleChanged(key.clone(), b))
                    .style(style::fluent_toggler),
            ]
            .align_y(Alignment::Center)
            .into()
        }
        ControlKind::Select => {
            let active_val = current
                .and_then(|v| v.as_str())
                .or_else(|| ctrl.default.as_str())
                .unwrap_or("");
            let active_label = ctrl
                .options
                .iter()
                .find(|o| o.value == active_val)
                .map(|o| o.label.as_str())
                .unwrap_or(active_val);

            let mut pills_rows = column![].spacing(8);
            for chunk in ctrl.options.chunks(5) {
                let mut pills = row![].spacing(8);
                for opt in chunk {
                    let selected = opt.value == active_val;
                    let key = ctrl.id.clone();
                    let val = opt.value.clone();
                    pills = pills.push(
                        button(text(&opt.label).size(12))
                            .style(style::option_pill(selected))
                            .on_press(Message::SelectChanged(key, val)),
                    );
                }
                pills_rows = pills_rows.push(pills);
            }

            column![
                row![
                    text(&ctrl.label).size(14).color(style::TEXT_PRIMARY),
                    Space::new().width(Fill),
                    text(active_label).size(12).color(style::ACCENT_HOVER),
                ]
                .align_y(Alignment::Center),
                pills_rows,
            ]
            .spacing(10)
            .into()
        }
        ControlKind::Color => {
            let hex = current
                .and_then(|v| v.as_str())
                .or_else(|| ctrl.default.as_str())
                .unwrap_or("#4ea1ff");
            let key = ctrl.id.clone();

            row![
                text(&ctrl.label).size(14).color(style::TEXT_PRIMARY),
                Space::new().width(Fill),
                text_input("#rrggbb", hex)
                    .on_input(move |s| Message::ColorChanged(key.clone(), s))
                    .width(120)
                    .padding(6)
                    .style(style::dark_input),
            ]
            .align_y(Alignment::Center)
            .into()
        }
    };

    container(body)
        .padding([12, 16])
        .width(Fill)
        .style(style::card_surface)
        .into()
}

fn view_settings_tab(state: &WallperUi) -> Element<'_, Message> {
    let health = state.snapshot.as_ref().and_then(|s| s.health.as_ref());
    let wallpapers_dir = state
        .snapshot
        .as_ref()
        .map(|s| PathBuf::from(&s.catalog.wallpapers_dir))
        .unwrap_or_else(wallper_shared::paths::resolve_wallpapers_dir);

    let daemon_card = if let Some(h) = health {
        container(
            column![
                text("wallper-core Daemon Telemetry").size(15).color(style::TEXT_PRIMARY),
                row![
                    metric_box("Private WS", &format!("{:.2} MB", h.memory.private_working_set_mb)),
                    metric_box("Working Set", &format!("{:.2} MB", h.memory.working_set_mb)),
                    metric_box("Commit", &format!("{:.2} MB", h.memory.private_bytes_mb)),
                    metric_box("Render Rate", &format!("{:.1} FPS", h.fps)),
                ]
                .spacing(10),
                text(format!(
                    "PID: {} · Tracked Windows: {} · Pause Reason: {}",
                    h.pid,
                    h.window_count,
                    h.pause_reason.as_deref().unwrap_or("none")
                ))
                .size(12)
                .color(style::TEXT_SECONDARY),
            ]
            .spacing(10),
        )
        .padding(16)
        .width(Fill)
        .style(style::card_surface)
    } else {
        container(
            text("wallper-core is currently offline.")
                .size(13)
                .color(style::TEXT_SECONDARY),
        )
        .padding(16)
        .width(Fill)
        .style(style::card_surface)
    };

    let mode_desc = match state.pause_mode {
        PauseMode::AlwaysActive => "Wallpaper keeps animating even when open apps cover the desktop.",
        PauseMode::Maximized => "Pauses only when a maximized or fullscreen window covers the screen.",
        PauseMode::AnyWindow => "Stops rendering whenever any normal window is open; resumes on desktop view.",
    };

    let perf_card = container(
        column![
            text("Performance & Window Behavior").size(15).color(style::TEXT_PRIMARY),
            row![
                text("Wallpaper Frame Rate").size(13).color(style::TEXT_PRIMARY),
                Space::new().width(Fill),
                button(text("−").size(12))
                    .style(style::secondary_button)
                    .on_press(Message::StepFps(-1.0)),
                text(format!("{:.0} FPS", state.target_fps))
                    .size(13)
                    .color(style::ACCENT_HOVER),
                button(text("+").size(12))
                    .style(style::secondary_button)
                    .on_press(Message::StepFps(1.0)),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            slider(1.0_f32..=60.0_f32, state.target_fps, Message::TargetFpsChanged)
                .step(1.0_f32)
                .on_release(Message::TargetFpsReleased)
                .style(style::fluent_slider),
            row![
                button(text("1 FPS").size(11))
                    .style(style::option_pill((state.target_fps - 1.0).abs() < 0.5))
                    .on_press(Message::SetTargetFpsPreset(1.0)),
                button(text("3 FPS").size(11))
                    .style(style::option_pill((state.target_fps - 3.0).abs() < 0.5))
                    .on_press(Message::SetTargetFpsPreset(3.0)),
                button(text("5 FPS").size(11))
                    .style(style::option_pill((state.target_fps - 5.0).abs() < 0.5))
                    .on_press(Message::SetTargetFpsPreset(5.0)),
                button(text("6 FPS").size(11))
                    .style(style::option_pill((state.target_fps - 6.0).abs() < 0.5))
                    .on_press(Message::SetTargetFpsPreset(6.0)),
                button(text("8 FPS").size(11))
                    .style(style::option_pill((state.target_fps - 8.0).abs() < 0.5))
                    .on_press(Message::SetTargetFpsPreset(8.0)),
                button(text("15 FPS").size(11))
                    .style(style::option_pill((state.target_fps - 15.0).abs() < 0.5))
                    .on_press(Message::SetTargetFpsPreset(15.0)),
                button(text("30 FPS").size(11))
                    .style(style::option_pill((state.target_fps - 30.0).abs() < 0.5))
                    .on_press(Message::SetTargetFpsPreset(30.0)),
                button(text("60 FPS").size(11))
                    .style(style::option_pill((state.target_fps - 60.0).abs() < 0.5))
                    .on_press(Message::SetTargetFpsPreset(60.0)),
            ]
            .spacing(6),
            Space::new().height(4),
            text("Window Activity Mode").size(13).color(style::TEXT_PRIMARY),
            row![
                button(text("Keep Always Active").size(12))
                    .style(style::option_pill(state.pause_mode == PauseMode::AlwaysActive))
                    .on_press(Message::PauseModeChanged(PauseMode::AlwaysActive)),
                button(text("Pause on Maximized").size(12))
                    .style(style::option_pill(state.pause_mode == PauseMode::Maximized))
                    .on_press(Message::PauseModeChanged(PauseMode::Maximized)),
                button(text("Pause on Any Window").size(12))
                    .style(style::option_pill(state.pause_mode == PauseMode::AnyWindow))
                    .on_press(Message::PauseModeChanged(PauseMode::AnyWindow)),
            ]
            .spacing(8),
            text(mode_desc).size(11).color(style::TEXT_MUTED),
            Space::new().height(4),
            text("3D Scene Camera Movement").size(13).color(style::TEXT_PRIMARY),
            row![
                button(text("Mouse Parallax").size(12))
                    .style(style::option_pill(!state.static_camera))
                    .on_press(Message::StaticCameraChanged(false)),
                button(text("Stop Camera (Static)").size(12))
                    .style(style::option_pill(state.static_camera))
                    .on_press(Message::StaticCameraChanged(true)),
            ]
            .spacing(8),
            text(if state.static_camera {
                "Camera locked completely still — desktop mouse movement will not pan interactive 3D rooms."
            } else {
                "Subtle gentle camera parallax follows your desktop cursor."
            })
            .size(11)
            .color(style::TEXT_MUTED),
        ]
        .spacing(10),
    )
    .padding(16)
    .width(Fill)
    .style(style::card_surface);

    let paths_card = container(
        column![
            text("Paths & Lifecycle").size(15).color(style::TEXT_PRIMARY),
            text(format!("Wallpapers: {}", wallpapers_dir.display()))
                .size(12)
                .color(style::TEXT_SECONDARY),
            text(format!("Data & Discovery: {}", local_data_dir().display()))
                .size(12)
                .color(style::TEXT_SECONDARY),
            text("Closing this window terminates wallper-ui.exe completely (0 MB residual UI RAM) while wallper-core keeps running in the system tray.")
                .size(12)
                .color(style::TEXT_MUTED),
            row![
                column![
                    text("Start with Windows").size(13).color(style::TEXT_PRIMARY),
                    text("Launches wallper-core silently in the system tray when you sign in to Windows.")
                        .size(11)
                        .color(style::TEXT_MUTED),
                ]
                .spacing(2)
                .width(Fill),
                toggler(state.autostart_enabled)
                    .on_toggle(Message::AutoStartToggled)
                    .style(style::fluent_toggler),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
            row![
                button(text("Open Wallpapers Folder").size(12))
                    .style(style::secondary_button)
                    .on_press(Message::OpenFolder(wallpapers_dir)),
                button(text("Open Data Folder").size(12))
                    .style(style::secondary_button)
                    .on_press(Message::OpenFolder(local_data_dir())),
                button(text("Reload Catalog").size(12))
                    .style(style::secondary_button)
                    .on_press(Message::ReloadClicked),
            ]
            .spacing(8),
        ]
        .spacing(10),
    )
    .padding(16)
    .width(Fill)
    .style(style::card_surface);

    column![
        text("Settings").size(24).color(style::TEXT_PRIMARY),
        scrollable(column![daemon_card, perf_card, paths_card].spacing(12)).height(Fill),
    ]
    .spacing(12)
    .height(Fill)
    .into()
}

fn metric_box<'a>(label: &'a str, value: &str) -> Element<'a, Message> {
    container(
        column![
            text(label).size(11).color(style::TEXT_MUTED),
            text(value.to_string()).size(16).color(style::TEXT_PRIMARY),
        ]
        .spacing(3),
    )
    .padding([10, 12])
    .width(Fill)
    .style(style::main_surface)
    .into()
}

fn view_status_bar(state: &WallperUi) -> Element<'_, Message> {
    let color = if state.status_is_error {
        style::DANGER
    } else {
        style::TEXT_SECONDARY
    };
    row![text(&state.status_banner).size(11).color(color)]
        .align_y(Alignment::Center)
        .into()
}
