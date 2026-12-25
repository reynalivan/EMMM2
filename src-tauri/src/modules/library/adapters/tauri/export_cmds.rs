//! Tauri commands for clean modpack export and offline share-code decoding.

use crate::modules::library::application::export::{
    self,
    share_code::{self, ModpackSharePayload},
    ModpackExportPreview, ModpackExportRequest, ModpackExportResult,
};
use crate::modules::settings::api::config::ConfigService;
use crate::shared::errors::AppError;
use sqlx::SqlitePool;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use tauri::{AppHandle, State};

static EXPORT_CANCEL_FLAG: OnceLock<Arc<AtomicBool>> = OnceLock::new();
static EXPORT_IN_PROGRESS: AtomicBool = AtomicBool::new(false);

struct ExportInProgressGuard;

impl ExportInProgressGuard {
    fn try_acquire() -> Result<Self, AppError> {
        if EXPORT_IN_PROGRESS
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(AppError::Validation(
                "Another modpack export is already in progress".to_string(),
            ));
        }
        Ok(Self)
    }
}

impl Drop for ExportInProgressGuard {
    fn drop(&mut self) {
        EXPORT_IN_PROGRESS.store(false, Ordering::Release);
    }
}

fn active_cancel_flag() -> Arc<AtomicBool> {
    EXPORT_CANCEL_FLAG
        .get_or_init(|| Arc::new(AtomicBool::new(false)))
        .clone()
}

#[specta::specta]
#[tauri::command]
pub async fn preview_modpack_export(
    request: ModpackExportRequest,
    config: State<'_, ConfigService>,
    pool: State<'_, SqlitePool>,
) -> Result<ModpackExportPreview, AppError> {
    let mods_root = config.require_mods_root(&request.game_id)?;
    export::preview_modpack_export(pool.inner(), &mods_root, &request).await
}

#[specta::specta]
#[tauri::command]
pub async fn execute_modpack_export(
    app: AppHandle,
    request: ModpackExportRequest,
    config: State<'_, ConfigService>,
    pool: State<'_, SqlitePool>,
) -> Result<ModpackExportResult, AppError> {
    let _guard = ExportInProgressGuard::try_acquire()?;
    let mods_root = config.require_mods_root(&request.game_id)?;
    let flag = active_cancel_flag();
    flag.store(false, Ordering::Relaxed);
    export::execute_modpack_export(Some(&app), pool.inner(), &mods_root, &request, flag).await
}

#[specta::specta]
#[tauri::command]
pub fn cancel_modpack_export() {
    active_cancel_flag().store(true, Ordering::Relaxed);
}

#[specta::specta]
#[tauri::command]
pub fn decode_modpack_share_code(code: String) -> Result<ModpackSharePayload, AppError> {
    share_code::decode_share_code(&code)
}
