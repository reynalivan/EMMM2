use super::*;

fn prune_discover_and_variant_caches(
    app_data_dir: Option<&std::path::Path>,
    app_cache_dir: Option<&std::path::Path>,
) -> usize {
    use crate::platform::images::thumbnail_cache::THUMBNAIL_RETENTION_DAYS;
    let thumbs = app_data_dir
        .map(|dir| {
            crate::modules::discover::api::thumbnail::prune_thumbnail_cache(
                dir,
                THUMBNAIL_RETENTION_DAYS,
            )
        })
        .unwrap_or(0);
    let feeds = app_cache_dir
        .map(|dir| {
            crate::modules::discover::api::client::prune_disk_feed_cache(
                dir,
                THUMBNAIL_RETENTION_DAYS,
            )
        })
        .unwrap_or(0);
    let variants = app_cache_dir
        .map(|dir| {
            crate::modules::library::api::mods::preview_variants::prune_preview_variants(
                dir,
                THUMBNAIL_RETENTION_DAYS,
            )
        })
        .unwrap_or(0);
    thumbs + feeds + variants
}

#[specta::specta]
#[tauri::command]
pub async fn run_maintenance(
    app: tauri::AppHandle,
    pool: State<'_, sqlx::SqlitePool>,
) -> Result<u64, AppError> {
    use tauri::Manager;
    let app_data_dir = app.path().app_data_dir()?;
    let app_cache_dir = app.path().app_cache_dir().ok();
    let mut total = crate::modules::system::api::app::maintenance_service::run_maintenance_counts(
        pool.inner(),
        &app_data_dir,
    )
    .await?;
    if let Some(config) = app.try_state::<ConfigService>() {
        let history_settings = config.get_settings().history;
        if let Err(err) =
            crate::modules::system::api::app::maintenance_service::prune_history_with_settings(
                pool.inner(),
                &history_settings,
            )
            .await
        {
            log::warn!("Failed to prune action history during maintenance: {err}");
        }
    }

    let discover_pruned = tokio::task::spawn_blocking(move || {
        prune_discover_and_variant_caches(Some(&app_data_dir), app_cache_dir.as_deref())
    })
    .await
    .map_err(|error| AppError::Io(error.to_string()))?;

    total += discover_pruned as u64;
    Ok(total)
}

#[specta::specta]
#[tauri::command]
pub async fn clear_old_thumbnails(app: tauri::AppHandle) -> Result<u64, AppError> {
    use crate::platform::images::thumbnail_cache::{ThumbnailCache, THUMBNAIL_RETENTION_DAYS};
    use tauri::Manager;
    let app_data_dir = app.path().app_data_dir().ok();
    let app_cache_dir = app.path().app_cache_dir().ok();
    let pruned = tokio::task::spawn_blocking(move || -> Result<usize, AppError> {
        let base = ThumbnailCache::clear_old_cache(THUMBNAIL_RETENTION_DAYS)?;
        let extra =
            prune_discover_and_variant_caches(app_data_dir.as_deref(), app_cache_dir.as_deref());
        Ok(base + extra)
    })
    .await
    .map_err(|error| AppError::Io(format!("Thumbnail cleanup task failed: {error}")))??;
    Ok(pruned as u64)
}
