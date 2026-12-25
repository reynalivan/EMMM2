use crate::platform::fs::guard::ValidatedPath;
use crate::shared::errors::AppError;
use sqlx::SqlitePool;
use std::path::Path;

/// Set the category for the mod's owning Object and every sibling mod.
///
/// A mod inherits its Object category; allowing a terminal folder to carry a
/// contradictory `object_type` makes category filters and randomizer disagree.
pub async fn set_mod_category(
    pool: &SqlitePool,
    game_id: &str,
    canonical_path: &ValidatedPath,
    category: &str,
) -> Result<(), AppError> {
    let folder_path_str = canonical_path.to_string_lossy();

    let exists = crate::modules::library::adapters::sqlite::mods::get_mod_id_and_object_id_by_path(
        pool,
        &folder_path_str,
        game_id,
    )
    .await?;

    let Some((_mod_id, Some(object_id))) = exists else {
        return Err(AppError::NotFound(
            "Mod must belong to an Object before its category can be changed. Please sync first."
                .to_string(),
        ));
    };

    crate::modules::catalog::api::objects::mutate::set_object_and_mods_category(
        pool, game_id, &object_id, category,
    )
    .await?;

    Ok(())
}

/// Update the thumbnail for a mod folder.
/// Normalizes the source image into the reserved thumbnail file in the mod folder.
/// This never reuses the source file name, which could collide with a mod asset.
pub fn update_mod_thumbnail(
    target_dir: &ValidatedPath,
    source_path: &str,
) -> Result<String, AppError> {
    let source_path_obj =
        crate::modules::library::application::mods::preview_ops::validate_thumbnail_source_path(
            source_path,
        )?;

    let source_bytes =
        crate::modules::library::application::mods::preview_ops::read_bounded_image_bytes(
            &source_path_obj,
        )?;
    let normalized =
        crate::modules::library::application::mods::preview_ops::normalize_thumbnail_png(
            &source_bytes,
        )?;
    let new_thumbnail_path =
        crate::modules::library::application::mods::preview_image::write_custom_thumbnail(
            target_dir,
            &normalized,
        )?;

    Ok(new_thumbnail_path.to_string_lossy().to_string())
}

pub async fn toggle_mod_safe(
    pool: &SqlitePool,
    game_id: &str,
    full_path: &ValidatedPath,
    safe: bool,
) -> Result<(), AppError> {
    let game_mod_path = crate::modules::games::api::sqlite::game::get_mod_path(pool, game_id)
        .await?
        .ok_or_else(|| AppError::NotFound("Game not found or has no mods_path".to_string()))?;

    let base = std::path::Path::new(&game_mod_path);
    let rel_path = full_path
        .strip_prefix(base)
        .unwrap_or(full_path)
        .to_string_lossy()
        .to_string();

    let info_path = full_path.join("info.json");
    let write_folder = full_path.as_ref().to_path_buf();
    let write_info_path = info_path.clone();
    let previous = tokio::task::spawn_blocking(move || -> Result<Option<Vec<u8>>, AppError> {
        let previous = match std::fs::read(&write_info_path) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(error.into()),
        };
        let update = crate::modules::library::application::mods::info_json::ModInfoUpdate {
            is_safe: Some(safe),
            ..Default::default()
        };
        crate::modules::library::application::mods::info_json::update_info_json(
            &write_folder,
            &update,
        )?;
        Ok(previous)
    })
    .await
    .map_err(|error| AppError::Io(error.to_string()))??;
    if let Err(error) = crate::modules::library::adapters::sqlite::mods::set_mod_safe_by_path(
        pool, game_id, &rel_path, safe,
    )
    .await
    {
        let rollback = tokio::task::spawn_blocking(move || match previous.as_deref() {
            Some(bytes) => crate::platform::fs::atomic_file::atomic_write(&info_path, bytes),
            None if info_path.exists() => std::fs::remove_file(&info_path).map_err(AppError::from),
            None => Ok(()),
        })
        .await
        .map_err(|join_error| AppError::Io(join_error.to_string()))
        .and_then(|res| res);
        return Err(match rollback {
            Ok(()) => error.into(),
            Err(rollback_error) => AppError::Io(format!(
                "Safety database update failed ({error}); info.json rollback failed: {rollback_error}"
            )),
        });
    }

    Ok(())
}

mod randomizer;
#[cfg(test)]
use randomizer::is_randomizer_candidate;
pub use randomizer::*;

pub async fn get_active_mod_conflicts(
    pool: &SqlitePool,
    game_id: &str,
) -> Result<Vec<crate::modules::workspace::api::scanner::conflict::ConflictInfo>, AppError> {
    let (mods_path_res, rows_res, cache_res) = tokio::join!(
        crate::modules::games::api::sqlite::game::get_mod_path(pool, game_id),
        crate::modules::library::adapters::sqlite::mods::get_enabled_mods_paths(pool, game_id),
        crate::modules::library::adapters::sqlite::mods::fetch_conflict_hashes_cache(pool, game_id),
    );
    let mods_path = mods_path_res?
        .ok_or_else(|| AppError::NotFound(format!("Game {game_id} has no mods path")))?;
    let rows = rows_res?;
    let cache = cache_res.unwrap_or_default();
    let owned_game_id = game_id.to_string();

    let (conflicts, dirty_entries) = tokio::task::spawn_blocking(move || {
        crate::modules::workspace::api::scanner::conflict::hash_scan::detect_runtime_conflicts_cached(
            &owned_game_id,
            Path::new(&mods_path),
            &rows,
            &cache,
        )
    })
    .await
    .map_err(|error| AppError::Io(error.to_string()))?;

    if !dirty_entries.is_empty() {
        if let Err(error) =
            crate::modules::library::adapters::sqlite::mods::upsert_conflict_hashes_cache_batch(
                pool,
                game_id,
                &dirty_entries,
            )
            .await
        {
            log::warn!("Could not persist conflict hashes cache for {game_id}: {error}");
        }
    }

    Ok(conflicts)
}

/// Conflict detection over an enabled-mod path list the caller already has.
///
/// Post-apply needs both the conflicts and the same path list for its harvest;
/// without this it issued the identical query twice.
///
/// `enabled_paths` are `mods.folder_path` values, which disk reconcile writes
/// relative to the mods root. This used to test them with `Path::exists`
/// directly: a relative path resolves against the process working directory,
/// so every such row failed the check and was skipped, and the whole feature
/// reported "no conflicts" without ever reading a file. `join` handles both
/// conventions -- an absolute argument replaces the base -- which matters
/// while the scanner commit still writes absolute paths.
pub fn conflicts_for_enabled_paths(
    mods_root: &Path,
    enabled_paths: &[crate::modules::system::api::domain::mod_path::ModFolderPath],
) -> Vec<crate::modules::workspace::api::scanner::conflict::ConflictInfo> {
    let mod_roots: Vec<std::path::PathBuf> = enabled_paths
        .iter()
        .map(|stored| stored.resolve(mods_root))
        .filter(|path| path.exists())
        .collect();

    crate::modules::workspace::api::scanner::conflict::hash_scan::detect_runtime_conflicts(
        &mod_roots,
    )
}

#[cfg(test)]
#[path = "../tests/metadata_conflict_tests.rs"]
mod metadata_conflict_tests;
