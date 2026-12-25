//! 2-phase Selective Undo engine (`preview_undo` -> `execute_undo`).
//!
//! Splits dry-run checks (`undo_preview`), shared helpers (`undo_helpers`), and
//! specialized tooling rollback dispatch (`delegated_rollback`). Each executed
//! step is marked `undone` immediately after committing on disk/DB so partial
//! failures never leave SQLite claiming already-reverted steps are still `applied`.

use sqlx::SqlitePool;
use tauri::{AppHandle, Manager};

use crate::modules::history::adapters::sqlite as repo;
use crate::modules::history::application::delegated_rollback::{
    delegated_handler_acquires_own_locks, dispatch_delegated_rollback,
};
use crate::modules::history::application::undo_helpers::{
    ensure_under_mods_root, extract_json_str, is_collection_locked, plan_rename_undo_target,
    step_is_unsafe, step_label,
};
use crate::modules::history::application::{hardlink_undo, recycle_bin};
use crate::modules::history::domain::{
    NewHistoryRecord, StepStatus, UndoActionResult, UndoExecutionOptions,
};
use crate::modules::settings::api::config::ConfigService;
use crate::modules::workspace::api::domain::normalizer::is_disabled_folder;
use crate::platform::fs::file_utils::is_reparse_or_symlink;
use crate::shared::errors::AppError;

pub use crate::modules::history::application::undo_preview::preview_undo;

