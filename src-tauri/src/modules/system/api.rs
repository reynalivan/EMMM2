pub(crate) use super::adapters::sqlite;
pub(crate) use super::adapters::tauri::theme_cmds::{
    list_theme_metadata_from_dir, parse_theme_bytes, save_theme_to_dir, BUILTIN_THEME_IDS,
};
pub use super::application::app::app_service::sync_asset_protocol_scope;
pub use super::application::file_lock::{
    bind_file_lock_scope, file_lock_retry_identities, rebind_file_lock_error,
    register_file_lock_with_identity, validate_file_lock_recovery,
    validate_file_lock_recovery_for_game, validate_file_lock_recovery_for_paths,
    validate_file_lock_replay_scope,
};
pub use super::application::game_detector::{
    focused_game_window, foreground_game_id, running_game_ids, GameWindowGeometry,
};
pub use super::application::*;
pub(crate) use super::domain;
pub use super::domain::file_lock::{FileLockDiscoveryStatus, FileLockProcess, FileLockReport};

#[cfg(debug_assertions)]
pub mod testing {
    pub mod adapters {
        pub use super::super::super::adapters::*;
    }
    pub mod domain {
        pub use super::super::super::domain::*;
    }
    pub mod application {
        pub use super::super::super::application::*;
    }
}
