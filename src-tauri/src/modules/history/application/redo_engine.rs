//! 2-phase Selective Redo engine (`preview_redo` -> `execute_redo`).
//!
//! Operates on previously `undone` entries with zero schema migration by re-applying
//! recorded `ActionHistoryStep` rows in forward order (`old_path -> new_path`, `after_json`).

use std::path::Path;

use sqlx::SqlitePool;
use tauri::{AppHandle, Manager};
use uuid::Uuid;

use crate::modules::history::adapters::sqlite as repo;
use crate::modules::history::application::undo_engine::apply_info_json_undo;
use crate::modules::history::application::undo_helpers::{
    ensure_under_mods_root, load_cold_storage_paths, plan_rename_undo_target, push_step_preview,
    step_is_unsafe,
};
use crate::modules::history::domain::{
    HistoryStatus, NewHistoryRecord, StepStatus, UndoActionResult, UndoExecutionOptions,
    UndoPreviewReport,
};
use crate::modules::settings::api::config::ConfigService;
use crate::modules::workspace::api::domain::normalizer::is_disabled_folder;
use crate::shared::errors::AppError;

fn disabled_variant_path(path: &Path) -> Option<std::path::PathBuf> {
    let name = path.file_name()?.to_str()?;
    if is_disabled_folder(name) {
        return None;
    }
    Some(path.with_file_name(format!("{}{}", crate::DISABLED_PREFIX, name)))
}

fn redo_rename_source(old_p: &Path, new_p: &Path) -> std::path::PathBuf {
    plan_rename_undo_target(old_p, new_p).unwrap_or_else(|| old_p.to_path_buf())
}

