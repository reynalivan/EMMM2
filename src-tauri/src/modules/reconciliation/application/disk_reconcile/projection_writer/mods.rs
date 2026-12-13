//! Mod pass: applies every mod found on disk to the `mods` table.

use crate::modules::library::adapters::sqlite::mods::{
    insert_reconcile_mods_tx, ReconcileModInsert, RECONCILE_INSERT_BATCH_SIZE,
};
use crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::{
    DiskModEntry, DiskProjection, ONBOARDING_ROOT_PARALLELISM,
};
use crate::modules::reconciliation::application::disk_reconcile::helpers::{
    derive_runtime_mod_metadata, observe_runtime_mod_metadata, DiskModMetadata,
};
use crate::modules::reconciliation::application::disk_reconcile::path_updates::push_path_update;
use crate::modules::reconciliation::application::disk_reconcile::types::{
    DiskReconcilePathKind, DiskReconcilePhase,
};
use crate::modules::system::adapters::sqlite::utils::stable_ids::generate_stable_id_from_key;
use crate::shared::errors::AppError;
use crate::shared::safety_constants::{SAFETY_SOURCE_MANUAL, SAFETY_SOURCE_UNKNOWN};
use rayon::prelude::*;
use std::collections::HashSet;

use super::index::DbIndex;
use super::keys::{is_runtime_prefix_transition, runtime_logical_path_key};
use super::objects::ResolvedObjects;
use super::state::ProjectionWriteState;
use super::write::IdentityTransitionState;

pub(super) struct ModPassInput<'a> {
    pub(super) game_id: &'a str,
    pub(super) mods_root: &'a str,
    pub(super) safe_mode_keywords: &'a [String],
    pub(super) projection: &'a DiskProjection,
    pub(super) index: &'a DbIndex,
    pub(super) resolved_objects: &'a ResolvedObjects,
    pub(super) identity_transitions: &'a IdentityTransitionState,
    pub(super) metadata_observations: Option<&'a [DiskModMetadata]>,
    pub(super) on_progress: Option<&'a (dyn Fn(DiskReconcilePhase, u64, Option<u64>) + Sync)>,
}

pub(crate) async fn observe_metadata_batch(
    disk_mods: &[DiskModEntry],
) -> Result<Vec<DiskModMetadata>, AppError> {
    let paths = disk_mods
        .iter()
        .map(|disk_mod| disk_mod.absolute_path.clone())
        .collect::<Vec<_>>();
    tokio::task::spawn_blocking(move || {
        let mut observations = Vec::with_capacity(paths.len());
        // Share discovery's Rayon pool and width; each awaited job owns only
        // this finite batch, including when its async caller is cancelled.
        for group in paths.chunks(ONBOARDING_ROOT_PARALLELISM.get()) {
            observations.extend(
                group
                    .par_iter()
                    .map(|path| observe_runtime_mod_metadata(path))
                    .collect::<Vec<_>>(),
            );
        }
        observations
    })
    .await
    .map_err(|error| AppError::Internal(format!("Disk Reconcile metadata worker failed: {error}")))
}

