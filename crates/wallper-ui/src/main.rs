#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod client;
mod discover;
mod scaffold;
mod style;
mod updater;

use client::{
    DaemonSnapshot, apply_wallpaper, ensure_core_running, fetch_snapshot, offline_snapshot,
    reload_catalog, set_paused, stop_wallpaper, update_params, update_settings,
};
use iced::font::Weight;
use iced::widget::{
    Space, button, column, container, image, row, scrollable, slider, text, text_input, toggler,
};
use iced::{Alignment, ContentFit, Element, Fill, Font, Subscription, Task, time};
use scaffold::create_starter_wallpaper;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};
use wallper_shared::catalog::PauseMode;
use wallper_shared::ipc::CatalogEntry;
use wallper_shared::manifest::{ControlKind, ParamValue, WallpaperType, default_params};
use wallper_shared::paths::local_data_dir;

const WINDOW_TITLE: &str = "Wallper — Interactive Wallpaper Studio";
const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const SCROLL_PAD: iced::Padding = iced::Padding {
    top: 0.0,
    right: 14.0,
    bottom: 8.0,
    left: 0.0,
};

const GEIST_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/Geist-Regular.ttf");
const GEIST_MEDIUM: &[u8] = include_bytes!("../../../assets/fonts/Geist-Medium.ttf");
const GEIST_SEMIBOLD: &[u8] = include_bytes!("../../../assets/fonts/Geist-SemiBold.ttf");
const GEIST_MONO: &[u8] = include_bytes!("../../../assets/fonts/GeistMono-Regular.ttf");

