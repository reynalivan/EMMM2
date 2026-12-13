//! Prune passes: drops DB rows whose folders are gone from disk, scoped to the
//! roots this run actually covered.

use crate::shared::errors::AppError;
use std::collections::HashSet;
use std::path::Path;

use crate::modules::workspace::domain::normalizer::normalize_display_name;

use super::index::DbIndex;
use super::keys::root_key_for_folder_path;
use super::state::ProjectionWriteState;

pub(super) struct PruneScope<'a> {
    pub scope_root_keys: &'a HashSet<String>,
    pub force_full: bool,
    pub protected_object_keys: &'a HashSet<String>,
    pub protected_mod_keys: &'a HashSet<String>,
}

pub(super) async fn prune_missing_objects(
    conn: &mut sqlx::SqliteConnection,
    game_id: &str,
    index: &DbIndex,
    scope: &PruneScope<'_>,
    state: &mut ProjectionWriteState<'_>,
) -> Result<(), AppError> {
    for db_object in &index.objects {
        let in_scope =
            scope.force_full || scope.scope_root_keys.contains(&db_object.folder_path_key);
        if !in_scope
            || scope
                .protected_object_keys
                .contains(&db_object.folder_path_key)
            || state.seen_object_keys.contains(&db_object.folder_path_key)
        {
            continue;
        }

        crate::modules::catalog::adapters::sqlite::object::delete_object_and_mods_by_folder(
            &mut *conn,
            game_id,
            &db_object.folder_path,
        )
        .await?;
        state
            .deleted_object_keys
            .insert(db_object.folder_path_key.clone());
        state.touched_object_ids.insert(db_object.id.clone());
        state.objects_changed = true;
        state.folders_changed = true;
        state
            .change_summary
            .record_object_removed(&normalize_display_name(&db_object.folder_path));
    }

    Ok(())
}

pub(super) async fn prune_missing_mods(
    conn: &mut sqlx::SqliteConnection,
    game_id: &str,
    mods_path: &Path,
    index: &DbIndex,
    scope: &PruneScope<'_>,
    state: &mut ProjectionWriteState<'_>,
) -> Result<(), AppError> {
    let mut candidates = Vec::new();
    for db_mod in &index.mods {
        let Some(db_root_key) = root_key_for_folder_path(&db_mod.folder_path) else {
            continue;
        };
        let in_scope = scope.force_full || scope.scope_root_keys.contains(&db_root_key);
        if !in_scope
            || scope.protected_object_keys.contains(&db_root_key)
            || scope.protected_mod_keys.contains(&db_mod.folder_path_key)
            || state.seen_mod_keys.contains(&db_mod.folder_path_key)
            || state.deleted_object_keys.contains(&db_root_key)
        {
            continue;
        }
        candidates.push(db_mod);
    }

    if candidates.is_empty() {
        return Ok(());
    }

    let check_paths = candidates
        .iter()
        .map(|db_mod| mods_path.join(&db_mod.folder_path))
        .collect::<Vec<_>>();
    let exists_flags = tokio::task::spawn_blocking(move || {
        check_paths
            .into_iter()
            .map(|path| path.exists())
            .collect::<Vec<_>>()
    })
    .await
    .map_err(|error| AppError::Internal(format!("Disk Reconcile prune worker failed: {error}")))?;

    let mut missing_ids = Vec::new();
    for (db_mod, exists) in candidates.into_iter().zip(exists_flags) {
        if exists {
            continue;
        }

        let impact = crate::modules::collections::application::collection::handle_mod_missing_tx(
            &mut *conn,
            game_id,
            &db_mod.folder_path,
        )
        .await?;
        state.collection_reference_impact.merge(impact);

        missing_ids.push(db_mod.id.clone());
        state.folders_changed = true;
        state.change_summary.record_mod_removed(&db_mod.actual_name);
    }

    if !missing_ids.is_empty() {
        crate::modules::library::adapters::sqlite::mods::delete_mods_by_ids_tx(
            &mut *conn,
            &missing_ids,
        )
        .await?;
    }

    Ok(())
}