pub(super) async fn apply_disk_mods(
    conn: &mut sqlx::SqliteConnection,
    input: ModPassInput<'_>,
    state: &mut ProjectionWriteState<'_>,
) -> Result<(), AppError> {
    let ModPassInput {
        game_id,
        mods_root,
        safe_mode_keywords,
        projection,
        index,
        resolved_objects,
        identity_transitions,
        metadata_observations,
        on_progress,
    } = input;

    let referenced_path_keys = sqlx::query_scalar::<_, Option<String>>(
        "SELECT cm.mod_path_key FROM collection_mods cm
         JOIN collections c ON c.id = cm.collection_id WHERE c.game_id = ?",
    )
    .bind(game_id)
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .flatten()
    .collect::<HashSet<_>>();

    let mut pending = Vec::with_capacity(RECONCILE_INSERT_BATCH_SIZE);
    let mut pending_rebinds: Vec<(String, String, String, String)> = Vec::new();
    let total = projection.mods.len() as u64;
    if let Some(report) = on_progress {
        report(DiskReconcilePhase::Projecting, 0, Some(total));
    }
    for (batch_position, disk_mods) in projection
        .mods
        .chunks(RECONCILE_INSERT_BATCH_SIZE)
        .enumerate()
    {
        let start = batch_position * RECONCILE_INSERT_BATCH_SIZE;
        let end = start + disk_mods.len();
        let owned_observations;
        let observations: &[DiskModMetadata] = if let Some(precomputed) = metadata_observations {
            &precomputed[start..end]
        } else {
            let metadata_started = std::time::Instant::now();
            owned_observations = observe_metadata_batch(disk_mods).await?;
            state.metadata_read_time += metadata_started.elapsed();
            &owned_observations
        };
        for (offset, (disk_mod, observation)) in disk_mods.iter().zip(observations).enumerate() {
            let position = batch_position * RECONCILE_INSERT_BATCH_SIZE + offset;
            let runtime_key = runtime_logical_path_key(&disk_mod.folder_path);
            let existing = index
                .mod_by_filesystem_identity(
                    disk_mod.filesystem_identity.as_deref().unwrap_or_default(),
                )
                .or_else(|| index.mod_by_key(&disk_mod.folder_path_key))
                .or_else(|| index.mod_by_path_lower(&disk_mod.folder_path.to_ascii_lowercase()))
                .or_else(|| index.mod_by_runtime_key(&runtime_key));
            let persisted = existing.map(|row| {
                identity_transitions
                    .original_mods
                    .get(&row.id)
                    .unwrap_or(row)
            });
            let existing_manual_safe = persisted.and_then(|row| {
                let same_physical_mod = row
                    .filesystem_identity
                    .as_deref()
                    .zip(disk_mod.filesystem_identity.as_deref())
                    .is_none_or(|(previous, current)| previous == current);
                (same_physical_mod && row.safety_source.as_deref() == Some(SAFETY_SOURCE_MANUAL))
                    .then_some(row.is_safe)
            });
            let policy_started = std::time::Instant::now();
            let metadata = derive_runtime_mod_metadata(
                observation,
                &disk_mod.raw_name,
                safe_mode_keywords,
                existing_manual_safe,
            );
            state.metadata_read_time += policy_started.elapsed();
            let object = resolved_objects
                .get(&disk_mod.object_folder_path_key)
                .ok_or_else(|| {
                    AppError::Internal(format!(
                        "Disk Reconcile object mapping missing for '{}'",
                        disk_mod.folder_path
                    ))
                })?;
            let object_id = &object.id;
            let object_type = &object.object_type;
            // The snapshot already derived this key; re-deriving it per mod would
            // walk every path component through the normalizer again.
            let new_id = generate_stable_id_from_key(game_id, &disk_mod.folder_path_key);
            let referenced = referenced_path_keys.contains(&disk_mod.folder_path_key)
                || referenced_path_keys.contains(&runtime_key);

            let mut existing_needs_rebind = false;
            if let Some(existing_mod) = existing {
                let persisted_mod = persisted.unwrap_or(existing_mod);
                let existing_safety_source = persisted_mod
                    .safety_source
                    .as_deref()
                    .unwrap_or(SAFETY_SOURCE_UNKNOWN);
                let path_changed = persisted_mod.folder_path != disk_mod.folder_path;
                let name_changed = persisted_mod.actual_name != metadata.actual_name;
                let status_changed = persisted_mod.status != metadata.status;
                let safety_changed = persisted_mod.is_safe != metadata.is_safe
                    || existing_safety_source != metadata.safety_source;
                // `mods.object_type` is a denormalized projection of its owning
                // Object. Reconcile repairs stale child rows even when the mod did
                // not move, so filters and the randomizer observe one taxonomy.
                let desired_mod_type = object_type.as_str();
                let object_changed = existing_mod.object_id.as_deref() != Some(object_id.as_str());
                let type_changed = existing_mod.object_type.as_deref() != Some(desired_mod_type);
                let id_changed = existing_mod.id != new_id;

                if path_changed || name_changed || status_changed || safety_changed || id_changed {
                    if id_changed {
                        crate::modules::collections::adapters::sqlite::detach_mod_runtime_id(
                            &mut *conn,
                            game_id,
                            &existing_mod.id,
                        )
                        .await?;
                        crate::modules::library::adapters::sqlite::mods::rewrite_dependent_mod_ids_tx(
                            &mut *conn,
                            &existing_mod.id,
                            &new_id,
                        )
                        .await?;
                    }
                    crate::modules::library::adapters::sqlite::mods::update_mod_identity_tx(
                        &mut *conn,
                        &new_id,
                        &disk_mod.folder_path,
                        &metadata.actual_name,
                        metadata.status,
                        metadata.is_safe,
                        metadata.safety_source,
                        &existing_mod.id,
                        Some(mods_root),
                    )
                    .await?;
                    state.folders_changed = true;
                    if path_changed {
                        push_path_update(
                            state.path_updates,
                            DiskReconcilePathKind::Mod,
                            &persisted_mod.folder_path,
                            &disk_mod.folder_path,
                        );
                        state
                            .change_summary
                            .record_mod_renamed(&metadata.actual_name);
                    }
                }

                if object_changed || type_changed {
                    crate::modules::library::adapters::sqlite::mods::update_mod_object_id_and_type_tx(
                    &mut *conn,
                    &new_id,
                    object_id,
                    desired_mod_type,
                )
                .await?;
                    state.folders_changed = true;
                }

                if path_changed
                    && !is_runtime_prefix_transition(
                        &persisted_mod.folder_path,
                        &disk_mod.folder_path,
                    )
                    && !identity_transitions
                        .original_mods
                        .contains_key(&existing_mod.id)
                {
                    let impact = crate::modules::collections::application::collection::handle_mod_moved_or_renamed_tx(
                    &mut *conn,
                    game_id,
                    &persisted_mod.folder_path,
                    &disk_mod.folder_path,
                    Some(object_id.as_str()),
                )
                .await?;
                    state.collection_reference_impact.merge(impact);
                }

                // The row may have been found under its old key; retire that one too.
                state
                    .seen_mod_keys
                    .insert(persisted_mod.folder_path_key.clone());
                state
                    .seen_mod_keys
                    .insert(existing_mod.folder_path_key.clone());
                existing_needs_rebind =
                    referenced && (path_changed || object_changed || id_changed);
            } else {
                pending.push(ReconcileModInsert {
                    id: new_id.clone(),
                    object_id,
                    actual_name: metadata.actual_name.clone(),
                    folder_path: &disk_mod.folder_path,
                    folder_path_key: crate::shared::path_key::folder_path_key(
                        &disk_mod.folder_path,
                        Some(mods_root),
                    ),
                    status: metadata.status,
                    object_type,
                    is_safe: metadata.is_safe,
                    safety_source: metadata.safety_source,
                    filesystem_identity: disk_mod.filesystem_identity.as_deref(),
                });
                if referenced {
                    pending_rebinds.push((
                        disk_mod.folder_path_key.clone(),
                        runtime_key.clone(),
                        new_id.clone(),
                        object_id.clone(),
                    ));
                }
                // Referenced mods must exist before rebinding collection foreign keys.
                if pending.len() == RECONCILE_INSERT_BATCH_SIZE {
                    insert_reconcile_mods_tx(&mut *conn, game_id, &pending).await?;
                    pending.clear();
                    for (path_key, r_key, mod_id, obj_id) in pending_rebinds.drain(..) {
                        crate::modules::collections::adapters::sqlite::rebind_mod_references(
                            &mut *conn, game_id, &path_key, &r_key, &mod_id, &obj_id,
                        )
                        .await?;
                    }
                }
                state.folders_changed = true;
                state.change_summary.record_mod_added(&metadata.actual_name);
            }

            if existing_needs_rebind {
                crate::modules::collections::adapters::sqlite::rebind_mod_references(
                    &mut *conn,
                    game_id,
                    &disk_mod.folder_path_key,
                    &runtime_key,
                    &new_id,
                    object_id,
                )
                .await?;
            }
            if existing.is_some_and(|row| row.filesystem_identity != disk_mod.filesystem_identity) {
                crate::modules::library::adapters::sqlite::mods::set_filesystem_identity_tx(
                    &mut *conn,
                    &new_id,
                    disk_mod.filesystem_identity.as_deref(),
                )
                .await?;
            }

            state.seen_mod_keys.insert(disk_mod.folder_path_key.clone());
            if (position + 1).is_multiple_of(RECONCILE_INSERT_BATCH_SIZE) {
                if let Some(report) = on_progress {
                    report(
                        DiskReconcilePhase::Projecting,
                        (position + 1 - pending.len()) as u64,
                        Some(total),
                    );
                }
            }
        }
    }
    insert_reconcile_mods_tx(&mut *conn, game_id, &pending).await?;
    for (path_key, r_key, mod_id, obj_id) in pending_rebinds.drain(..) {
        crate::modules::collections::adapters::sqlite::rebind_mod_references(
            &mut *conn, game_id, &path_key, &r_key, &mod_id, &obj_id,
        )
        .await?;
    }
    if let Some(report) = on_progress {
        report(DiskReconcilePhase::Projecting, total, Some(total));
    }
    Ok(())
}
