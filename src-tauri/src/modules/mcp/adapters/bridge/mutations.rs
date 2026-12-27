use super::guards::{
    parse_arg, req_bool, req_non_empty_str, req_str, req_str_vec, require_confirm,
    require_contained_file_str, require_contained_mod_path, require_contained_mod_str,
    require_contained_relative_ini,
};
use super::server::McpBridgeState;
use crate::modules::library::api::mods::info_json::ModInfoUpdate;
use crate::modules::library::api::prune_mod_noop_switches_internal;
use crate::modules::mcp::adapters::bridge::protocol::BridgeMutationRequest;
use crate::modules::mutation::coordinator::{MutationCoordinator, MutationExemption};
use crate::modules::settings::api::config::ConfigService;
use crate::modules::system::api::{
    list_theme_metadata_from_dir, parse_theme_bytes, save_theme_to_dir, BUILTIN_THEME_IDS,
};
use crate::modules::workspace::api::scanner::watcher::WatcherState;
use crate::shared::errors::AppError;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

pub(super) async fn execute_mutation(
    app: &AppHandle,
    req: &BridgeMutationRequest,
) -> Result<Value, AppError> {
    let config = app.state::<ConfigService>();
    let pool = app.state::<sqlx::SqlitePool>();
    let watcher = app.state::<WatcherState>();
    let op_lock = app.state::<MutationCoordinator>();
    let disk_reconcile = app.state::<
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    >();

    match req.tool_name.as_str() {
        "toggle_mod" => {
            let folder_path = req_str(&req.arguments, "folder_path")?;
            let enable = req_bool(&req.arguments, "enable")?;
            let contained = require_contained_mod_str(config.inner(), &req.game_id, &folder_path)?;
            let op_id = format!("mcp-toggle-{}", uuid::Uuid::new_v4().simple());
            let result = crate::modules::library::adapters::tauri::mod_bulk_cmds::bulk_toggle_mods(
                app.clone(),
                pool,
                watcher,
                req.game_id.clone(),
                vec![contained],
                enable,
                op_id,
                None,
                None,
                None,
            )
            .await?;
            Ok(serde_json::to_value(result)?)
        }
        "apply_collection" => {
            let collection_id = req_str(&req.arguments, "collection_id")?;
            let result = crate::modules::collections::adapters::tauri::tauri::apply_collection(
                app.clone(),
                pool,
                config,
                watcher,
                disk_reconcile,
                op_lock,
                req.game_id.clone(),
                collection_id,
                Some(false),
                None,
            )
            .await?;
            Ok(serde_json::to_value(result)?)
        }
        "set_safe_mode" => {
            let desired = req_bool(&req.arguments, "enabled")?;
            let bridge_state = app.state::<McpBridgeState>();
            let _safe_mode_guard = bridge_state.safe_mode_lock.lock().await;
            let current = config.with_settings(|s| s.safety.runtime_safe_mode_for(&req.game_id));
            if current == desired {
                return Ok(json!({
                    "game_id": req.game_id,
                    "safe_mode_enabled": current,
                    "changed": false
                }));
            }
            let next_state =
                crate::modules::automation::adapters::tauri::hotkey_cmds::toggle_safe_mode(
                    app.clone(),
                    req.game_id.clone(),
                )
                .await?;
            Ok(json!({
                "game_id": req.game_id,
                "safe_mode_enabled": next_state,
                "changed": true
            }))
        }
        "prune_noop_switches" => {
            let folder_path = req_str(&req.arguments, "folder_path")?;
            let mod_root = require_contained_mod_path(config.inner(), &req.game_id, &folder_path)?;
            let _lock = op_lock
                .acquire_exempt(MutationExemption::LibraryMetadata)
                .await?;
            let _suppress = watcher.suppressor.suppress_paths([mod_root.as_path()]);
            let result =
                tokio::task::spawn_blocking(move || prune_mod_noop_switches_internal(&mod_root))
                    .await??;
            Ok(serde_json::to_value(result)?)
        }
        "update_mod_metadata" => {
            let folder_path = req_str(&req.arguments, "folder_path")?;
            let contained = require_contained_mod_str(config.inner(), &req.game_id, &folder_path)?;

            let mut update = ModInfoUpdate {
                author: req
                    .arguments
                    .get("author")
                    .and_then(Value::as_str)
                    .map(ToString::to_string),
                description: req
                    .arguments
                    .get("description")
                    .and_then(Value::as_str)
                    .map(ToString::to_string),
                version: req
                    .arguments
                    .get("version")
                    .and_then(Value::as_str)
                    .map(ToString::to_string),
                tags: req.arguments.get("tags").and_then(|v| {
                    v.as_array().map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .map(ToString::to_string)
                            .collect()
                    })
                }),
                ..Default::default()
            };
            if let Some(url) = req.arguments.get("url").and_then(Value::as_str) {
                let mut meta = std::collections::HashMap::new();
                meta.insert("url".to_string(), url.to_string());
                update.metadata = Some(meta);
            }

            let updated = crate::modules::library::adapters::tauri::mod_meta_cmds::update_mod_info(
                app.clone(),
                config,
                pool,
                watcher,
                op_lock,
                req.game_id.clone(),
                contained,
                update,
            )
            .await?;
            Ok(serde_json::to_value(updated)?)
        }
        "create_manual_checkpoint" => {
            let label = req_non_empty_str(&req.arguments, "label")?;
            let safe_mode = config.with_settings(|s| s.safety.runtime_safe_mode_for(&req.game_id));
            let cp = crate::modules::history::api::create_checkpoint_for_trigger(
                pool.inner(),
                &req.game_id,
                "manual",
                &label,
                safe_mode,
                true,
            )
            .await?;
            Ok(serde_json::to_value(cp)?)
        }
        "set_theme" => {
            let theme_id = req_non_empty_str(&req.arguments, "theme_id")?;
            let is_builtin = BUILTIN_THEME_IDS
                .iter()
                .any(|id| id.eq_ignore_ascii_case(&theme_id));
            let resolved_id = if is_builtin {
                theme_id.to_ascii_lowercase()
            } else {
                let themes_dir = app.path().app_data_dir()?.join("themes");
                let custom = if themes_dir.exists() {
                    let dir = themes_dir.clone();
                    tokio::task::spawn_blocking(move || list_theme_metadata_from_dir(&dir))
                        .await
                        .map_err(|e| AppError::Io(e.to_string()))??
                } else {
                    Vec::new()
                };
                if !custom.iter().any(|t| t.id == theme_id) {
                    let available: Vec<&str> = BUILTIN_THEME_IDS
                        .iter()
                        .copied()
                        .chain(custom.iter().map(|t| t.id.as_str()))
                        .collect();
                    return Err(AppError::NotFound(format!(
                        "Theme '{theme_id}' not found. Available theme_id values: [{}].",
                        available.join(", ")
                    )));
                }
                theme_id
            };

            config.set_theme(resolved_id.clone())?;
            Ok(json!({
                "active_theme": resolved_id,
                "changed": true,
            }))
        }
        "import_theme_json" => {
            let raw_json = req_str(&req.arguments, "theme_json")?;
            let apply = req
                .arguments
                .get("apply")
                .and_then(Value::as_bool)
                .unwrap_or(true);

            let theme = parse_theme_bytes(raw_json.as_bytes())?;
            let themes_dir = app.path().app_data_dir()?.join("themes");
            let theme_id = theme.id.clone();
            let theme_label = theme.label.clone();
            tokio::task::spawn_blocking(move || save_theme_to_dir(&themes_dir, &theme))
                .await
                .map_err(|e| AppError::Io(e.to_string()))??;

            if apply {
                config.set_theme(theme_id.clone())?;
            }

            Ok(json!({
                "id": theme_id,
                "label": theme_label,
                "applied": apply,
                "active_theme": config.with_settings(|s| s.theme.clone()),
            }))
        }
        "create_collection" => {
            let name = req_non_empty_str(&req.arguments, "name")?;
            let source_id = req
                .arguments
                .get("source_collection_id")
                .and_then(Value::as_str)
                .map(ToString::to_string);
            let created = crate::modules::collections::adapters::tauri::tauri::create_collection(
                app.clone(),
                pool,
                config,
                op_lock,
                req.game_id.clone(),
                name,
                None,
                source_id,
            )
            .await?;
            Ok(serde_json::to_value(created)?)
        }
        "save_collection_changes" => {
            let collection_id = req_str(&req.arguments, "collection_id")?;
            let confirm_remove_missing = req
                .arguments
                .get("confirm_remove_missing")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let saved =
                crate::modules::collections::adapters::tauri::tauri::save_collection_changes(
                    app.clone(),
                    pool,
                    config,
                    op_lock,
                    req.game_id.clone(),
                    collection_id,
                    confirm_remove_missing,
                )
                .await?;
            Ok(serde_json::to_value(saved)?)
        }
        "undo_action" => {
            let history_id = req_str(&req.arguments, "history_id")?;
            let result = crate::modules::history::api::execute_undo(
                app,
                pool.inner(),
                config.inner(),
                &history_id,
                crate::modules::history::api::UndoExecutionOptions::default(),
            )
            .await?;
            Ok(serde_json::to_value(result)?)
        }
        "toggle_mod_safe" => {
            let folder_path = req_str(&req.arguments, "folder_path")?;
            let safe = req_bool(&req.arguments, "safe")?;
            let contained = require_contained_mod_str(config.inner(), &req.game_id, &folder_path)?;
            let result = crate::modules::library::adapters::tauri::mod_meta_cmds::toggle_mod_safe(
                app.clone(),
                config,
                pool,
                watcher,
                op_lock,
                req.game_id.clone(),
                contained,
                safe,
            )
            .await?;
            Ok(serde_json::to_value(result)?)
        }
        "write_mod_ini" => {
            require_confirm(&req.arguments, "write_mod_ini")?;
            let folder_path = req_str(&req.arguments, "folder_path")?;
            let ini_path = req_str(&req.arguments, "ini_path")?;
            let content = req_str(&req.arguments, "content")?;
            if content.len() > crate::modules::mcp::domain::MAX_INI_READ_BYTES {
                return Err(AppError::Validation(format!(
                    "INI content exceeds the {}-byte limit",
                    crate::modules::mcp::domain::MAX_INI_READ_BYTES
                )));
            }
            if content.contains('\0') {
                return Err(AppError::Validation(
                    "INI content cannot contain NUL bytes".to_string(),
                ));
            }
            let mod_root = require_contained_mod_path(config.inner(), &req.game_id, &folder_path)?;
            let target_ini =
                crate::modules::mcp::domain::resolve_contained_ini_path(&mod_root, &ini_path)?;

            let _lock = op_lock
                .acquire_exempt(MutationExemption::LibraryMetadata)
                .await?;
            let _suppress = watcher.suppressor.suppress_paths([mod_root.as_path()]);

            let result = tokio::task::spawn_blocking(move || {
                let old_bytes = std::fs::read(&target_ini)?;
                let backup_path = target_ini.with_extension("ini.mcp-bak");
                crate::platform::fs::atomic_file::atomic_write(&backup_path, &old_bytes)?;
                crate::platform::fs::atomic_file::atomic_write(&target_ini, content.as_bytes())?;
                let old_lines = String::from_utf8_lossy(&old_bytes).lines().count() as i64;
                let new_lines = content.lines().count() as i64;
                Ok::<_, AppError>(json!({
                    "bytes_before": old_bytes.len(),
                    "bytes_after": content.len(),
                    "line_delta": new_lines - old_lines,
                    "backup_path": backup_path.to_string_lossy().to_string(),
                }))
            })
            .await??;
            Ok(result)
        }
        "apply_safe_ini_repair" => {
            require_confirm(&req.arguments, "apply_safe_ini_repair")?;
            let rel_ini = require_contained_relative_ini(
                config.inner(),
                &req.game_id,
                &req_str(&req.arguments, "relative_ini_path")?,
            )?;
            let mods_root = config.require_mods_root(&req.game_id)?;
            let _lock = op_lock
                .acquire_exempt(MutationExemption::LibraryMetadata)
                .await?;
            let ini_abs = mods_root.join(&rel_ini);
            let suppress_target = ini_abs.parent().unwrap_or(&mods_root).to_path_buf();
            let _suppress = watcher.suppressor.suppress_paths([&suppress_target]);
            let applied = tokio::task::spawn_blocking(move || {
                crate::modules::library::api::mod_health::ini_repair::apply_safe_ini_repair(
                    &mods_root, &rel_ini,
                )
            })
            .await??;
            Ok(serde_json::to_value(applied)?)
        }
        "apply_multi_ini_merge" => {
            require_confirm(&req.arguments, "apply_multi_ini_merge")?;
            let folder_path = req_str(&req.arguments, "folder_path")?;
            let output_name = req
                .arguments
                .get("output_ini_name")
                .and_then(Value::as_str)
                .map(ToString::to_string);
            let disable_sources = req
                .arguments
                .get("disable_sources")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let mods_root = config.require_mods_root(&req.game_id)?;
            let mod_root = require_contained_mod_path(config.inner(), &req.game_id, &folder_path)?;
            let _lock = op_lock
                .acquire_exempt(MutationExemption::LibraryMetadata)
                .await?;
            let _suppress = watcher.suppressor.suppress_paths([mod_root.as_path()]);
            let merged = tokio::task::spawn_blocking(move || {
                crate::modules::library::api::ini::merge::service::apply_multi_ini_merge(
                    &mods_root,
                    &folder_path,
                    output_name.as_deref(),
                    disable_sources,
                )
            })
            .await??;
            Ok(serde_json::to_value(merged)?)
        }
        "move_mods_to_object" => {
            let folder_paths = req_str_vec(&req.arguments, "folder_paths")?;
            if folder_paths.is_empty() {
                return Err(AppError::Validation(
                    "'folder_paths' cannot be empty".to_string(),
                ));
            }
            let target_object_id = req_str(&req.arguments, "target_object_id")?;
            let target_subpath = req
                .arguments
                .get("target_subpath")
                .and_then(Value::as_str)
                .map(ToString::to_string);
            let mut validated_paths = Vec::with_capacity(folder_paths.len());
            for rel in &folder_paths {
                validated_paths.push(require_contained_mod_str(
                    config.inner(),
                    &req.game_id,
                    rel,
                )?);
            }
            let input = crate::modules::library::api::MoveModsToObjectInput {
                game_id: req.game_id.clone(),
                folder_paths: validated_paths,
                target_object_id,
                target_subpath,
                status: None,
            };
            let result =
                crate::modules::library::adapters::tauri::mod_meta_cmds::move_mods_to_object(
                    app.clone(),
                    config,
                    op_lock,
                    disk_reconcile,
                    watcher,
                    input,
                    None,
                )
                .await?;
            Ok(serde_json::to_value(result)?)
        }
        "create_object" => {
            let name = req_str(&req.arguments, "name")?;
            let object_type = req_str(&req.arguments, "object_type")?;
            let folder_path = req
                .arguments
                .get("folder_path")
                .and_then(Value::as_str)
                .map(ToString::to_string);
            let sub_category = req
                .arguments
                .get("sub_category")
                .and_then(Value::as_str)
                .map(ToString::to_string);
            let input = crate::modules::catalog::domain::objects::CreateObjectInput {
                game_id: req.game_id.clone(),
                name,
                folder_path,
                object_type,
                sub_category,
                status: None,
                metadata: None,
                hash_db: None,
                custom_skins: None,
                thumbnail: None,
                thumbnail_url: None,
            };
            let created = crate::modules::catalog::adapters::tauri::object_cmds::create_object_cmd(
                input,
                pool,
                app.clone(),
                watcher,
                disk_reconcile,
                op_lock,
            )
            .await?;
            Ok(serde_json::to_value(created)?)
        }
        "update_object" => {
            let object_id = req_str(&req.arguments, "object_id")?;
            let updates = crate::modules::catalog::domain::objects::UpdateObjectInput {
                name: req
                    .arguments
                    .get("name")
                    .and_then(Value::as_str)
                    .map(ToString::to_string),
                object_type: req
                    .arguments
                    .get("object_type")
                    .and_then(Value::as_str)
                    .map(ToString::to_string),
                sub_category: req
                    .arguments
                    .get("sub_category")
                    .and_then(Value::as_str)
                    .map(ToString::to_string),
                ..Default::default()
            };
            crate::modules::catalog::adapters::tauri::object_cmds::update_object_cmd(
                object_id.clone(),
                updates,
                pool,
                app.clone(),
                disk_reconcile,
            )
            .await?;
            Ok(json!({ "object_id": object_id, "updated": true }))
        }
        "delete_object" => {
            require_confirm(&req.arguments, "delete_object")?;
            let object_id = req_str(&req.arguments, "object_id")?;
            let force = req
                .arguments
                .get("force")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            crate::modules::catalog::adapters::tauri::object_cmds::delete_object_cmd(
                object_id.clone(),
                force,
                app.clone(),
                watcher,
                disk_reconcile,
                op_lock,
                None,
            )
            .await?;
            Ok(json!({ "object_id": object_id, "deleted": true }))
        }
        "pin_object" => {
            let object_id = req_str(&req.arguments, "object_id")?;
            let pin = req_bool(&req.arguments, "pin")?;
            crate::modules::catalog::adapters::tauri::master_db_cmds::pin_object(
                pool,
                object_id.clone(),
                pin,
            )
            .await?;
            Ok(json!({ "object_id": object_id, "pinned": pin }))
        }
        "update_collection" => {
            let collection_id = req_str(&req.arguments, "collection_id")?;
            let name = req
                .arguments
                .get("name")
                .and_then(Value::as_str)
                .map(ToString::to_string);
            let sync_ini_preferences = req
                .arguments
                .get("sync_ini_preferences")
                .and_then(Value::as_bool);
            let updated = crate::modules::collections::adapters::tauri::tauri::update_collection(
                pool,
                op_lock,
                req.game_id.clone(),
                collection_id,
                name,
                sync_ini_preferences,
                None,
            )
            .await?;
            Ok(serde_json::to_value(updated)?)
        }
        "delete_collection" => {
            require_confirm(&req.arguments, "delete_collection")?;
            let collection_id = req_str(&req.arguments, "collection_id")?;
            crate::modules::collections::adapters::tauri::tauri::delete_collection(
                app.clone(),
                pool,
                op_lock,
                config,
                req.game_id.clone(),
                collection_id.clone(),
            )
            .await?;
            Ok(json!({ "collection_id": collection_id, "deleted": true }))
        }
        "set_collection_locked" => {
            let collection_id = req_str(&req.arguments, "collection_id")?;
            let is_locked = req_bool(&req.arguments, "is_locked")?;
            let updated =
                crate::modules::collections::adapters::tauri::tauri::set_collection_locked(
                    pool,
                    op_lock,
                    req.game_id.clone(),
                    collection_id,
                    is_locked,
                )
                .await?;
            Ok(serde_json::to_value(updated)?)
        }
        "replace_collection_mod_member" => {
            let collection_id = req_str(&req.arguments, "collection_id")?;
            let old_mod_path = req_str(&req.arguments, "old_mod_path")?;
            let new_mod_id = req_str(&req.arguments, "new_mod_id")?;
            let updated =
                crate::modules::collections::adapters::tauri::tauri::replace_collection_mod_member(
                    pool,
                    op_lock,
                    req.game_id.clone(),
                    collection_id,
                    old_mod_path,
                    new_mod_id,
                )
                .await?;
            Ok(serde_json::to_value(updated)?)
        }
        "restore_collection_revision" => {
            require_confirm(&req.arguments, "restore_collection_revision")?;
            let revision_id = req_str(&req.arguments, "revision_id")?;
            let restored = crate::modules::history::adapters::tauri::restore_collection_revision(
                pool,
                revision_id,
            )
            .await?;
            Ok(serde_json::to_value(restored)?)
        }
        "redo_action" => {
            let history_id = req_str(&req.arguments, "history_id")?;
            let result = crate::modules::history::adapters::tauri::redo_history_action(
                app.clone(),
                pool,
                config,
                history_id,
                crate::modules::history::api::UndoExecutionOptions::default(),
            )
            .await?;
            Ok(serde_json::to_value(result)?)
        }
        "restore_checkpoint" => {
            require_confirm(&req.arguments, "restore_checkpoint")?;
            let checkpoint_id = req_str(&req.arguments, "checkpoint_id")?;
            let result = crate::modules::history::adapters::tauri::restore_action_checkpoint(
                app.clone(),
                pool,
                config,
                checkpoint_id,
                crate::modules::history::domain::CheckpointRestoreOptions::default(),
            )
            .await?;
            Ok(serde_json::to_value(result)?)
        }
        "delete_checkpoint" => {
            require_confirm(&req.arguments, "delete_checkpoint")?;
            let checkpoint_id = req_str(&req.arguments, "checkpoint_id")?;
            crate::modules::history::adapters::tauri::delete_action_checkpoint(
                pool,
                checkpoint_id.clone(),
            )
            .await?;
            Ok(json!({ "checkpoint_id": checkpoint_id, "deleted": true }))
        }
        // ── Wave F: Storage Actions ──
        "dup_hardlink_internal_asset" => {
            require_confirm(&req.arguments, "dup_hardlink_internal_asset")?;
            let keeper_path = require_contained_file_str(
                config.inner(),
                &req.game_id,
                &req_str(&req.arguments, "keeper_path")?,
            )?;
            let raw_duplicates = req_str_vec(&req.arguments, "duplicate_paths")?;
            let mut duplicate_paths = Vec::with_capacity(raw_duplicates.len());
            for raw in &raw_duplicates {
                duplicate_paths.push(require_contained_file_str(
                    config.inner(),
                    &req.game_id,
                    raw,
                )?);
            }
            let res =
                crate::modules::duplicates::adapters::tauri::tauri::dup_hardlink_internal_asset(
                    app.clone(),
                    req.game_id.clone(),
                    keeper_path,
                    duplicate_paths,
                    watcher,
                    disk_reconcile,
                    op_lock,
                    pool,
                )
                .await?;
            Ok(serde_json::to_value(res)?)
        }
        "cold_storage_compress_mods" => {
            require_confirm(&req.arguments, "cold_storage_compress_mods")?;
            let mod_ids = req_str_vec(&req.arguments, "mod_ids")?;
            let res =
                crate::modules::duplicates::adapters::tauri::tauri::cold_storage_compress_mods(
                    app.clone(),
                    req.game_id.clone(),
                    mod_ids,
                    None,
                    watcher,
                    disk_reconcile,
                    op_lock,
                    pool,
                )
                .await?;
            Ok(serde_json::to_value(res)?)
        }
        "cold_storage_restore_mod" => {
            let mod_id = req_str(&req.arguments, "mod_id")?;
            let enable_after = req
                .arguments
                .get("enable_after")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let res = crate::modules::duplicates::adapters::tauri::tauri::cold_storage_restore_mod(
                app.clone(),
                req.game_id.clone(),
                mod_id,
                enable_after,
                watcher,
                disk_reconcile,
                op_lock,
                pool,
            )
            .await?;
            Ok(serde_json::to_value(res)?)
        }
        "dup_resolve_batch" => {
            require_confirm(&req.arguments, "dup_resolve_batch")?;
            let requests = parse_arg(&req.arguments, "requests")?;
            let res = crate::modules::duplicates::adapters::tauri::tauri::dup_resolve_batch(
                app.clone(),
                requests,
                req.game_id.clone(),
                watcher,
                disk_reconcile,
                op_lock,
                pool,
            )
            .await?;
            Ok(serde_json::to_value(res)?)
        }
        // ── Wave F: Advanced Library Tooling ──
        "rename_mod_folder" => {
            let folder_path = req_str(&req.arguments, "folder_path")?;
            let new_name = req_str(&req.arguments, "new_name")?;
            let contained = require_contained_mod_str(config.inner(), &req.game_id, &folder_path)?;
            let res = crate::modules::library::adapters::tauri::mod_core_cmds::rename_mod_folder(
                app.clone(),
                config,
                pool,
                watcher,
                disk_reconcile,
                op_lock,
                contained,
                new_name,
                req.game_id.clone(),
                None,
            )
            .await?;
            Ok(serde_json::to_value(res)?)
        }
        "execute_mod_merge" => {
            require_confirm(&req.arguments, "execute_mod_merge")?;
            let raw_sources = req_str_vec(&req.arguments, "source_folders")?;
            let mut source_folders = Vec::with_capacity(raw_sources.len());
            for src in &raw_sources {
                source_folders.push(require_contained_mod_str(
                    config.inner(),
                    &req.game_id,
                    src,
                )?);
            }
            let output_name = req_str(&req.arguments, "output_name")?;
            let cycle_key = req_str(&req.arguments, "cycle_key")?;
            let disable_sources = req
                .arguments
                .get("disable_sources")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let res =
                crate::modules::library::adapters::tauri::mod_tooling_cmds::execute_mod_merge(
                    app.clone(),
                    config,
                    op_lock,
                    watcher,
                    req.game_id.clone(),
                    source_folders,
                    output_name,
                    cycle_key,
                    disable_sources,
                )
                .await?;
            Ok(serde_json::to_value(res)?)
        }
        "apply_auto_variant" => {
            require_confirm(&req.arguments, "apply_auto_variant")?;
            let folder_path = require_contained_mod_str(
                config.inner(),
                &req.game_id,
                &req_str(&req.arguments, "folder_path")?,
            )?;
            let rules = parse_arg(&req.arguments, "rules")?;
            let allow_missing = req
                .arguments
                .get("allow_missing_libraries")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let res =
                crate::modules::library::adapters::tauri::mod_tooling_cmds::apply_auto_variant(
                    app.clone(),
                    config,
                    op_lock,
                    watcher,
                    req.game_id.clone(),
                    folder_path,
                    rules,
                    allow_missing,
                )
                .await?;
            Ok(serde_json::to_value(res)?)
        }
        "glossy_skin_apply" => {
            require_confirm(&req.arguments, "glossy_skin_apply")?;
            let mod_path = require_contained_mod_str(
                config.inner(),
                &req.game_id,
                &req_str(&req.arguments, "mod_path")?,
            )?;
            let target_rel_paths = req_str_vec(&req.arguments, "target_rel_paths")?;
            let params = parse_arg(&req.arguments, "params")?;
            let res =
                crate::modules::library::adapters::tauri::glossy_skin_cmds::glossy_skin_apply(
                    app.clone(),
                    config,
                    op_lock,
                    req.game_id.clone(),
                    mod_path,
                    target_rel_paths,
                    params,
                )
                .await?;
            Ok(serde_json::to_value(res)?)
        }
        "body_shape_apply" => {
            require_confirm(&req.arguments, "body_shape_apply")?;
            let mod_path = require_contained_mod_str(
                config.inner(),
                &req.game_id,
                &req_str(&req.arguments, "mod_path")?,
            )?;
            let target_rel_paths = req_str_vec(&req.arguments, "target_rel_paths")?;
            let params = parse_arg(&req.arguments, "params")?;
            let res = crate::modules::library::adapters::tauri::body_shape_cmds::body_shape_apply(
                app.clone(),
                config,
                op_lock,
                req.game_id.clone(),
                mod_path,
                target_rel_paths,
                params,
            )
            .await?;
            Ok(serde_json::to_value(res)?)
        }
        "texture_tools_execute_batch" => {
            require_confirm(&req.arguments, "texture_tools_execute_batch")?;
            let target_path = require_contained_mod_str(
                config.inner(),
                &req.game_id,
                &req_str(&req.arguments, "target_path")?,
            )?;
            let entries = parse_arg(&req.arguments, "entries")?;
            let options = parse_arg(&req.arguments, "options")?;
            let cancel_state = app.state::<crate::modules::library::adapters::tauri::texture_tools_cmds::TextureToolsCancelState>();
            let job_id = format!("mcp-tex-{}", uuid::Uuid::new_v4().simple());
            let res = crate::modules::library::adapters::tauri::texture_tools_cmds::texture_tools_execute_batch(
                app.clone(),
                config,
                op_lock,
                watcher,
                cancel_state,
                req.game_id.clone(),
                job_id,
                target_path,
                entries,
                options,
            )
            .await?;
            Ok(serde_json::to_value(res)?)
        }
        "install_mod_shaderfixes" => {
            require_confirm(&req.arguments, "install_mod_shaderfixes")?;
            let mod_id = req_str(&req.arguments, "mod_id")?;
            let mod_folder = require_contained_mod_str(
                config.inner(),
                &req.game_id,
                &req_str(&req.arguments, "mod_folder")?,
            )?;
            let allow_overwrite = req
                .arguments
                .get("allow_overwrite_conflicts")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let res = crate::modules::library::adapters::tauri::shaderfixes_cmds::install_mod_shaderfixes_cmd(
                pool,
                config,
                op_lock,
                req.game_id.clone(),
                mod_id,
                mod_folder,
                allow_overwrite,
            )
            .await?;
            Ok(serde_json::to_value(res)?)
        }
        "uninstall_mod_shaderfixes" => {
            require_confirm(&req.arguments, "uninstall_mod_shaderfixes")?;
            let mod_id = req_str(&req.arguments, "mod_id")?;
            let res = crate::modules::library::adapters::tauri::shaderfixes_cmds::uninstall_mod_shaderfixes_cmd(
                pool,
                config,
                op_lock,
                req.game_id.clone(),
                mod_id,
            )
            .await?;
            Ok(serde_json::to_value(res)?)
        }
        "bisect_start" => {
            let request = parse_arg(&req.arguments, "request")?;
            let res = crate::modules::library::adapters::tauri::bisect_cmds::bisect_start(
                app.clone(),
                config,
                op_lock,
                watcher,
                request,
            )
            .await?;
            Ok(serde_json::to_value(res)?)
        }
        "bisect_submit_verdict" => {
            let session_id = req_str(&req.arguments, "session_id")?;
            let expected_version = req
                .arguments
                .get("expected_version")
                .and_then(Value::as_u64)
                .ok_or_else(|| {
                    AppError::Validation("Missing integer 'expected_version'".to_string())
                })? as u32;
            let fixed = req_bool(&req.arguments, "fixed")?;
            let res = crate::modules::library::adapters::tauri::bisect_cmds::bisect_submit_verdict(
                app.clone(),
                config,
                op_lock,
                watcher,
                req.game_id.clone(),
                session_id,
                expected_version,
                fixed,
            )
            .await?;
            Ok(serde_json::to_value(res)?)
        }
        "bisect_finalize" => {
            require_confirm(&req.arguments, "bisect_finalize")?;
            let session_id = req_str(&req.arguments, "session_id")?;
            let keep_disabled = req
                .arguments
                .get("keep_culprit_disabled")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let res = crate::modules::library::adapters::tauri::bisect_cmds::bisect_finalize(
                app.clone(),
                config,
                op_lock,
                watcher,
                req.game_id.clone(),
                session_id,
                keep_disabled,
            )
            .await?;
            Ok(serde_json::to_value(res)?)
        }
        "execute_modpack_export" => {
            require_confirm(&req.arguments, "execute_modpack_export")?;
            let request = parse_arg(&req.arguments, "request")?;
            let res =
                crate::modules::library::adapters::tauri::export_cmds::execute_modpack_export(
                    app.clone(),
                    request,
                    config,
                    pool,
                )
                .await?;
            Ok(serde_json::to_value(res)?)
        }
        // ── Wave F: Discover & Import Batch Actions ──
        "discover_link_local_mod" => {
            let url_or_id = req_str(&req.arguments, "url_or_id")?;
            let mod_id = req
                .arguments
                .get("mod_id")
                .and_then(Value::as_str)
                .map(ToString::to_string);
            let folder_path = match req.arguments.get("folder_path").and_then(Value::as_str) {
                Some(fp) => Some(require_contained_mod_str(config.inner(), &req.game_id, fp)?),
                None => None,
            };
            let file_id = req.arguments.get("file_id").and_then(Value::as_f64);
            let res = crate::modules::discover::adapters::tauri::discover_link_local_mod(
                app.clone(),
                pool,
                config,
                watcher,
                op_lock,
                req.game_id.clone(),
                mod_id,
                folder_path,
                url_or_id,
                file_id,
            )
            .await?;
            Ok(serde_json::to_value(res)?)
        }
        "discover_unlink_local_mod" => {
            require_confirm(&req.arguments, "discover_unlink_local_mod")?;
            let mod_id = req
                .arguments
                .get("mod_id")
                .and_then(Value::as_str)
                .map(ToString::to_string);
            let folder_path = match req.arguments.get("folder_path").and_then(Value::as_str) {
                Some(fp) => Some(require_contained_mod_str(config.inner(), &req.game_id, fp)?),
                None => None,
            };
            let unlinked = crate::modules::discover::adapters::tauri::discover_unlink_local_mod(
                app.clone(),
                pool,
                config,
                watcher,
                op_lock,
                req.game_id.clone(),
                mod_id,
                folder_path,
            )
            .await?;
            Ok(json!({ "unlinked": unlinked }))
        }
        "discover_restore_mod_backup" => {
            require_confirm(&req.arguments, "discover_restore_mod_backup")?;
            let backup_id = req_str(&req.arguments, "backup_id")?;
            let res = crate::modules::discover::adapters::tauri::discover_restore_mod_backup(
                app.clone(),
                pool,
                config,
                watcher,
                op_lock,
                req.game_id.clone(),
                backup_id,
            )
            .await?;
            Ok(serde_json::to_value(res)?)
        }
        "analyze_import_batch" => {
            let input = parse_arg(&req.arguments, "input")?;
            let extraction_state = app.state::<crate::modules::ingestion::application::import_batch::extraction_state::ImportExtractionState>();
            let target_manifest_index = app.state::<crate::modules::ingestion::application::import_batch::target_manifest_index::TargetManifestIndexState>();
            let channel = tauri::ipc::Channel::new(|_| Ok(()));
            let res = crate::modules::ingestion::adapters::tauri::tauri::analyze_import_batch_with_options(
                app.clone(),
                pool,
                extraction_state,
                target_manifest_index,
                input,
                channel,
            )
            .await?;
            Ok(serde_json::to_value(res)?)
        }
        "commit_import_batch" => {
            require_confirm(&req.arguments, "commit_import_batch")?;
            let input = parse_arg(&req.arguments, "input")?;
            let target_manifest_index = app.state::<crate::modules::ingestion::application::import_batch::target_manifest_index::TargetManifestIndexState>();
            let res = crate::modules::ingestion::adapters::tauri::tauri::commit_import_batch(
                app.clone(),
                pool,
                target_manifest_index,
                input,
            )
            .await?;
            Ok(serde_json::to_value(res)?)
        }
        // ── Wave G: Automation, KeyViewer, Overlay & Reload Mutations ──
        "save_hotkey_configuration" => {
            require_confirm(&req.arguments, "save_hotkey_configuration")?;
            let expected_revision = req
                .arguments
                .get("expected_revision")
                .and_then(Value::as_u64)
                .ok_or_else(|| {
                    AppError::Validation("Missing integer 'expected_revision'".to_string())
                })?;
            let hotkeys = parse_arg(&req.arguments, "hotkeys")?;
            let keyviewer = parse_arg(&req.arguments, "keyviewer")?;
            let hotkey_manager = app.state::<crate::modules::automation::application::hotkeys::manager::HotkeyManager>();
            let res = crate::modules::automation::adapters::tauri::hotkey_cmds::save_hotkey_configuration(
                app.clone(),
                expected_revision,
                hotkeys,
                keyviewer,
                config,
                hotkey_manager,
                pool,
            )
            .await?;
            Ok(serde_json::to_value(res)?)
        }
        "toggle_ingame_overlay" => {
            let visible =
                crate::modules::automation::adapters::tauri::overlay_cmds::toggle_ingame_overlay(
                    app.clone(),
                )?;
            Ok(json!({ "visible": visible }))
        }
        "hide_ingame_overlay" => {
            crate::modules::automation::adapters::tauri::overlay_cmds::hide_ingame_overlay(
                app.clone(),
            )?;
            Ok(json!({ "hidden": true }))
        }
        "save_overlay_bounds" => {
            let width = req
                .arguments
                .get("width")
                .and_then(Value::as_u64)
                .ok_or_else(|| AppError::Validation("Missing integer 'width'".to_string()))?
                as u32;
            let height = req
                .arguments
                .get("height")
                .and_then(Value::as_u64)
                .ok_or_else(|| AppError::Validation("Missing integer 'height'".to_string()))?
                as u32;
            let x = req
                .arguments
                .get("x")
                .and_then(Value::as_i64)
                .ok_or_else(|| AppError::Validation("Missing integer 'x'".to_string()))?
                as i32;
            let y = req
                .arguments
                .get("y")
                .and_then(Value::as_i64)
                .ok_or_else(|| AppError::Validation("Missing integer 'y'".to_string()))?
                as i32;
            crate::modules::automation::adapters::tauri::overlay_cmds::save_overlay_bounds(
                width, height, x, y, config,
            )?;
            Ok(json!({ "saved": true, "width": width, "height": height, "x": x, "y": y }))
        }
        "reset_overlay_position" => {
            crate::modules::automation::adapters::tauri::overlay_cmds::reset_overlay_position(
                app.clone(),
            )?;
            Ok(json!({ "reset": true }))
        }
        "set_overlay_layout_mode" => {
            let mode = parse_arg(&req.arguments, "mode")?;
            let res =
                crate::modules::automation::adapters::tauri::overlay_cmds::set_overlay_layout_mode(
                    app.clone(),
                    mode,
                    config,
                )?;
            Ok(serde_json::to_value(res)?)
        }
        "dismiss_pending_game_reload" => {
            let ok = crate::modules::automation::adapters::tauri::hotkey_cmds::dismiss_pending_game_reload(
                app.clone(),
                req.game_id.clone(),
            );
            Ok(json!({ "game_id": req.game_id, "dismissed": ok }))
        }
        "reload_game_config_confirmed" => {
            require_confirm(&req.arguments, "reload_game_config_confirmed")?;
            let outcome = crate::modules::automation::adapters::tauri::hotkey_cmds::reload_game_config_confirmed(
                app.clone(),
                config,
            )
            .await?;
            Ok(serde_json::to_value(outcome)?)
        }
        // ── Wave H: 3D Snapshots, Thumbnails, Crop & Gallery Mutations ──
        "save_mod_3d_snapshot" => {
            let folder_path = require_contained_mod_str(
                config.inner(),
                &req.game_id,
                &req_str(&req.arguments, "folder_path")?,
            )?;
            let fingerprint = req_str(&req.arguments, "fingerprint")?;
            let preset_id = req_str(&req.arguments, "preset_id")?;
            let image_base64 = req_str(&req.arguments, "image_base64")?;
            let path =
                crate::modules::library::adapters::tauri::mod3d_cmds::save_mod_3d_snapshot_cmd(
                    app.clone(),
                    config,
                    req.game_id.clone(),
                    folder_path,
                    fingerprint,
                    preset_id,
                    image_base64,
                )
                .await?;
            Ok(json!({ "snapshot_path": path }))
        }
        "paste_thumbnail" => {
            use base64::Engine as _;
            let folder_path = require_contained_mod_str(
                config.inner(),
                &req.game_id,
                &req_str(&req.arguments, "folder_path")?,
            )?;
            let raw_b64 = req_str(&req.arguments, "image_base64")?;
            let cleaned = raw_b64
                .split_once(',')
                .map(|(_, rest)| rest)
                .unwrap_or(&raw_b64);
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(cleaned.trim())
                .map_err(|e| AppError::Validation(format!("Invalid base64 image_base64: {e}")))?;
            let saved =
                crate::modules::library::adapters::tauri::mod_thumbnail_cmds::paste_thumbnail(
                    app.clone(),
                    config,
                    pool,
                    watcher,
                    op_lock,
                    req.game_id.clone(),
                    folder_path,
                    bytes,
                )
                .await?;
            Ok(json!({ "thumbnail_path": saved }))
        }
        "update_mod_thumbnail" => {
            let folder_path = require_contained_mod_str(
                config.inner(),
                &req.game_id,
                &req_str(&req.arguments, "folder_path")?,
            )?;
            let source_path = req_str(&req.arguments, "source_path")?;
            let saved =
                crate::modules::library::adapters::tauri::mod_thumbnail_cmds::update_mod_thumbnail(
                    app.clone(),
                    config,
                    pool,
                    watcher,
                    op_lock,
                    req.game_id.clone(),
                    folder_path,
                    source_path,
                )
                .await?;
            Ok(json!({ "thumbnail_path": saved }))
        }
        "save_mod_preview_image" => {
            use base64::Engine as _;
            let folder_path = require_contained_mod_str(
                config.inner(),
                &req.game_id,
                &req_str(&req.arguments, "folder_path")?,
            )?;
            let object_name = req_str(&req.arguments, "object_name")?;
            let raw_b64 = req_str(&req.arguments, "image_base64")?;
            let cleaned = raw_b64
                .split_once(',')
                .map(|(_, rest)| rest)
                .unwrap_or(&raw_b64);
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(cleaned.trim())
                .map_err(|e| AppError::Validation(format!("Invalid base64 image_base64: {e}")))?;
            let saved =
                crate::modules::library::adapters::tauri::preview_cmds::save_mod_preview_image(
                    app.clone(),
                    config,
                    pool,
                    op_lock,
                    watcher,
                    req.game_id.clone(),
                    folder_path,
                    object_name,
                    bytes,
                )
                .await?;
            Ok(json!({ "preview_path": saved }))
        }
        "import_mod_preview_from_url" => {
            let folder_path = require_contained_mod_str(
                config.inner(),
                &req.game_id,
                &req_str(&req.arguments, "folder_path")?,
            )?;
            let object_name = req_str(&req.arguments, "object_name")?;
            let image_url = req_str(&req.arguments, "image_url")?;
            let saved =
                crate::modules::library::adapters::tauri::preview_cmds::import_mod_preview_from_url(
                    app.clone(),
                    config,
                    pool,
                    op_lock,
                    watcher,
                    req.game_id.clone(),
                    folder_path,
                    object_name,
                    image_url,
                )
                .await?;
            Ok(json!({ "preview_path": saved }))
        }
        "set_mod_thumbnail_crop" => {
            let folder_path = require_contained_mod_str(
                config.inner(),
                &req.game_id,
                &req_str(&req.arguments, "folder_path")?,
            )?;
            let clear = req
                .arguments
                .get("clear")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let mut update = ModInfoUpdate::default();
            if clear {
                update.clear_thumbnail_crop = Some(true);
            } else {
                let x = req
                    .arguments
                    .get("x")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.5) as f32;
                let y = req
                    .arguments
                    .get("y")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.5) as f32;
                let scale = req
                    .arguments
                    .get("scale")
                    .and_then(Value::as_f64)
                    .unwrap_or(1.0) as f32;
                update.thumbnail_crop = Some(
                    crate::modules::library::api::mods::info_json::ThumbnailCrop { x, y, scale }
                        .clamped(),
                );
            }
            let updated = crate::modules::library::adapters::tauri::mod_meta_cmds::update_mod_info(
                app.clone(),
                config,
                pool,
                watcher,
                op_lock,
                req.game_id.clone(),
                folder_path,
                update,
            )
            .await?;
            Ok(serde_json::to_value(updated)?)
        }
        "set_mod_preview_image_hidden" => {
            let folder_path = require_contained_mod_str(
                config.inner(),
                &req.game_id,
                &req_str(&req.arguments, "folder_path")?,
            )?;
            let image_path = req_str(&req.arguments, "image_path")?;
            let hidden = req_bool(&req.arguments, "hidden")?;
            crate::modules::library::adapters::tauri::preview_cmds::set_mod_preview_image_hidden(
                app.clone(),
                config,
                pool,
                op_lock,
                watcher,
                req.game_id.clone(),
                folder_path,
                image_path.clone(),
                hidden,
            )
            .await?;
            Ok(json!({ "image_path": image_path, "hidden": hidden }))
        }
        "remove_mod_preview_image" => {
            require_confirm(&req.arguments, "remove_mod_preview_image")?;
            let folder_path = require_contained_mod_str(
                config.inner(),
                &req.game_id,
                &req_str(&req.arguments, "folder_path")?,
            )?;
            let image_path = req_str(&req.arguments, "image_path")?;
            crate::modules::library::adapters::tauri::preview_cmds::remove_mod_preview_image(
                app.clone(),
                config,
                pool,
                op_lock,
                watcher,
                req.game_id.clone(),
                folder_path,
                image_path.clone(),
            )
            .await?;
            Ok(json!({ "image_path": image_path, "removed": true }))
        }
        // ── Wave I: Bulk Toggle, Mod Inbox Batch Flow, Settings & Keybind Updates ──
        "bulk_toggle_mods" => {
            require_confirm(&req.arguments, "bulk_toggle_mods")?;
            let paths = req_str_vec(&req.arguments, "paths")?;
            let enable = req_bool(&req.arguments, "enable")?;
            let mut validated = Vec::with_capacity(paths.len());
            for rel in &paths {
                validated.push(require_contained_mod_str(
                    config.inner(),
                    &req.game_id,
                    rel,
                )?);
            }
            let op_id = format!("mcp-bulk-{}", uuid::Uuid::new_v4().simple());
            let res = crate::modules::library::adapters::tauri::mod_bulk_cmds::bulk_toggle_mods(
                app.clone(),
                pool,
                watcher,
                req.game_id.clone(),
                validated,
                enable,
                op_id,
                None,
                None,
                None,
            )
            .await?;
            Ok(serde_json::to_value(res)?)
        }
        "create_mod_inbox_batch" => {
            let input = parse_arg(&req.arguments, "input")?;
            let res = crate::modules::ingestion::adapters::tauri::tauri::create_mod_inbox_batch(
                app.clone(),
                pool,
                disk_reconcile,
                input,
            )
            .await?;
            Ok(serde_json::to_value(res)?)
        }
        "set_import_item_classification" => {
            let input = parse_arg(&req.arguments, "input")?;
            let res =
                crate::modules::ingestion::adapters::tauri::tauri::set_import_item_classification(
                    pool, input,
                )
                .await?;
            Ok(serde_json::to_value(res)?)
        }
        "set_import_item_decision" => {
            let input = parse_arg(&req.arguments, "input")?;
            let target_manifest_index = app.state::<crate::modules::ingestion::application::import_batch::target_manifest_index::TargetManifestIndexState>();
            let res = crate::modules::ingestion::adapters::tauri::tauri::set_import_item_decision(
                app.clone(),
                pool,
                target_manifest_index,
                input,
            )
            .await?;
            Ok(serde_json::to_value(res)?)
        }
        "set_import_batch_decisions" => {
            let input = parse_arg(&req.arguments, "input")?;
            let target_manifest_index = app.state::<crate::modules::ingestion::application::import_batch::target_manifest_index::TargetManifestIndexState>();
            let res =
                crate::modules::ingestion::adapters::tauri::tauri::set_import_batch_decisions(
                    app.clone(),
                    pool,
                    target_manifest_index,
                    input,
                )
                .await?;
            Ok(serde_json::to_value(res)?)
        }
        "set_language" => {
            let language = req_str(&req.arguments, "language")?;
            let saved = config.set_language(language)?;
            Ok(serde_json::to_value(saved)?)
        }
        "set_display_comfort" => {
            let comfort = parse_arg(&req.arguments, "comfort")?;
            let saved = config.set_display_comfort(comfort)?;
            Ok(serde_json::to_value(saved)?)
        }
        "save_overlay_gamepad_config" => {
            require_confirm(&req.arguments, "save_overlay_gamepad_config")?;
            let expected_revision = req
                .arguments
                .get("expected_revision")
                .and_then(Value::as_f64)
                .ok_or_else(|| {
                    AppError::Validation("Missing number 'expected_revision'".to_string())
                })?;
            let overlay = parse_arg(&req.arguments, "overlay")?;
            let gamepad = parse_arg(&req.arguments, "gamepad")?;
            let res =
                crate::modules::automation::adapters::tauri::overlay_cmds::save_overlay_gamepad_config(
                    app.clone(),
                    expected_revision,
                    overlay,
                    gamepad,
                    config,
                )?;
            Ok(serde_json::to_value(res)?)
        }
        "rekey_cycle_var" => {
            require_confirm(&req.arguments, "rekey_cycle_var")?;
            let folder_path = require_contained_mod_str(
                config.inner(),
                &req.game_id,
                &req_str(&req.arguments, "folder_path")?,
            )?;
            let var_name = req_str(&req.arguments, "var_name")?;
            let key_input = req_str(&req.arguments, "key_input")?;
            let res = crate::modules::library::adapters::tauri::preview_cmds::rekey_cycle_var_cmd(
                app.clone(),
                config,
                pool,
                op_lock,
                watcher,
                req.game_id.clone(),
                folder_path,
                var_name,
                key_input,
            )
            .await?;
            Ok(serde_json::to_value(res)?)
        }
        "apply_keybind_scope" => {
            require_confirm(&req.arguments, "apply_keybind_scope")?;
            let folder_path = require_contained_mod_str(
                config.inner(),
                &req.game_id,
                &req_str(&req.arguments, "folder_path")?,
            )?;
            let options = parse_arg(&req.arguments, "options")?;
            let res =
                crate::modules::library::adapters::tauri::preview_cmds::apply_keybind_scope_cmd(
                    app.clone(),
                    config,
                    pool,
                    op_lock,
                    watcher,
                    req.game_id.clone(),
                    folder_path,
                    options,
                )
                .await?;
            Ok(serde_json::to_value(res)?)
        }
        "preview_optimize_run" => {
            require_confirm(&req.arguments, "preview_optimize_run")?;
            let opt_cfg = parse_arg(&req.arguments, "config")?;
            let opt_state = app.state::<crate::modules::library::application::mods::preview_optimizer::PreviewOptimizerState>();
            let res = crate::modules::library::adapters::tauri::preview_cmds::preview_optimize_run(
                app.clone(),
                pool,
                opt_state,
                opt_cfg,
            )
            .await?;
            Ok(serde_json::to_value(res)?)
        }
        "preview_optimize_cancel" => {
            let opt_state = app.state::<crate::modules::library::application::mods::preview_optimizer::PreviewOptimizerState>();
            crate::modules::library::adapters::tauri::preview_cmds::preview_optimize_cancel(
                opt_state,
            )?;
            Ok(json!({ "cancelled": true }))
        }
        // ── Wave K: Daily Snapshots, Tooling Reverts, Reconcile & Maintenance ──
        "capture_daily_snapshot_now" => {
            let snap =
                crate::modules::system::adapters::tauri::backup_cmds::capture_daily_snapshot_now_cmd(
                    app.clone(),
                    pool,
                )
                .await?;
            Ok(serde_json::to_value(snap)?)
        }
        "restore_daily_snapshot" => {
            require_confirm(&req.arguments, "restore_daily_snapshot")?;
            let filename = req_str(&req.arguments, "filename")?;
            crate::modules::system::adapters::tauri::backup_cmds::restore_daily_snapshot_cmd(
                app.clone(),
                pool,
                config,
                filename.clone(),
            )
            .await?;
            Ok(json!({ "filename": filename, "restored": true }))
        }
        "rollback_mod_merge" => {
            require_confirm(&req.arguments, "rollback_mod_merge")?;
            let merged_folder = require_contained_mod_str(
                config.inner(),
                &req.game_id,
                &req_str(&req.arguments, "merged_folder")?,
            )?;
            let res =
                crate::modules::library::adapters::tauri::mod_tooling_cmds::rollback_mod_merge(
                    config,
                    op_lock,
                    watcher,
                    req.game_id.clone(),
                    merged_folder,
                )
                .await?;
            Ok(serde_json::to_value(res)?)
        }
        "remove_auto_variant" => {
            require_confirm(&req.arguments, "remove_auto_variant")?;
            let folder_path = require_contained_mod_str(
                config.inner(),
                &req.game_id,
                &req_str(&req.arguments, "folder_path")?,
            )?;
            let removed =
                crate::modules::library::adapters::tauri::mod_tooling_cmds::remove_auto_variant(
                    config,
                    op_lock,
                    watcher,
                    req.game_id.clone(),
                    folder_path,
                )
                .await?;
            Ok(json!({ "removed": removed }))
        }
        "glossy_skin_revert" => {
            require_confirm(&req.arguments, "glossy_skin_revert")?;
            let mod_path = require_contained_mod_str(
                config.inner(),
                &req.game_id,
                &req_str(&req.arguments, "mod_path")?,
            )?;
            let res =
                crate::modules::library::adapters::tauri::glossy_skin_cmds::glossy_skin_revert(
                    app.clone(),
                    config,
                    op_lock,
                    req.game_id.clone(),
                    mod_path,
                )
                .await?;
            Ok(serde_json::to_value(res)?)
        }
        "body_shape_revert" => {
            require_confirm(&req.arguments, "body_shape_revert")?;
            let mod_path = require_contained_mod_str(
                config.inner(),
                &req.game_id,
                &req_str(&req.arguments, "mod_path")?,
            )?;
            let res = crate::modules::library::adapters::tauri::body_shape_cmds::body_shape_revert(
                app.clone(),
                config,
                op_lock,
                req.game_id.clone(),
                mod_path,
            )
            .await?;
            Ok(serde_json::to_value(res)?)
        }
        "texture_tools_restore_backups" => {
            require_confirm(&req.arguments, "texture_tools_restore_backups")?;
            let target_path = require_contained_mod_str(
                config.inner(),
                &req.game_id,
                &req_str(&req.arguments, "target_path")?,
            )?;
            let restored =
                crate::modules::library::adapters::tauri::texture_tools_cmds::texture_tools_restore_backups(
                    config,
                    op_lock,
                    watcher,
                    req.game_id.clone(),
                    target_path,
                )
                .await?;
            Ok(json!({ "restored_count": restored }))
        }
        "restore_safe_ini_repair" => {
            require_confirm(&req.arguments, "restore_safe_ini_repair")?;
            let relative_ini_path = require_contained_relative_ini(
                config.inner(),
                &req.game_id,
                &req_str(&req.arguments, "relative_ini_path")?,
            )?;
            let restored =
                crate::modules::library::adapters::tauri::mod_health_cmds::restore_safe_ini_repair(
                    app.clone(),
                    config,
                    op_lock,
                    req.game_id.clone(),
                    relative_ini_path,
                )
                .await?;
            Ok(json!({ "restored_path": restored }))
        }
        "reconcile_disk_state" => {
            let force_full = req
                .arguments
                .get("force_full")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let res = crate::modules::reconciliation::adapters::tauri::disk_reconcile_cmds::reconcile_disk_state_cmd(
                app.clone(),
                req.game_id.clone(),
                crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileReason::ManualRepair,
                None,
                Some(force_full),
                pool,
                config,
                watcher,
                disk_reconcile,
                op_lock,
            )
            .await?;
            Ok(serde_json::to_value(res)?)
        }
        "run_maintenance" => {
            let pruned = crate::modules::settings::adapters::tauri::settings_cmds::run_maintenance(
                app.clone(),
                pool,
            )
            .await?;
            Ok(json!({ "pruned_count": pruned }))
        }
        "clear_old_thumbnails" => {
            require_confirm(&req.arguments, "clear_old_thumbnails")?;
            let pruned =
                crate::modules::settings::adapters::tauri::settings_cmds::clear_old_thumbnails(
                    app.clone(),
                )
                .await?;
            Ok(json!({ "pruned_count": pruned }))
        }
        "clean_empty_mod_folders" => {
            require_confirm(&req.arguments, "clean_empty_mod_folders")?;
            let raw_paths = req_str_vec(&req.arguments, "paths")?;
            let mut paths = Vec::with_capacity(raw_paths.len());
            for rel in &raw_paths {
                paths.push(require_contained_mod_str(
                    config.inner(),
                    &req.game_id,
                    rel,
                )?);
            }
            let res =
                crate::modules::library::adapters::tauri::trash_cmds::clean_empty_mod_folders(
                    app.clone(),
                    req.game_id.clone(),
                    paths,
                )
                .await?;
            Ok(serde_json::to_value(res)?)
        }
        "ignore_object_conflict" => {
            let object_id = req_str(&req.arguments, "object_id")?;
            let mod_ids = req_str_vec(&req.arguments, "mod_ids")?;
            crate::modules::library::adapters::tauri::conflict_cmds::ignore_object_conflict(
                pool,
                req.game_id.clone(),
                object_id.clone(),
                mod_ids,
            )
            .await?;
            Ok(json!({ "object_id": object_id, "ignored": true }))
        }
        "revoke_object_conflict" => {
            let object_id = req_str(&req.arguments, "object_id")?;
            crate::modules::library::adapters::tauri::conflict_cmds::revoke_object_conflict(
                pool,
                req.game_id.clone(),
                object_id.clone(),
            )
            .await?;
            Ok(json!({ "object_id": object_id, "revoked": true }))
        }
        other => Err(AppError::Validation(format!(
            "Unsupported MCP mutation tool: {other}"
        ))),
    }
}
