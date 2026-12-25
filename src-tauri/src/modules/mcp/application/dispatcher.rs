use crate::modules::collections::api::collection::preset_diff;
use crate::modules::collections::api::collection::preview_apply as preview_apply_collection;
use crate::modules::collections::api::sqlite as collection_sqlite;
use crate::modules::dashboard::api::{fetch_game_stats, get_active_keybindings_service};
use crate::modules::discover::api::sqlite::mod_update_checks;
use crate::modules::duplicates::api::sqlite::dedup as dup_sqlite;
use crate::modules::duplicates::api::{junk_orphans, space_explorer};
use crate::modules::history::api::{
    list_checkpoints, list_history_with_safety, ActionHistoryFilter,
};
use crate::modules::ingestion::api::sqlite::import_batch as import_batch_sqlite;
use crate::modules::library::api::ini::components::analyze_mod_components;
use crate::modules::library::api::ini::merge::service as ini_merge_service;
use crate::modules::library::api::ini::mod_preferences;
use crate::modules::library::api::mod3d::resolver::resolve_mod_3d_manifest;
use crate::modules::library::api::mod_health::{
    ini_repair, library_rules, service as mod_health_service, workspace_perf_scan,
};
use crate::modules::library::api::mods::{info_json, metadata as mod_metadata};
use crate::modules::library::api::scan_mod_resources_internal;
use crate::modules::library::api::shaderfixes::detect_mod_shaderfixes;
use crate::modules::matching::api::sqlite::learned_hashes;
use crate::modules::mcp::adapters::bridge::client as bridge_client;
use crate::modules::mcp::adapters::bridge::protocol::BridgeMutationRequest;
use crate::modules::mcp::application::registry;
use crate::modules::mcp::domain::{
    is_disabled_folder_path, resolve_contained_ini_path, resolve_contained_mod_path, McpAuditLog,
    McpAuditStatus, MutationScope, ToolSafety, MAX_INI_READ_BYTES, MAX_MOD_LIST_LIMIT,
};
use crate::modules::settings::api::config::{AppSettings, ConfigService, GameConfig};
use crate::modules::system::api::{
    list_theme_metadata_from_dir, parse_theme_bytes, running_game_ids, BUILTIN_THEME_IDS,
};
use crate::shared::errors::AppError;
use serde_json::{json, Value};
use sqlx::{Row, SqlitePool};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

pub struct McpDispatcher {
    pub pool: SqlitePool,
    pub app_data_dir: PathBuf,
    pub allow_mutations_cli: bool,
    pub audit_log: Arc<McpAuditLog>,
}

impl McpDispatcher {
    pub fn new(
        pool: SqlitePool,
        app_data_dir: PathBuf,
        allow_mutations_cli: bool,
        audit_log: Arc<McpAuditLog>,
    ) -> Self {
        Self {
            pool,
            app_data_dir,
            allow_mutations_cli,
            audit_log,
        }
    }

    pub async fn load_settings(&self) -> Result<AppSettings, AppError> {
        ConfigService::load_from_db(&self.pool).await
    }

    pub async fn effective_mutation_scopes(&self) -> (bool, bool) {
        if !self.allow_mutations_cli {
            return (false, false);
        }
        self.load_settings()
            .await
            .map(|s| {
                if !s.mcp.enabled {
                    (false, false)
                } else {
                    (s.mcp.allow_mutations, s.mcp.allow_ini_mutations)
                }
            })
            .unwrap_or((false, false))
    }

