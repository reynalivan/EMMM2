use super::preview_cmds::{run_exempt_suppressed_folder_mutation, FolderMutationOutput};
use crate::modules::library::application::ini::document::MAX_PARSEABLE_INI_BYTES;
use crate::modules::library::application::ini::encoding::decode_ini_bytes;
use crate::modules::matching::api::deep_matcher::analysis::content::extract_hashes_from_ini_text;
use crate::modules::matching::api::deep_matcher::MasterDb;
use crate::modules::mutation::coordinator::MutationExemption;
use crate::modules::reconciliation::api::disk_reconcile::path_classifier::VISIBILITY_FILE;
use crate::modules::settings::api::config::ConfigService;
use crate::modules::workspace::api::scanner::watcher::WatcherState;
use crate::platform::fs::guard::{validate_mod_target_path, validate_path};
use crate::shared::errors::AppError;
use std::collections::{BTreeSet, HashMap};
use std::path::Path;

#[cfg(test)]
#[path = "tests/thumbnail_cmds_tests.rs"]
mod tests;

/// Lazily resolve thumbnail for a single mod folder.
/// Called per-card from the frontend after the folder list is rendered.
/// Delegates to ThumbnailCache::resolve() which caps concurrency (4 max),
/// checks folder-keyed L1, falls back to FS traversal + image processing,
/// and finally resolves a non-destructive read-only catalog/INI-hash portrait
/// if no local thumbnail exists on disk.
#[tauri::command]
#[specta::specta]
pub async fn get_mod_thumbnail(
    app: tauri::AppHandle,
    config: tauri::State<'_, ConfigService>,
    pool: tauri::State<'_, sqlx::SqlitePool>,
    game_id: String,
    folder_path: String,
) -> Result<Option<String>, AppError> {
    let folder = validate_path(&config, &game_id, &folder_path)?;
    resolve_thumbnail_with_catalog_fallback(Some(&app), pool.inner(), &config, &game_id, &folder)
        .await
}

const MAX_THUMBNAIL_BATCH: usize = 64;
const THUMBNAIL_BATCH_CONCURRENCY: usize = 4;

/// Batch variant of [`get_mod_thumbnail`]: resolves up to `MAX_THUMBNAIL_BATCH` folders in
/// one IPC round-trip. Results keep the input order; a folder that fails validation or
/// resolution yields `None` so one bad path never fails the whole batch.
#[tauri::command]
#[specta::specta]
pub async fn get_mod_thumbnails(
    app: tauri::AppHandle,
    config: tauri::State<'_, ConfigService>,
    pool: tauri::State<'_, sqlx::SqlitePool>,
    game_id: String,
    folder_paths: Vec<String>,
) -> Result<Vec<Option<String>>, AppError> {
    use futures_util::StreamExt;

    if folder_paths.len() > MAX_THUMBNAIL_BATCH {
        return Err(AppError::Validation(format!(
            "Too many thumbnails requested at once (max {MAX_THUMBNAIL_BATCH})."
        )));
    }
    let config = config.inner();
    let pool = pool.inner();
    let app = &app;
    let game_id = game_id.as_str();

    Ok(futures_util::stream::iter(folder_paths)
        .map(|folder_path| async move {
            let folder = validate_path(config, game_id, &folder_path).ok()?;
            resolve_thumbnail_with_catalog_fallback(Some(app), pool, config, game_id, &folder)
                .await
                .ok()
                .flatten()
        })
        .buffered(THUMBNAIL_BATCH_CONCURRENCY)
        .collect()
        .await)
}

pub(crate) async fn resolve_thumbnail_with_catalog_fallback(
    app: Option<&tauri::AppHandle>,
    pool: &sqlx::SqlitePool,
    config: &ConfigService,
    game_id: &str,
    folder: &Path,
) -> Result<Option<String>, AppError> {
    use crate::platform::images::thumbnail_cache::ThumbnailCache;

    if let Some(local_cached) = ThumbnailCache::resolve(&folder.to_string_lossy()).await? {
        return Ok(Some(local_cached));
    }

    let Some(mods_root) = config.mods_root_for(game_id) else {
        return Ok(None);
    };
    if let Some(object_portrait) =
        query_object_portrait_fallback(pool, &mods_root, game_id, folder).await?
    {
        return Ok(Some(object_portrait));
    }

    let Some(app_handle) = app else {
        return Ok(None);
    };
    let game_type = config.with_settings(|settings| {
        settings
            .games
            .iter()
            .find(|game| game.id == game_id)
            .map(|game| game.game_type as i32)
    });
    let Some(game_type) = game_type else {
        return Ok(None);
    };
    let Ok(master_db) =
        crate::modules::workspace::api::scanner::master_db::get_cached(app_handle, game_type).await
    else {
        return Ok(None);
    };
    let folder_buf = folder.to_path_buf();
    tokio::task::spawn_blocking(move || match_ini_hash_portrait(&folder_buf, &master_db))
        .await
        .map_err(|error| AppError::Io(format!("Hash portrait fallback failed: {error}")))
}

