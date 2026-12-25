//! Mod pass: applies every mod found on disk to the `mods` table.

use crate::modules::library::api::sqlite::mods::{
    insert_reconcile_mods_tx, ReconcileModInsert, RECONCILE_INSERT_BATCH_SIZE,
};
use crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::{
    DiskModEntry, DiskProjection, ONBOARDING_ROOT_PARALLELISM,
};
use crate::modules::reconciliation::application::disk_reconcile::helpers::{
    derive_runtime_mod_metadata, observe_runtime_mod_metadata_cached, DiskModMetadata,
};
use crate::modules::reconciliation::application::disk_reconcile::path_updates::push_path_update;
use crate::modules::reconciliation::application::disk_reconcile::types::{
    DiskReconcilePathKind, DiskReconcilePhase,
};
use crate::modules::system::api::sqlite::utils::stable_ids::generate_stable_id_from_key;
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
    observe_metadata_batch_cancellable(disk_mods, None).await
}

pub(crate) async fn observe_metadata_batch_cancellable(
    disk_mods: &[DiskModEntry],
    cancellation: Option<&std::sync::Arc<crate::modules::reconciliation::application::disk_reconcile::orchestrator::ReconcileCancellation>>,
) -> Result<Vec<DiskModMetadata>, AppError> {
    let empty = std::collections::HashMap::new();
    observe_metadata_batch_cancellable_cached(disk_mods, &empty, cancellation).await
}

pub(crate) async fn observe_metadata_batch_cancellable_cached(
    disk_mods: &[DiskModEntry],
    cached_mtimes: &std::collections::HashMap<String, i64>,
    cancellation: Option<&std::sync::Arc<crate::modules::reconciliation::application::disk_reconcile::orchestrator::ReconcileCancellation>>,
) -> Result<Vec<DiskModMetadata>, AppError> {
    let targets = disk_mods
        .iter()
        .map(|disk_mod| {
            (
                disk_mod.absolute_path.clone(),
                cached_mtimes.get(&disk_mod.folder_path_key).copied(),
            )
        })
        .collect::<Vec<_>>();
    let work = move |cancel: Option<&std::sync::atomic::AtomicBool>| {
        let mut observations = Vec::with_capacity(targets.len());
        // Share discovery's Rayon pool and width; each awaited job owns only
        // this finite batch, including when its async caller is cancelled.
        for group in targets.chunks(ONBOARDING_ROOT_PARALLELISM.get()) {
            if cancel.is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Relaxed)) {
                return Err(AppError::Cancelled);
            }
            observations.extend(
                group
                    .par_iter()
                    .map(|(path, cached_sentinel)| {
                        observe_runtime_mod_metadata_cached(path, *cached_sentinel)
                    })
                    .collect::<Vec<_>>(),
            );
        }
        Ok(observations)
    };
    if let Some(cancellation) = cancellation {
        cancellation
            .run_blocking(move |cancel| work(Some(cancel)))
            .await?
    } else {
        tokio::task::spawn_blocking(move || work(None))
            .await
            .map_err(|error| {
                AppError::Internal(format!("Disk Reconcile metadata worker failed: {error}"))
            })?
    }
}

