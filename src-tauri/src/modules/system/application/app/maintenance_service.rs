//! Application-level maintenance service.
//!
//! Extracts the vacuum-db + prune-thumbnails orchestration that
//! was previously inlined in `settings_cmds.rs`.

use crate::shared::errors::AppError;
use std::path::Path;

use sqlx::SqlitePool;

/// Run all maintenance tasks and return the number of pruned thumbnails.
pub async fn run_maintenance_counts(
    pool: &SqlitePool,
    app_data_dir: &Path,
) -> Result<u64, AppError> {
    use crate::platform::images::thumbnail_cache::{ThumbnailCache, THUMBNAIL_RETENTION_DAYS};

    // 1. Vacuum DB
    crate::modules::system::adapters::sqlite::settings::vacuum_database(pool).await?;

    // 2. Prune thumbnails nothing has looked at in a while.
    //
    // This used to prune "orphans", keeping only cache entries whose key
    // matched an `objects.thumbnail_path`. But the cache is keyed by the image
    // file found *inside a mod folder*, and object thumbnails are a different
    // population entirely — so the keep-set almost never matched and every run
    // wiped the whole folder-grid cache while reporting it as cleanup. Age is
    // a predicate this layer can actually evaluate correctly.
    let app_data_dir_owned = app_data_dir.to_path_buf();
    let pruned_count = tokio::task::spawn_blocking(move || {
        ThumbnailCache::clear_old_cache_for_app_data(&app_data_dir_owned, THUMBNAIL_RETENTION_DAYS)
    })
    .await
    .map_err(|error| AppError::Io(error.to_string()))??;

    // 3. Prune expired action history, auto-checkpoints, and collection revisions.
    // Callers with ConfigService should invoke `prune_history_with_settings` instead.
    Ok(pruned_count as u64)
}

/// Prune action history, auto-checkpoints, and collection revisions using configured retention limits.
pub async fn prune_history_with_settings(
    pool: &SqlitePool,
    settings: &crate::modules::settings::api::config::models::HistorySettings,
) -> Result<u64, AppError> {
    crate::modules::history::api::prune_history_for_all_games(
        pool,
        Some(i64::from(settings.max_single_toggles)),
        Some(i64::from(settings.max_structural_entries)),
        Some(i64::from(settings.retention_days)),
        Some(i64::from(settings.max_auto_checkpoints)),
    )
    .await
}