    fn resolve_game<'a>(
        settings: &'a AppSettings,
        requested_game_id: Option<&str>,
    ) -> Result<&'a GameConfig, AppError> {
        let target_id = requested_game_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or(settings.active_game_id.as_deref());

        if let Some(id) = target_id {
            settings.games.iter().find(|g| g.id == id).ok_or_else(|| {
                let valid_ids: Vec<&str> = settings.games.iter().map(|g| g.id.as_str()).collect();
                AppError::NotFound(format!(
                    "Game not found: '{id}'. Available game_id values: [{}]. Call list_games for details.",
                    valid_ids.join(", ")
                ))
            })
        } else {
            settings.games.first().ok_or_else(|| {
                AppError::NotFound(
                    "No games configured in EMMM2. Configure a game in Settings -> Games first."
                        .to_string(),
                )
            })
        }
    }

    pub async fn call_tool(&self, name: &str, args: Value) -> Result<Value, AppError> {
        let started = Instant::now();
        let tool_def = registry::find_tool(name).ok_or_else(|| {
            AppError::Validation(format!(
                "Unknown MCP tool: '{name}'. Call tools/list to inspect available tools."
            ))
        })?;
        let safety = tool_def.safety;

        let settings = self.load_settings().await?;
        if !settings.mcp.enabled {
            let msg = "EMMM AI Assistant Bridge is disabled in Settings -> Extensions.".to_string();
            self.audit_log.record(
                name,
                safety,
                None,
                McpAuditStatus::Denied,
                &msg,
                started.elapsed().as_millis() as u64,
            );
            return Err(AppError::Validation(msg));
        }

        let dry_run = args
            .get("dry_run")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if safety == ToolSafety::Mutating && !dry_run {
            let scope_allowed = match tool_def.scope {
                MutationScope::None => true,
                MutationScope::Workspace => {
                    self.allow_mutations_cli && settings.mcp.allow_mutations
                }
                MutationScope::IniCleanup => {
                    self.allow_mutations_cli && settings.mcp.allow_ini_mutations
                }
            };
            if !scope_allowed {
                let msg = match tool_def.scope {
                    MutationScope::IniCleanup => "INI cleanup mutations require both Settings -> Extensions -> Allow INI cleanup mutations AND --allow-mutations (or pass dry_run=true).".to_string(),
                    _ => "Workspace mutations require both Settings -> Extensions -> Allow guarded mutations AND --allow-mutations (or pass dry_run=true where supported).".to_string(),
                };
                self.audit_log.record(
                    name,
                    safety,
                    args.get("folder_path")
                        .and_then(Value::as_str)
                        .map(ToString::to_string),
                    McpAuditStatus::Denied,
                    &msg,
                    started.elapsed().as_millis() as u64,
                );
                return Err(AppError::Validation(msg));
            }
        }

        let target_summary = args
            .get("folder_path")
            .or_else(|| args.get("collection_id"))
            .or_else(|| args.get("theme_id"))
            .or_else(|| args.get("label"))
            .or_else(|| args.get("game_id"))
            .and_then(Value::as_str)
            .map(ToString::to_string);

        let result = match name {
            "list_games" => self.tool_list_games(&settings),
            "list_mods" => self.tool_list_mods(&settings, &args).await,
            "get_mod_detail" => self.tool_get_mod_detail(&settings, &args).await,
            "read_mod_ini" => self.tool_read_mod_ini(&settings, &args).await,
            "analyze_mod_health" => self.tool_analyze_mod_health(&settings, &args).await,
            "scan_conflicts" => self.tool_scan_conflicts(&settings, &args).await,
            "scan_resource_dedupe" => self.tool_scan_resource_dedupe(&settings, &args).await,
            "list_collections" => self.tool_list_collections(&settings, &args).await,
            "get_dashboard_summary" => self.tool_get_dashboard_summary(&settings, &args).await,
            // Wave A
            "get_active_keybindings" => self.tool_get_active_keybindings(&settings, &args).await,
            "audit_game_mod_diagnostics" => {
                self.tool_audit_game_mod_diagnostics(&settings, &args).await
            }
            "audit_game_heavy_mods" => self.tool_audit_game_heavy_mods(&settings, &args).await,
            "list_objects" => self.tool_list_objects(&settings, &args).await,
            "get_collection_runtime_state" => {
                self.tool_get_collection_runtime_state(&settings, &args)
                    .await
            }
            "preview_apply_collection" => {
                self.tool_preview_apply_collection(&settings, &args).await
            }
            // Wave B
            "list_action_history" => self.tool_list_action_history(&settings, &args).await,
            "list_action_checkpoints" => self.tool_list_action_checkpoints(&settings, &args).await,
            "get_space_explorer" => self.tool_get_space_explorer(&settings, &args).await,
            "scan_junk_orphans" => self.tool_scan_junk_orphans(&settings, &args).await,
            "analyze_mod_components" => self.tool_analyze_mod_components(&settings, &args).await,
            "detect_mod_shaderfixes" => self.tool_detect_mod_shaderfixes(&settings, &args).await,
            // Wave C
            "list_mod_updates" => self.tool_list_mod_updates(&settings, &args).await,
            "get_recent_app_logs" => self.tool_get_recent_app_logs(&args).await,
            "list_themes" => self.tool_list_themes(&settings).await,
            "get_settings" => Ok(serde_json::to_value(&settings)?),
            "browser_list_downloads" => self.tool_browser_list_downloads(&settings, &args).await,
            "get_mod_folder_size_bytes" => {
                self.tool_get_mod_folder_size_bytes(&settings, &args).await
            }
            "run_full_mod_diagnose" => self.tool_run_full_mod_diagnose(&settings, &args).await,
            // Wave D (Direct read-only)
            "diff_collection_presets" => self.tool_diff_collection_presets(&args).await,
            "get_mod_preferences" => self.tool_get_mod_preferences(&settings, &args).await,
            "get_runtime_status" => self.tool_get_runtime_status(&settings).await,
            "get_duplicate_report" => self.tool_get_duplicate_report(&settings, &args).await,
            "preview_safe_ini_repair" => {
                self.tool_preview_safe_ini_repair(&settings, &args).await
            }
            "preview_multi_ini_merge" => {
                self.tool_preview_multi_ini_merge(&settings, &args).await
            }
            "list_import_batches" => self.tool_list_import_batches(&args).await,
            "get_learned_hash_stats" => self.tool_get_learned_hash_stats(&settings, &args).await,
            "resolve_mod_3d_manifest" => {
                self.tool_resolve_mod_3d_manifest(&settings, &args).await
            }
            "list_move_targets_for_object" => {
                self.tool_list_move_targets_for_object(&settings, &args)
                    .await
            }
            // Wave D/E/F (Read-only via live bridge)
            "preview_undo_action"
            | "search_master_db"
            | "get_cold_storage_overview"
            | "list_mod_backups"
            | "get_mod_inbox"
            | "match_check_mod"
            | "diff_ini_backup"
            | "dup_scan_internal_assets"
            | "preview_mod_merge"
            | "preview_auto_variant"
            | "glossy_skin_status"
            | "body_shape_status"
            | "texture_tools_preview_batch"
            | "bisect_get_session"
            | "preview_modpack_export"
            | "discover_check_mod_updates"
            | "get_keyviewer_preview"
            | "get_keyviewer_runtime_diagnostics"
            | "get_overlay_state"
            | "get_overlay_keybinds"
            | "get_reload_key"
            | "get_pending_game_reload"
            | "get_mod_3d_snapshot_path"
            | "get_mod_3d_base_assets_cache_stats"
            | "get_mod_thumbnail"
            | "list_mod_preview_images"
            | "preview_optimize_plan"
            | "test_ai_connection"
            | "list_daily_snapshots"
            | "scan_empty_mod_folders" => self.forward_query(name, &settings, &args).await,
            // Guarded Mutations (with dry_run support where applicable)
            "toggle_mod" if dry_run => self.tool_toggle_mod_dry_run(&settings, &args),
            "prune_noop_switches" if dry_run => {
                self.tool_prune_noop_dry_run(&settings, &args).await
            }
            "import_theme_json" if dry_run => self.tool_import_theme_json_dry_run(&args),
            "write_mod_ini" if dry_run => self.tool_write_mod_ini_dry_run(&settings, &args).await,
            "apply_safe_ini_repair" if dry_run => {
                self.tool_preview_safe_ini_repair(&settings, &args).await
            }
            "apply_multi_ini_merge" if dry_run => {
                self.tool_preview_multi_ini_merge(&settings, &args).await
            }
            "write_mod_ini"
            | "apply_safe_ini_repair"
            | "apply_multi_ini_merge"
            | "rekey_cycle_var"
            | "apply_keybind_scope"
            | "restore_safe_ini_repair"
                if !args.get("confirm").and_then(Value::as_bool).unwrap_or(false) =>
            {
                Err(AppError::Validation(format!(
                    "Guardrail blocked '{name}': high-impact INI write requires either dry_run=true (to review changes first) or confirm=true (after user approval)."
                )))
            }
            "delete_object"
            | "delete_collection"
            | "restore_collection_revision"
            | "restore_checkpoint"
            | "delete_checkpoint"
            | "dup_hardlink_internal_asset"
            | "cold_storage_compress_mods"
            | "dup_resolve_batch"
            | "execute_mod_merge"
            | "apply_auto_variant"
            | "glossy_skin_apply"
            | "body_shape_apply"
            | "texture_tools_execute_batch"
            | "install_mod_shaderfixes"
            | "uninstall_mod_shaderfixes"
            | "bisect_finalize"
            | "execute_modpack_export"
            | "discover_unlink_local_mod"
            | "discover_restore_mod_backup"
            | "commit_import_batch"
            | "save_hotkey_configuration"
            | "reload_game_config_confirmed"
            | "remove_mod_preview_image"
            | "bulk_toggle_mods"
            | "save_overlay_gamepad_config"
            | "preview_optimize_run"
            | "restore_daily_snapshot"
            | "rollback_mod_merge"
            | "remove_auto_variant"
            | "glossy_skin_revert"
            | "body_shape_revert"
            | "texture_tools_restore_backups"
            | "clear_old_thumbnails"
            | "clean_empty_mod_folders"
                if !args.get("confirm").and_then(Value::as_bool).unwrap_or(false) =>
            {
                Err(AppError::Validation(format!(
                    "Guardrail blocked '{name}': destructive or state-replacing action requires confirm=true (after user approval)."
                )))
            }
            "toggle_mod"
            | "toggle_mod_safe"
            | "apply_collection"
            | "set_safe_mode"
            | "prune_noop_switches"
            | "write_mod_ini"
            | "apply_safe_ini_repair"
            | "apply_multi_ini_merge"
            | "update_mod_metadata"
            | "create_manual_checkpoint"
            | "set_theme"
            | "import_theme_json"
            | "create_collection"
            | "save_collection_changes"
            | "undo_action"
            | "move_mods_to_object"
            | "create_object"
            | "update_object"
            | "delete_object"
            | "pin_object"
            | "update_collection"
            | "delete_collection"
            | "set_collection_locked"
            | "replace_collection_mod_member"
            | "restore_collection_revision"
            | "redo_action"
            | "restore_checkpoint"
            | "delete_checkpoint"
            | "dup_hardlink_internal_asset"
            | "cold_storage_compress_mods"
            | "cold_storage_restore_mod"
            | "dup_resolve_batch"
            | "rename_mod_folder"
            | "execute_mod_merge"
            | "apply_auto_variant"
            | "glossy_skin_apply"
            | "body_shape_apply"
            | "texture_tools_execute_batch"
            | "install_mod_shaderfixes"
            | "uninstall_mod_shaderfixes"
            | "bisect_start"
            | "bisect_submit_verdict"
            | "bisect_finalize"
            | "execute_modpack_export"
            | "discover_link_local_mod"
            | "discover_unlink_local_mod"
            | "discover_restore_mod_backup"
            | "analyze_import_batch"
            | "commit_import_batch"
            | "save_hotkey_configuration"
            | "toggle_ingame_overlay"
            | "hide_ingame_overlay"
            | "save_overlay_bounds"
            | "reset_overlay_position"
            | "set_overlay_layout_mode"
            | "dismiss_pending_game_reload"
            | "reload_game_config_confirmed"
            | "save_mod_3d_snapshot"
            | "paste_thumbnail"
            | "update_mod_thumbnail"
            | "save_mod_preview_image"
            | "import_mod_preview_from_url"
            | "set_mod_thumbnail_crop"
            | "set_mod_preview_image_hidden"
            | "remove_mod_preview_image"
            | "bulk_toggle_mods"
            | "create_mod_inbox_batch"
            | "set_import_item_classification"
            | "set_import_item_decision"
            | "set_import_batch_decisions"
            | "set_language"
            | "set_display_comfort"
            | "save_overlay_gamepad_config"
            | "rekey_cycle_var"
            | "apply_keybind_scope"
            | "preview_optimize_run"
            | "preview_optimize_cancel"
            | "capture_daily_snapshot_now"
            | "restore_daily_snapshot"
            | "rollback_mod_merge"
            | "remove_auto_variant"
            | "glossy_skin_revert"
            | "body_shape_revert"
            | "texture_tools_restore_backups"
            | "restore_safe_ini_repair"
            | "reconcile_disk_state"
            | "run_maintenance"
            | "clear_old_thumbnails"
            | "clean_empty_mod_folders"
            | "ignore_object_conflict"
            | "revoke_object_conflict" => self.forward_mutation(name, &settings, &args).await,
            _ => Err(AppError::Validation(format!("Unknown MCP tool: {name}"))),
        };

        let elapsed = started.elapsed().as_millis() as u64;
        // Record read-only calls and dry-runs here (live bridge records real mutations on emmm.exe side).
        if safety == ToolSafety::ReadOnly || dry_run {
            match &result {
                Ok(_) => self.audit_log.record(
                    name,
                    safety,
                    target_summary,
                    McpAuditStatus::Ok,
                    if dry_run {
                        "Dry-run completed"
                    } else {
                        "Completed"
                    },
                    elapsed,
                ),
                Err(err) => self.audit_log.record(
                    name,
                    safety,
                    target_summary,
                    McpAuditStatus::Error,
                    err.to_string(),
                    elapsed,
                ),
            }
        }

        result
    }

    fn tool_list_games(&self, settings: &AppSettings) -> Result<Value, AppError> {
        let games: Vec<Value> = settings
            .games
            .iter()
            .map(|game| {
                json!({
                    "id": game.id,
                    "name": game.name,
                    "game_type": game.game_type,
                    "mod_path": game.mod_path,
                    "is_active": settings.active_game_id.as_deref() == Some(game.id.as_str()),
                    "safe_mode_enabled": settings.safety.runtime_safe_mode_for(&game.id),
                })
            })
            .collect();
        Ok(json!({
            "active_game_id": settings.active_game_id,
            "total": games.len(),
            "games": games,
        }))
    }

    async fn tool_list_mods(
        &self,
        settings: &AppSettings,
        args: &Value,
    ) -> Result<Value, AppError> {
        let game = Self::resolve_game(settings, args.get("game_id").and_then(Value::as_str))?;
        let status_filter = args.get("status").and_then(Value::as_str).unwrap_or("all");
        let search = args
            .get("search")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let object_type = args
            .get("object_type")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let limit = args
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(50)
            .clamp(1, MAX_MOD_LIST_LIMIT as u64) as i64;
        let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0) as i64;

        let status_clause = match status_filter {
            "enabled" => Some(1i64),
            "disabled" => Some(0i64),
            "all" => None,
            other => {
                return Err(AppError::Validation(format!(
                    "Invalid status filter '{other}'. Expected 'all', 'enabled', or 'disabled'."
                )))
            }
        };

        let search_like = search.map(|q| format!("%{}%", q.to_lowercase()));
        let rows = sqlx::query(
            r#"
            SELECT id, actual_name, folder_path, status, object_type, is_favorite, COALESCE(is_safe, 1) AS is_safe
            FROM mods
            WHERE game_id = ?
              AND (? IS NULL OR status = ?)
              AND (? IS NULL OR LOWER(actual_name) LIKE ? OR LOWER(folder_path) LIKE ?)
              AND (? IS NULL OR LOWER(COALESCE(object_type, '')) = LOWER(?))
            ORDER BY actual_name COLLATE NOCASE ASC
            LIMIT ? OFFSET ?
            "#,
        )
        .bind(&game.id)
        .bind(status_clause)
        .bind(status_clause)
        .bind(&search_like)
        .bind(&search_like)
        .bind(&search_like)
        .bind(object_type)
        .bind(object_type)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?;

        let items: Vec<Value> = rows
            .into_iter()
            .map(|row| {
                let status: i64 = row.try_get("status").unwrap_or(0);
                let is_favorite: i64 = row.try_get("is_favorite").unwrap_or(0);
                let is_safe: i64 = row.try_get("is_safe").unwrap_or(1);
                json!({
                    "id": row.try_get::<String, _>("id").unwrap_or_default(),
                    "name": row.try_get::<String, _>("actual_name").unwrap_or_default(),
                    "folder_path": row.try_get::<String, _>("folder_path").unwrap_or_default(),
                    "enabled": status == 1,
                    "object_type": row.try_get::<Option<String>, _>("object_type").unwrap_or(None),
                    "is_favorite": is_favorite == 1,
                    "is_safe": is_safe == 1,
                })
            })
            .collect();

        Ok(json!({
            "game_id": game.id,
            "limit": limit,
            "offset": offset,
            "count": items.len(),
            "mods": items,
        }))
    }

    async fn tool_get_mod_detail(
        &self,
        settings: &AppSettings,
        args: &Value,
    ) -> Result<Value, AppError> {
        let game = Self::resolve_game(settings, args.get("game_id").and_then(Value::as_str))?;
        let folder_path = args
            .get("folder_path")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                AppError::Validation("Missing required parameter: folder_path".to_string())
            })?;

        let mod_root = resolve_contained_mod_path(&game.mod_path, folder_path)?;
        let mod_root_clone = mod_root.clone();
        let (info, ini_files, preview_images) = tokio::task::spawn_blocking(move || {
            let info = info_json::read_info_json(&mod_root_clone).ok().flatten();
            let mut ini_files = Vec::new();
            let mut preview_images = 0u32;
            collect_mod_files_bounded(
                &mod_root_clone,
                &mod_root_clone,
                0,
                &mut ini_files,
                &mut preview_images,
            );
            ini_files.sort();
            (info, ini_files, preview_images)
        })
        .await?;

        let is_disabled_on_disk = is_disabled_folder_path(&mod_root);

        Ok(json!({
            "game_id": game.id,
            "folder_path": folder_path,
            "enabled_on_disk": !is_disabled_on_disk,
            "info_json": info,
            "ini_files": ini_files,
            "preview_image_count": preview_images,
        }))
    }

    async fn tool_read_mod_ini(
        &self,
        settings: &AppSettings,
        args: &Value,
    ) -> Result<Value, AppError> {
        let game = Self::resolve_game(settings, args.get("game_id").and_then(Value::as_str))?;
        let folder_path = args
            .get("folder_path")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                AppError::Validation("Missing required parameter: folder_path".to_string())
            })?;
        let ini_path = args
            .get("ini_path")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                AppError::Validation("Missing required parameter: ini_path".to_string())
            })?;

        let mod_root = resolve_contained_mod_path(&game.mod_path, folder_path)?;
        let target_ini = resolve_contained_ini_path(&mod_root, ini_path)?;

        let (content, truncated, total_bytes) = tokio::task::spawn_blocking(move || {
            use std::io::Read;
            let file = fs::File::open(&target_ini)?;
            let total = file.metadata()?.len();
            let truncated = total > MAX_INI_READ_BYTES as u64;
            let mut buf = Vec::with_capacity((total.min(MAX_INI_READ_BYTES as u64)) as usize);
            file.take(MAX_INI_READ_BYTES as u64).read_to_end(&mut buf)?;
            let text = String::from_utf8_lossy(&buf).into_owned();
            Ok::<_, std::io::Error>((text, truncated, total as usize))
        })
        .await??;

        Ok(json!({
            "game_id": game.id,
            "folder_path": folder_path,
            "ini_path": ini_path,
            "total_bytes": total_bytes,
            "truncated": truncated,
            "content": content,
        }))
    }

    async fn tool_analyze_mod_health(
        &self,
        settings: &AppSettings,
        args: &Value,
    ) -> Result<Value, AppError> {
        let game = Self::resolve_game(settings, args.get("game_id").and_then(Value::as_str))?;
        let folder_path = args
            .get("folder_path")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                AppError::Validation("Missing required parameter: folder_path".to_string())
            })?;

        let mod_root = resolve_contained_mod_path(&game.mod_path, folder_path)?;
        let mods_root = game.mod_path.clone();
        let importer_root =
            (!game.instance_path.as_os_str().is_empty()).then(|| game.instance_path.clone());
        let game_type = game.game_type;

        let report = tokio::task::spawn_blocking(move || {
            mod_health_service::analyze_mod_health_with_runtime_roots(
                &mod_root,
                Some(mods_root.as_path()),
                importer_root.as_deref(),
                game_type,
            )
        })
        .await??;

        Ok(serde_json::to_value(report)?)
    }

    async fn tool_scan_conflicts(
        &self,
        settings: &AppSettings,
        args: &Value,
    ) -> Result<Value, AppError> {
        let game = Self::resolve_game(settings, args.get("game_id").and_then(Value::as_str))?;
        let conflicts = mod_metadata::get_active_mod_conflicts(&self.pool, &game.id).await?;
        Ok(json!({
            "game_id": game.id,
            "conflict_count": conflicts.len(),
            "conflicts": conflicts,
        }))
    }

    async fn tool_scan_resource_dedupe(
        &self,
        settings: &AppSettings,
        args: &Value,
    ) -> Result<Value, AppError> {
        let game = Self::resolve_game(settings, args.get("game_id").and_then(Value::as_str))?;
        let folder_path = args
            .get("folder_path")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                AppError::Validation("Missing required parameter: folder_path".to_string())
            })?;

        let mod_root = resolve_contained_mod_path(&game.mod_path, folder_path)?;
        let report =
            tokio::task::spawn_blocking(move || scan_mod_resources_internal(&mod_root)).await??;
        Ok(serde_json::to_value(report)?)
    }

    async fn tool_list_collections(
        &self,
        settings: &AppSettings,
        args: &Value,
    ) -> Result<Value, AppError> {
        let game = Self::resolve_game(settings, args.get("game_id").and_then(Value::as_str))?;
        let collections = collection_sqlite::list_for_game(&self.pool, &game.id).await?;
        Ok(json!({
            "game_id": game.id,
            "count": collections.len(),
            "collections": collections,
        }))
    }

    async fn tool_get_dashboard_summary(
        &self,
        settings: &AppSettings,
        args: &Value,
    ) -> Result<Value, AppError> {
        let game = Self::resolve_game(settings, args.get("game_id").and_then(Value::as_str))?;
        let stats = fetch_game_stats(&self.pool, Some(&game.id)).await?;
        Ok(json!({
            "game_id": game.id,
            "game_name": game.name,
            "safe_mode_enabled": settings.safety.runtime_safe_mode_for(&game.id),
            "stats": stats,
        }))
    }

    // ── Wave A Tools ──

    async fn tool_get_active_keybindings(
        &self,
        settings: &AppSettings,
        args: &Value,
    ) -> Result<Value, AppError> {
        let game = Self::resolve_game(settings, args.get("game_id").and_then(Value::as_str))?;
        let search = args
            .get("search")
            .and_then(Value::as_str)
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty());

        let mut bindings = get_active_keybindings_service(&self.pool, &game.id).await?;
        if let Some(q) = search {
            bindings.retain(|b| {
                b.mod_name.to_ascii_lowercase().contains(&q)
                    || b.folder_path.to_ascii_lowercase().contains(&q)
                    || b.section_name.to_ascii_lowercase().contains(&q)
                    || b.object_type
                        .as_deref()
                        .is_some_and(|o| o.to_ascii_lowercase().contains(&q))
                    || b.matched_alias_name
                        .as_deref()
                        .is_some_and(|a| a.to_ascii_lowercase().contains(&q))
            });
        }
        Ok(json!({
            "game_id": game.id,
            "count": bindings.len(),
            "keybindings": bindings,
        }))
    }

    async fn tool_audit_game_mod_diagnostics(
        &self,
        settings: &AppSettings,
        args: &Value,
    ) -> Result<Value, AppError> {
        let game = Self::resolve_game(settings, args.get("game_id").and_then(Value::as_str))?;
        let mods_root = game.mod_path.clone();
        let importer =
            (!game.instance_path.as_os_str().is_empty()).then(|| game.instance_path.clone());
        let report = tokio::task::spawn_blocking(move || {
            library_rules::audit_game_mod_diagnostics_with_importer(&mods_root, importer.as_deref())
        })
        .await??;
        Ok(serde_json::to_value(report)?)
    }

    async fn tool_audit_game_heavy_mods(
        &self,
        settings: &AppSettings,
        args: &Value,
    ) -> Result<Value, AppError> {
        let game = Self::resolve_game(settings, args.get("game_id").and_then(Value::as_str))?;
        let mods_root = game.mod_path.clone();
        let report = tokio::task::spawn_blocking(move || {
            workspace_perf_scan::scan_workspace_heavy_mods(&mods_root)
        })
        .await??;
        Ok(serde_json::to_value(report)?)
    }

    async fn tool_list_objects(
        &self,
        settings: &AppSettings,
        args: &Value,
    ) -> Result<Value, AppError> {
        let game = Self::resolve_game(settings, args.get("game_id").and_then(Value::as_str))?;
        let search = args
            .get("search")
            .and_then(Value::as_str)
            .map(|s| format!("%{}%", s.trim().to_lowercase()))
            .filter(|s| s != "%%");
        let limit = args
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(100)
            .clamp(1, 200) as i64;

        let rows = sqlx::query(
            r#"
            SELECT
                o.id,
                o.name,
                o.folder_path,
                o.object_type,
                COALESCE(o.is_pinned, 0) AS is_pinned,
                COUNT(m.id) AS total_mods,
                COALESCE(SUM(CASE WHEN m.status = 1 THEN 1 ELSE 0 END), 0) AS enabled_mods
            FROM objects o
            LEFT JOIN mods m ON m.object_id = o.id AND m.game_id = o.game_id
            WHERE o.game_id = ?
              AND (? IS NULL OR LOWER(o.name) LIKE ? OR LOWER(o.folder_path) LIKE ?)
            GROUP BY o.id
            ORDER BY o.is_pinned DESC, o.name COLLATE NOCASE ASC
            LIMIT ?
            "#,
        )
        .bind(&game.id)
        .bind(&search)
        .bind(&search)
        .bind(&search)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;

        let objects: Vec<Value> = rows
            .into_iter()
            .map(|r| {
                json!({
                    "id": r.try_get::<String, _>("id").unwrap_or_default(),
                    "name": r.try_get::<String, _>("name").unwrap_or_default(),
                    "folder_path": r.try_get::<String, _>("folder_path").unwrap_or_default(),
                    "object_type": r.try_get::<String, _>("object_type").unwrap_or_default(),
                    "is_pinned": r.try_get::<i64, _>("is_pinned").unwrap_or(0) == 1,
                    "total_mods": r.try_get::<i64, _>("total_mods").unwrap_or(0),
                    "enabled_mods": r.try_get::<i64, _>("enabled_mods").unwrap_or(0),
                })
            })
            .collect();

        Ok(json!({
            "game_id": game.id,
            "count": objects.len(),
            "objects": objects,
        }))
    }

    async fn tool_get_collection_runtime_state(
        &self,
        settings: &AppSettings,
        args: &Value,
    ) -> Result<Value, AppError> {
        let game = Self::resolve_game(settings, args.get("game_id").and_then(Value::as_str))?;
        let row = sqlx::query(
            r#"
            SELECT active_collection_id, draft_collection_id, updated_at
            FROM collection_runtime_state
            WHERE game_id = ?
            "#,
        )
        .bind(&game.id)
        .fetch_optional(&self.pool)
        .await?;

        Ok(match row {
            Some(r) => json!({
                "game_id": game.id,
                "active_collection_id": r.try_get::<Option<String>, _>("active_collection_id").unwrap_or(None),
                "draft_collection_id": r.try_get::<Option<String>, _>("draft_collection_id").unwrap_or(None),
                "updated_at": r.try_get::<Option<String>, _>("updated_at").unwrap_or(None),
                "safe_mode_enabled": settings.safety.runtime_safe_mode_for(&game.id),
            }),
            None => json!({
                "game_id": game.id,
                "active_collection_id": null,
                "draft_collection_id": null,
                "updated_at": null,
                "safe_mode_enabled": settings.safety.runtime_safe_mode_for(&game.id),
            }),
        })
    }

    async fn tool_preview_apply_collection(
        &self,
        settings: &AppSettings,
        args: &Value,
    ) -> Result<Value, AppError> {
        let game = Self::resolve_game(settings, args.get("game_id").and_then(Value::as_str))?;
        let collection_id = args
            .get("collection_id")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                AppError::Validation("Missing required parameter: collection_id".to_string())
            })?;
        let mods_path_str = game.mod_path.to_string_lossy().to_string();
        let safe_mode = settings.safety.runtime_safe_mode_for(&game.id);
        let preview = preview_apply_collection(
            &self.pool,
            &game.id,
            collection_id,
            Some(&mods_path_str),
            safe_mode,
        )
        .await?;
        Ok(serde_json::to_value(preview)?)
    }

    // ── Wave B Tools ──

    async fn tool_list_action_history(
        &self,
        settings: &AppSettings,
        args: &Value,
    ) -> Result<Value, AppError> {
        let game = Self::resolve_game(settings, args.get("game_id").and_then(Value::as_str))?;
        let limit = args
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(30)
            .clamp(1, 100) as u32;
        let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0) as u32;
        let search = args
            .get("search")
            .and_then(Value::as_str)
            .map(ToString::to_string);

        let filter = ActionHistoryFilter {
            game_id: game.id.clone(),
            category: None,
            search,
            only_undoable: None,
            only_redoable: None,
            limit,
            offset,
        };
        let safe_mode = settings.safety.runtime_safe_mode_for(&game.id);
        let page = list_history_with_safety(&self.pool, &filter, safe_mode).await?;
        Ok(serde_json::to_value(page)?)
    }

    async fn tool_list_action_checkpoints(
        &self,
        settings: &AppSettings,
        args: &Value,
    ) -> Result<Value, AppError> {
        let game = Self::resolve_game(settings, args.get("game_id").and_then(Value::as_str))?;
        let checkpoints = list_checkpoints(&self.pool, &game.id).await?;
        Ok(json!({
            "game_id": game.id,
            "count": checkpoints.len(),
            "checkpoints": checkpoints,
        }))
    }

    async fn tool_get_space_explorer(
        &self,
        settings: &AppSettings,
        args: &Value,
    ) -> Result<Value, AppError> {
        let game = Self::resolve_game(settings, args.get("game_id").and_then(Value::as_str))?;
        let safe_mode = settings.safety.runtime_safe_mode_for(&game.id);
        let report =
            space_explorer::get_space_explorer(&self.pool, &game.mod_path, &game.id, safe_mode)
                .await?;
        Ok(serde_json::to_value(report)?)
    }

    async fn tool_scan_junk_orphans(
        &self,
        settings: &AppSettings,
        args: &Value,
    ) -> Result<Value, AppError> {
        let game = Self::resolve_game(settings, args.get("game_id").and_then(Value::as_str))?;
        let safe_mode = settings.safety.runtime_safe_mode_for(&game.id);
        let report =
            junk_orphans::scan_junk_orphans(&self.pool, &game.mod_path, &game.id, safe_mode)
                .await?;
        Ok(serde_json::to_value(report)?)
    }

    async fn tool_analyze_mod_components(
        &self,
        settings: &AppSettings,
        args: &Value,
    ) -> Result<Value, AppError> {
        let game = Self::resolve_game(settings, args.get("game_id").and_then(Value::as_str))?;
        let folder_path = args
            .get("folder_path")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                AppError::Validation("Missing required parameter: folder_path".to_string())
            })?;
        let mod_root = resolve_contained_mod_path(&game.mod_path, folder_path)?;
        let analysis =
            tokio::task::spawn_blocking(move || analyze_mod_components(&mod_root)).await??;
        Ok(serde_json::to_value(analysis)?)
    }

    async fn tool_detect_mod_shaderfixes(
        &self,
        settings: &AppSettings,
        args: &Value,
    ) -> Result<Value, AppError> {
        let game = Self::resolve_game(settings, args.get("game_id").and_then(Value::as_str))?;
        let folder_path = args
            .get("folder_path")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                AppError::Validation("Missing required parameter: folder_path".to_string())
            })?;
        let mod_root = resolve_contained_mod_path(&game.mod_path, folder_path)?;
        if game.instance_path.as_os_str().is_empty() {
            return Err(AppError::NotFound(format!(
                "Importer root not configured for game '{}'",
                game.id
            )));
        }
        let importer = game.instance_path.clone();
        let candidates =
            tokio::task::spawn_blocking(move || detect_mod_shaderfixes(&mod_root, &importer))
                .await??;
        Ok(json!({
            "game_id": game.id,
            "folder_path": folder_path,
            "count": candidates.len(),
            "candidates": candidates,
        }))
    }

    // ── Wave C Tools ──

    async fn tool_list_mod_updates(
        &self,
        settings: &AppSettings,
        args: &Value,
    ) -> Result<Value, AppError> {
        let game = Self::resolve_game(settings, args.get("game_id").and_then(Value::as_str))?;
        let updates = mod_update_checks::list_mod_updates(&self.pool, &game.id).await?;
        Ok(json!({
            "game_id": game.id,
            "count": updates.len(),
            "updates": updates,
        }))
    }

    async fn tool_get_recent_app_logs(&self, args: &Value) -> Result<Value, AppError> {
        let max_lines = args
            .get("lines")
            .and_then(Value::as_u64)
            .unwrap_or(50)
            .clamp(1, 100) as usize;
        let log_path = self.app_data_dir.join("logs").join("emmm.log");
        let lines = tokio::task::spawn_blocking(move || {
            use std::io::{Read, Seek, SeekFrom};
            const MAX_LOG_TAIL_BYTES: u64 = 128 * 1024;
            let Ok(mut file) = fs::File::open(&log_path) else {
                return Vec::new();
            };
            let Ok(meta) = file.metadata() else {
                return Vec::new();
            };
            let len = meta.len();
            let start_offset = len.saturating_sub(MAX_LOG_TAIL_BYTES);
            if start_offset > 0 && file.seek(SeekFrom::Start(start_offset)).is_err() {
                return Vec::new();
            }
            let mut buf = Vec::with_capacity((len - start_offset) as usize);
            if file.read_to_end(&mut buf).is_err() {
                return Vec::new();
            }
            let raw = String::from_utf8_lossy(&buf);
            let mut all: Vec<&str> = raw.lines().collect();
            if start_offset > 0 && !all.is_empty() {
                all.remove(0); // Drop potentially truncated leading line
            }
            let start = all.len().saturating_sub(max_lines);
            all[start..]
                .iter()
                .map(|line| redact_log_line(line))
                .collect::<Vec<_>>()
        })
        .await?;

        Ok(json!({
            "count": lines.len(),
            "lines": lines,
        }))
    }

    async fn tool_list_themes(&self, settings: &AppSettings) -> Result<Value, AppError> {
        let themes_dir = self.app_data_dir.join("themes");
        let custom_themes = if themes_dir.exists() {
            tokio::task::spawn_blocking(move || list_theme_metadata_from_dir(&themes_dir))
                .await
                .map_err(|e| AppError::Io(e.to_string()))??
        } else {
            Vec::new()
        };
        Ok(json!({
            "active_theme": settings.theme,
            "builtin_themes": BUILTIN_THEME_IDS,
            "custom_themes": custom_themes,
        }))
    }

    fn tool_import_theme_json_dry_run(&self, args: &Value) -> Result<Value, AppError> {
        let raw_json = args
            .get("theme_json")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                AppError::Validation("Missing required parameter: theme_json".to_string())
            })?;
        let theme = parse_theme_bytes(raw_json.as_bytes())?;
        let apply = args.get("apply").and_then(Value::as_bool).unwrap_or(true);
        Ok(json!({
            "dry_run": true,
            "valid": true,
            "id": theme.id,
            "label": theme.label,
            "would_apply": apply,
        }))
    }

    async fn tool_write_mod_ini_dry_run(
        &self,
        settings: &AppSettings,
        args: &Value,
    ) -> Result<Value, AppError> {
        let game = Self::resolve_game(settings, args.get("game_id").and_then(Value::as_str))?;
        let folder_path = args
            .get("folder_path")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                AppError::Validation("Missing required parameter: folder_path".to_string())
            })?;
        let ini_path = args
            .get("ini_path")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                AppError::Validation("Missing required parameter: ini_path".to_string())
            })?;
        let content = args.get("content").and_then(Value::as_str).ok_or_else(|| {
            AppError::Validation("Missing required parameter: content".to_string())
        })?;
        if content.len() > MAX_INI_READ_BYTES {
            return Err(AppError::Validation(format!(
                "INI content exceeds the {MAX_INI_READ_BYTES}-byte limit"
            )));
        }
        if content.contains('\0') {
            return Err(AppError::Validation(
                "INI content cannot contain NUL bytes".to_string(),
            ));
        }
        let mod_root = resolve_contained_mod_path(&game.mod_path, folder_path)?;
        let target_ini = resolve_contained_ini_path(&mod_root, ini_path)?;
        let old_bytes = fs::read(&target_ini)?;
        let old_lines = String::from_utf8_lossy(&old_bytes).lines().count() as i64;
        let new_lines = content.lines().count() as i64;
        Ok(json!({
            "dry_run": true,
            "game_id": game.id,
            "folder_path": folder_path,
            "ini_path": ini_path,
            "bytes_before": old_bytes.len(),
            "bytes_after": content.len(),
            "line_delta": new_lines - old_lines,
            "would_write": true,
        }))
    }

    // ── Wave D Direct Read-Only Tools ──

    async fn tool_diff_collection_presets(&self, args: &Value) -> Result<Value, AppError> {
        let source_id = args
            .get("source_collection_id")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                AppError::Validation("Missing required parameter: source_collection_id".to_string())
            })?;
        let target_id = args
            .get("target_collection_id")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                AppError::Validation("Missing required parameter: target_collection_id".to_string())
            })?;
        let load = |id: &str| {
            let pool = self.pool.clone();
            let id = id.to_string();
            async move {
                let rows =
                    collection_sqlite::list_collection_preset_diff_entries(&pool, &id).await?;
                Ok::<_, AppError>(
                    rows.into_iter()
                        .map(|(mod_key, mod_name)| preset_diff::CollectionModStateEntry {
                            mod_key,
                            mod_name,
                            enabled: true,
                        })
                        .collect::<Vec<_>>(),
                )
            }
        };
        let source_mods = load(source_id).await?;
        let target_mods = load(target_id).await?;
        let empty = std::collections::BTreeMap::new();
        let diff = preset_diff::diff_collection_presets(&source_mods, &target_mods, &empty, &empty);
        Ok(serde_json::to_value(diff)?)
    }

    async fn tool_get_mod_preferences(
        &self,
        settings: &AppSettings,
        args: &Value,
    ) -> Result<Value, AppError> {
        let game = Self::resolve_game(settings, args.get("game_id").and_then(Value::as_str))?;
        let folder_path = args
            .get("folder_path")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                AppError::Validation("Missing required parameter: folder_path".to_string())
            })?;
        let mod_root = resolve_contained_mod_path(&game.mod_path, folder_path)?;
        let mods_root = game.mod_path.clone();
        let instance_path =
            (!game.instance_path.as_os_str().is_empty()).then(|| game.instance_path.clone());
        let prefs = tokio::task::spawn_blocking(move || {
            mod_preferences::inspect_mod_preferences(
                instance_path.as_deref(),
                &mods_root,
                &mod_root,
            )
        })
        .await??;
        Ok(serde_json::to_value(prefs)?)
    }

    async fn tool_get_runtime_status(&self, settings: &AppSettings) -> Result<Value, AppError> {
        let game_entries: Vec<(String, Option<PathBuf>)> = settings
            .games
            .iter()
            .map(|g| (g.id.clone(), g.game_exe.clone()))
            .collect();
        let running = tokio::task::spawn_blocking(move || {
            let borrowed: Vec<(&str, Option<&Path>)> = game_entries
                .iter()
                .map(|(id, exe)| (id.as_str(), exe.as_deref()))
                .collect();
            let mut ids: Vec<String> = running_game_ids(borrowed).into_iter().collect();
            ids.sort();
            ids
        })
        .await?;
        let bridge_pending = bridge_client::send_query(
            &self.app_data_dir,
            BridgeMutationRequest {
                tool_name: "get_pending_reloads".to_string(),
                game_id: settings.active_game_id.clone().unwrap_or_default(),
                arguments: json!({}),
            },
            5,
        )
        .await
        .ok();
        Ok(json!({
            "active_game_id": settings.active_game_id,
            "running_game_ids": running,
            "bridge_connected": bridge_pending.is_some(),
            "pending_reload_game_ids": bridge_pending
                .and_then(|v| v.get("pending_reload_game_ids").cloned())
                .unwrap_or_else(|| json!([])),
        }))
    }

    async fn tool_get_duplicate_report(
        &self,
        settings: &AppSettings,
        args: &Value,
    ) -> Result<Value, AppError> {
        let game = Self::resolve_game(settings, args.get("game_id").and_then(Value::as_str))?;
        let report = dup_sqlite::load_latest_completed_report(&self.pool, &game.id).await?;
        Ok(json!({
            "game_id": game.id,
            "has_report": report.is_some(),
            "report": report,
        }))
    }

    async fn tool_preview_safe_ini_repair(
        &self,
        settings: &AppSettings,
        args: &Value,
    ) -> Result<Value, AppError> {
        let game = Self::resolve_game(settings, args.get("game_id").and_then(Value::as_str))?;
        let rel_ini = args
            .get("relative_ini_path")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                AppError::Validation("Missing required parameter: relative_ini_path".to_string())
            })?;
        let mods_root = game.mod_path.clone();
        let rel_owned = rel_ini.to_string();
        let preview = tokio::task::spawn_blocking(move || {
            ini_repair::preview_safe_ini_repair(&mods_root, &rel_owned)
        })
        .await??;
        Ok(serde_json::to_value(preview)?)
    }

    async fn tool_preview_multi_ini_merge(
        &self,
        settings: &AppSettings,
        args: &Value,
    ) -> Result<Value, AppError> {
        let game = Self::resolve_game(settings, args.get("game_id").and_then(Value::as_str))?;
        let folder_path = args
            .get("folder_path")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                AppError::Validation("Missing required parameter: folder_path".to_string())
            })?;
        let output_name = args
            .get("output_ini_name")
            .and_then(Value::as_str)
            .map(ToString::to_string);
        let mods_root = game.mod_path.clone();
        let folder_owned = folder_path.to_string();
        let preview = tokio::task::spawn_blocking(move || {
            ini_merge_service::preview_multi_ini_merge(
                &mods_root,
                &folder_owned,
                output_name.as_deref(),
            )
        })
        .await??;
        Ok(serde_json::to_value(preview)?)
    }

    async fn tool_list_import_batches(&self, args: &Value) -> Result<Value, AppError> {
        let game_id = args
            .get("game_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let batches = import_batch_sqlite::list_batches(&self.pool, game_id).await?;
        Ok(json!({
            "count": batches.len(),
            "batches": batches,
        }))
    }

    async fn tool_get_learned_hash_stats(
        &self,
        settings: &AppSettings,
        args: &Value,
    ) -> Result<Value, AppError> {
        let game = Self::resolve_game(settings, args.get("game_id").and_then(Value::as_str))?;
        let count = learned_hashes::count_learned_hashes(&self.pool, &game.id).await?;
        Ok(json!({
            "game_id": game.id,
            "learned_hash_count": count,
        }))
    }

    async fn tool_resolve_mod_3d_manifest(
        &self,
        settings: &AppSettings,
        args: &Value,
    ) -> Result<Value, AppError> {
        let game = Self::resolve_game(settings, args.get("game_id").and_then(Value::as_str))?;
        let folder_path = args
            .get("folder_path")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                AppError::Validation("Missing required parameter: folder_path".to_string())
            })?;
        let mod_root = resolve_contained_mod_path(&game.mod_path, folder_path)?;
        let game_type = game.game_type;
        let manifest =
            tokio::task::spawn_blocking(move || resolve_mod_3d_manifest(&mod_root, game_type))
                .await??;
        Ok(serde_json::to_value(manifest)?)
    }

    async fn tool_list_move_targets_for_object(
        &self,
        settings: &AppSettings,
        args: &Value,
    ) -> Result<Value, AppError> {
        let game = Self::resolve_game(settings, args.get("game_id").and_then(Value::as_str))?;
        let object_id = args
            .get("object_id")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                AppError::Validation("Missing required parameter: object_id".to_string())
            })?;
        let targets = crate::modules::library::api::mods::organizer_ext::list_move_targets_for_object_service(
            &self.pool,
            &game.id,
            object_id,
        )
        .await?;
        Ok(json!({
            "game_id": game.id,
            "object_id": object_id,
            "count": targets.len(),
            "targets": targets,
        }))
    }

    async fn tool_browser_list_downloads(
        &self,
        settings: &AppSettings,
        args: &Value,
    ) -> Result<Value, AppError> {
        let game = Self::resolve_game(settings, args.get("game_id").and_then(Value::as_str))?;
        let downloads = crate::modules::browser::api::browser::download_service::list_downloads(
            &self.pool, &game.id,
        )
        .await
        .map_err(|e| AppError::Io(e.to_string()))?;
        Ok(json!({
            "game_id": game.id,
            "count": downloads.len(),
            "downloads": downloads,
        }))
    }

    async fn tool_get_mod_folder_size_bytes(
        &self,
        settings: &AppSettings,
        args: &Value,
    ) -> Result<Value, AppError> {
        let game = Self::resolve_game(settings, args.get("game_id").and_then(Value::as_str))?;
        let folder_path = args
            .get("folder_path")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                AppError::Validation("Missing required parameter: folder_path".to_string())
            })?;
        let mod_root = resolve_contained_mod_path(&game.mod_path, folder_path)?;
        let size_bytes =
            tokio::task::spawn_blocking(move || compute_dir_size_bounded(&mod_root, 0)).await?;
        Ok(json!({
            "game_id": game.id,
            "folder_path": folder_path,
            "size_bytes": size_bytes,
            "size_mb": (size_bytes as f64) / (1024.0 * 1024.0),
        }))
    }

    async fn tool_run_full_mod_diagnose(
        &self,
        settings: &AppSettings,
        args: &Value,
    ) -> Result<Value, AppError> {
        let detail = self.tool_get_mod_detail(settings, args).await?;
        let size = self.tool_get_mod_folder_size_bytes(settings, args).await?;
        let health = self.tool_analyze_mod_health(settings, args).await.ok();
        let dedupe = self.tool_scan_resource_dedupe(settings, args).await.ok();
        let components = self.tool_analyze_mod_components(settings, args).await.ok();
        Ok(json!({
            "detail": detail,
            "size": size,
            "health": health,
            "resource_dedupe": dedupe,
            "components": components,
        }))
    }

    async fn forward_query(
        &self,
        tool_name: &str,
        settings: &AppSettings,
        args: &Value,
    ) -> Result<Value, AppError> {
        let game_id = if args
            .get("game_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .is_some_and(|s| !s.is_empty())
        {
            Self::resolve_game(settings, args.get("game_id").and_then(Value::as_str))?
                .id
                .clone()
        } else if matches!(
            tool_name,
            "preview_undo_action"
                | "get_overlay_state"
                | "get_reload_key"
                | "get_mod_3d_base_assets_cache_stats"
                | "preview_optimize_plan"
                | "test_ai_connection"
                | "list_daily_snapshots"
        ) {
            settings.active_game_id.clone().unwrap_or_default()
        } else {
            Self::resolve_game(settings, None)?.id.clone()
        };
        let req = BridgeMutationRequest {
            tool_name: tool_name.to_string(),
            game_id,
            arguments: args.clone(),
        };
        bridge_client::send_query(&self.app_data_dir, req, settings.mcp.tool_timeout_sec).await
    }

    // ── Dry-Run Helpers ──

    fn tool_toggle_mod_dry_run(
        &self,
        settings: &AppSettings,
        args: &Value,
    ) -> Result<Value, AppError> {
        let game = Self::resolve_game(settings, args.get("game_id").and_then(Value::as_str))?;
        let folder_path = args
            .get("folder_path")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::Validation("Missing folder_path".to_string()))?;
        let enable = args
            .get("enable")
            .and_then(Value::as_bool)
            .ok_or_else(|| AppError::Validation("Missing boolean 'enable'".to_string()))?;
        let mod_root = resolve_contained_mod_path(&game.mod_path, folder_path)?;
        let currently_disabled = is_disabled_folder_path(&mod_root);
        Ok(json!({
            "dry_run": true,
            "game_id": game.id,
            "folder_path": folder_path,
            "currently_enabled": !currently_disabled,
            "requested_enabled": enable,
            "would_change": currently_disabled == enable,
        }))
    }

    async fn tool_prune_noop_dry_run(
        &self,
        settings: &AppSettings,
        args: &Value,
    ) -> Result<Value, AppError> {
        let game = Self::resolve_game(settings, args.get("game_id").and_then(Value::as_str))?;
        let folder_path = args
            .get("folder_path")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::Validation("Missing folder_path".to_string()))?;
        let mod_root = resolve_contained_mod_path(&game.mod_path, folder_path)?;
        let report =
            tokio::task::spawn_blocking(move || scan_mod_resources_internal(&mod_root)).await??;
        Ok(json!({
            "dry_run": true,
            "game_id": game.id,
            "folder_path": folder_path,
            "noop_switch_count": report.noop_switches.len(),
            "noop_switches": report.noop_switches,
        }))
    }

    async fn forward_mutation(
        &self,
        tool_name: &str,
        settings: &AppSettings,
        args: &Value,
    ) -> Result<Value, AppError> {
        let game_id = if args
            .get("game_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .is_some_and(|s| !s.is_empty())
        {
            Self::resolve_game(settings, args.get("game_id").and_then(Value::as_str))?
                .id
                .clone()
        } else if matches!(
            tool_name,
            "set_theme"
                | "import_theme_json"
                | "save_hotkey_configuration"
                | "toggle_ingame_overlay"
                | "hide_ingame_overlay"
                | "save_overlay_bounds"
                | "reset_overlay_position"
                | "set_overlay_layout_mode"
                | "set_language"
                | "set_display_comfort"
                | "save_overlay_gamepad_config"
                | "preview_optimize_run"
                | "preview_optimize_cancel"
                | "capture_daily_snapshot_now"
                | "restore_daily_snapshot"
                | "run_maintenance"
                | "clear_old_thumbnails"
        ) {
            settings.active_game_id.clone().unwrap_or_default()
        } else {
            Self::resolve_game(settings, None)?.id.clone()
        };
        let req = BridgeMutationRequest {
            tool_name: tool_name.to_string(),
            game_id,
            arguments: args.clone(),
        };
        bridge_client::send_mutation(&self.app_data_dir, req, settings.mcp.tool_timeout_sec).await
    }

    pub async fn read_resource(&self, uri: &str) -> Result<Value, AppError> {
        let settings = self.load_settings().await?;
        if !settings.mcp.enabled {
            return Err(AppError::Validation(
                "EMMM AI Assistant Bridge is disabled in Settings -> Extensions.".to_string(),
            ));
        }

        if uri == "emmm://games" {
            return self.tool_list_games(&settings);
        }

        if let Some(rest) = uri.strip_prefix("emmm://game/") {
            let parts: Vec<&str> = rest.split('/').collect();
            if parts.len() == 2 {
                let game_id = parts[0];
                let resource = parts[1];
                let args = json!({ "game_id": game_id });
                return match resource {
                    "mods" => self.tool_list_mods(&settings, &args).await,
                    "objects" => self.tool_list_objects(&settings, &args).await,
                    "keybindings" => self.tool_get_active_keybindings(&settings, &args).await,
                    "collections" => self.tool_list_collections(&settings, &args).await,
                    "conflicts" => self.tool_scan_conflicts(&settings, &args).await,
                    "history" => self.tool_list_action_history(&settings, &args).await,
                    _ => Err(AppError::NotFound(format!("Unknown MCP resource: {uri}"))),
                };
            }
        }

        Err(AppError::NotFound(format!("Unknown MCP resource: {uri}")))
    }

    pub fn get_prompt(&self, name: &str, args: &Value) -> Result<Value, AppError> {
        let game_hint = args
            .get("game_id")
            .and_then(Value::as_str)
            .map(|id| format!(" for game_id '{id}'"))
            .unwrap_or_default();

        match name {
            "diagnose-mod-conflict" => {
                let target = args
                    .get("character_or_mod")
                    .and_then(Value::as_str)
                    .map(|s| format!(" focusing on '{s}'"))
                    .unwrap_or_default();
                Ok(json!({
                    "description": "Investigate active 3DMigoto mod conflicts and broken INI references.",
                    "messages": [{
                        "role": "user",
                        "content": {
                            "type": "text",
                            "text": format!(
                                "Inspect active mod conflicts{game_hint}{target}. Call scan_conflicts first, then inspect any conflicting mod folders with get_mod_detail and analyze_mod_health. Summarize the root cause and recommend which mod to disable or keep."
                            )
                        }
                    }]
                }))
            }
            "cleanup-unused-switches" => {
                let folder = args
                    .get("folder_path")
                    .and_then(Value::as_str)
                    .ok_or_else(|| {
                        AppError::Validation(
                            "Missing required prompt argument: folder_path".to_string(),
                        )
                    })?;
                Ok(json!({
                    "description": "Audit duplicate resources and no-op [Key*] switches in a mod folder.",
                    "messages": [{
                        "role": "user",
                        "content": {
                            "type": "text",
                            "text": format!(
                                "Run scan_resource_dedupe on folder_path '{folder}'{game_hint}. Report duplicate files with reclaimable bytes and any no-op [Key*] INI sections. Only call prune_noop_switches if INI cleanup mutations are enabled and the user confirms."
                            )
                        }
                    }]
                }))
            }
            "organize-loadout" => Ok(json!({
                "description": "Review enabled mods and saved collections to propose a clean loadout.",
                "messages": [{
                    "role": "user",
                    "content": {
                        "type": "text",
                        "text": format!(
                            "Call list_mods (status='enabled'), list_collections, and scan_conflicts{game_hint}. Identify overlapping character/weapon mods and suggest a clean, conflict-free collection organization."
                        )
                    }
                }]
            })),
            "find-keybind" => {
                let query = args.get("query").and_then(Value::as_str).ok_or_else(|| {
                    AppError::Validation("Missing required prompt argument: query".to_string())
                })?;
                Ok(json!({
                    "description": "Find active in-game keybindings and toggles for a character or mod.",
                    "messages": [{
                        "role": "user",
                        "content": {
                            "type": "text",
                            "text": format!(
                                "Call get_active_keybindings with search='{query}'{game_hint} and present a concise table of Mod, Section, Key, Back key, and what it toggles."
                            )
                        }
                    }]
                }))
            }
            "audit-game-health" => Ok(json!({
                "description": "Run a full diagnostic sweep across a game's mod library.",
                "messages": [{
                    "role": "user",
                    "content": {
                        "type": "text",
                        "text": format!(
                            "Run scan_conflicts, audit_game_mod_diagnostics, audit_game_heavy_mods, and list_mod_updates{game_hint}. Prioritize issues by severity and propose concrete fixes."
                        )
                    }
                }]
            })),
            "reclaim-disk-space" => Ok(json!({
                "description": "Analyze storage usage and junk/orphan files.",
                "messages": [{
                    "role": "user",
                    "content": {
                        "type": "text",
                        "text": format!(
                            "Call get_space_explorer and scan_junk_orphans{game_hint}. Highlight the largest mods and reclaimable orphan/junk bytes."
                        )
                    }
                }]
            })),
            _ => Err(AppError::NotFound(format!("Unknown MCP prompt: {name}"))),
        }
    }
}

