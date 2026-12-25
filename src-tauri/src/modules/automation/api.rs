pub use super::application::*;

pub(crate) fn toggle_overlay_from_tray(
    app: &tauri::AppHandle,
) -> Result<bool, crate::shared::errors::AppError> {
    super::adapters::tauri::overlay_cmds::toggle_overlay_from_tray(app)
}

pub(crate) fn reset_overlay_position(
    app: &tauri::AppHandle,
) -> Result<(), crate::shared::errors::AppError> {
    super::adapters::tauri::overlay_cmds::reset_overlay_position_internal(app)
}

pub(crate) fn update_hotkey_notice_runtime(
    app: &tauri::AppHandle,
    status: &crate::modules::reconciliation::api::disk_reconcile::types::RuntimeSyncStatus,
) {
    super::adapters::tauri::hotkey_notice::update_runtime_status(app, status);
}

#[cfg(debug_assertions)]
pub mod testing {
    pub mod adapters {
        pub use super::super::super::adapters::*;
    }
    pub mod application {
        pub use super::super::super::application::*;
    }
}