pub(super) async fn apply_disk_mods(
    conn: &mut sqlx::SqliteConnection,
    input: ModPassInput<'_>,
    state: &mut ProjectionWriteState<'_>,
) -> Result<Vec<(String, String, String)>, AppError> {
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
    let mut pending_skin_checks: Vec<(String, String, String)> = Vec::new();
    let mut pending_identity_updates: Vec<(String, Option<&str>)> = Vec::new();
    let mut deferred_signature_ids = std::collections::BTreeSet::<String>::new();
    let mut pending_gb_link_rewrites: Vec<(String, String)> = Vec::new();
    let mut pending_gb_hydrations: Vec<(String, u64, Option<u64>, Option<String>)> = Vec::new();
    let mut pending_info_mtime_updates: Vec<(String, i64)> = Vec::new();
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
            let metadata = if observation.info_json_unchanged {
                if let Some(persisted_mod) = persisted {
                    // Keyword/unknown classifications depend on the Safe Mode keyword list, not
                    // only on info.json, so they must be recomputed even when the mtime is unchanged.
                    let classification_is_stable = matches!(
                        persisted_mod.safety_source.as_deref(),
                        Some(SAFETY_SOURCE_MANUAL) | Some("info_json")
                    );
                    if persisted_mod.folder_path == disk_mod.folder_path && classification_is_stable
                    {
                        let status =
                            if crate::modules::workspace::api::domain::normalizer::is_disabled_folder(
                                &disk_mod.raw_name,
                            ) {
                                crate::modules::games::api::domain::models::ItemStatus::Disabled
                            } else {
                                crate::modules::games::api::domain::models::ItemStatus::Enabled
                            };
                        let safety_source = match persisted_mod.safety_source.as_deref() {
                            Some(SAFETY_SOURCE_MANUAL) => SAFETY_SOURCE_MANUAL,
                            Some("info_json") => "info_json",
                            Some("keyword") => "keyword",
                            _ => SAFETY_SOURCE_UNKNOWN,
                        };
                        crate::modules::reconciliation::application::disk_reconcile::helpers::RuntimeModMetadata {
                            actual_name: persisted_mod.actual_name.clone(),
                            is_safe: persisted_mod.is_safe,
                            safety_source,
                            status,
                        }
                    } else {
                        derive_runtime_mod_metadata(
                            observation,
                            &disk_mod.raw_name,
                            safe_mode_keywords,
                            existing_manual_safe,
                        )
                    }
                } else {
                    derive_runtime_mod_metadata(
                        observation,
                        &disk_mod.raw_name,
                        safe_mode_keywords,
                        existing_manual_safe,
                    )
                }
            } else {
                derive_runtime_mod_metadata(
                    observation,
                    &disk_mod.raw_name,
                    safe_mode_keywords,
                    existing_manual_safe,
                )
            };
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
            if !observation.info_json_unchanged {
                pending_info_mtime_updates
                    .push((new_id.clone(), observation.info_json_mtime_ns.unwrap_or(0)));
            }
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
                let id_collision = id_changed
                    && index
                        .mod_by_id(&new_id)
                        .is_some_and(|other| other.id != existing_mod.id);
                if id_collision {
                    log::warn!(
                        "Skipping in-place mod ID rewrite from '{}' to '{}' because target ID already exists",
                        existing_mod.id,
                        new_id
                    );
                    continue;
                }

                if path_changed || name_changed || status_changed || safety_changed || id_changed {
                    if id_changed {
                        crate::modules::library::api::sqlite::mods::defer_foreign_keys_tx(
                            &mut *conn,
                        )
                        .await?;
                        crate::modules::collections::api::sqlite::detach_mod_runtime_id(
                            &mut *conn,
                            game_id,
                            &existing_mod.id,
                        )
                        .await?;
                        crate::modules::library::api::sqlite::mods::rewrite_dependent_mod_ids_tx(
                            &mut *conn,
                            &existing_mod.id,
                            &new_id,
                        )
                        .await?;
                    }
                    crate::modules::library::api::sqlite::mods::update_mod_identity_tx(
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
                    crate::modules::library::api::sqlite::mods::update_mod_object_id_and_type_tx(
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
                {
                    let old_gb_key =
                        crate::modules::discover::api::sqlite::mod_update_checks::normalize_mod_match_key(
                            &persisted_mod.folder_path,
                            Some(std::path::Path::new(mods_root)),
                        );
                    let new_gb_key =
                        crate::modules::discover::api::sqlite::mod_update_checks::normalize_mod_match_key(
                            &disk_mod.folder_path,
                            Some(std::path::Path::new(mods_root)),
                        );
                    if old_gb_key != new_gb_key {
                        pending_gb_link_rewrites.push((old_gb_key, new_gb_key));
                    }
                    if !identity_transitions
                        .original_mods
                        .contains_key(&existing_mod.id)
                    {
                        let impact = crate::modules::collections::api::collection::handle_mod_moved_or_renamed_deferred_tx(
                            &mut *conn,
                            game_id,
                            &persisted_mod.folder_path,
                            &disk_mod.folder_path,
                            Some(object_id.as_str()),
                            &mut deferred_signature_ids,
                        )
                        .await?;
                        state.collection_reference_impact.merge(impact);
                    }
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
                pending_skin_checks.push((
                    new_id.clone(),
                    object_id.to_string(),
                    disk_mod.folder_path.clone(),
                ));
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
                    crate::modules::collections::api::sqlite::rebind_mod_references_batch(
                        &mut *conn,
                        game_id,
                        &pending_rebinds,
                    )
                    .await?;
                    pending_rebinds.clear();
                }
                state.folders_changed = true;
                state.change_summary.record_mod_added(&metadata.actual_name);
            }

            if existing_needs_rebind {
                pending_rebinds.push((
                    disk_mod.folder_path_key.clone(),
                    runtime_key.clone(),
                    new_id.clone(),
                    object_id.clone(),
                ));
            }
            if existing.is_some_and(|row| row.filesystem_identity != disk_mod.filesystem_identity) {
                pending_identity_updates
                    .push((new_id.clone(), disk_mod.filesystem_identity.as_deref()));
            }
            if let Some(gb_item_id) = observation.gb_item_id {
                let gb_key = crate::modules::discover::api::sqlite::mod_update_checks::normalize_mod_match_key(
                    &disk_mod.folder_path,
                    Some(std::path::Path::new(mods_root)),
                );
                pending_gb_hydrations.push((
                    gb_key,
                    gb_item_id,
                    observation.gb_file_id,
                    observation.gb_url.clone(),
                ));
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
    crate::modules::discover::api::sqlite::mod_update_checks::rewrite_mod_gb_link_paths_batch_tx(
        &mut *conn,
        game_id,
        &pending_gb_link_rewrites,
    )
    .await?;
    crate::modules::discover::api::sqlite::mod_update_checks::hydrate_gb_links_batch_tx(
        &mut *conn,
        game_id,
        &pending_gb_hydrations,
    )
    .await?;
    crate::modules::library::api::sqlite::mods::set_filesystem_identities_batch_tx(
        &mut *conn,
        &pending_identity_updates,
    )
    .await?;
    update_mod_info_mtimes_batch_tx(&mut *conn, &pending_info_mtime_updates).await?;
    crate::modules::collections::api::sqlite::rebind_mod_references_batch(
        &mut *conn,
        game_id,
        &pending_rebinds,
    )
    .await?;
    pending_rebinds.clear();
    if !deferred_signature_ids.is_empty() {
        let ids: Vec<String> = deferred_signature_ids.into_iter().collect();
        crate::modules::collections::api::collection::refresh_collection_signatures_tx(
            &mut *conn, &ids,
        )
        .await?;
    }
    if let Some(report) = on_progress {
        report(DiskReconcilePhase::Projecting, total, Some(total));
    }
    Ok(pending_skin_checks)
}

async fn update_mod_info_mtimes_batch_tx(
    conn: &mut sqlx::SqliteConnection,
    updates: &[(String, i64)],
) -> Result<(), AppError> {
    const CHUNK_SIZE: usize = 200;
    for chunk in updates.chunks(CHUNK_SIZE) {
        let mut builder = sqlx::QueryBuilder::new("UPDATE mods SET info_json_mtime_ns = CASE id ");
        for (mod_id, mtime_sentinel) in chunk {
            builder
                .push("WHEN ")
                .push_bind(mod_id)
                .push(" THEN ")
                .push_bind(*mtime_sentinel)
                .push(" ");
        }
        builder.push("END WHERE id IN (");
        let mut separated = builder.separated(", ");
        for (mod_id, _) in chunk {
            separated.push_bind(mod_id);
        }
        separated.push_unseparated(")");
        builder.build().execute(&mut *conn).await?;
    }
    Ok(())
}

/// Runs skin inference disk I/O off the SQLite writer lock (after tx commit)
/// using `spawn_blocking` + `rayon`, then persists auto-inferred rows in short
/// SQLite updates preserving all `'manual'` overrides.
pub(crate) async fn apply_pending_skin_inference_after_commit(
    pool: &sqlx::SqlitePool,
    game_id: &str,
    mods_root: &std::path::Path,
    entries: &[(String, String, String)],
) -> Result<(), AppError> {
    if entries.is_empty() {
        return Ok(());
    }
    use crate::modules::games::api::domain::models::{CustomSkinsPayload, HashDbPayload};
    use crate::modules::library::api::ini::skin_inference::{
        collect_ini_hashes_bounded, resolve_effective_target_skin, TargetSkinSource,
    };

    // Preload hash_db + custom_skins for distinct object IDs once before blocking FS work.
    let distinct_object_ids: Vec<String> = entries
        .iter()
        .map(|(_, obj_id, _)| obj_id.clone())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let mut object_cache: std::collections::HashMap<
        String,
        (HashDbPayload, Option<CustomSkinsPayload>),
    > = std::collections::HashMap::new();
    for chunk in distinct_object_ids.chunks(200) {
        let mut builder = sqlx::QueryBuilder::new(
            "SELECT id, hash_db, custom_skins FROM objects WHERE game_id = ",
        );
        builder.push_bind(game_id);
        builder.push(" AND id IN (");
        let mut sep = builder.separated(", ");
        for obj_id in chunk {
            sep.push_bind(obj_id);
        }
        sep.push_unseparated(")");
        let rows: Vec<(String, Option<String>, Option<String>)> =
            builder.build_query_as().fetch_all(pool).await?;
        for (obj_id, h_raw, s_raw) in rows {
            let Some(h) = h_raw
                .as_deref()
                .and_then(|r| serde_json::from_str::<HashDbPayload>(r).ok())
            else {
                continue;
            };
            if h.0.is_empty() {
                continue;
            }
            let s = s_raw
                .as_deref()
                .and_then(|r| serde_json::from_str::<CustomSkinsPayload>(r).ok());
            object_cache.insert(obj_id, (h, s));
        }
    }

    let entries_owned = entries.to_vec();
    let mods_root_owned = mods_root.to_path_buf();
    let updates: Vec<(String, String, &'static str)> = tokio::task::spawn_blocking(move || {
        entries_owned
            .par_iter()
            .filter_map(|(mod_id, object_id, folder_path)| {
                let mod_dir = {
                    let p = std::path::Path::new(folder_path);
                    if p.is_absolute() {
                        p.to_path_buf()
                    } else {
                        mods_root_owned.join(p)
                    }
                };
                if !mod_dir.is_dir() {
                    return None;
                }
                let manual_override =
                    crate::modules::library::api::mods::info_json::read_info_json(&mod_dir)
                        .ok()
                        .flatten()
                        .and_then(|info| info.target_skin);
                if let Some(skin) = manual_override {
                    return Some((mod_id.clone(), skin, "manual"));
                }
                let (hash_db, custom_skins) = object_cache.get(object_id)?;
                let hashes = collect_ini_hashes_bounded(&mod_dir);
                let (skin, src) =
                    resolve_effective_target_skin(None, &hashes, hash_db, custom_skins.as_ref());
                let skin = skin?;
                let src_str = match src {
                    TargetSkinSource::Manual => "manual",
                    TargetSkinSource::Auto => "auto",
                };
                Some((mod_id.clone(), skin, src_str))
            })
            .collect()
    })
    .await
    .map_err(|error| AppError::Internal(format!("Skin inference worker failed: {error}")))?;

    const UPDATE_CHUNK_SIZE: usize = 150;
    for chunk in updates.chunks(UPDATE_CHUNK_SIZE) {
        let mut builder = sqlx::QueryBuilder::new("UPDATE mods SET target_skin = CASE id ");
        for (mod_id, effective_skin, _) in chunk {
            builder
                .push("WHEN ")
                .push_bind(mod_id)
                .push(" THEN ")
                .push_bind(effective_skin)
                .push(" ");
        }
        builder.push("END, target_skin_source = CASE id ");
        for (mod_id, _, source) in chunk {
            builder
                .push("WHEN ")
                .push_bind(mod_id)
                .push(" THEN ")
                .push_bind(*source)
                .push(" ");
        }
        builder.push("END WHERE game_id = ");
        builder.push_bind(game_id);
        builder.push(" AND target_skin_source = 'auto' AND id IN (");
        let mut sep = builder.separated(", ");
        for (mod_id, _, _) in chunk {
            sep.push_bind(mod_id);
        }
        sep.push_unseparated(")");
        builder.build().execute(pool).await?;
    }
    Ok(())
}
