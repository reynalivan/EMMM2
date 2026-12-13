use super::*;

#[specta::specta]
#[tauri::command]
pub async fn run_maintenance(
    app: tauri::AppHandle,
    pool: State<'_, sqlx::SqlitePool>,
) -> Result<u64, AppError> {
    use tauri::Manager;
    let app_data_dir = app.path().app_data_dir()?;
    crate::modules::system::api::app::maintenance_service::run_maintenance_counts(
        pool.inner(),
        &app_data_dir,
    )
    .await
}

#[specta::specta]
#[tauri::command]
pub async fn clear_old_thumbnails() -> Result<u64, AppError> {
    use crate::platform::images::thumbnail_cache::{ThumbnailCache, THUMBNAIL_RETENTION_DAYS};
    let pruned = tokio::task::spawn_blocking(move || {
        ThumbnailCache::clear_old_cache(THUMBNAIL_RETENTION_DAYS)
    })
    .await
    .map_err(|error| AppError::Io(format!("Thumbnail cleanup task failed: {error}")))??;
    Ok(pruned as u64)
}
