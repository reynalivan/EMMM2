use std::collections::HashSet;
use std::path::Path;

use sqlx::SqlitePool;

use crate::modules::history::adapters::sqlite as repo;
use crate::modules::history::application::undo_helpers::{
    ensure_under_mods_root, extract_json_str, load_cold_storage_paths, load_locked_collection_ids,
    plan_rename_undo_target, push_step_preview, step_is_unsafe,
};
use crate::modules::history::application::{hardlink_undo, recycle_bin};
use crate::modules::history::domain::{HistoryStatus, StepStatus, UndoPreviewReport};
use crate::modules::settings::api::config::ConfigService;
use crate::modules::workspace::api::domain::normalizer::is_disabled_folder;
use crate::platform::fs::file_utils::filesystem_identity;
use crate::shared::errors::AppError;

pub async fn preview_undo(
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
    let mut has_recycle_bin_missing = false;
    let mut safe_mode_blocked_count = 0u32;

    if !entry.can_undo || entry.status != HistoryStatus::Undoable {
        blockers.push(format!(
            "This entry cannot be undone (status: {:?}).",
            entry.status
        ));
    }

    let cold_paths = load_cold_storage_paths(pool, &entry.game_id).await;
    let locked_cols = load_locked_collection_ids(pool, &entry.game_id).await?;
    let needs_recycle_scan = detail
        .steps
        .iter()
        .any(|s| s.status == StepStatus::Applied && s.step_kind == "move_to_recycle_bin");
    let recycle_keys: Option<HashSet<(String, String)>> = if needs_recycle_scan {
        tokio::task::spawn_blocking(recycle_bin::list_quarantined_keys)
            .await
            .map_err(|e| AppError::Io(e.to_string()))??
    } else {
        None
    };

    let mut planned_steps = Vec::with_capacity(detail.steps.len());
    for step in detail.steps.iter().rev() {
        let mut can_undo = entry.can_undo && entry.status == HistoryStatus::Undoable;
        let mut blocker = None;
        let mut warning = None;
        let mut requires_recycle_bin = false;
        let mut recycle_bin_found = None;

        if step.status != StepStatus::Applied {
            push_step_preview(
                &mut planned_steps,
                &mut blockers,
                step,
                false,
                Some(format!("Step already {:?}.", step.status)),
                None,
                false,
                None,
            );
            continue;
        }

        if let Some(ref p) = step.new_path {
            let rel_key = p.replace('\\', "/").to_ascii_lowercase();
            if cold_paths.contains(&rel_key) {
                can_undo = false;
                blocker = Some("Mod is currently in Cold Storage; restore it first.".to_string());
            }
        }

        if can_undo {
            match step.step_kind.as_str() {
                "rename_path" => {
                    let (Some(old_s), Some(new_s)) = (&step.old_path, &step.new_path) else {
                        push_step_preview(
                            &mut planned_steps,
                            &mut blockers,
                            step,
                            false,
                            Some("Missing path metadata.".to_string()),
                            None,
                            false,
                            None,
                        );
                        continue;
                    };
                    if ensure_under_mods_root(config, &entry.game_id, old_s).is_err()
                        || ensure_under_mods_root(config, &entry.game_id, new_s).is_err()
                    {
                        push_step_preview(
                            &mut planned_steps,
                            &mut blockers,
                            step,
                            false,
                            Some("Path is outside the game's mods folder.".to_string()),
                            None,
                            false,
                            None,
                        );
                        continue;
                    }
                    let old_p = Path::new(old_s);
                    let new_p = Path::new(new_s);
                    if !new_p.exists() {
                        can_undo = false;
                        blocker = Some(format!(
                            "Current folder missing on disk: {}",
                            new_p.display()
                        ));
                    } else if let Some(target_p) = plan_rename_undo_target(old_p, new_p) {
                        if target_p != new_p && target_p.exists() {
                            can_undo = false;
                            blocker = Some(format!(
                                "Destination already exists: {}",
                                target_p.display()
                            ));
                        }
                    }
                    if let Some(ref expected) = step.expected_identity {
                        if new_p.exists()
                            && filesystem_identity(new_p).as_deref() != Some(expected.as_str())
                        {
                            can_undo = false;
                            blocker = Some(
                                "Folder identity changed on disk since this action.".to_string(),
                            );
                        }
                    }
                }
                "toggle_prefix" => {
                    let (Some(old_s), Some(new_s)) = (&step.old_path, &step.new_path) else {
                        push_step_preview(
                            &mut planned_steps,
                            &mut blockers,
                            step,
                            false,
                            Some("Missing toggle path metadata.".to_string()),
                            None,
                            false,
                            None,
                        );
                        continue;
                    };
                    if ensure_under_mods_root(config, &entry.game_id, old_s).is_err()
                        || ensure_under_mods_root(config, &entry.game_id, new_s).is_err()
                    {
                        push_step_preview(
                            &mut planned_steps,
                            &mut blockers,
                            step,
                            false,
                            Some("Path is outside the game's mods folder.".to_string()),
                            None,
                            false,
                            None,
                        );
                        continue;
                    }
                    let old_p = Path::new(old_s);
                    let new_p = Path::new(new_s);
                    if !new_p.exists() {
                        can_undo = false;
                        blocker = Some("Mod folder no longer exists at expected path.".to_string());
                    } else if old_p != new_p && old_p.exists() {
                        can_undo = false;
                        blocker = Some("Target toggle path already exists.".to_string());
                    } else if safe_mode_active {
                        let would_enable = old_p
                            .file_name()
                            .and_then(|n| n.to_str())
                            .is_some_and(|n| !is_disabled_folder(n));
                        if would_enable && step_is_unsafe(step) {
                            can_undo = false;
                            safe_mode_blocked_count += 1;
                            blocker =
                                Some("Blocked by Safe Mode (unsafe/unclassified mod).".to_string());
                        }
                    }
                }
                "move_to_recycle_bin" => {
                    requires_recycle_bin = true;
                    let (Some(orig_s), Some(quar_s)) = (&step.old_path, &step.quarantine_path)
                    else {
                        push_step_preview(
                            &mut planned_steps,
                            &mut blockers,
                            step,
                            false,
                            Some("Missing Recycle Bin metadata.".to_string()),
                            None,
                            true,
                            None,
                        );
                        continue;
                    };
                    if ensure_under_mods_root(config, &entry.game_id, orig_s).is_err()
                        || ensure_under_mods_root(config, &entry.game_id, quar_s).is_err()
                    {
                        push_step_preview(
                            &mut planned_steps,
                            &mut blockers,
                            step,
                            false,
                            Some("Recycle Bin path is outside the game's mods folder.".to_string()),
                            None,
                            true,
                            None,
                        );
                        continue;
                    }
                    if Path::new(orig_s).exists() {
                        can_undo = false;
                        blocker = Some(format!("RestoreCollision: '{}' already exists.", orig_s));
                    } else if safe_mode_active {
                        let would_enable = Path::new(orig_s)
                            .file_name()
                            .and_then(|n| n.to_str())
                            .is_some_and(|n| !is_disabled_folder(n));
                        if would_enable && step_is_unsafe(step) {
                            can_undo = false;
                            safe_mode_blocked_count += 1;
                            blocker =
                                Some("Blocked by Safe Mode (unsafe/unclassified mod).".to_string());
                        }
                    }
                    let found = recycle_keys.as_ref().is_some_and(|keys| {
                        recycle_bin::quarantine_key(Path::new(quar_s))
                            .is_some_and(|k| keys.contains(&k))
                    });
                    recycle_bin_found = Some(found);
                    if !found {
                        can_undo = false;
                        has_recycle_bin_missing = true;
                        blocker = Some("Item is no longer in the OS Recycle Bin.".to_string());
                    }
                }
                "hardlink_replace" => {
                    if let (Some(keeper_s), Some(target_s)) = (&step.old_path, &step.new_path) {
                        let hash =
                            extract_json_str(&step.before_json, "blake3").unwrap_or_default();
                        if let Err(err) = ensure_under_mods_root(config, &entry.game_id, keeper_s)
                            .and_then(|k| {
                                let t = ensure_under_mods_root(config, &entry.game_id, target_s)?;
                                hardlink_undo::check_hardlink_undoable(&k, &t, &hash)
                            })
                        {
                            can_undo = false;
                            blocker = Some(err.to_string());
                        }
                    }
                }
                "collection_revision" => {
                    if let Some(col_id) = extract_json_str(&step.before_json, "collection_id") {
                        if locked_cols.contains(&col_id) {
                            can_undo = false;
                            blocker = Some(
                                "Collection is locked; unlock it before restoring.".to_string(),
                            );
                        }
                    }
                }
                "info_json"
                | "object_classification"
                | "mod_metadata"
                | "import_place"
                | "folder_create" => {
                    if step.step_kind == "info_json" || step.step_kind == "mod_metadata" {
                        if let Some(ref target) = step.new_path.as_ref().or(step.old_path.as_ref())
                        {
                            if ensure_under_mods_root(config, &entry.game_id, target).is_err()
                                || !Path::new(target).exists()
                            {
                                can_undo = false;
                                blocker = Some("Target folder no longer exists.".to_string());
                            }
                        }
                    }
                }
                _ => {
                    if entry.delegated_rollback_ref.as_deref() == Some("restore_ini_backup") {
                        let target_path = step
                            .new_path
                            .as_deref()
                            .or(step.old_path.as_deref())
                            .unwrap_or_default();
                        let Some(file_name) = extract_json_str(&step.before_json, "file_name")
                        else {
                            can_undo = false;
                            blocker = Some("Missing INI filename metadata for undo.".to_string());
                            push_step_preview(
                                &mut planned_steps,
                                &mut blockers,
                                step,
                                can_undo,
                                blocker,
                                warning,
                                requires_recycle_bin,
                                recycle_bin_found,
                            );
                            continue;
                        };
                        let generation = step
                            .before_json
                            .as_deref()
                            .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok())
                            .and_then(|v| v.get("generation").and_then(|n| n.as_u64()))
                            .unwrap_or(0) as usize;
                        let expected_live_hash =
                            extract_json_str(&step.before_json, "expected_live_hash");
                        match ensure_under_mods_root(config, &entry.game_id, target_path) {
                            Err(err) => {
                                can_undo = false;
                                blocker = Some(err.to_string());
                            }
                            Ok(folder) => {
                                let preview_check = tokio::task::spawn_blocking(move || {
                                    check_ini_backup_undoable(
                                        &folder,
                                        &file_name,
                                        generation,
                                        expected_live_hash.as_deref(),
                                    )
                                })
                                .await
                                .map_err(|e| AppError::Io(e.to_string()))?;
                                if let Err(msg) = preview_check {
                                    can_undo = false;
                                    blocker = Some(msg);
                                }
                            }
                        }
                    } else if entry.delegated_rollback_ref.is_some() {
                        warning = Some(
                            "Undo will invoke the tool's built-in rollback handler.".to_string(),
                        );
                    }
                }
            }
        }

        push_step_preview(
            &mut planned_steps,
            &mut blockers,
            step,
            can_undo,
            blocker,
            warning,
            requires_recycle_bin,
            recycle_bin_found,
        );
    }

    let overall_can_undo = entry.can_undo
        && entry.status == HistoryStatus::Undoable
        && (planned_steps.is_empty() && entry.delegated_rollback_ref.is_some()
            || planned_steps.iter().any(|s| s.can_undo));

    Ok(UndoPreviewReport {
        history_id: entry.id,
        action_kind: entry.action_kind,
        summary_text: entry.summary_text,
        can_undo: overall_can_undo,
        blockers,
        warnings,
        delegated_command: entry.delegated_rollback_ref,
        has_recycle_bin_missing,
        safe_mode_blocked_count,
        planned_steps,
    })
}