pub(crate) fn redact_log_line(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    const SENSITIVE_MARKERS: &[&str] = &[
        "bearer ",
        "api_key",
        "api-key",
        "x-api-key",
        "authorization:",
        "token=",
        "access_token",
        "refresh_token",
        "secret=",
        "password=",
        "passwd=",
        "cookie:",
        "set-cookie:",
    ];
    if SENSITIVE_MARKERS.iter().any(|m| lower.contains(m)) {
        "[redacted sensitive log line]".to_string()
    } else {
        line.chars().take(500).collect()
    }
}

fn compute_dir_size_bounded(dir: &Path, depth: usize) -> u64 {
    if depth > 8 {
        return 0;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let mut total: u64 = 0;
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            total = total.saturating_add(compute_dir_size_bounded(&entry.path(), depth + 1));
        } else if file_type.is_file() {
            if let Ok(meta) = entry.metadata() {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

fn collect_mod_files_bounded(
    root: &Path,
    current: &Path,
    depth: usize,
    ini_files: &mut Vec<String>,
    preview_images: &mut u32,
) {
    if depth > 4 || ini_files.len() >= 100 {
        return;
    }
    let Ok(entries) = fs::read_dir(current) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with('.') {
                continue;
            }
            collect_mod_files_bounded(root, &path, depth + 1, ini_files, preview_images);
        } else if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            if ext.eq_ignore_ascii_case("ini") {
                if let Ok(rel) = path.strip_prefix(root) {
                    ini_files.push(rel.to_string_lossy().replace('\\', "/"));
                }
            } else if matches!(
                ext.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "webp" | "gif"
            ) {
                *preview_images = preview_images.saturating_add(1);
            }
        }
    }
}