const FONT_REGULAR: Font = Font::with_name("Geist");
const FONT_MEDIUM: Font = Font {
    weight: Weight::Medium,
    ..Font::with_name("Geist")
};
const FONT_SEMIBOLD: Font = Font {
    weight: Weight::Semibold,
    ..Font::with_name("Geist")
};
const FONT_MONO: Font = Font::with_name("Geist Mono");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NavTab {
    Wallpapers,
    Discover,
    Customize,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LibraryFilter {
    All,
    Native,
    Web,
}

#[derive(Debug, Clone)]
enum Message {
    Tick,
    BootCompleted(DaemonSnapshot),
    SnapshotLoaded(DaemonSnapshot),
    SelectTab(NavTab),
    SearchChanged(String),
    FilterChanged(LibraryFilter),
    DiscoverSearchChanged(String),
    DiscoverFilterChanged(LibraryFilter),
    DiscoverRefresh,
    DiscoverCatalogLoaded(Result<Vec<discover::RemoteWallpaper>, String>),
    DiscoverPreviewsLoaded(HashMap<String, PathBuf>),
    DownloadPack(discover::RemoteWallpaper),
    PackDownloaded(String, Result<PathBuf, String>),
    DeletePack(String),
    PackDeleted(String, Result<(), String>),
    SelectWallpaper(String),
    OpenCustomize(String),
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
    CheckForUpdates(bool),
    UpdateCheckFinished(bool, Result<Option<updater::UpdateInfo>, String>),
    InstallUpdateClicked,
    UpdateDownloadFinished(Result<PathBuf, String>),
    DismissUpdateBanner,
    OpenReleasePage(String),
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
    logo_handle: Option<image::Handle>,
    snapshot: Option<DaemonSnapshot>,
    selected_id: Option<String>,
    search_query: String,
    library_filter: LibraryFilter,
    discover_search: String,
    discover_filter: LibraryFilter,
    discover_items: Vec<discover::RemoteWallpaper>,
    discover_previews: HashMap<String, PathBuf>,
    discover_loading: bool,
    discover_loaded_once: bool,
    discover_error: Option<String>,
    downloading_ids: HashSet<String>,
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
    update_phase: updater::UpdatePhase,
    update_info: Option<updater::UpdateInfo>,
    update_error: Option<String>,
    update_dismissed: bool,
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

fn load_logo_rgba() -> Option<(Vec<u8>, u32, u32)> {
    let bytes = include_bytes!("../../../assets/wallper_64.png");
    let decoded = ::image::load_from_memory(bytes).ok()?.to_rgba8();
    let (w, h) = decoded.dimensions();
    Some((decoded.into_raw(), w, h))
}

fn load_window_icon() -> Option<iced::window::Icon> {
    let (raw, w, h) = load_logo_rgba()?;
    iced::window::icon::from_rgba(raw, w, h).ok()
}

fn load_logo_handle() -> Option<image::Handle> {
    let (raw, w, h) = load_logo_rgba()?;
    Some(image::Handle::from_rgba(w, h, raw))
}

fn main() -> iced::Result {
    if focus_existing_ui_if_running() {
        return Ok(());
    }

    iced::application(boot, update, view)
        .title(|_: &WallperUi| WINDOW_TITLE.to_string())
        .theme(|_: &WallperUi| style::app_theme())
        .default_font(FONT_REGULAR)
        .font(GEIST_REGULAR)
        .font(GEIST_MEDIUM)
        .font(GEIST_SEMIBOLD)
        .font(GEIST_MONO)
        .window(iced::window::Settings {
            size: iced::Size::new(1060.0, 720.0),
            min_size: Some(iced::Size::new(860.0, 580.0)),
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
        NavTab::Customize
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
        logo_handle: load_logo_handle(),
        snapshot: Some(initial_snap),
        selected_id,
        search_query: String::new(),
        library_filter: LibraryFilter::All,
        discover_search: String::new(),
        discover_filter: LibraryFilter::All,
        discover_items: Vec::new(),
        discover_previews: HashMap::new(),
        discover_loading: false,
        discover_loaded_once: false,
        discover_error: None,
        downloading_ids: HashSet::new(),
        editing_params,
        edit_generation: 0,
        last_user_edit: Instant::now() - Duration::from_secs(10),
        pending_param_sync: false,
        last_param_push: Instant::now() - Duration::from_secs(1),
        sync_in_flight: false,
        target_fps: 15.0,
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
        update_phase: updater::UpdatePhase::Idle,
        update_info: None,
        update_error: None,
        update_dismissed: false,
    };

    let boot_task = Task::perform(
        run_blocking(|| {
            let _ = ensure_core_running();
            fetch_snapshot()
        }),
        Message::BootCompleted,
    );

    // Silent background check against GitHub Releases (never blocks launch).
    let update_task = if cfg!(debug_assertions) {
        Task::none()
    } else {
        Task::perform(
            run_blocking(|| {
                std::thread::sleep(Duration::from_millis(2500));
                updater::check_for_update()
            }),
            |res| Message::UpdateCheckFinished(false, res),
        )
    };

    (state, Task::batch([boot_task, update_task]))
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

    if !state.pending_fps_sync && state.last_settings_edit.elapsed() >= Duration::from_millis(2200)
    {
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
            "Offline preview — core daemon not running".to_string()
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
            if state.pending_fps_sync
                && state.last_settings_edit.elapsed() >= Duration::from_millis(90)
            {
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
            if tab == NavTab::Discover && !state.discover_loaded_once && !state.discover_loading {
                if let Some(cached) = discover::load_cached_catalog() {
                    state.discover_previews = discover::load_cached_previews(&cached);
                    state.discover_items = cached;
                }
                state.discover_loading = true;
                state.discover_error = None;
                return Task::perform(
                    run_blocking(discover::fetch_remote_catalog),
                    Message::DiscoverCatalogLoaded,
                );
            }
            Task::none()
        }
        Message::SearchChanged(q) => {
            state.search_query = q;
            Task::none()
        }
        Message::FilterChanged(filter) => {
            state.library_filter = filter;
            Task::none()
        }
        Message::DiscoverSearchChanged(q) => {
            state.discover_search = q;
            Task::none()
        }
        Message::DiscoverFilterChanged(filter) => {
            state.discover_filter = filter;
            Task::none()
        }
        Message::DiscoverRefresh => {
            state.discover_loading = true;
            state.discover_error = None;
            state.status_banner = "Refreshing Discover catalog...".to_string();
            state.status_is_error = false;
            Task::perform(
                run_blocking(discover::fetch_remote_catalog),
                Message::DiscoverCatalogLoaded,
            )
        }
        Message::DiscoverCatalogLoaded(res) => {
            state.discover_loading = false;
            state.discover_loaded_once = true;
            match res {
                Ok(list) => {
                    let count = list.len();
                    state.discover_previews = discover::load_cached_previews(&list);
                    state.discover_items = list.clone();
                    state.discover_error = None;
                    state.status_banner = format!("Loaded {count} wallpapers from wallper-packs");
                    state.status_is_error = false;
                    // Fetch any missing remote previews in the background so cards show immediately.
                    return Task::perform(
                        run_blocking(move || discover::cache_previews(&list)),
                        Message::DiscoverPreviewsLoaded,
                    );
                }
                Err(err) => {
                    state.discover_error = Some(err.clone());
                    state.status_banner = err;
                    state.status_is_error = true;
                }
            }
            Task::none()
        }
        Message::DiscoverPreviewsLoaded(previews) => {
            for (id, path) in previews {
                state.discover_previews.insert(id, path);
            }
            Task::none()
        }
        Message::DownloadPack(item) => {
            let id = item.id.clone();
            let name = item.name.clone();
            state.downloading_ids.insert(id.clone());
            state.status_banner = format!("Downloading '{name}'...");
            state.status_is_error = false;
            Task::perform(
                run_blocking(move || discover::install_pack(&item)),
                move |res| Message::PackDownloaded(id, res),
            )
        }
        Message::PackDownloaded(id, res) => {
            state.downloading_ids.remove(&id);
            match res {
                Ok(_) => {
                    state.status_banner = format!("Installed '{id}' — now in Library");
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
        Message::DeletePack(id) => {
            let is_active = state
                .snapshot
                .as_ref()
                .and_then(|s| s.catalog.active_id.as_deref())
                == Some(id.as_str());
            let id_copy = id.clone();
            state.status_banner = format!("Removing '{id}'...");
            state.status_is_error = false;
            Task::perform(
                run_blocking(move || {
                    if is_active {
                        let _ = stop_wallpaper();
                    }
                    discover::delete_pack(&id_copy)
                }),
                move |res| Message::PackDeleted(id, res),
            )
        }
        Message::PackDeleted(id, res) => {
            match res {
                Ok(()) => {
                    state.status_banner = format!("Removed downloaded pack '{id}'");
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
        Message::OpenCustomize(id) => {
            state.selected_id = Some(id.clone());
            state.tab = NavTab::Customize;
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
        Message::CheckForUpdates(manual) => {
            state.update_phase = updater::UpdatePhase::Checking;
            state.update_error = None;
            if manual {
                state.update_dismissed = false;
                state.status_banner = "Checking for updates...".to_string();
                state.status_is_error = false;
            }
            Task::perform(
                run_blocking(updater::check_for_update),
                move |res| Message::UpdateCheckFinished(manual, res),
            )
        }
        Message::UpdateCheckFinished(manual, res) => {
            match res {
                Ok(Some(info)) => {
                    state.status_banner = format!("Update available: v{}", info.version);
                    state.status_is_error = false;
                    state.update_info = Some(info);
                    state.update_phase = updater::UpdatePhase::Available;
                    state.update_dismissed = false;
                }
                Ok(None) => {
                    state.update_info = None;
                    state.update_phase = updater::UpdatePhase::UpToDate;
                    if manual {
                        state.status_banner =
                            format!("Wallper v{} is up to date", updater::current_version());
                        state.status_is_error = false;
                    }
                }
                Err(err) => {
                    state.update_error = Some(err.clone());
                    state.update_phase = if manual {
                        updater::UpdatePhase::Error
                    } else {
                        updater::UpdatePhase::Idle
                    };
                    if manual {
                        state.status_banner = err;
                        state.status_is_error = true;
                    }
                }
            }
            Task::none()
        }
        Message::InstallUpdateClicked => {
            let Some(info) = state.update_info.clone() else {
                return Task::none();
            };
            if info.asset_url.is_none() {
                updater::open_release_page(&info.release_url);
                return Task::none();
            }
            state.update_phase = updater::UpdatePhase::Downloading;
            state.update_error = None;
            state.status_banner = format!("Downloading Wallper v{}...", info.version);
            state.status_is_error = false;
            Task::perform(
                run_blocking(move || updater::download_installer(&info)),
                Message::UpdateDownloadFinished,
            )
        }
        Message::UpdateDownloadFinished(res) => {
            match res {
                Ok(installer_path) => {
                    state.update_phase = updater::UpdatePhase::Installing;
                    state.status_banner = "Launching installer...".to_string();
                    state.status_is_error = false;
                    if let Err(err) = updater::launch_installer(&installer_path) {
                        state.update_phase = updater::UpdatePhase::Error;
                        state.update_error = Some(err.clone());
                        state.status_banner = err;
                        state.status_is_error = true;
                        return Task::none();
                    }
                    // Exit cleanly so the NSIS installer can overwrite all exes.
                    std::process::exit(0);
                }
                Err(err) => {
                    state.update_phase = updater::UpdatePhase::Error;
                    state.update_error = Some(err.clone());
                    state.status_banner = err;
                    state.status_is_error = true;
                }
            }
            Task::none()
        }
        Message::DismissUpdateBanner => {
            state.update_dismissed = true;
            Task::none()
        }
        Message::OpenReleasePage(url) => {
            updater::open_release_page(&url);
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
                    state.tab = NavTab::Customize;
                    state.status_banner = format!("Created starter in {}", created_dir.display());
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
            #[cfg(windows)]
            let _ = Command::new("explorer").arg(path).spawn();
            #[cfg(target_os = "macos")]
            let _ = Command::new("open").arg(path).spawn();
            #[cfg(not(any(windows, target_os = "macos")))]
            let _ = Command::new("xdg-open").arg(path).spawn();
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

fn type_label(kind: WallpaperType) -> &'static str {
    match kind {
        WallpaperType::NativeShader => "GPU Shader",
        WallpaperType::NativeScene => "3D Scene",
        WallpaperType::Web => "Web Scene",
    }
}

fn engine_status(state: &WallperUi) -> (&'static str, iced::Color, iced::Color) {
    let health = state.snapshot.as_ref().and_then(|s| s.health.as_ref());
    match health {
        Some(h) if h.active_id.is_none() => ("Stopped", style::TEXT_MUTED, style::BG_INSET),
        Some(h) if h.paused && h.pause_reason.as_deref() == Some("window_open") => {
            ("Paused · Window", style::AMBER, style::AMBER_SOFT)
        }
        Some(h) if h.paused && h.pause_reason.as_deref() == Some("fullscreen_or_maximized") => {
            ("Paused · Fullscreen", style::AMBER, style::AMBER_SOFT)
        }
        Some(h) if h.paused => ("Paused", style::AMBER, style::AMBER_SOFT),
        Some(_) => ("Live", style::LIVE, style::LIVE_SOFT),
        None => ("Offline", style::TEXT_MUTED, style::BG_INSET),
    }
}

fn view(state: &WallperUi) -> Element<'_, Message> {
    let sidebar = view_sidebar(state);
    let body = match state.tab {
        NavTab::Wallpapers => view_wallpapers_tab(state),
        NavTab::Discover => view_discover_tab(state),
        NavTab::Customize => view_customize_tab(state),
        NavTab::Settings => view_settings_tab(state),
    };

    let update_banner = view_update_banner(state);
    let mut main_col = column![];
    if let Some(banner) = update_banner {
        main_col = main_col.push(container(banner).width(Fill).padding([14, 28]));
        main_col = main_col.push(style::h_divider());
    }
    main_col = main_col
        .push(container(body).width(Fill).height(Fill).padding([24, 28]))
        .push(style::h_divider())
        .push(view_status_bar(state));

    let main_pane = container(main_col.height(Fill))
        .width(Fill)
        .height(Fill)
        .style(style::main_surface);

    let sidebar_divider = container(Space::new().width(1))
        .height(Fill)
        .style(|_: &iced::Theme| container::Style {
            background: Some(iced::Background::Color(style::BORDER_HAIRLINE)),
            ..Default::default()
        });

    row![sidebar, sidebar_divider, main_pane]
        .height(Fill)
        .width(Fill)
        .into()
}

fn view_sidebar(state: &WallperUi) -> Element<'_, Message> {
    let health = state.snapshot.as_ref().and_then(|s| s.health.as_ref());
    let (status_label, status_color, status_bg) = engine_status(state);

    let logo: Element<'_, Message> = if let Some(handle) = &state.logo_handle {
        image(handle.clone())
            .width(30)
            .height(30)
            .border_radius(8)
            .into()
    } else {
        container(text("W").size(14).font(FONT_SEMIBOLD).color(style::ACCENT_INK))
            .width(30)
            .height(30)
            .center_x(30)
            .center_y(30)
            .style(style::pill_badge(
                style::ACCENT,
                style::ACCENT_INK,
                style::ACCENT,
            ))
            .into()
    };

    let brand = row![
        logo,
        column![
            row![
                text("Wallper")
                    .size(16)
                    .font(FONT_SEMIBOLD)
                    .color(style::TEXT_PRIMARY),
                Space::new().width(Fill),
                text(format!("v{APP_VERSION}"))
                    .size(10)
                    .font(FONT_MONO)
                    .color(style::TEXT_MUTED),
            ]
            .align_y(Alignment::Center),
            text("Wallpaper Studio")
                .size(11)
                .color(style::TEXT_MUTED),
        ]
        .spacing(1)
        .width(Fill),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    let nav_item = |label: &'static str, tab: NavTab, hint: Option<&'static str>| -> Element<'_, Message> {
        let selected = state.tab == tab;
        let content = row![
            container(Space::new().width(3).height(14)).style(style::nav_indicator(selected)),
            text(label)
                .size(13.5)
                .font(if selected { FONT_MEDIUM } else { FONT_REGULAR })
                .color(if selected {
                    style::TEXT_PRIMARY
                } else {
                    style::TEXT_SECONDARY
                }),
            Space::new().width(Fill),
            if let Some(h) = hint {
                text(h).size(10).font(FONT_MONO).color(style::TEXT_MUTED)
            } else {
                text("")
            },
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        button(content)
            .padding([8, 10])
            .width(Fill)
            .style(style::nav_button(selected))
            .on_press(Message::SelectTab(tab))
            .into()
    };

    let total_count = state
        .snapshot
        .as_ref()
        .map(|s| s.catalog.items.len())
        .unwrap_or(0);

    let mem_line = health
        .map(|h| {
            let fps_val = if h.paused { 0.0 } else { h.fps };
            format!("{:.0} MB  ·  {:.0} FPS", h.memory.private_working_set_mb, fps_val)
        })
        .unwrap_or_else(|| "Engine offline".to_string());

    let engine_dock = container(
        column![
            row![
                container(
                    row![
                        container(Space::new().width(6).height(6))
                            .style(style::dot_badge(status_color)),
                        text(status_label)
                            .size(11)
                            .font(FONT_MEDIUM)
                            .color(status_color),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .padding([3, 9])
                .style(style::pill_badge(
                    status_bg,
                    status_color,
                    iced::Color::from_rgba(1.0, 1.0, 1.0, 0.06),
                )),
                Space::new().width(Fill),
            ]
            .align_y(Alignment::Center),
            text(mem_line)
                .size(11)
                .font(FONT_MONO)
                .color(style::TEXT_MUTED),
            if let Some(h) = health {
                let pause_label = if h.paused { "Resume" } else { "Pause" };
                row![
                    button(
                        container(text(pause_label).size(11.5).font(FONT_MEDIUM))
                            .width(Fill)
                            .center_x(Fill),
                    )
                    .padding([6, 10])
                    .width(Fill)
                    .style(style::secondary_button)
                    .on_press(Message::TogglePauseClicked),
                    button(text("Stop").size(11.5).font(FONT_MEDIUM))
                        .padding([6, 12])
                        .style(style::danger_button)
                        .on_press(Message::StopClicked),
                ]
                .spacing(6)
            } else {
                row![]
            },
        ]
        .spacing(10),
    )
    .padding(12)
    .width(Fill)
    .style(style::inset_surface);

    let library_nav = {
        let selected = state.tab == NavTab::Wallpapers;
        button(
            row![
                container(Space::new().width(3).height(14)).style(style::nav_indicator(selected)),
                text("Library")
                    .size(13.5)
                    .font(if selected { FONT_MEDIUM } else { FONT_REGULAR })
                    .color(if selected {
                        style::TEXT_PRIMARY
                    } else {
                        style::TEXT_SECONDARY
                    }),
                Space::new().width(Fill),
                text(format!("{total_count}"))
                    .size(10.5)
                    .font(FONT_MONO)
                    .color(if selected {
                        style::TEXT_SECONDARY
                    } else {
                        style::TEXT_MUTED
                    }),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        )
        .padding([8, 10])
        .width(Fill)
        .style(style::nav_button(selected))
        .on_press(Message::SelectTab(NavTab::Wallpapers))
    };

    container(
        column![
            brand,
            Space::new().height(22),
            text("WORKSPACE")
                .size(10)
                .font(FONT_SEMIBOLD)
                .color(style::TEXT_MUTED),
            Space::new().height(4),
            library_nav,
            nav_item("Discover", NavTab::Discover, None),
            nav_item("Customize", NavTab::Customize, None),
            Space::new().height(Fill),
            engine_dock,
            Space::new().height(6),
            style::h_divider(),
            Space::new().height(4),
            nav_item("Settings", NavTab::Settings, None),
        ]
        .spacing(4)
        .height(Fill),
    )
    .width(226)
    .height(Fill)
    .padding([20, 14])
    .style(style::sidebar_surface)
    .into()
}

fn view_wallpapers_tab(state: &WallperUi) -> Element<'_, Message> {
    let all_items: Vec<&CatalogEntry> = state
        .snapshot
        .as_ref()
        .map(|s| s.catalog.items.iter().collect())
        .unwrap_or_default();
    let live_count = all_items.iter().filter(|i| i.is_current).count();

    let header = row![
        column![
            text("Library")
                .size(26)
                .font(FONT_SEMIBOLD)
                .color(style::TEXT_PRIMARY),
            text(if live_count > 0 {
                format!("{} wallpapers  ·  1 active on desktop", all_items.len())
            } else {
                format!("{} wallpapers  ·  select one to go live", all_items.len())
            })
            .size(12.5)
            .color(style::TEXT_MUTED),
        ]
        .spacing(3),
        Space::new().width(Fill),
        button(text("Reload").size(12).font(FONT_MEDIUM))
            .padding([8, 13])
            .style(style::ghost_button)
            .on_press(Message::ReloadClicked),
        button(
            text(if state.show_creator {
                "Close"
            } else {
                "+ New Wallpaper"
            })
            .size(12)
            .font(FONT_MEDIUM),
        )
        .padding([8, 14])
        .style(if state.show_creator {
            style::secondary_button
        } else {
            style::primary_button
        })
        .on_press(Message::ToggleCreator),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let filter_bar = row![
        text_input("Search scenes...", &state.search_query)
            .on_input(Message::SearchChanged)
            .padding([7, 12])
            .size(12.5)
            .width(240)
            .style(style::studio_input),
        Space::new().width(Fill),
        container(
            row![
                filter_segment("All", LibraryFilter::All, state.library_filter),
                filter_segment("Shaders", LibraryFilter::Native, state.library_filter),
                filter_segment("Web", LibraryFilter::Web, state.library_filter),
            ]
            .spacing(2)
            .padding(3),
        )
        .style(style::segmented_track),
    ]
    .spacing(12)
    .align_y(Alignment::Center);

    let mut content = column![header, filter_bar].spacing(16);

    if state.show_creator {
        let is_native = state.creator_type != WallpaperType::Web;
        let creator_sheet = container(
            column![
                row![
                    column![
                        text("New Wallpaper Starter")
                            .size(14)
                            .font(FONT_SEMIBOLD)
                            .color(style::TEXT_PRIMARY),
                        text("Scaffolds a ready-to-edit scene folder with manifest and controls.")
                            .size(11.5)
                            .color(style::TEXT_MUTED),
                    ]
                    .spacing(2),
                    Space::new().width(Fill),
                ],
                row![
                    text_input("Name, e.g. Rainy Loft or Polar Drift", &state.creator_name)
                        .on_input(Message::CreatorNameChanged)
                        .on_submit(Message::CreateWallpaperSubmit)
                        .padding([8, 12])
                        .size(12.5)
                        .style(style::studio_input)
                        .width(Fill),
                    container(
                        row![
                            button(text("GPU Shader").size(11.5).font(FONT_MEDIUM))
                                .padding([6, 11])
                                .style(style::segmented_item(is_native))
                                .on_press(Message::CreatorTypeChanged(WallpaperType::NativeShader)),
                            button(text("Web Scene").size(11.5).font(FONT_MEDIUM))
                                .padding([6, 11])
                                .style(style::segmented_item(!is_native))
                                .on_press(Message::CreatorTypeChanged(WallpaperType::Web)),
                        ]
                        .spacing(2)
                        .padding(3),
                    )
                    .style(style::segmented_track),
                    button(text("Create").size(12).font(FONT_MEDIUM))
                        .padding([8, 16])
                        .style(style::primary_button)
                        .on_press(Message::CreateWallpaperSubmit),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            ]
            .spacing(12),
        )
        .padding(16)
        .width(Fill)
        .style(style::sheet_surface);
        content = content.push(creator_sheet);
    }

    let query = state.search_query.trim().to_lowercase();
    let filtered: Vec<&CatalogEntry> = all_items
        .iter()
        .copied()
        .filter(|entry| match state.library_filter {
            LibraryFilter::All => true,
            LibraryFilter::Native => entry.manifest.wallpaper_type != WallpaperType::Web,
            LibraryFilter::Web => entry.manifest.wallpaper_type == WallpaperType::Web,
        })
        .filter(|entry| {
            if query.is_empty() {
                return true;
            }
            entry.manifest.name.to_lowercase().contains(&query)
                || entry.manifest.description.to_lowercase().contains(&query)
                || entry.manifest.id.to_lowercase().contains(&query)
        })
        .collect();

    if filtered.is_empty() {
        let msg = if all_items.is_empty() {
            "No wallpapers discovered yet. Click '+ New Wallpaper' to scaffold one."
        } else {
            "No wallpapers match your filter."
        };
        content = content.push(
            container(text(msg).size(13).color(style::TEXT_SECONDARY))
                .padding(32)
                .width(Fill)
                .center_x(Fill)
                .style(style::sheet_surface),
        );
        return content.height(Fill).into();
    }

    let mut scroll_body = column![].spacing(18);

    // Show the featured spotlight banner when browsing the full unfiltered catalog.
    let show_spotlight = query.is_empty() && state.library_filter == LibraryFilter::All;
    if show_spotlight {
        if let Some(featured) = all_items
            .iter()
            .copied()
            .find(|e| e.is_current)
            .or_else(|| selected_entry(state))
        {
            scroll_body = scroll_body.push(view_spotlight_banner(state, featured));
        }
    }

    let mut grid = column![].spacing(14);
    for chunk in filtered.chunks(2) {
        let mut row_items = row![].spacing(14);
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

    scroll_body = scroll_body.push(
        column![
            row![
                text(if show_spotlight {
                    "All Scenes"
                } else {
                    "Results"
                })
                .size(12)
                .font(FONT_SEMIBOLD)
                .color(style::TEXT_MUTED),
                Space::new().width(Fill),
                text(format!("{} shown", filtered.len()))
                    .size(11)
                    .font(FONT_MONO)
                    .color(style::TEXT_MUTED),
            ]
            .align_y(Alignment::Center),
            grid,
        ]
        .spacing(10),
    );

    content = content.push(
        scrollable(container(scroll_body).padding(SCROLL_PAD))
            .height(Fill)
            .style(style::studio_scrollable),
    );
    content.height(Fill).into()
}

fn filter_segment(
    label: &'static str,
    target: LibraryFilter,
    active: LibraryFilter,
) -> Element<'static, Message> {
    button(text(label).size(11.5).font(FONT_MEDIUM))
        .padding([5, 12])
        .style(style::segmented_item(target == active))
        .on_press(Message::FilterChanged(target))
        .into()
}

fn view_spotlight_banner<'a>(
    state: &'a WallperUi,
    entry: &'a CatalogEntry,
) -> Element<'a, Message> {
    let preview: Element<'a, Message> = if PathBuf::from(&entry.preview_path).is_file() {
        image(image::Handle::from_path(&entry.preview_path))
            .width(340)
            .height(190)
            .content_fit(ContentFit::Cover)
            .border_radius(11)
            .into()
    } else {
        container(text("No preview").size(12).color(style::TEXT_MUTED))
            .width(340)
            .height(190)
            .center_x(340)
            .center_y(190)
            .style(style::inset_surface)
            .into()
    };

    let is_paused = state
        .snapshot
        .as_ref()
        .and_then(|s| s.health.as_ref())
        .map(|h| h.paused)
        .unwrap_or(false);

    let badge = if entry.is_current {
        let (lbl, col, bg) = if is_paused {
            ("PAUSED ON DESKTOP", style::AMBER, style::AMBER_SOFT)
        } else {
            ("LIVE ON DESKTOP", style::LIVE, style::LIVE_SOFT)
        };
        container(
            row![
                container(Space::new().width(6).height(6)).style(style::dot_badge(col)),
                text(lbl).size(10).font(FONT_SEMIBOLD).color(col),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([4, 10])
        .style(style::pill_badge(
            bg,
            col,
            iced::Color::from_rgba(1.0, 1.0, 1.0, 0.06),
        ))
    } else {
        container(
            text("SELECTED SCENE")
                .size(10)
                .font(FONT_SEMIBOLD)
                .color(style::TEXT_SECONDARY),
        )
        .padding([4, 10])
        .style(style::pill_badge(
            style::BG_INSET,
            style::TEXT_SECONDARY,
            style::BORDER_HAIRLINE,
        ))
    };

    let primary_cta = if entry.is_current {
        button(text("Stop Live").size(12).font(FONT_MEDIUM))
            .padding([8, 14])
            .style(style::danger_button)
            .on_press(Message::StopClicked)
    } else {
        button(text("Set Live").size(12).font(FONT_MEDIUM))
            .padding([8, 16])
            .style(style::primary_button)
            .on_press(Message::ApplyClicked(entry.manifest.id.clone()))
    };

    container(
        row![
            preview,
            column![
                row![
                    badge,
                    Space::new().width(Fill),
                    text(type_label(entry.manifest.wallpaper_type))
                        .size(11)
                        .font(FONT_MONO)
                        .color(style::TEXT_MUTED),
                ]
                .align_y(Alignment::Center),
                Space::new().height(4),
                text(&entry.manifest.name)
                    .size(21)
                    .font(FONT_SEMIBOLD)
                    .color(style::TEXT_PRIMARY),
                text(&entry.manifest.description)
                    .size(12.5)
                    .color(style::TEXT_SECONDARY),
                Space::new().height(Fill),
                row![
                    primary_cta,
                    button(text("Customize").size(12).font(FONT_MEDIUM))
                        .padding([8, 14])
                        .style(style::secondary_button)
                        .on_press(Message::OpenCustomize(entry.manifest.id.clone())),
                    button(text("Open Folder").size(12))
                        .padding([8, 12])
                        .style(style::ghost_button)
                        .on_press(Message::OpenFolder(PathBuf::from(&entry.dir_path))),
                ]
                .spacing(8),
            ]
            .spacing(6)
            .width(Fill)
            .height(190),
        ]
        .spacing(20)
        .align_y(Alignment::Center),
    )
    .padding(14)
    .width(Fill)
    .style(style::hero_surface)
    .into()
}

fn view_wallpaper_card(entry: &CatalogEntry, selected: bool) -> Element<'_, Message> {
    let preview: Element<'_, Message> = if PathBuf::from(&entry.preview_path).is_file() {
        image(image::Handle::from_path(&entry.preview_path))
            .width(Fill)
            .height(168)
            .content_fit(ContentFit::Cover)
            .border_radius(10)
            .into()
    } else {
        container(text("No preview").size(12).color(style::TEXT_MUTED))
            .width(Fill)
            .height(168)
            .center_x(Fill)
            .center_y(168)
            .style(style::inset_surface)
            .into()
    };

    let status_chip: Element<'_, Message> = if entry.is_current {
        container(
            row![
                container(Space::new().width(6).height(6)).style(style::dot_badge(style::LIVE)),
                text("Live").size(10.5).font(FONT_MEDIUM).color(style::LIVE),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([3, 8])
        .style(style::pill_badge(
            style::LIVE_SOFT,
            style::LIVE,
            iced::Color::from_rgba(0.243, 0.769, 0.561, 0.25),
        ))
        .into()
    } else {
        text(type_label(entry.manifest.wallpaper_type))
            .size(10.5)
            .font(FONT_MONO)
            .color(style::TEXT_MUTED)
            .into()
    };

    let id_apply = entry.manifest.id.clone();
    let id_edit = entry.manifest.id.clone();
    let id_sel = entry.manifest.id.clone();

    let action_btn = if entry.is_current {
        button(text("Stop").size(12).font(FONT_MEDIUM))
            .padding([6, 13])
            .style(style::danger_button)
            .on_press(Message::StopClicked)
    } else {
        button(text("Apply").size(12).font(FONT_MEDIUM))
            .padding([6, 14])
            .style(style::primary_button)
            .on_press(Message::ApplyClicked(id_apply))
    };

    let select_btn = button(
        column![
            preview,
            column![
                row![
                    text(&entry.manifest.name)
                        .size(15)
                        .font(FONT_SEMIBOLD)
                        .color(style::TEXT_PRIMARY),
                    Space::new().width(Fill),
                    status_chip,
                ]
                .align_y(Alignment::Center),
                text(&entry.manifest.description)
                    .size(11.5)
                    .color(style::TEXT_SECONDARY),
            ]
            .spacing(4),
        ]
        .spacing(12),
    )
    .padding(0)
    .style(style::transparent_button)
    .on_press(Message::SelectWallpaper(id_sel))
    .width(Fill);

    let is_downloaded = discover::is_downloaded_pack(&entry.manifest.id);

    container(
        column![
            select_btn,
            style::h_divider(),
            row![
                action_btn,
                button(text("Customize").size(12).font(FONT_MEDIUM))
                    .padding([6, 11])
                    .style(style::ghost_button)
                    .on_press(Message::OpenCustomize(id_edit)),
                Space::new().width(Fill),
                if is_downloaded {
                    button(text("Delete").size(11.5))
                        .padding([6, 10])
                        .style(style::danger_button)
                        .on_press(Message::DeletePack(entry.manifest.id.clone()))
                } else {
                    button(text("Folder").size(11.5))
                        .padding([6, 10])
                        .style(style::ghost_button)
                        .on_press(Message::OpenFolder(PathBuf::from(&entry.dir_path)))
                },
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        ]
        .spacing(10),
    )
    .padding(12)
    .width(Fill)
    .style(style::gallery_card(selected, entry.is_current))
    .into()
}

fn discover_filter_segment(
    label: &'static str,
    target: LibraryFilter,
    active: LibraryFilter,
) -> Element<'static, Message> {
    button(text(label).size(11.5).font(FONT_MEDIUM))
        .padding([5, 12])
        .style(style::segmented_item(target == active))
        .on_press(Message::DiscoverFilterChanged(target))
        .into()
}

fn view_discover_tab(state: &WallperUi) -> Element<'_, Message> {
    let header = row![
        column![
            text("Discover")
                .size(26)
                .font(FONT_SEMIBOLD)
                .color(style::TEXT_PRIMARY),
            text("Browse & download wallpaper packs from wallper-packs")
                .size(12.5)
                .color(style::TEXT_MUTED),
        ]
        .spacing(3),
        Space::new().width(Fill),
        button(
            text(if state.discover_loading {
                "Refreshing..."
            } else {
                "Refresh"
            })
            .size(12)
            .font(FONT_MEDIUM),
        )
        .padding([8, 14])
        .style(style::secondary_button)
        .on_press(Message::DiscoverRefresh),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let filter_bar = row![
        text_input("Search available wallpapers...", &state.discover_search)
            .on_input(Message::DiscoverSearchChanged)
            .padding([7, 12])
            .size(12.5)
            .width(260)
            .style(style::studio_input),
        Space::new().width(Fill),
        container(
            row![
                discover_filter_segment("All", LibraryFilter::All, state.discover_filter),
                discover_filter_segment("Shaders", LibraryFilter::Native, state.discover_filter),
                discover_filter_segment("Web", LibraryFilter::Web, state.discover_filter),
            ]
            .spacing(2)
            .padding(3),
        )
        .style(style::segmented_track),
    ]
    .spacing(12)
    .align_y(Alignment::Center);

    let mut content = column![header, filter_bar].spacing(16);

    if state.discover_loading && state.discover_items.is_empty() {
        content = content.push(
            container(
                text("Fetching wallpaper catalog from GitHub...")
                    .size(13)
                    .color(style::TEXT_SECONDARY),
            )
            .padding(32)
            .width(Fill)
            .center_x(Fill)
            .style(style::sheet_surface),
        );
        return content.height(Fill).into();
    }

    if let Some(err) = &state.discover_error {
        if state.discover_items.is_empty() {
            content = content.push(
                container(
                    column![
                        text(err.clone()).size(13).color(style::DANGER),
                        button(text("Try Again").size(12).font(FONT_MEDIUM))
                            .padding([7, 14])
                            .style(style::secondary_button)
                            .on_press(Message::DiscoverRefresh),
                    ]
                    .spacing(12)
                    .align_x(Alignment::Center),
                )
                .padding(32)
                .width(Fill)
                .center_x(Fill)
                .style(style::sheet_surface),
            );
            return content.height(Fill).into();
        }
    }

    let query = state.discover_search.trim().to_lowercase();
    let filtered: Vec<&discover::RemoteWallpaper> = state
        .discover_items
        .iter()
        .filter(|entry| match state.discover_filter {
            LibraryFilter::All => true,
            LibraryFilter::Native => entry.wallpaper_type != WallpaperType::Web,
            LibraryFilter::Web => entry.wallpaper_type == WallpaperType::Web,
        })
        .filter(|entry| {
            if query.is_empty() {
                return true;
            }
            entry.name.to_lowercase().contains(&query)
                || entry.description.to_lowercase().contains(&query)
                || entry.author.to_lowercase().contains(&query)
                || entry.id.to_lowercase().contains(&query)
        })
        .collect();

    if filtered.is_empty() {
        let msg = if state.discover_items.is_empty() {
            "No wallpapers available in the catalog yet."
        } else {
            "No wallpapers match your search."
        };
        content = content.push(
            container(text(msg).size(13).color(style::TEXT_SECONDARY))
                .padding(32)
                .width(Fill)
                .center_x(Fill)
                .style(style::sheet_surface),
        );
        return content.height(Fill).into();
    }

    let local_entries = state
        .snapshot
        .as_ref()
        .map(|s| &s.catalog.items[..])
        .unwrap_or(&[]);

    let mut grid = column![].spacing(14);
    for chunk in filtered.chunks(2) {
        let mut r = row![].spacing(14);
        for item in chunk {
            r = r.push(view_discover_card(state, item, local_entries));
        }
        if chunk.len() == 1 {
            r = r.push(Space::new().width(Fill));
        }
        grid = grid.push(r);
    }

    let body = column![
        row![
            text("CATALOG")
                .size(11)
                .font(FONT_SEMIBOLD)
                .color(style::TEXT_MUTED),
            Space::new().width(Fill),
            text(format!("{} shown", filtered.len()))
                .size(11)
                .font(FONT_MONO)
                .color(style::TEXT_MUTED),
        ]
        .align_y(Alignment::Center),
        grid,
    ]
    .spacing(10);

    content = content.push(
        scrollable(container(body).padding(SCROLL_PAD))
            .height(Fill)
            .style(style::studio_scrollable),
    );
    content.height(Fill).into()
}

fn view_discover_card<'a>(
    state: &'a WallperUi,
    item: &'a discover::RemoteWallpaper,
    local_entries: &'a [CatalogEntry],
) -> Element<'a, Message> {
    let local = local_entries.iter().find(|e| e.manifest.id == item.id);
    let is_downloaded = discover::is_downloaded_pack(&item.id);
    let is_installed = local.is_some();
    let is_downloading = state.downloading_ids.contains(&item.id);
    let has_update = local
        .map(|e| discover::is_newer_version(&item.version, &e.manifest.version))
        .unwrap_or(false);

    let preview_path = state
        .discover_previews
        .get(&item.id)
        .filter(|p| p.is_file())
        .cloned()
        .or_else(|| {
            local
                .map(|e| PathBuf::from(&e.preview_path))
                .filter(|p| p.is_file())
        });

    let preview: Element<'a, Message> = if let Some(path) = preview_path {
        image(image::Handle::from_path(path))
            .width(Fill)
            .height(168)
            .content_fit(ContentFit::Cover)
            .border_radius(10)
            .into()
    } else {
        container(text("Preview unavailable").size(12).color(style::TEXT_MUTED))
            .width(Fill)
            .height(168)
            .center_x(Fill)
            .center_y(168)
            .style(style::inset_surface)
            .into()
    };

    let status_chip: Element<'a, Message> = if has_update {
        container(
            text(format!("Update v{}", item.version))
                .size(10.5)
                .font(FONT_MEDIUM)
                .color(style::AMBER),
        )
        .padding([3, 8])
        .style(style::pill_badge(
            style::AMBER_SOFT,
            style::AMBER,
            iced::Color::from_rgba(0.898, 0.663, 0.298, 0.30),
        ))
        .into()
    } else if is_downloaded {
        container(
            row![
                container(Space::new().width(6).height(6)).style(style::dot_badge(style::LIVE)),
                text("Installed")
                    .size(10.5)
                    .font(FONT_MEDIUM)
                    .color(style::LIVE),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding([3, 8])
        .style(style::pill_badge(
            style::LIVE_SOFT,
            style::LIVE,
            iced::Color::from_rgba(0.243, 0.769, 0.561, 0.25),
        ))
        .into()
    } else if is_installed && item.bundled {
        container(
            text("Bundled")
                .size(10.5)
                .font(FONT_MEDIUM)
                .color(style::TEXT_SECONDARY),
        )
        .padding([3, 8])
        .style(style::pill_badge(
            style::BG_INSET,
            style::TEXT_SECONDARY,
            style::BORDER_HAIRLINE,
        ))
        .into()
    } else {
        text(discover::format_bytes(item.size))
            .size(10.5)
            .font(FONT_MONO)
            .color(style::TEXT_MUTED)
            .into()
    };

    let primary_btn: Element<'a, Message> = if is_downloading {
        button(text("Downloading...").size(12).font(FONT_MEDIUM))
            .padding([6, 14])
            .style(style::secondary_button)
            .into()
    } else if has_update || !is_installed {
        button(
            text(if has_update {
                "Update".to_string()
            } else {
                format!("Download · {}", discover::format_bytes(item.size))
            })
            .size(12)
            .font(FONT_MEDIUM),
        )
        .padding([6, 14])
        .style(style::primary_button)
        .on_press(Message::DownloadPack(item.clone()))
        .into()
    } else {
        button(text("Apply").size(12).font(FONT_MEDIUM))
            .padding([6, 14])
            .style(style::primary_button)
            .on_press(Message::ApplyClicked(item.id.clone()))
            .into()
    };

    let trailing_btn: Element<'a, Message> = if is_downloaded {
        button(text("Delete").size(11.5))
            .padding([6, 10])
            .style(style::danger_button)
            .on_press(Message::DeletePack(item.id.clone()))
            .into()
    } else if is_installed {
        button(text("Customize").size(11.5))
            .padding([6, 10])
            .style(style::ghost_button)
            .on_press(Message::OpenCustomize(item.id.clone()))
            .into()
    } else {
        text(format!("v{}", item.version))
            .size(10.5)
            .font(FONT_MONO)
            .color(style::TEXT_MUTED)
            .into()
    };

    container(
        column![
            preview,
            column![
                row![
                    text(&item.name)
                        .size(15)
                        .font(FONT_SEMIBOLD)
                        .color(style::TEXT_PRIMARY),
                    Space::new().width(Fill),
                    status_chip,
                ]
                .align_y(Alignment::Center),
                text(format!(
                    "{}  ·  {}",
                    type_label(item.wallpaper_type),
                    if item.author.is_empty() {
                        "Wallper"
                    } else {
                        item.author.as_str()
                    }
                ))
                .size(10.5)
                .font(FONT_MONO)
                .color(style::TEXT_MUTED),
                text(&item.description)
                    .size(11.5)
                    .color(style::TEXT_SECONDARY),
            ]
            .spacing(4),
            style::h_divider(),
            row![
                primary_btn,
                Space::new().width(Fill),
                trailing_btn,
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        ]
        .spacing(10),
    )
    .padding(12)
    .width(Fill)
    .style(style::gallery_card(false, false))
    .into()
}

fn view_customize_tab(state: &WallperUi) -> Element<'_, Message> {
    let Some(entry) = selected_entry(state) else {
        return container(
            text("No wallpaper selected.")
                .size(14)
                .color(style::TEXT_SECONDARY),
        )
        .into();
    };

    let header = row![
        column![
            text("Customize")
                .size(26)
                .font(FONT_SEMIBOLD)
                .color(style::TEXT_PRIMARY),
            text(format!(
                "Presets & {} live parameters for {}",
                entry.manifest.controls.len(),
                entry.manifest.name
            ))
            .size(12.5)
            .color(style::TEXT_MUTED),
        ]
        .spacing(3),
        Space::new().width(Fill),
        button(text("Reset Defaults").size(12).font(FONT_MEDIUM))
            .padding([8, 13])
            .style(style::secondary_button)
            .on_press(Message::ResetDefaults),
    ]
    .align_y(Alignment::Center);

    let hero = view_hero_card(state, entry);
    let mut scroll_col = column![hero].spacing(16);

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
        let mut preset_grid = column![].spacing(8);
        for chunk in quick_presets.chunks(3) {
            let mut r = row![].spacing(8);
            for (label, vals) in chunk {
                r = r.push(
                    button(
                        container(text(*label).size(12.5).font(FONT_MEDIUM))
                            .width(Fill)
                            .center_x(Fill),
                    )
                    .padding([10, 14])
                    .width(Fill)
                    .style(style::secondary_button)
                    .on_press(Message::ApplyPreset(vals.clone())),
                );
            }
            for _ in chunk.len()..3 {
                r = r.push(Space::new().width(Fill));
            }
            preset_grid = preset_grid.push(r);
        }

        scroll_col = scroll_col.push(
            column![
                text("QUICK MOODS")
                    .size(11)
                    .font(FONT_SEMIBOLD)
                    .color(style::TEXT_MUTED),
                preset_grid,
            ]
            .spacing(8),
        );
    }

    if entry.manifest.controls.is_empty() {
        scroll_col = scroll_col.push(
            container(
                text("This wallpaper does not expose configurable controls.")
                    .size(13)
                    .color(style::TEXT_SECONDARY),
            )
            .padding(24)
            .width(Fill)
            .style(style::sheet_surface),
        );
    } else {
        let refs: Vec<&wallper_shared::manifest::ControlDef> =
            entry.manifest.controls.iter().collect();
        scroll_col = scroll_col.push(
            column![
                text("ALL PARAMETERS")
                    .size(11)
                    .font(FONT_SEMIBOLD)
                    .color(style::TEXT_MUTED),
                view_controls_sheet(state, &refs),
            ]
            .spacing(8),
        );
    }

    column![
        header,
        scrollable(container(scroll_col).padding(SCROLL_PAD))
            .height(Fill)
            .style(style::studio_scrollable),
    ]
    .spacing(16)
    .height(Fill)
    .into()
}

fn view_hero_card<'a>(state: &'a WallperUi, entry: &'a CatalogEntry) -> Element<'a, Message> {
    let preview: Element<'a, Message> = if PathBuf::from(&entry.preview_path).is_file() {
        image(image::Handle::from_path(&entry.preview_path))
            .width(248)
            .height(140)
            .content_fit(ContentFit::Cover)
            .border_radius(10)
            .into()
    } else {
        container(text("No preview").size(12).color(style::TEXT_MUTED))
            .width(248)
            .height(140)
            .center_x(248)
            .center_y(140)
            .style(style::inset_surface)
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
            style::LIVE
        }
    } else {
        style::TEXT_MUTED
    };

    let apply_btn = if entry.is_current {
        button(text("Stop Live").size(12).font(FONT_MEDIUM))
            .padding([7, 14])
            .style(style::danger_button)
            .on_press(Message::StopClicked)
    } else {
        button(text("Apply to Desktop").size(12).font(FONT_MEDIUM))
            .padding([7, 15])
            .style(style::primary_button)
            .on_press(Message::ApplyClicked(entry.manifest.id.clone()))
    };

    container(
        row![
            preview,
            column![
                row![
                    text(&entry.manifest.name)
                        .size(18)
                        .font(FONT_SEMIBOLD)
                        .color(style::TEXT_PRIMARY),
                    container(Space::new().width(7).height(7)).style(style::dot_badge(dot_col)),
                    Space::new().width(Fill),
                    text(type_label(entry.manifest.wallpaper_type))
                        .size(10.5)
                        .font(FONT_MONO)
                        .color(style::TEXT_MUTED),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
                text(&entry.manifest.description)
                    .size(12)
                    .color(style::TEXT_SECONDARY),
                Space::new().height(Fill),
                row![
                    apply_btn,
                    button(text("Library").size(12).font(FONT_MEDIUM))
                        .padding([7, 12])
                        .style(style::secondary_button)
                        .on_press(Message::SelectTab(NavTab::Wallpapers)),
                    button(text("Open Folder").size(12))
                        .padding([7, 12])
                        .style(style::ghost_button)
                        .on_press(Message::OpenFolder(PathBuf::from(&entry.dir_path))),
                ]
                .spacing(8),
            ]
            .spacing(6)
            .width(Fill)
            .height(140),
        ]
        .spacing(16)
        .align_y(Alignment::Center),
    )
    .padding(12)
    .width(Fill)
    .style(style::hero_surface)
    .into()
}

/// Renders all controls inside one clean tonal sheet separated by 1px hairlines.
fn view_controls_sheet<'a>(
    state: &'a WallperUi,
    controls: &[&'a wallper_shared::manifest::ControlDef],
) -> Element<'a, Message> {
    let mut rows = column![];
    for (idx, ctrl) in controls.iter().enumerate() {
        if idx > 0 {
            rows = rows.push(style::h_divider());
        }
        rows = rows.push(view_control_row(state, ctrl));
    }
    container(rows)
        .width(Fill)
        .style(style::sheet_surface)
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

            column![
                row![
                    text(&ctrl.label)
                        .size(13.5)
                        .font(FONT_MEDIUM)
                        .color(style::TEXT_PRIMARY),
                    Space::new().width(Fill),
                    container(
                        text(format!("{val:.2}"))
                            .size(11.5)
                            .font(FONT_MONO)
                            .color(style::TEXT_SECONDARY),
                    )
                    .padding([2, 8])
                    .style(style::inset_surface),
                ]
                .align_y(Alignment::Center),
                slider(min..=max, val, move |v| Message::SliderChanged(key.clone(), v))
                    .step(step)
                    .on_release(Message::SliderReleased)
                    .style(style::studio_slider),
            ]
            .spacing(10)
            .into()
        }
        ControlKind::Toggle => {
            let val = current
                .and_then(|v| v.as_bool())
                .unwrap_or_else(|| ctrl.default.as_bool().unwrap_or(false));
            let key = ctrl.id.clone();

            row![
                text(&ctrl.label)
                    .size(13.5)
                    .font(FONT_MEDIUM)
                    .color(style::TEXT_PRIMARY),
                Space::new().width(Fill),
                toggler(val)
                    .label(if val { "On" } else { "Off" })
                    .size(18)
                    .text_size(11.5)
                    .on_toggle(move |b| Message::ToggleChanged(key.clone(), b))
                    .style(style::studio_toggler),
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

            let mut pills_rows = column![].spacing(6);
            for chunk in ctrl.options.chunks(4) {
                let mut pills = row![].spacing(6);
                for opt in chunk {
                    let selected = opt.value == active_val;
                    let key = ctrl.id.clone();
                    let val = opt.value.clone();
                    pills = pills.push(
                        button(text(&opt.label).size(12).font(FONT_MEDIUM))
                            .padding([6, 12])
                            .style(style::option_pill(selected))
                            .on_press(Message::SelectChanged(key, val)),
                    );
                }
                pills_rows = pills_rows.push(pills);
            }

            column![
                row![
                    text(&ctrl.label)
                        .size(13.5)
                        .font(FONT_MEDIUM)
                        .color(style::TEXT_PRIMARY),
                    Space::new().width(Fill),
                    text(active_label)
                        .size(11.5)
                        .font(FONT_MONO)
                        .color(style::TEXT_MUTED),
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
                text(&ctrl.label)
                    .size(13.5)
                    .font(FONT_MEDIUM)
                    .color(style::TEXT_PRIMARY),
                Space::new().width(Fill),
                container(Space::new().width(22).height(22)).style(style::color_swatch(hex)),
                text_input("#rrggbb", hex)
                    .on_input(move |s| Message::ColorChanged(key.clone(), s))
                    .width(116)
                    .padding([6, 10])
                    .size(12)
                    .style(style::studio_input),
            ]
            .spacing(10)
            .align_y(Alignment::Center)
            .into()
        }
    };

    container(body).padding([14, 18]).width(Fill).into()
}

fn view_settings_tab(state: &WallperUi) -> Element<'_, Message> {
    let health = state.snapshot.as_ref().and_then(|s| s.health.as_ref());
    let wallpapers_dir = state
        .snapshot
        .as_ref()
        .map(|s| PathBuf::from(&s.catalog.wallpapers_dir))
        .unwrap_or_else(wallper_shared::paths::resolve_wallpapers_dir);

    let header = column![
        text("Settings")
            .size(26)
            .font(FONT_SEMIBOLD)
            .color(style::TEXT_PRIMARY),
        text("Engine telemetry, frame pacing, and desktop behavior")
            .size(12.5)
            .color(style::TEXT_MUTED),
    ]
    .spacing(3);

    let telemetry_sheet = if let Some(h) = health {
        container(
            column![
                row![
                    metric_cell(
                        "PRIVATE WS",
                        &format!("{:.1} MB", h.memory.private_working_set_mb),
                    ),
                    style::v_divider(38.0),
                    metric_cell(
                        "WORKING SET",
                        &format!("{:.1} MB", h.memory.working_set_mb),
                    ),
                    style::v_divider(38.0),
                    metric_cell("COMMIT", &format!("{:.1} MB", h.memory.private_bytes_mb)),
                    style::v_divider(38.0),
                    metric_cell("RENDER RATE", &format!("{:.1} FPS", h.fps)),
                ]
                .spacing(18)
                .align_y(Alignment::Center),
                style::h_divider(),
                row![
                    text(format!("PID {}", h.pid))
                        .size(11)
                        .font(FONT_MONO)
                        .color(style::TEXT_MUTED),
                    text("·").size(11).color(style::TEXT_MUTED),
                    text(format!("{} tracked windows", h.window_count))
                        .size(11)
                        .font(FONT_MONO)
                        .color(style::TEXT_MUTED),
                    Space::new().width(Fill),
                    text(format!(
                        "Pause reason: {}",
                        h.pause_reason.as_deref().unwrap_or("none")
                    ))
                    .size(11)
                    .font(FONT_MONO)
                    .color(style::TEXT_MUTED),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            ]
            .spacing(14),
        )
        .padding([16, 20])
        .width(Fill)
        .style(style::sheet_surface)
    } else {
        container(
            row![
                container(Space::new().width(7).height(7))
                    .style(style::dot_badge(style::TEXT_MUTED)),
                text("wallper-core is currently offline.")
                    .size(13)
                    .color(style::TEXT_SECONDARY),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .padding([16, 20])
        .width(Fill)
        .style(style::sheet_surface)
    };

    let mode_desc = match state.pause_mode {
        PauseMode::AlwaysActive => "Keeps animating even when apps cover the desktop.",
        PauseMode::Maximized => "Pauses automatically when a maximized or fullscreen app is open.",
        PauseMode::AnyWindow => "Pauses whenever any normal window is open; resumes on desktop.",
    };

    let perf_sheet = container(
        column![
            // Frame Rate row
            container(
                column![
                    row![
                        column![
                            text("Frame Rate")
                                .size(13.5)
                                .font(FONT_MEDIUM)
                                .color(style::TEXT_PRIMARY),
                            text("Lower values reduce GPU usage on laptops and idle desktops.")
                                .size(11.5)
                                .color(style::TEXT_MUTED),
                        ]
                        .spacing(2),
                        Space::new().width(Fill),
                        button(text("−").size(13))
                            .padding([4, 10])
                            .style(style::secondary_button)
                            .on_press(Message::StepFps(-1.0)),
                        container(
                            text(format!("{:.0} FPS", state.target_fps))
                                .size(12)
                                .font(FONT_MONO)
                                .color(style::TEXT_PRIMARY),
                        )
                        .padding([5, 10])
                        .style(style::inset_surface),
                        button(text("+").size(13))
                            .padding([4, 10])
                            .style(style::secondary_button)
                            .on_press(Message::StepFps(1.0)),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                    slider(1.0_f32..=60.0_f32, state.target_fps, Message::TargetFpsChanged)
                        .step(1.0_f32)
                        .on_release(Message::TargetFpsReleased)
                        .style(style::studio_slider),
                    row![
                        fps_chip(1.0, state.target_fps),
                        fps_chip(3.0, state.target_fps),
                        fps_chip(5.0, state.target_fps),
                        fps_chip(6.0, state.target_fps),
                        fps_chip(8.0, state.target_fps),
                        fps_chip(15.0, state.target_fps),
                        fps_chip(30.0, state.target_fps),
                        fps_chip(60.0, state.target_fps),
                    ]
                    .spacing(6),
                ]
                .spacing(12),
            )
            .padding([16, 20]),
            style::h_divider(),
            // Window Behavior row
            container(
                column![
                    row![
                        column![
                            text("Window Activity")
                                .size(13.5)
                                .font(FONT_MEDIUM)
                                .color(style::TEXT_PRIMARY),
                            text(mode_desc).size(11.5).color(style::TEXT_MUTED),
                        ]
                        .spacing(2)
                        .width(Fill),
                    ],
                    container(
                        row![
                            button(text("Always Active").size(12).font(FONT_MEDIUM))
                                .padding([6, 14])
                                .style(style::segmented_item(
                                    state.pause_mode == PauseMode::AlwaysActive,
                                ))
                                .on_press(Message::PauseModeChanged(PauseMode::AlwaysActive)),
                            button(text("Pause on Maximized").size(12).font(FONT_MEDIUM))
                                .padding([6, 14])
                                .style(style::segmented_item(
                                    state.pause_mode == PauseMode::Maximized,
                                ))
                                .on_press(Message::PauseModeChanged(PauseMode::Maximized)),
                            button(text("Pause on Any Window").size(12).font(FONT_MEDIUM))
                                .padding([6, 14])
                                .style(style::segmented_item(
                                    state.pause_mode == PauseMode::AnyWindow,
                                ))
                                .on_press(Message::PauseModeChanged(PauseMode::AnyWindow)),
                        ]
                        .spacing(2)
                        .padding(3),
                    )
                    .style(style::segmented_track),
                ]
                .spacing(10),
            )
            .padding([16, 20]),
            style::h_divider(),
            // 3D Camera row
            container(
                row![
                    column![
                        text("3D Camera Parallax")
                            .size(13.5)
                            .font(FONT_MEDIUM)
                            .color(style::TEXT_PRIMARY),
                        text(if state.static_camera {
                            "Locked still — mouse movement will not pan 3D scenes."
                        } else {
                            "Gentle parallax follows your desktop cursor."
                        })
                        .size(11.5)
                        .color(style::TEXT_MUTED),
                    ]
                    .spacing(2)
                    .width(Fill),
                    container(
                        row![
                            button(text("Parallax").size(12).font(FONT_MEDIUM))
                                .padding([6, 13])
                                .style(style::segmented_item(!state.static_camera))
                                .on_press(Message::StaticCameraChanged(false)),
                            button(text("Locked").size(12).font(FONT_MEDIUM))
                                .padding([6, 13])
                                .style(style::segmented_item(state.static_camera))
                                .on_press(Message::StaticCameraChanged(true)),
                        ]
                        .spacing(2)
                        .padding(3),
                    )
                    .style(style::segmented_track),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            )
            .padding([16, 20]),
        ],
    )
    .width(Fill)
    .style(style::sheet_surface);

    let system_sheet = container(
        column![
            container(
                row![
                    column![
                        text("Start with Windows")
                            .size(13.5)
                            .font(FONT_MEDIUM)
                            .color(style::TEXT_PRIMARY),
                        text("Launches wallper-core silently in the system tray on sign-in.")
                            .size(11.5)
                            .color(style::TEXT_MUTED),
                    ]
                    .spacing(2)
                    .width(Fill),
                    toggler(state.autostart_enabled)
                        .size(18)
                        .on_toggle(Message::AutoStartToggled)
                        .style(style::studio_toggler),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            )
            .padding([16, 20]),
            style::h_divider(),
            container(
                row![
                    column![
                        row![
                            text("Updates")
                                .size(13.5)
                                .font(FONT_MEDIUM)
                                .color(style::TEXT_PRIMARY),
                            text(format!("v{}", updater::current_version()))
                                .size(11)
                                .font(FONT_MONO)
                                .color(style::TEXT_MUTED),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                        text(match state.update_phase {
                            updater::UpdatePhase::Checking => {
                                "Checking GitHub Releases...".to_string()
                            }
                            updater::UpdatePhase::UpToDate => {
                                "You're on the latest version.".to_string()
                            }
                            updater::UpdatePhase::Available => state
                                .update_info
                                .as_ref()
                                .map(|i| format!("Version {} is ready to install.", i.version))
                                .unwrap_or_else(|| "Update available.".to_string()),
                            updater::UpdatePhase::Downloading => {
                                "Downloading installer...".to_string()
                            }
                            updater::UpdatePhase::Installing => {
                                "Launching installer...".to_string()
                            }
                            updater::UpdatePhase::Error => state
                                .update_error
                                .clone()
                                .unwrap_or_else(|| "Update check failed.".to_string()),
                            updater::UpdatePhase::Idle => {
                                "Checks silently on launch for new releases.".to_string()
                            }
                        })
                        .size(11.5)
                        .color(if state.update_phase == updater::UpdatePhase::Error {
                            style::DANGER
                        } else {
                            style::TEXT_MUTED
                        }),
                    ]
                    .spacing(2)
                    .width(Fill),
                    if state.update_phase == updater::UpdatePhase::Available {
                        button(text("Update Now").size(12).font(FONT_MEDIUM))
                            .padding([7, 14])
                            .style(style::primary_button)
                            .on_press(Message::InstallUpdateClicked)
                    } else if state.update_phase == updater::UpdatePhase::Checking
                        || state.update_phase == updater::UpdatePhase::Downloading
                    {
                        button(text("Working...").size(12).font(FONT_MEDIUM))
                            .padding([7, 14])
                            .style(style::secondary_button)
                    } else {
                        button(text("Check for Updates").size(12).font(FONT_MEDIUM))
                            .padding([7, 13])
                            .style(style::secondary_button)
                            .on_press(Message::CheckForUpdates(true))
                    },
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            )
            .padding([16, 20]),
            style::h_divider(),
            container(
                column![
                    row![
                        text("Wallpapers").size(12).font(FONT_MEDIUM).color(style::TEXT_SECONDARY).width(96),
                        text(wallpapers_dir.display().to_string())
                            .size(11.5)
                            .font(FONT_MONO)
                            .color(style::TEXT_MUTED),
                    ]
                    .align_y(Alignment::Center),
                    row![
                        text("Data Dir").size(12).font(FONT_MEDIUM).color(style::TEXT_SECONDARY).width(96),
                        text(local_data_dir().display().to_string())
                            .size(11.5)
                            .font(FONT_MONO)
                            .color(style::TEXT_MUTED),
                    ]
                    .align_y(Alignment::Center),
                    text("Closing this window exits wallper-ui.exe completely (0 MB UI RAM) while wallper-core stays in the tray.")
                        .size(11.5)
                        .color(style::TEXT_MUTED),
                    Space::new().height(2),
                    row![
                        button(text("Open Wallpapers").size(12).font(FONT_MEDIUM))
                            .padding([7, 13])
                            .style(style::secondary_button)
                            .on_press(Message::OpenFolder(wallpapers_dir)),
                        button(text("Open Data Folder").size(12).font(FONT_MEDIUM))
                            .padding([7, 13])
                            .style(style::secondary_button)
                            .on_press(Message::OpenFolder(local_data_dir())),
                        button(text("Reload Catalog").size(12).font(FONT_MEDIUM))
                            .padding([7, 13])
                            .style(style::ghost_button)
                            .on_press(Message::ReloadClicked),
                    ]
                    .spacing(8),
                ]
                .spacing(10),
            )
            .padding([16, 20]),
        ],
    )
    .width(Fill)
    .style(style::sheet_surface);

    let scroll_body = column![
        column![
            text("ENGINE TELEMETRY")
                .size(11)
                .font(FONT_SEMIBOLD)
                .color(style::TEXT_MUTED),
            telemetry_sheet,
        ]
        .spacing(8),
        column![
            text("PERFORMANCE")
                .size(11)
                .font(FONT_SEMIBOLD)
                .color(style::TEXT_MUTED),
            perf_sheet,
        ]
        .spacing(8),
        column![
            text("SYSTEM & STORAGE")
                .size(11)
                .font(FONT_SEMIBOLD)
                .color(style::TEXT_MUTED),
            system_sheet,
        ]
        .spacing(8),
    ]
    .spacing(18);

    column![
        header,
        scrollable(container(scroll_body).padding(SCROLL_PAD))
            .height(Fill)
            .style(style::studio_scrollable),
    ]
    .spacing(16)
    .height(Fill)
    .into()
}

fn fps_chip(fps: f32, current: f32) -> Element<'static, Message> {
    let selected = (current - fps).abs() < 0.5;
    button(text(format!("{fps:.0}")).size(11.5).font(FONT_MONO))
        .padding([5, 11])
        .style(style::option_pill(selected))
        .on_press(Message::SetTargetFpsPreset(fps))
        .into()
}

fn metric_cell<'a>(label: &'a str, value: &str) -> Element<'a, Message> {
    column![
        text(label)
            .size(10)
            .font(FONT_SEMIBOLD)
            .color(style::TEXT_MUTED),
        text(value.to_string())
            .size(18)
            .font(FONT_SEMIBOLD)
            .color(style::TEXT_PRIMARY),
    ]
    .spacing(4)
    .width(Fill)
    .into()
}

fn view_update_banner(state: &WallperUi) -> Option<Element<'_, Message>> {
    if state.update_dismissed {
        return None;
    }
    let info = state.update_info.as_ref()?;
    match state.update_phase {
        updater::UpdatePhase::Available
        | updater::UpdatePhase::Downloading
        | updater::UpdatePhase::Installing
        | updater::UpdatePhase::Error => {}
        _ => return None,
    }

    let (subtitle, accent_col) = match state.update_phase {
        updater::UpdatePhase::Downloading => (
            "Downloading installer from GitHub Releases...".to_string(),
            style::LIVE,
        ),
        updater::UpdatePhase::Installing => ("Launching installer...".to_string(), style::LIVE),
        updater::UpdatePhase::Error => (
            state
                .update_error
                .clone()
                .unwrap_or_else(|| "Download failed.".to_string()),
            style::DANGER,
        ),
        _ => (
            info.notes
                .clone()
                .unwrap_or_else(|| "A newer Wallper release is ready to install.".to_string()),
            style::LIVE,
        ),
    };

    let primary_action: Element<'_, Message> = match state.update_phase {
        updater::UpdatePhase::Downloading => {
            button(text("Downloading...").size(11.5).font(FONT_MEDIUM))
                .padding([6, 13])
                .style(style::secondary_button)
                .into()
        }
        updater::UpdatePhase::Installing => {
            button(text("Installing...").size(11.5).font(FONT_MEDIUM))
                .padding([6, 13])
                .style(style::secondary_button)
                .into()
        }
        _ => button(
            text(if info.asset_url.is_some() {
                "Update Now"
            } else {
                "Download"
            })
            .size(11.5)
            .font(FONT_MEDIUM),
        )
        .padding([6, 14])
        .style(style::primary_button)
        .on_press(Message::InstallUpdateClicked)
        .into(),
    };

    Some(
        container(
            row![
                container(Space::new().width(8).height(8)).style(style::dot_badge(accent_col)),
                column![
                    row![
                        text(format!("Wallper v{} available", info.version))
                            .size(13)
                            .font(FONT_SEMIBOLD)
                            .color(style::TEXT_PRIMARY),
                        text(format!("({})", info.tag))
                            .size(10.5)
                            .font(FONT_MONO)
                            .color(style::TEXT_MUTED),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                    text(subtitle).size(11.5).color(style::TEXT_SECONDARY),
                ]
                .spacing(2)
                .width(Fill),
                button(text("Notes").size(11.5))
                    .padding([6, 10])
                    .style(style::ghost_button)
                    .on_press(Message::OpenReleasePage(info.release_url.clone())),
                button(text("Later").size(11.5))
                    .padding([6, 10])
                    .style(style::ghost_button)
                    .on_press(Message::DismissUpdateBanner),
                primary_action,
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        )
        .padding([11, 14])
        .width(Fill)
        .style(style::sheet_surface)
        .into(),
    )
}

fn view_status_bar(state: &WallperUi) -> Element<'_, Message> {
    let (_, dot_col, _) = engine_status(state);
    let msg_color = if state.status_is_error {
        style::DANGER
    } else {
        style::TEXT_MUTED
    };
    let right_text = state
        .snapshot
        .as_ref()
        .and_then(|s| s.health.as_ref())
        .map(|h| {
            format!(
                "PID {}  ·  {:.0} MB  ·  {:.0} FPS",
                h.pid,
                h.memory.private_working_set_mb,
                if h.paused { 0.0 } else { h.fps }
            )
        })
        .unwrap_or_else(|| "Offline".to_string());

    container(
        row![
            container(Space::new().width(6).height(6)).style(style::dot_badge(if state.status_is_error {
                style::DANGER
            } else {
                dot_col
            })),
            text(&state.status_banner).size(11).color(msg_color),
            Space::new().width(Fill),
            text(right_text)
                .size(10.5)
                .font(FONT_MONO)
                .color(style::TEXT_MUTED),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding([9, 28])
    .width(Fill)
    .style(style::sidebar_surface)
    .into()
}
