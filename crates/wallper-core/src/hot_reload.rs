use crate::tray::CoreCommand;
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::path::Path;
use std::sync::mpsc::Sender;

pub struct HotReloadWatcher {
    _watcher: RecommendedWatcher,
}

impl HotReloadWatcher {
    pub fn start(
        wallpapers_dir: &Path,
        cmd_tx: Sender<CoreCommand>,
        wake_fn: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            if let Ok(event) = res {
                if matches!(
                    event.kind,
                    EventKind::Modify(_) | EventKind::Create(_) | EventKind::Remove(_)
                ) {
                    if !event.paths.is_empty() {
                        let _ = cmd_tx.send(CoreCommand::HotReloadPaths(event.paths));
                        wake_fn();
                    }
                }
            }
        })
        .map_err(|err| format!("Failed to start file watcher: {err}"))?;

        if wallpapers_dir.is_dir() {
            watcher
                .watch(wallpapers_dir, RecursiveMode::Recursive)
                .map_err(|err| format!("Failed to watch {}: {err}", wallpapers_dir.display()))?;
        }

        Ok(Self { _watcher: watcher })
    }
}
