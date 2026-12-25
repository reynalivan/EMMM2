use crate::shared::errors::AppError;
use crate::shared::sync::lock;
use notify::RecursiveMode;
use notify_debouncer_full::{DebounceEventResult, Debouncer, RecommendedCache};
use serde::Serialize;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;
use tauri::Emitter;

type InboxWatcher = Debouncer<notify::RecommendedWatcher, RecommendedCache>;

struct ActiveInboxWatcher {
    game_id: String,
    raw_root_key: String,
    root_key: String,
    _watcher: InboxWatcher,
}

#[derive(Clone)]
pub struct ModInboxWatcherState {
    lifecycle: std::sync::Arc<Mutex<()>>,
    active: std::sync::Arc<Mutex<Option<ActiveInboxWatcher>>>,
}

impl ModInboxWatcherState {
    pub fn new() -> Self {
        Self {
            lifecycle: std::sync::Arc::new(Mutex::new(())),
            active: std::sync::Arc::new(Mutex::new(None)),
        }
    }
}

impl Default for ModInboxWatcherState {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ModInboxChangedPayload {
    pub game_id: String,
    pub root_path: String,
    pub error: Option<String>,
}

fn normalize_root_key(root: &Path) -> String {
    let canonical = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    crate::shared::path_key::exact_location_key_for_path(&canonical)
}

fn path_matches_dir_prefix(path_key: &str, dir_key: &str) -> bool {
    path_key == dir_key
        || path_key
            .strip_prefix(dir_key)
            .is_some_and(|rest| rest.starts_with('/'))
}

fn event_touches_processed(
    event: &notify_debouncer_full::DebouncedEvent,
    processed_dir: &Path,
) -> bool {
    let processed_key = crate::shared::path_key::exact_location_key_for_path(processed_dir);
    !event.paths.is_empty()
        && event.paths.iter().all(|path| {
            let key = crate::shared::path_key::exact_location_key_for_path(path);
            path_matches_dir_prefix(&key, &processed_key)
        })
}

pub fn start(
    app: tauri::AppHandle,
    state: &ModInboxWatcherState,
    game_id: &str,
    root: &Path,
) -> Result<(), AppError> {
    if !root.is_dir() {
        return Err(AppError::Validation(format!(
            "Create the Mod Inbox folder before watching it: {}",
            root.display()
        )));
    }
    let canonical_root = root.canonicalize()?;
    let _lifecycle = lock(&state.lifecycle);
    let raw_root_key = crate::shared::path_key::exact_location_key_for_path(root);
    let root_key = crate::shared::path_key::exact_location_key_for_path(&canonical_root);
    let processed_dir = canonical_root.join("Processed");
    let callback_game_id = game_id.to_string();
    let callback_root = canonical_root.to_string_lossy().into_owned();
    let callback_app = app;
    let mut watcher = notify_debouncer_full::new_debouncer(
        Duration::from_millis(500),
        None,
        move |result: DebounceEventResult| {
            let error = match result {
                Ok(events) => {
                    let relevant = events.iter().any(|event| {
                        !matches!(event.kind, notify::EventKind::Access(_))
                            && !event_touches_processed(event, &processed_dir)
                    });
                    if !relevant {
                        return;
                    }
                    None
                }
                Err(errors) => Some(
                    errors
                        .into_iter()
                        .map(|error| error.to_string())
                        .collect::<Vec<_>>()
                        .join("; "),
                ),
            };
            let _ = callback_app.emit(
                "mod-inbox://changed",
                ModInboxChangedPayload {
                    game_id: callback_game_id.clone(),
                    root_path: callback_root.clone(),
                    error,
                },
            );
        },
    )
    .map_err(|error| AppError::Io(format!("Could not start Mod Inbox watcher: {error}")))?;
    watcher
        .watch(&canonical_root, RecursiveMode::Recursive)
        .map_err(|error| AppError::Io(format!("Could not watch Mod Inbox: {error}")))?;

    *lock(&state.active) = Some(ActiveInboxWatcher {
        game_id: game_id.to_string(),
        raw_root_key,
        root_key,
        _watcher: watcher,
    });
    Ok(())
}

pub fn stop(state: &ModInboxWatcherState, game_id: &str, root_path: &str) {
    let _lifecycle = lock(&state.lifecycle);
    let raw_key = crate::shared::path_key::exact_location_key_for_path(Path::new(root_path));
    let target_key = normalize_root_key(Path::new(root_path));
    let mut active = lock(&state.active);
    if active.as_ref().is_some_and(|watcher| {
        watcher.game_id == game_id
            && (watcher.root_key == target_key
                || watcher.raw_root_key == raw_key
                || watcher.root_key == raw_key)
    }) {
        *active = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_ignores_mismatched_game_or_root() {
        let state = ModInboxWatcherState::new();
        stop(&state, "game-1", "C:/Inbox");
        assert!(lock(&state.active).is_none());
    }

    #[test]
    fn normalize_root_key_matches_case_and_separators() {
        assert_eq!(
            normalize_root_key(Path::new("C:\\Inbox\\Mods")),
            normalize_root_key(Path::new("c:/inbox/mods"))
        );
    }

    #[test]
    fn event_touches_processed_ignores_only_processed_subtree() {
        let processed = Path::new("C:/Inbox/Processed");
        let processed_event = notify_debouncer_full::DebouncedEvent::new(
            notify::Event::new(notify::EventKind::Any)
                .add_path("C:/Inbox/Processed/mod.zip".into()),
            std::time::Instant::now(),
        );
        let ready_event = notify_debouncer_full::DebouncedEvent::new(
            notify::Event::new(notify::EventKind::Any).add_path("C:/Inbox/new.zip".into()),
            std::time::Instant::now(),
        );
        assert!(event_touches_processed(&processed_event, processed));
        assert!(!event_touches_processed(&ready_event, processed));

        let mixed_case = notify_debouncer_full::DebouncedEvent::new(
            notify::Event::new(notify::EventKind::Any)
                .add_path("c:\\inbox\\processed\\sub\\mod.zip".into()),
            std::time::Instant::now(),
        );
        let sibling_prefix = notify_debouncer_full::DebouncedEvent::new(
            notify::Event::new(notify::EventKind::Any)
                .add_path("C:/Inbox/ProcessedV2/mod.zip".into()),
            std::time::Instant::now(),
        );
        assert!(event_touches_processed(&mixed_case, processed));
        assert!(!event_touches_processed(&sibling_prefix, processed));
    }
}
