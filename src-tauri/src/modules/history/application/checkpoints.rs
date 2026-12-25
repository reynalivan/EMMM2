//! Lightweight gzip-JSON pre-change checkpoints reusing `backup::snapshot` compression.

use std::collections::{HashMap, HashSet};

use sqlx::{Row, SqlitePool};
use tauri::{AppHandle, Manager};

use crate::modules::history::adapters::sqlite as repo;
use crate::modules::history::domain::{
    ActionCheckpointSummary, CheckpointCollectionEntry, CheckpointCollectionMod,
    CheckpointCollectionObject, CheckpointModEntry, CheckpointObjectEntry, CheckpointPayload,
    CheckpointRestoreOptions, CheckpointRestorePreview, CheckpointRestoreResult, HistoryCategory,
    NewHistoryRecord,
};
use crate::modules::settings::api::config::ConfigService;
use crate::shared::errors::AppError;

pub async fn collect_checkpoint_payload(
    pool: &SqlitePool,
    game_id: &str,
    safe_mode_enabled: bool,
) -> Result<CheckpointPayload, AppError> {
    let runtime_row = sqlx::query(
        "SELECT active_collection_id, draft_collection_id FROM collection_runtime_state WHERE game_id = ?",
    )
    .bind(game_id)
    .fetch_optional(pool)
    .await?;
    let (active_collection_id, draft_id): (Option<String>, Option<String>) = match runtime_row {
        Some(row) => (
            row.get("active_collection_id"),
            row.get("draft_collection_id"),
        ),
        None => (None, None),
    };

    let mod_rows = sqlx::query(
        r#"SELECT id, folder_path, folder_path_key, object_id, object_type,
                  status, is_safe, safety_source, is_favorite, is_pinned, target_skin
           FROM mods WHERE game_id = ?"#,
    )
    .bind(game_id)
    .fetch_all(pool)
    .await?;
    let mods: Vec<CheckpointModEntry> = mod_rows
        .into_iter()
        .map(|r| CheckpointModEntry {
            mod_id: r.get("id"),
            folder_path: r.get("folder_path"),
            folder_path_key: r.get("folder_path_key"),
            object_id: r.get("object_id"),
            object_type: r.get("object_type"),
            is_enabled: r.get::<i64, _>("status") != 0,
            is_safe: r.get::<i64, _>("is_safe") != 0,
            safety_source: r.get("safety_source"),
            is_favorite: r.get::<i64, _>("is_favorite") != 0,
            is_pinned: r.get::<i64, _>("is_pinned") != 0,
            target_skin: r.get("target_skin"),
        })
        .collect();

    let obj_rows = sqlx::query(
        r#"SELECT id, name, folder_path, object_type, sub_category, status,
                  tags, metadata, custom_skins, matched_entry_key, matched_alias_name
           FROM objects WHERE game_id = ?"#,
    )
    .bind(game_id)
    .fetch_all(pool)
    .await?;
    let objects: Vec<CheckpointObjectEntry> = obj_rows
        .into_iter()
        .map(|r| CheckpointObjectEntry {
            id: r.get("id"),
            name: r.get("name"),
            folder_path: r.get("folder_path"),
            object_type: r.get("object_type"),
            sub_category: r.get("sub_category"),
            status: r.get("status"),
            tags: r.get("tags"),
            metadata: r.get("metadata"),
            custom_skins: r.get("custom_skins"),
            matched_entry_key: r.get("matched_entry_key"),
            matched_alias_name: r.get("matched_alias_name"),
        })
        .collect();

    let col_rows = sqlx::query(
        r#"SELECT id, name, is_safe, is_locked, sync_ini_preferences, swaplock_mode, signature,
                  display_mod_count, snapshot_json
           FROM collections WHERE game_id = ?"#,
    )
    .bind(game_id)
    .fetch_all(pool)
    .await?;

    let all_cm_rows = sqlx::query(
        r#"SELECT cm.collection_id, cm.mod_path, cm.mod_path_key, cm.object_ref_key,
                  cm.preview_path, cm.node_type, cm.warnings_json, cm.is_safe,
                  cm.safety_source, cm.ini_preferences_json
           FROM collection_mods cm
           INNER JOIN collections c ON c.id = cm.collection_id
           WHERE c.game_id = ?"#,
    )
    .bind(game_id)
    .fetch_all(pool)
    .await?;
    let mut col_mods_map: HashMap<String, Vec<CheckpointCollectionMod>> = HashMap::new();
    for r in all_cm_rows {
        let cid: String = r.get("collection_id");
        col_mods_map
            .entry(cid)
            .or_default()
            .push(CheckpointCollectionMod {
                mod_path: r.get("mod_path"),
                mod_path_key: r.get("mod_path_key"),
                object_ref_key: r.get("object_ref_key"),
                preview_path: r.get("preview_path"),
                node_type: r.get("node_type"),
                warnings_json: r.get("warnings_json"),
                is_safe: r.get::<i64, _>("is_safe") != 0,
                safety_source: r.get("safety_source"),
                ini_preferences_json: r.get("ini_preferences_json"),
            });
    }

    let all_co_rows = sqlx::query(
        r#"SELECT co.collection_id, co.object_ref_key, co.object_display_name, co.is_enabled
           FROM collection_objects co
           INNER JOIN collections c ON c.id = co.collection_id
           WHERE c.game_id = ?"#,
    )
    .bind(game_id)
    .fetch_all(pool)
    .await?;
    let mut col_objs_map: HashMap<String, Vec<CheckpointCollectionObject>> = HashMap::new();
    for r in all_co_rows {
        let cid: String = r.get("collection_id");
        col_objs_map
            .entry(cid)
            .or_default()
            .push(CheckpointCollectionObject {
                object_ref_key: r.get("object_ref_key"),
                object_display_name: r.get("object_display_name"),
                is_enabled: r.get::<i64, _>("is_enabled") != 0,
            });
    }

    let mut collections = Vec::new();
    for cr in col_rows {
        let col_id: String = cr.get("id");
        if draft_id.as_deref() == Some(col_id.as_str()) {
            continue;
        }
        let col_mods = col_mods_map.remove(&col_id).unwrap_or_default();
        let col_objs = col_objs_map.remove(&col_id).unwrap_or_default();
        collections.push(CheckpointCollectionEntry {
            id: col_id,
            name: cr.get("name"),
            is_safe: cr.get::<i64, _>("is_safe") != 0,
            is_locked: cr.get::<i64, _>("is_locked") != 0,
            sync_ini_preferences: cr.get::<i64, _>("sync_ini_preferences") != 0,
            swaplock_mode: cr
                .try_get::<Option<String>, _>("swaplock_mode")
                .ok()
                .flatten(),
            signature: cr.get("signature"),
            display_mod_count: cr.get("display_mod_count"),
            snapshot_json: cr.get("snapshot_json"),
            mods: col_mods,
            objects: col_objs,
        });
    }

    Ok(CheckpointPayload {
        format_version: 1,
        game_id: game_id.to_string(),
        safe_mode_enabled,
        active_collection_id,
        mods,
        objects,
        collections,
    })
}