async fn query_object_portrait_fallback(
    pool: &sqlx::SqlitePool,
    mods_root: &Path,
    game_id: &str,
    folder: &Path,
) -> Result<Option<String>, AppError> {
    let key = crate::shared::path_key::folder_path_key(
        &folder.to_string_lossy(),
        Some(&mods_root.to_string_lossy()),
    );
    let (mod_object_thumb, direct_object_thumb) =
        crate::modules::library::adapters::sqlite::mods::find_object_thumbnail_by_mod_or_object_key(
            pool, game_id, &key,
        )
        .await?;
    if let Some(thumb) = mod_object_thumb.filter(|value| is_usable_portrait(value)) {
        return Ok(Some(thumb));
    }
    Ok(direct_object_thumb.filter(|value| is_usable_portrait(value)))
}

pub(crate) fn match_ini_hash_portrait(folder: &Path, master_db: &MasterDb) -> Option<String> {
    if !folder.is_dir() || master_db.indexes.hash_index.is_empty() {
        return None;
    }

    let mut observed_hashes: BTreeSet<String> = BTreeSet::new();
    let Ok(entries) = std::fs::read_dir(folder) else {
        return None;
    };
    let mut ini_paths = Vec::new();
    for entry in entries.flatten() {
        if ini_paths.len() >= 10 {
            break;
        }
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if !ft.is_file() {
            continue;
        }
        let path = entry.path();
        if path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("ini"))
            && !path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.eq_ignore_ascii_case("desktop.ini"))
        {
            ini_paths.push(path);
        }
    }

    for path in ini_paths {
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if meta.len() > MAX_PARSEABLE_INI_BYTES {
            continue;
        }
        let Ok(bytes) = crate::platform::fs::shared_read::read_bytes_shared(
            &path,
            Some(MAX_PARSEABLE_INI_BYTES),
        ) else {
            continue;
        };
        let (decoded, _, _) = decode_ini_bytes(&bytes);
        for hash in extract_hashes_from_ini_text(&decoded) {
            observed_hashes.insert(hash);
        }
    }

    if observed_hashes.is_empty() {
        return None;
    }

    let mut votes: HashMap<usize, usize> = HashMap::new();
    for hash in &observed_hashes {
        if let Some(posting) = master_db.indexes.hash_index.get(hash) {
            for &entry_id in posting {
                *votes.entry(entry_id).or_default() += 1;
            }
        }
    }
    let (&best_entry_id, &best_count) = votes.iter().max_by_key(|(_, count)| *count)?;
    let tied_top_count = votes.values().filter(|count| **count == best_count).count();
    if tied_top_count > 1 {
        return None;
    }
    let entry = master_db.entries.get(best_entry_id)?;
    entry
        .thumbnail_path
        .as_deref()
        .filter(|value| is_usable_portrait(value))
        .map(str::to_string)
}

fn is_usable_portrait(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return false;
    }
    if trimmed.starts_with("https://") {
        return true;
    }
    let path = Path::new(trimmed);
    path.is_absolute() && path.is_file()
}

/// Delete the thumbnail file for a mod folder (if found) and invalidate cache.
#[tauri::command]
#[specta::specta]
pub async fn delete_mod_thumbnail(
    app: tauri::AppHandle,
    config: tauri::State<'_, ConfigService>,
    pool: tauri::State<'_, sqlx::SqlitePool>,
    watcher: tauri::State<'_, WatcherState>,
    op_lock: tauri::State<'_, crate::modules::mutation::coordinator::MutationCoordinator>,
    game_id: String,
    folder_path: String,
) -> Result<(), AppError> {
    use crate::modules::workspace::api::scanner::core::thumbnail::find_thumbnail;
    use crate::platform::images::thumbnail_cache::ThumbnailCache;

    let path = validate_mod_target_path(&config, &game_id, &folder_path)?;
    run_exempt_suppressed_folder_mutation(
        &app,
        &config,
        pool.inner(),
        &op_lock,
        &watcher,
        &game_id,
        &path,
        MutationExemption::Thumbnail,
        || Ok(()),
        move |root| {
            let mut echo_paths = Vec::new();
            if let Some(thumb_path) = find_thumbnail(root) {
                crate::modules::library::application::mods::preview_image::remove_preview_image(
                    root,
                    &thumb_path,
                )?;
                echo_paths.push(thumb_path);
                echo_paths.push(root.join(VISIBILITY_FILE));
            }

            // Always invalidate the folder-keyed cache entry regardless of whether a file was found.
            ThumbnailCache::invalidate_folder(&root.to_string_lossy());
            Ok(FolderMutationOutput {
                value: (),
                echo_paths,
            })
        },
    )
    .await?;
    let _ = crate::modules::history::api::record_best_effort(
        pool.inner(),
        crate::modules::history::api::NewHistoryRecord::info_only(
            game_id,
            crate::modules::history::api::HistoryCategory::Classification,
            "mod-thumbnail-delete",
            "Deleted mod thumbnail",
        )
        .with_step(crate::modules::history::api::NewHistoryStep::simple(
            0,
            "metadata",
            "mod",
            Some(folder_path),
            None,
        )),
    )
    .await;
    Ok(())
}