pub async fn execute_undo(
    app: &AppHandle,
    pool: &SqlitePool,
    config: &ConfigService,
    history_id: &str,
    options: UndoExecutionOptions,
) -> Result<UndoActionResult, AppError> {
    let initial_detail = repo::get_history_detail(pool, history_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("History entry '{history_id}' not found")))?;
    let game_id = initial_detail.entry.game_id.clone();

    let safe_mode_active = config.get_settings().safety.runtime_safe_mode_for(&game_id);
    let watcher = app.state::<crate::modules::workspace::api::scanner::watcher::WatcherState>();
    let disk_reconcile = app.state::<crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState>();
    let op_lock = app.state::<crate::modules::mutation::coordinator::MutationCoordinator>();

    // Acquire locks BEFORE re-running preview to close the TOCTOU race window.
    let mut game_guard = Some(disk_reconcile.game_lock(&game_id).lock_owned().await);
    let mut op_guard = Some(
        op_lock
            .acquire_exempt(
                crate::modules::mutation::coordinator::MutationExemption::LibraryMetadata,
            )
            .await?,
    );

    let preview = preview_undo(pool, config, history_id).await?;
    if !preview.can_undo {
        return Err(AppError::Validation(
            preview
                .blockers
                .first()
                .cloned()
                .unwrap_or_else(|| "Action cannot be undone".to_string()),
        ));
    }
    if !options.allow_partial && !preview.blockers.is_empty() {
        return Err(AppError::Validation(preview.blockers.join("; ")));
    }

    let detail = repo::get_history_detail(pool, history_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("History entry '{history_id}' not found")))?;
    let entry = detail.entry;

    let mut reverted_count = 0u32;
    let mut skipped_count = 0u32;
    let mut warnings = Vec::new();
    let mut undone_step_ids = Vec::new();
    let mut needs_reconcile = false;
    let mut needs_master_db_invalidate = false;

    if let Some(ref delegated) = entry.delegated_rollback_ref {
        let self_locked = delegated_handler_acquires_own_locks(delegated);
        if self_locked {
            op_guard.take();
            game_guard.take();
        }
        dispatch_delegated_rollback(app, pool, config, &game_id, delegated, &detail.steps).await?;
        for step in &detail.steps {
            if let Err(err) = repo::mark_step_status(pool, &step.id, StepStatus::Undone).await {
                log::warn!(
                    "Failed to mark delegated history step '{}' as Undone: {err}",
                    step.id
                );
            }
            undone_step_ids.push(step.id.clone());
        }
        reverted_count = detail.steps.len().max(1) as u32;
        needs_reconcile = !self_locked;
    } else {
        for step in detail.steps.iter().rev() {
            if step.status != StepStatus::Applied {
                skipped_count += 1;
                continue;
            }
            let step_preview = preview.planned_steps.iter().find(|p| p.step_id == step.id);
            if step_preview.is_some_and(|p| !p.can_undo) {
                if step_preview.is_some_and(|p| p.recycle_bin_found == Some(false)) {
                    if let Err(err) =
                        repo::mark_step_status(pool, &step.id, StepStatus::RecycleBinMissing).await
                    {
                        log::warn!(
                            "Failed to mark history step '{}' as RecycleBinMissing: {err}",
                            step.id
                        );
                    }
                    if options.skip_missing_recycle_bin {
                        skipped_count += 1;
                        warnings.push(format!(
                            "Skipped missing Recycle Bin item '{}'",
                            step_label(step)
                        ));
                        continue;
                    }
                }
                if options.allow_partial {
                    skipped_count += 1;
                    continue;
                }
                return Err(AppError::Validation(
                    step_preview
                        .and_then(|p| p.blocker.clone())
                        .unwrap_or_else(|| "Undo step blocked".to_string()),
                ));
            }

            let mut step_reverted = false;
            match step.step_kind.as_str() {
                "rename_path" => {
                    let (Some(old_s), Some(new_s)) = (&step.old_path, &step.new_path) else {
                        skipped_count += 1;
                        continue;
                    };
                    let old_p = ensure_under_mods_root(config, &game_id, old_s)?;
                    let new_p = ensure_under_mods_root(config, &game_id, new_s)?;
                    let target_p =
                        plan_rename_undo_target(&old_p, &new_p).unwrap_or_else(|| old_p.clone());
                    let _supp = watcher
                        .suppressor
                        .suppress_paths([new_p.as_path(), target_p.as_path()]);
                    crate::platform::fs::rename::rename_no_replace(&new_p, &target_p)?;
                    needs_reconcile = true;
                    step_reverted = true;
                }
                "toggle_prefix" => {
                    let (Some(old_s), Some(new_s)) = (&step.old_path, &step.new_path) else {
                        skipped_count += 1;
                        continue;
                    };
                    let old_p = ensure_under_mods_root(config, &game_id, old_s)?;
                    let new_p = ensure_under_mods_root(config, &game_id, new_s)?;
                    let _supp = watcher
                        .suppressor
                        .suppress_paths([new_p.as_path(), old_p.as_path()]);
                    crate::platform::fs::rename::rename_no_replace(&new_p, &old_p)?;
                    needs_reconcile = true;
                    step_reverted = true;
                }
                "move_to_recycle_bin" => {
                    let (Some(orig_s), Some(quar_s)) = (&step.old_path, &step.quarantine_path)
                    else {
                        skipped_count += 1;
                        continue;
                    };
                    let mut target_p = ensure_under_mods_root(config, &game_id, orig_s)?;
                    if safe_mode_active && step_is_unsafe(step) {
                        if let Some(name) = target_p.file_name().and_then(|n| n.to_str()) {
                            if !is_disabled_folder(name) {
                                target_p = target_p.with_file_name(format!(
                                    "{}{}",
                                    crate::DISABLED_PREFIX,
                                    name
                                ));
                                warnings.push(
                                    "Restored unsafe mod as DISABLED under Safe Mode.".to_string(),
                                );
                            }
                        }
                    }
                    let quar_p = ensure_under_mods_root(config, &game_id, quar_s)?;
                    let expected_id = step.expected_identity.clone();
                    let _supp = watcher
                        .suppressor
                        .suppress_paths([quar_p.as_path(), target_p.as_path()]);
                    let q_clone = quar_p.clone();
                    let t_clone = target_p.clone();
                    tokio::task::spawn_blocking(move || {
                        recycle_bin::restore_quarantined_item(
                            &q_clone,
                            &t_clone,
                            expected_id.as_deref(),
                        )
                    })
                    .await
                    .map_err(|e| AppError::Io(e.to_string()))??;
                    needs_reconcile = true;
                    step_reverted = true;
                }
                "hardlink_replace" => {
                    let (Some(keeper_s), Some(target_s)) = (&step.old_path, &step.new_path) else {
                        skipped_count += 1;
                        continue;
                    };
                    let hash = extract_json_str(&step.before_json, "blake3").unwrap_or_default();
                    let k = ensure_under_mods_root(config, &game_id, keeper_s)?;
                    let t = ensure_under_mods_root(config, &game_id, target_s)?;
                    let _supp = watcher.suppressor.suppress_paths([t.as_path()]);
                    tokio::task::spawn_blocking(move || {
                        hardlink_undo::unlink_hardlink_by_copy(&k, &t, &hash)
                    })
                    .await
                    .map_err(|e| AppError::Io(e.to_string()))??;
                    step_reverted = true;
                }
                "object_classification" => {
                    if let Some(ref before) = step.before_json {
                        let v: serde_json::Value = serde_json::from_str(before)?;
                        if let Some(obj_id) = v.get("id").and_then(|s| s.as_str()) {
                            sqlx::query(
                                r#"UPDATE objects
                                   SET object_type = ?, sub_category = ?, matched_entry_key = ?,
                                       matched_alias_name = ?, tags = ?, metadata = ?, custom_skins = ?,
                                       updated_at = CURRENT_TIMESTAMP
                                   WHERE id = ? AND game_id = ?"#,
                            )
                            .bind(v.get("object_type").and_then(|x| x.as_str()))
                            .bind(v.get("sub_category").and_then(|x| x.as_str()))
                            .bind(v.get("matched_entry_key").and_then(|x| x.as_str()))
                            .bind(v.get("matched_alias_name").and_then(|x| x.as_str()))
                            .bind(v.get("tags").and_then(|x| x.as_str()))
                            .bind(v.get("metadata").and_then(|x| x.as_str()))
                            .bind(v.get("custom_skins").and_then(|x| x.as_str()))
                            .bind(obj_id)
                            .bind(&game_id)
                            .execute(pool)
                            .await?;
                            needs_master_db_invalidate = true;
                            step_reverted = true;
                        }
                    }
                }
                "info_json" => {
                    if let Some(target_folder) = step.new_path.as_ref().or(step.old_path.as_ref()) {
                        let validated_folder =
                            ensure_under_mods_root(config, &game_id, target_folder)?;
                        let info_path = validated_folder.join("info.json");
                        let _supp = watcher.suppressor.suppress_paths([info_path.as_path()]);
                        let prev = extract_json_str(&step.before_json, "raw_text");
                        apply_info_json_undo(&info_path, prev.as_deref())?;
                        needs_reconcile = true;
                        step_reverted = true;
                    }
                }
                "import_place" => {
                    if let Some(ref placed) = step.new_path {
                        let p = ensure_under_mods_root(config, &game_id, placed)?;
                        if p.exists() {
                            let _supp = watcher.suppressor.suppress_paths([p.as_path()]);
                            tokio::task::spawn_blocking(move || {
                                crate::platform::fs::recycle_bin::move_path_to_recycle_bin(&p)
                            })
                            .await
                            .map_err(|e| AppError::Io(e.to_string()))??;
                            needs_reconcile = true;
                            step_reverted = true;
                        }
                    }
                }
                "folder_create" => {
                    if let Some(ref created) = step.new_path {
                        let p = ensure_under_mods_root(config, &game_id, created)?;
                        if p.is_dir() && std::fs::read_dir(&p)?.next().is_none() {
                            let _supp = watcher.suppressor.suppress_paths([p.as_path()]);
                            std::fs::remove_dir(&p)?;
                            needs_reconcile = true;
                            step_reverted = true;
                        } else {
                            skipped_count += 1;
                            warnings.push(format!(
                                "Created folder '{}' is no longer empty and was kept.",
                                p.display()
                            ));
                        }
                    }
                }
                "collection_revision" => {
                    if let Some(rev_id) = extract_json_str(&step.before_json, "revision_id") {
                        let (_, col_entry) = repo::load_collection_revision(pool, &rev_id).await?;
                        if is_collection_locked(pool, &col_entry.id).await? {
                            return Err(AppError::Validation(
                                "Collection is locked; unlock it before restoring.".to_string(),
                            ));
                        }
                        super::checkpoints::upsert_collection_entry(pool, &game_id, &col_entry)
                            .await?;
                        step_reverted = true;
                    }
                }
                "mod_metadata" => {
                    if let Some(ref before) = step.before_json {
                        let v: serde_json::Value = serde_json::from_str(before)?;
                        if let Some(mod_id) = v.get("mod_id").and_then(|s| s.as_str()) {
                            let has_target_skin = v.get("target_skin").is_some();
                            let target_skin = v.get("target_skin").and_then(|x| x.as_str());
                            sqlx::query(
                                r#"UPDATE mods
                                   SET object_type = COALESCE(?, object_type),
                                       target_skin = CASE WHEN ? THEN ? ELSE target_skin END,
                                       is_safe = COALESCE(?, is_safe),
                                       safety_source = COALESCE(?, safety_source),
                                       is_favorite = COALESCE(?, is_favorite),
                                       is_pinned = COALESCE(?, is_pinned),
                                       updated_at = CURRENT_TIMESTAMP
                                   WHERE id = ? AND game_id = ?"#,
                            )
                            .bind(v.get("object_type").and_then(|x| x.as_str()))
                            .bind(i64::from(has_target_skin))
                            .bind(target_skin)
                            .bind(v.get("is_safe").and_then(|x| x.as_bool()).map(i64::from))
                            .bind(v.get("safety_source").and_then(|x| x.as_str()))
                            .bind(
                                v.get("is_favorite")
                                    .and_then(|x| x.as_bool())
                                    .map(i64::from),
                            )
                            .bind(v.get("is_pinned").and_then(|x| x.as_bool()).map(i64::from))
                            .bind(mod_id)
                            .bind(&game_id)
                            .execute(pool)
                            .await?;
                            step_reverted = true;
                        }
                    }
                }
                _ => {
                    skipped_count += 1;
                }
            }

            if step_reverted {
                // Persist immediately so a later step error never leaves DB claiming this step is still applied.
                if let Err(err) = repo::mark_step_status(pool, &step.id, StepStatus::Undone).await {
                    log::warn!("Failed to mark history step '{}' as Undone: {err}", step.id);
                }
                reverted_count += 1;
                undone_step_ids.push(step.id.clone());
            }
        }
    }

    drop(op_guard);
    drop(game_guard);

    let mut sync_warning = None;
    if needs_reconcile {
        match crate::modules::reconciliation::api::disk_reconcile::emit::run_full_internal_disk_reconcile(
            app,
            pool,
            &game_id,
        )
        .await
        {
            Ok(_) => {}
            Err(err) => sync_warning = Some(err.to_string()),
        }
    }
    if needs_master_db_invalidate {
        crate::modules::workspace::api::scanner::master_db::MasterDbCache::invalidate(app).await;
    }

    repo::mark_history_undone(pool, history_id, &undone_step_ids).await?;
    let inverse_id = repo::insert_history_record(
        pool,
        NewHistoryRecord::info_only(
            game_id,
            entry.category,
            format!("undo:{}", entry.action_kind),
            format!("Undid: {}", entry.summary_text),
        )
        .with_params(entry.summary_params_json)
        .with_checkpoint(entry.checkpoint_id)
        .with_undo_parent(Some(history_id.to_string()))
        .with_metadata(
            serde_json::json!({
                "reverted_count": reverted_count,
                "skipped_count": skipped_count,
            })
            .to_string(),
        ),
    )
    .await?;

    Ok(UndoActionResult {
        history_id: history_id.to_string(),
        inverse_history_id: Some(inverse_id),
        reverted_count,
        skipped_count,
        warnings,
        sync_warning,
    })
}

pub(super) fn apply_info_json_undo(
    info_path: &std::path::Path,
    previous_text: Option<&str>,
) -> Result<(), AppError> {
    let exists = match std::fs::symlink_metadata(info_path) {
        Ok(meta) => {
            if is_reparse_or_symlink(&meta) {
                return Err(AppError::Security(format!(
                    "Refusing to modify info.json symlink or reparse point: {}",
                    info_path.display()
                )));
            }
            true
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
        Err(err) => {
            return Err(AppError::Io(format!(
                "Failed to inspect info.json at '{}': {err}",
                info_path.display()
            )));
        }
    };

    match previous_text {
        Some(text) => crate::platform::fs::atomic_file::atomic_write(info_path, text.as_bytes()),
        None if exists => match std::fs::remove_file(info_path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(AppError::Io(format!(
                "Failed to remove info.json at '{}': {err}",
                info_path.display()
            ))),
        },
        None => Ok(()),
    }
}