pub async fn create_checkpoint_for_trigger(
    pool: &SqlitePool,
    game_id: &str,
    trigger_kind: &str,
    label: &str,
    safe_mode_enabled: bool,
    is_pinned: bool,
) -> Result<ActionCheckpointSummary, AppError> {
    let payload = collect_checkpoint_payload(pool, game_id, safe_mode_enabled).await?;
    repo::insert_checkpoint(pool, game_id, trigger_kind, label, is_pinned, &payload).await
}

pub async fn preview_checkpoint_restore(
    pool: &SqlitePool,
    config: &ConfigService,
    checkpoint_id: &str,
) -> Result<CheckpointRestorePreview, AppError> {
    let (game_id, label, payload) = repo::load_checkpoint_payload(pool, checkpoint_id).await?;
    let safe_mode_active = config.get_settings().safety.runtime_safe_mode_for(&game_id);

    let live_mods: HashMap<String, (bool, String, bool, String)> = sqlx::query(
        "SELECT id, status, folder_path, is_safe, safety_source FROM mods WHERE game_id = ?",
    )
    .bind(&game_id)
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|r| {
        (
            r.get::<String, _>("id"),
            (
                r.get::<i64, _>("status") != 0,
                r.get::<String, _>("folder_path"),
                r.get::<i64, _>("is_safe") != 0,
                r.try_get::<Option<String>, _>("safety_source")
                    .ok()
                    .flatten()
                    .unwrap_or_default(),
            ),
        )
    })
    .collect();

    let cold_ids: HashSet<String> = sqlx::query_scalar(
        "SELECT mod_id FROM mod_cold_storage WHERE game_id = ? AND storage_state = 'cold'",
    )
    .bind(&game_id)
    .fetch_all(pool)
    .await?
    .into_iter()
    .collect();

    let locked_cols: HashSet<String> =
        sqlx::query_scalar("SELECT id FROM collections WHERE game_id = ? AND is_locked = 1")
            .bind(&game_id)
            .fetch_all(pool)
            .await?
            .into_iter()
            .collect();

    let mut mods_to_enable = 0u32;
    let mut mods_to_disable = 0u32;
    let mut missing_mods = Vec::new();
    let mut cold_storage_skipped = Vec::new();
    let mut safe_mode_excluded = 0u32;

    for m in &payload.mods {
        if cold_ids.contains(&m.mod_id) {
            cold_storage_skipped.push(m.folder_path.clone());
            continue;
        }
        let Some((live_enabled, _, live_is_safe, live_safety_source)) = live_mods.get(&m.mod_id)
        else {
            missing_mods.push(m.folder_path.clone());
            continue;
        };
        if m.is_enabled && !*live_enabled {
            let eligible = !safe_mode_active
                || (*live_is_safe
                    && !live_safety_source.is_empty()
                    && live_safety_source != "unknown");
            if eligible {
                mods_to_enable += 1;
            } else {
                safe_mode_excluded += 1;
            }
        } else if !m.is_enabled && *live_enabled {
            mods_to_disable += 1;
        }
    }

    let live_objs: HashMap<String, Vec<Option<String>>> = sqlx::query(
        r#"SELECT id, object_type, sub_category, tags, metadata,
                  custom_skins, matched_entry_key, matched_alias_name
           FROM objects WHERE game_id = ?"#,
    )
    .bind(&game_id)
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|r| {
        (
            r.get("id"),
            vec![
                r.get("object_type"),
                r.get("sub_category"),
                r.get("tags"),
                r.get("metadata"),
                r.get("custom_skins"),
                r.get("matched_entry_key"),
                r.get("matched_alias_name"),
            ],
        )
    })
    .collect();

    let mut objects_to_revert = 0u32;
    for obj in &payload.objects {
        if let Some(live_cols) = live_objs.get(&obj.id) {
            let snap_cols = [
                &obj.object_type,
                &obj.sub_category,
                &obj.tags,
                &obj.metadata,
                &obj.custom_skins,
                &obj.matched_entry_key,
                &obj.matched_alias_name,
            ];
            if live_cols
                .iter()
                .zip(snap_cols.iter())
                .any(|(live, snap)| live != *snap)
            {
                objects_to_revert += 1;
            }
        }
    }

    let mut locked_collections_skipped = Vec::new();
    let mut collections_to_restore = 0u32;
    for col in &payload.collections {
        if locked_cols.contains(&col.id) {
            locked_collections_skipped.push(col.name.clone());
        } else {
            collections_to_restore += 1;
        }
    }

    let mut warnings = Vec::new();
    if !missing_mods.is_empty() {
        warnings.push(format!(
            "{} mod(s) from this checkpoint are currently missing from disk.",
            missing_mods.len()
        ));
    }
    if !cold_storage_skipped.is_empty() {
        warnings.push(format!(
            "{} cold-archived mod(s) will be skipped until restored from Cold Storage.",
            cold_storage_skipped.len()
        ));
    }
    if !locked_collections_skipped.is_empty() {
        warnings.push(format!(
            "{} locked collection(s) will be skipped.",
            locked_collections_skipped.len()
        ));
    }
    if safe_mode_excluded > 0 {
        warnings.push(format!(
            "{safe_mode_excluded} unsafe/unclassified mod(s) will remain disabled under Safe Mode."
        ));
    }

    Ok(CheckpointRestorePreview {
        checkpoint_id: checkpoint_id.to_string(),
        label,
        mods_to_enable,
        mods_to_disable,
        missing_mods,
        cold_storage_skipped,
        locked_collections_skipped,
        objects_to_revert,
        collections_to_restore,
        safe_mode_excluded,
        warnings,
    })
}