fn check_ini_backup_undoable(
    mod_folder: &Path,
    file_name: &str,
    generation: usize,
    expected_live_hash: Option<&str>,
) -> Result<(), String> {
    if generation > 3 {
        return Err(format!("Unsupported INI backup generation: {generation}"));
    }
    let ini_path =
        crate::modules::library::api::mods::preview_ops::resolve_ini_path(mod_folder, file_name)
            .map_err(|e| format!("Target INI is unavailable: {e}"))?;
    let backup_path = if generation == 0 {
        crate::modules::library::api::ini::write::backup_path_for(&ini_path)
    } else {
        crate::modules::library::api::ini::write::numbered_backup_path(&ini_path, generation)
    }
    .map_err(|e| e.to_string())?;
    let backup_meta = std::fs::symlink_metadata(&backup_path)
        .map_err(|_| format!("INI backup not found: {}", backup_path.display()))?;
    if !backup_meta.is_file() || backup_meta.file_type().is_symlink() {
        return Err("INI backup must be a regular non-symlink file.".to_string());
    }
    if let Some(expected) = expected_live_hash {
        let live_bytes = std::fs::read(&ini_path)
            .map_err(|e| format!("Failed to read live INI for verification: {e}"))?;
        let current_hash =
            crate::modules::library::api::ini::encoding::source_fingerprint(&live_bytes);
        if current_hash != expected {
            return Err(
                "INI changed on disk since this edit; restoring the backup may overwrite newer changes."
                    .to_string(),
            );
        }
    }
    Ok(())
}