pub async fn preview_redo(
    pool: &SqlitePool,
    config: &ConfigService,
    history_id: &str,
) -> Result<UndoPreviewReport, AppError> {
    let detail = repo::get_history_detail(pool, history_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("History entry '{history_id}' not found")))?;
    let entry = detail.entry;
    let safe_mode_active = config
        .get_settings()
        .safety
        .runtime_safe_mode_for(&entry.game_id);

    let mut blockers = Vec::new();
    let warnings = Vec::new();
    let mut safe_mode_blocked_count = 0u32;

    if entry.status != HistoryStatus::Undone {
        blockers.push(format!(
            "Only undone entries can be redone (status: {:?}).",
            entry.status
        ));
    }
    if entry.delegated_rollback_ref.is_some() {
        blockers.push("Redo is not supported for delegated tool rollbacks.".to_string());
    }

    let cold_paths = load_cold_storage_paths(pool, &entry.game_id).await;
    let mut planned_steps = Vec::with_capacity(detail.steps.len());

    for step in &detail.steps {
        let mut can_redo =
            entry.status == HistoryStatus::Undone && entry.delegated_rollback_ref.is_none();
        let mut blocker = None;
        let mut warning = None;

        if step.status != StepStatus::Undone {
            push_step_preview(
                &mut planned_steps,
                &mut blockers,
                step,
                false,
                Some(format!(
                    "Step status is {:?}, expected Undone.",
                    step.status
                )),
                None,
                false,
                None,
            );
            continue;
        }

        if let Some(p) = step.old_path.as_ref().or(step.new_path.as_ref()) {
            let rel_key = p.replace('\\', "/").to_ascii_lowercase();
            if cold_paths.contains(&rel_key) {
                can_redo = false;
                blocker = Some("Mod is currently in Cold Storage; restore it first.".to_string());
            }
        }

        if can_redo {
            match step.step_kind.as_str() {
                "rename_path" => {
                    let (Some(old_s), Some(new_s)) = (&step.old_path, &step.new_path) else {
                        can_redo = false;
                        blocker = Some("Missing rename path metadata.".to_string());
                        push_step_preview(
                            &mut planned_steps,
                            &mut blockers,
                            step,
                            false,
                            blocker,
                            None,
                            false,
                            None,
                        );
                        continue;
                    };
                    if ensure_under_mods_root(config, &entry.game_id, old_s).is_err()
                        || ensure_under_mods_root(config, &entry.game_id, new_s).is_err()
                    {
                        can_redo = false;
                        blocker = Some("Path is outside the game's mods folder.".to_string());
                    } else {
                        let source_p = redo_rename_source(Path::new(old_s), Path::new(new_s));
                        let dest_p = Path::new(new_s);
                        if !source_p.exists() {
                            can_redo = false;
                            blocker = Some(format!(
                                "Expected folder missing on disk: {}",
                                source_p.display()
                            ));
                        } else if dest_p != source_p && dest_p.exists() {
                            can_redo = false;
                            blocker =
                                Some(format!("Destination already exists: {}", dest_p.display()));
                        }
                    }
                }
                "toggle_prefix" => {
                    let (Some(old_s), Some(new_s)) = (&step.old_path, &step.new_path) else {
                        can_redo = false;
                        blocker = Some("Missing toggle path metadata.".to_string());
                        push_step_preview(
                            &mut planned_steps,
                            &mut blockers,
                            step,
                            false,
                            blocker,
                            None,
                            false,
                            None,
                        );
                        continue;
                    };
                    if ensure_under_mods_root(config, &entry.game_id, old_s).is_err()
                        || ensure_under_mods_root(config, &entry.game_id, new_s).is_err()
                    {
                        can_redo = false;
                        blocker = Some("Path is outside the game's mods folder.".to_string());
                    } else {
                        let source_p = Path::new(old_s);
                        let dest_p = Path::new(new_s);
                        if !source_p.exists() {
                            can_redo = false;
                            blocker =
                                Some("Mod folder no longer exists at expected path.".to_string());
                        } else if dest_p != source_p && dest_p.exists() {
                            can_redo = false;
                            blocker = Some("Target toggle path already exists.".to_string());
                        } else if safe_mode_active {
                            let would_enable = dest_p
                                .file_name()
                                .and_then(|n| n.to_str())
                                .is_some_and(|n| !is_disabled_folder(n));
                            if would_enable && step_is_unsafe(step) {
                                can_redo = false;
                                safe_mode_blocked_count += 1;
                                blocker = Some(
                                    "Blocked by Safe Mode (unsafe/unclassified mod).".to_string(),
                                );
                            }
                        }
                    }
                }
                "move_to_recycle_bin" => {
                    let Some(orig_s) = &step.old_path else {
                        can_redo = false;
                        blocker = Some("Missing original path metadata.".to_string());
                        push_step_preview(
                            &mut planned_steps,
                            &mut blockers,
                            step,
                            false,
                            blocker,
                            None,
                            false,
                            None,
                        );
                        continue;
                    };
                    if ensure_under_mods_root(config, &entry.game_id, orig_s).is_err() {
                        can_redo = false;
                        blocker = Some("Path is outside the game's mods folder.".to_string());
                    } else {
                        let orig_p = Path::new(orig_s);
                        let fallback_p = disabled_variant_path(orig_p);
                        if !orig_p.exists() && !fallback_p.as_ref().is_some_and(|p| p.exists()) {
                            can_redo = false;
                            blocker = Some(format!(
                                "Restored folder missing on disk: {}",
                                orig_p.display()
                            ));
                        } else {
                            warning = Some(
                                "Folder will be sent to the OS Recycle Bin again.".to_string(),
                            );
                        }
                    }
                }
                "folder_create" => {
                    let Some(new_s) = &step.new_path else {
                        can_redo = false;
                        blocker = Some("Missing folder path metadata.".to_string());
                        push_step_preview(
                            &mut planned_steps,
                            &mut blockers,
                            step,
                            false,
                            blocker,
                            None,
                            false,
                            None,
                        );
                        continue;
                    };
                    if ensure_under_mods_root(config, &entry.game_id, new_s).is_err() {
                        can_redo = false;
                        blocker = Some("Path is outside the game's mods folder.".to_string());
                    } else if Path::new(new_s).exists() {
                        can_redo = false;
                        blocker = Some("Folder already exists on disk.".to_string());
                    }
                }
                "info_json" => {
                    let Some(target) = step.new_path.as_ref().or(step.old_path.as_ref()) else {
                        can_redo = false;
                        blocker = Some("Missing info.json target folder.".to_string());
                        push_step_preview(
                            &mut planned_steps,
                            &mut blockers,
                            step,
                            false,
                            blocker,
                            None,
                            false,
                            None,
                        );
                        continue;
                    };
                    if step.after_json.is_none() {
                        can_redo = false;
                        blocker = Some("No redo snapshot stored for this info.json edit.".into());
                    } else if ensure_under_mods_root(config, &entry.game_id, target).is_err()
                        || !Path::new(target).exists()
                    {
                        can_redo = false;
                        blocker = Some("Target folder no longer exists.".to_string());
                    }
                }
                "object_classification" | "mod_metadata" => {
                    if step.after_json.is_none() {
                        can_redo = false;
                        blocker = Some("No redo snapshot stored for this metadata step.".into());
                    }
                }
                _ => {
                    can_redo = false;
                    blocker = Some("Redo is not supported for this step type.".to_string());
                }
            }
        }

        push_step_preview(
            &mut planned_steps,
            &mut blockers,
            step,
            can_redo,
            blocker,
            warning,
            false,
            None,
        );
    }

    let overall_can_redo = entry.status == HistoryStatus::Undone
        && entry.delegated_rollback_ref.is_none()
        && planned_steps.iter().any(|s| s.can_undo);

    Ok(UndoPreviewReport {
        history_id: entry.id,
        action_kind: entry.action_kind,
        summary_text: entry.summary_text,
        can_undo: overall_can_redo,
        blockers,
        warnings,
        delegated_command: None,
        has_recycle_bin_missing: false,
        safe_mode_blocked_count,
        planned_steps,
    })
}