pub async fn restore_checkpoint(
    app: &AppHandle,
    pool: &SqlitePool,
    config: &ConfigService,
    checkpoint_id: &str,
    options: CheckpointRestoreOptions,
) -> Result<CheckpointRestoreResult, AppError> {
    let (game_id, label, payload) = repo::load_checkpoint_payload(pool, checkpoint_id).await?;
    let safe_mode_active = config.get_settings().safety.runtime_safe_mode_for(&game_id);
    let mods_root = config
        .mods_root_for(&game_id)
        .ok_or_else(|| AppError::NotFound("Game mods path not found".into()))?;
    let mut warnings = Vec::new();
    let mut toggled_count = 0u32;
    let mut reverted_objects = 0u32;
    let mut restored_collections = 0u32;

    let watcher = app.state::<crate::modules::workspace::api::scanner::watcher::WatcherState>();
    let disk_reconcile = app.state::<crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState>();
    let op_lock = app.state::<crate::modules::mutation::coordinator::MutationCoordinator>();
    let _game_guard = disk_reconcile.game_lock(&game_id).lock_owned().await;
    let _op_guard = op_lock
        .acquire_exempt(crate::modules::mutation::coordinator::MutationExemption::LibraryMetadata)
        .await?;

    if options.restore_object_metadata {
        let mut tx = pool.begin().await?;
        for obj in &payload.objects {
            let affected = sqlx::query(
                r#"UPDATE objects
                   SET object_type = ?, sub_category = ?, tags = ?, metadata = ?,
                       custom_skins = ?, matched_entry_key = ?, matched_alias_name = ?,
                       updated_at = CURRENT_TIMESTAMP
                   WHERE id = ? AND game_id = ?
                     AND (
                         object_type IS NOT ? OR sub_category IS NOT ? OR tags IS NOT ?
                         OR metadata IS NOT ? OR custom_skins IS NOT ?
                         OR matched_entry_key IS NOT ? OR matched_alias_name IS NOT ?
                     )"#,
            )
            .bind(&obj.object_type)
            .bind(&obj.sub_category)
            .bind(&obj.tags)
            .bind(&obj.metadata)
            .bind(&obj.custom_skins)
            .bind(&obj.matched_entry_key)
            .bind(&obj.matched_alias_name)
            .bind(&obj.id)
            .bind(&game_id)
            .bind(&obj.object_type)
            .bind(&obj.sub_category)
            .bind(&obj.tags)
            .bind(&obj.metadata)
            .bind(&obj.custom_skins)
            .bind(&obj.matched_entry_key)
            .bind(&obj.matched_alias_name)
            .execute(&mut *tx)
            .await?
            .rows_affected();
            if affected > 0 {
                reverted_objects += 1;
            }
        }
        tx.commit().await?;
        crate::modules::workspace::api::scanner::master_db::MasterDbCache::invalidate(app).await;
    }

    if options.restore_collections {
        let locked_cols: HashSet<String> =
            sqlx::query_scalar("SELECT id FROM collections WHERE game_id = ? AND is_locked = 1")
                .bind(&game_id)
                .fetch_all(pool)
                .await?
                .into_iter()
                .collect();
        for col in &payload.collections {
            if locked_cols.contains(&col.id) {
                warnings.push(format!("Skipped locked collection '{}'", col.name));
                continue;
            }
            upsert_collection_entry(pool, &game_id, col).await?;
            restored_collections += 1;
        }
    }

    let mut needs_reconcile = false;
    if options.restore_mod_states {
        let cold_ids: HashSet<String> = sqlx::query_scalar(
            "SELECT mod_id FROM mod_cold_storage WHERE game_id = ? AND storage_state = 'cold'",
        )
        .bind(&game_id)
        .fetch_all(pool)
        .await?
        .into_iter()
        .collect();
        let mut changed_paths = Vec::new();
        for m in &payload.mods {
            if cold_ids.contains(&m.mod_id) {
                continue;
            }
            let live_row = sqlx::query(
                "SELECT folder_path, is_safe, safety_source FROM mods WHERE id = ? AND game_id = ?",
            )
            .bind(&m.mod_id)
            .bind(&game_id)
            .fetch_optional(pool)
            .await?;
            let Some(live_row) = live_row else {
                continue;
            };
            let live_rel: String = live_row.get("folder_path");
            let live_is_safe = live_row.get::<i64, _>("is_safe") != 0;
            let live_safety_source = live_row
                .try_get::<Option<String>, _>("safety_source")
                .ok()
                .flatten()
                .unwrap_or_default();
            let target_enabled = m.is_enabled
                && (!safe_mode_active
                    || (live_is_safe
                        && !live_safety_source.is_empty()
                        && live_safety_source != "unknown"));
            let current_abs = mods_root.join(&live_rel);
            if !current_abs.exists() {
                continue;
            }
            let Some(current_name) = current_abs.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let is_disabled_now =
                crate::modules::workspace::api::domain::normalizer::is_disabled_folder(
                    current_name,
                );
            let want_disabled = !target_enabled;
            if is_disabled_now != want_disabled {
                let base_name = current_name
                    .strip_prefix(crate::DISABLED_PREFIX)
                    .unwrap_or(current_name);
                let next_name = if want_disabled {
                    format!("{}{}", crate::DISABLED_PREFIX, base_name)
                } else {
                    base_name.to_string()
                };
                let next_abs = current_abs.with_file_name(next_name);
                if next_abs.exists() {
                    warnings.push(format!(
                        "Skipped toggle for '{}': target path already exists",
                        m.folder_path
                    ));
                    continue;
                }
                let _supp = watcher
                    .suppressor
                    .suppress_paths([current_abs.as_path(), next_abs.as_path()]);
                if let Err(err) =
                    crate::platform::fs::rename::rename_no_replace(&current_abs, &next_abs)
                {
                    warnings.push(format!("Failed to toggle '{}': {err}", m.folder_path));
                    continue;
                }
                changed_paths.push(current_abs.to_string_lossy().into_owned());
                changed_paths.push(next_abs.to_string_lossy().into_owned());
                toggled_count += 1;
            }
        }
        needs_reconcile = !changed_paths.is_empty();
    }
    drop(_op_guard);
    drop(_game_guard);

    if needs_reconcile {
        if let Err(err) = crate::modules::reconciliation::api::disk_reconcile::emit::run_full_internal_disk_reconcile(
            app,
            pool,
            &game_id,
        )
        .await
        {
            warnings.push(format!(
                "Disk reconcile after checkpoint restore failed: {err}"
            ));
        }
    }

    let history_id = repo::insert_history_record(
        pool,
        NewHistoryRecord::info_only(
            game_id,
            HistoryCategory::Backup,
            "checkpoint_restore",
            format!("Restored checkpoint: {label}"),
        )
        .with_params(serde_json::json!({ "label": label }).to_string())
        .with_checkpoint(Some(checkpoint_id.to_string()))
        .with_metadata(
            serde_json::json!({
                "toggled_count": toggled_count,
                "reverted_objects": reverted_objects,
                "restored_collections": restored_collections,
            })
            .to_string(),
        ),
    )
    .await?;

    Ok(CheckpointRestoreResult {
        checkpoint_id: checkpoint_id.to_string(),
        history_id,
        toggled_count,
        reverted_objects,
        restored_collections,
        warnings,
    })
}