pub async fn execute_redo(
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

    let watcher = app.state::<crate::modules::workspace::api::scanner::watcher::WatcherState>();
    let disk_reconcile = app.state::<crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState>();
    let op_lock = app.state::<crate::modules::mutation::coordinator::MutationCoordinator>();

    // Acquire locks BEFORE re-running preview to close the TOCTOU race window.
    let game_guard = disk_reconcile.game_lock(&game_id).lock_owned().await;
    let op_guard = op_lock
        .acquire_exempt(crate::modules::mutation::coordinator::MutationExemption::LibraryMetadata)
        .await?;

    let preview = preview_redo(pool, config, history_id).await?;
    if !preview.can_undo {
        return Err(AppError::Validation(
            preview
                .blockers
                .first()
                .cloned()
                .unwrap_or_else(|| "Action cannot be redone".to_string()),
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
    let warnings = Vec::new();
    let mut redone_step_ids = Vec::new();
    let mut needs_reconcile = false;
    let mut needs_master_db_invalidate = false;

    for step in &detail.steps {
        if step.status != StepStatus::Undone {
            skipped_count += 1;
            continue;
        }
        let step_preview = preview.planned_steps.iter().find(|p| p.step_id == step.id);
        if step_preview.is_some_and(|p| !p.can_undo) {
            if options.allow_partial {
                skipped_count += 1;
                continue;
            }
            return Err(AppError::Validation(
                step_preview
                    .and_then(|p| p.blocker.clone())
                    .unwrap_or_else(|| "Redo step blocked".to_string()),
            ));
        }

        let mut step_redone = false;
        match step.step_kind.as_str() {
            "rename_path" => {
                let (Some(old_s), Some(new_s)) = (&step.old_path, &step.new_path) else {
                    skipped_count += 1;
                    continue;
                };
                let old_p = ensure_under_mods_root(config, &game_id, old_s)?;
                let new_p = ensure_under_mods_root(config, &game_id, new_s)?;
                let source_p = redo_rename_source(&old_p, &new_p);
                let _supp = watcher
                    .suppressor
                    .suppress_paths([source_p.as_path(), new_p.as_path()]);
                crate::platform::fs::rename::rename_no_replace(&source_p, &new_p)?;
                needs_reconcile = true;
                step_redone = true;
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
                    .suppress_paths([old_p.as_path(), new_p.as_path()]);
                crate::platform::fs::rename::rename_no_replace(&old_p, &new_p)?;
                needs_reconcile = true;
                step_redone = true;
            }
            "move_to_recycle_bin" => {
                let Some(orig_s) = &step.old_path else {
                    skipped_count += 1;
                    continue;
                };
                let orig_p = ensure_under_mods_root(config, &game_id, orig_s)?;
                let source_p = if orig_p.exists() {
                    orig_p
                } else if let Some(disabled_p) = disabled_variant_path(&orig_p) {
                    if disabled_p.exists() {
                        disabled_p
                    } else {
                        skipped_count += 1;
                        continue;
                    }
                } else {
                    skipped_count += 1;
                    continue;
                };
                let parent = source_p.parent().ok_or_else(|| {
                    AppError::Validation("Redo delete target has no parent folder".to_string())
                })?;
                let quarantine_p = parent.join(format!(".emmm-trash-{}", Uuid::new_v4()));
                let _supp = watcher
                    .suppressor
                    .suppress_paths([source_p.as_path(), quarantine_p.as_path()]);
                crate::platform::fs::rename::rename_no_replace(&source_p, &quarantine_p)?;
                let q_for_trash = quarantine_p.clone();
                let trash_res = tokio::task::spawn_blocking(move || {
                    crate::platform::fs::recycle_bin::move_path_to_recycle_bin(&q_for_trash)
                })
                .await
                .map_err(|e| AppError::Io(e.to_string()))?;
                if let Err(err) = trash_res {
                    if let Err(restore_err) =
                        crate::platform::fs::rename::rename_no_replace(&quarantine_p, &source_p)
                    {
                        log::error!(
                            "Failed to restore redo delete quarantine '{}' -> '{}': {restore_err}",
                            quarantine_p.display(),
                            source_p.display()
                        );
                    }
                    return Err(err);
                }
                repo::update_step_quarantine_path(pool, &step.id, &quarantine_p.to_string_lossy())
                    .await?;
                needs_reconcile = true;
                step_redone = true;
            }
            "folder_create" => {
                if let Some(ref created) = step.new_path {
                    let p = ensure_under_mods_root(config, &game_id, created)?;
                    let _supp = watcher.suppressor.suppress_paths([p.as_path()]);
                    std::fs::create_dir(&p)?;
                    needs_reconcile = true;
                    step_redone = true;
                }
            }
            "info_json" => {
                if let (Some(target_folder), Some(ref after)) = (
                    step.new_path.as_ref().or(step.old_path.as_ref()),
                    &step.after_json,
                ) {
                    let validated_folder = ensure_under_mods_root(config, &game_id, target_folder)?;
                    let info_path = validated_folder.join("info.json");
                    let next_text = serde_json::from_str::<serde_json::Value>(after)
                        .ok()
                        .and_then(|v| {
                            v.get("raw_text")
                                .and_then(|x| x.as_str())
                                .map(ToOwned::to_owned)
                        });
                    let _supp = watcher.suppressor.suppress_paths([info_path.as_path()]);
                    apply_info_json_undo(&info_path, next_text.as_deref())?;
                    needs_reconcile = true;
                    step_redone = true;
                }
            }
            "object_classification" => {
                if let Some(ref after) = step.after_json {
                    let v: serde_json::Value = serde_json::from_str(after)?;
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
                        step_redone = true;
                    }
                }
            }
            "mod_metadata" => {
                if let Some(ref after) = step.after_json {
                    let v: serde_json::Value = serde_json::from_str(after)?;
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
                        step_redone = true;
                    }
                }
            }
            _ => {
                skipped_count += 1;
            }
        }

        if step_redone {
            if let Err(err) = repo::mark_step_status(pool, &step.id, StepStatus::Applied).await {
                log::warn!(
                    "Failed to mark history step '{}' as Applied after redo: {err}",
                    step.id
                );
            }
            reverted_count += 1;
            redone_step_ids.push(step.id.clone());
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

    repo::mark_history_redone(pool, history_id, &redone_step_ids).await?;
    let inverse_id = repo::insert_history_record(
        pool,
        NewHistoryRecord::info_only(
            game_id,
            entry.category,
            format!("redo:{}", entry.action_kind),
            format!("Redid: {}", entry.summary_text),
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