pub async fn upsert_collection_entry(
    pool: &SqlitePool,
    game_id: &str,
    col: &CheckpointCollectionEntry,
) -> Result<(), AppError> {
    let mut tx = pool.begin().await?;
    let name_key = col.name.trim().to_ascii_lowercase();
    let has_swaplock_mode = col.swaplock_mode.is_some();
    let swaplock_mode = col.swaplock_mode.as_deref().unwrap_or("inherit");
    sqlx::query(
        r#"INSERT INTO collections (
               id, game_id, name, name_key, is_safe, is_locked, sync_ini_preferences, swaplock_mode,
               snapshot_json, signature, display_mod_count, updated_at
           ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, CURRENT_TIMESTAMP)
           ON CONFLICT(id) DO UPDATE SET
               name = excluded.name,
               name_key = excluded.name_key,
               is_safe = excluded.is_safe,
               sync_ini_preferences = excluded.sync_ini_preferences,
               swaplock_mode = CASE WHEN ? THEN excluded.swaplock_mode ELSE collections.swaplock_mode END,
               snapshot_json = excluded.snapshot_json,
               signature = excluded.signature,
               display_mod_count = excluded.display_mod_count,
               updated_at = CURRENT_TIMESTAMP"#,
    )
    .bind(&col.id)
    .bind(game_id)
    .bind(&col.name)
    .bind(&name_key)
    .bind(i64::from(col.is_safe))
    .bind(i64::from(col.is_locked))
    .bind(i64::from(col.sync_ini_preferences))
    .bind(swaplock_mode)
    .bind(&col.snapshot_json)
    .bind(&col.signature)
    .bind(col.display_mod_count)
    .bind(i64::from(has_swaplock_mode))
    .execute(&mut *tx)
    .await?;

    sqlx::query("DELETE FROM collection_mods WHERE collection_id = ?")
        .bind(&col.id)
        .execute(&mut *tx)
        .await?;
    for m in &col.mods {
        sqlx::query(
            r#"INSERT INTO collection_mods (
                   collection_id, mod_path, mod_path_key, object_ref_key,
                   preview_path, node_type, warnings_json, is_safe, safety_source,
                   ini_preferences_json
               ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"#,
        )
        .bind(&col.id)
        .bind(&m.mod_path)
        .bind(&m.mod_path_key)
        .bind(&m.object_ref_key)
        .bind(&m.preview_path)
        .bind(&m.node_type)
        .bind(&m.warnings_json)
        .bind(i64::from(m.is_safe))
        .bind(&m.safety_source)
        .bind(&m.ini_preferences_json)
        .execute(&mut *tx)
        .await?;
    }

    sqlx::query("DELETE FROM collection_objects WHERE collection_id = ?")
        .bind(&col.id)
        .execute(&mut *tx)
        .await?;
    for o in &col.objects {
        sqlx::query(
            r#"INSERT INTO collection_objects (collection_id, object_ref_key, object_display_name, is_enabled)
               VALUES (?, ?, ?, ?)"#,
        )
        .bind(&col.id)
        .bind(&o.object_ref_key)
        .bind(&o.object_display_name)
        .bind(i64::from(o.is_enabled))
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}
