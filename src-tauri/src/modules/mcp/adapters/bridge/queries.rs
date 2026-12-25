use super::guards::{
    parse_arg, req_str, req_str_vec, require_contained_mod_path, require_contained_mod_str,
    require_safe_relative_filename,
};
use crate::modules::mcp::adapters::bridge::protocol::BridgeMutationRequest;
use crate::modules::mutation::coordinator::MutationCoordinator;
use crate::modules::settings::api::config::ConfigService;
use crate::shared::errors::AppError;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

pub(super) async fn execute_query(
    app: &AppHandle,
    req: &BridgeMutationRequest,
) -> Result<Value, AppError> {
    let config = app.state::<ConfigService>();
    let pool = app.state::<sqlx::SqlitePool>();

    match req.tool_name.as_str() {
        "get_pending_reloads" => {
            let pending = app.try_state::<
                std::sync::Arc<
                    crate::modules::automation::application::hotkeys::deferred_reload::PendingReloadState,
                >,
            >();
            let pending_ids: Vec<String> = config.with_settings(|s| {
                s.games
                    .iter()
                    .filter(|g| pending.as_ref().is_some_and(|p| p.is_pending(&g.id)))
                    .map(|g| g.id.clone())
                    .collect()
            });
            Ok(json!({ "pending_reload_game_ids": pending_ids }))
        }
        "preview_undo_action" => {
            let history_id = req_str(&req.arguments, "history_id")?;
            let preview = crate::modules::history::api::preview_undo(
                pool.inner(),
                config.inner(),
                &history_id,
            )
            .await?;
            Ok(serde_json::to_value(preview)?)
        }
        "search_master_db" => {
            let query = req_str(&req.arguments, "query")?;
            let object_type = req.arguments.get("object_type").and_then(Value::as_str);
            let game_type = config.require_game(&req.game_id, |g| g.game_type as i32)?;
            let db = crate::modules::workspace::api::scanner::master_db::get_cached(app, game_type)
                .await?;
            let hits = crate::modules::workspace::api::scanner::master_db::search_master_db_service(
                &db,
                &query,
                object_type,
            );
            Ok(json!({
                "game_id": req.game_id,
                "count": hits.len(),
                "results": hits,
            }))
        }
        "get_cold_storage_overview" => {
            let min_idle_days = req
                .arguments
                .get("min_idle_days")
                .and_then(Value::as_u64)
                .unwrap_or(30)
                .clamp(1, 3650) as u32;
            let disk_reconcile = app.state::<crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState>();
            let overview = crate::modules::duplicates::api::cold_storage::get_overview(
                pool.inner(),
                disk_reconcile.inner(),
                config.inner(),
                &req.game_id,
                min_idle_days,
            )
            .await?;
            Ok(serde_json::to_value(overview)?)
        }
        "list_mod_backups" => {
            let backups = crate::modules::discover::api::update_installer::list_mod_backups(
                config.inner(),
                &req.game_id,
            )?;
            Ok(json!({
                "game_id": req.game_id,
                "count": backups.len(),
                "backups": backups,
            }))
        }
        "get_mod_inbox" => {
            let snapshot = crate::modules::ingestion::adapters::tauri::tauri::get_mod_inbox(
                app.clone(),
                pool,
                req.game_id.clone(),
            )
            .await?;
            Ok(serde_json::to_value(snapshot)?)
        }
        "match_check_mod" => {
            let folder_path = req_str(&req.arguments, "folder_path")?;
            let mod_root = require_contained_mod_path(config.inner(), &req.game_id, &folder_path)?;
            let game_type = config.require_game(&req.game_id, |g| g.game_type as i32)?;
            let db = crate::modules::workspace::api::scanner::master_db::get_cached(app, game_type)
                .await?;
            let raw_name = mod_root
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| folder_path.clone());
            let result = tokio::task::spawn_blocking(move || {
                let candidate = crate::modules::workspace::api::scanner::core::walker::ModCandidate {
                    path: mod_root.clone(),
                    display_name: crate::modules::workspace::api::domain::normalizer::normalize_display_name(&raw_name).into_owned(),
                    is_disabled: crate::modules::workspace::api::domain::normalizer::is_disabled_folder(&raw_name),
                    raw_name,
                };
                let content = crate::modules::workspace::api::scanner::core::walker::scan_folder_content(&mod_root, 3);
                let filters = crate::modules::matching::api::deep_matcher::analysis::content::PreparedTokenFilters::default();
                let ai_cfg = crate::modules::matching::api::deep_matcher::analysis::ai_rerank::AiRerankConfig::default();
                crate::modules::matching::api::deep_matcher::match_folder_phased(
                    &candidate,
                    &db,
                    &content,
                    &filters,
                    &ai_cfg,
                )
            })
            .await?;
            Ok(json!({
                "game_id": req.game_id,
                "folder_path": folder_path,
                "status": format!("{:?}", result.status),
                "best": result.best.as_ref().map(|b| json!({
                    "name": b.name,
                    "object_type": b.object_type,
                    "score": b.score,
                    "confidence": format!("{:?}", b.confidence),
                })),
                "top_candidates": result.candidates_topk.into_iter().take(5).map(|c| json!({
                    "name": c.name,
                    "object_type": c.object_type,
                    "score": c.score,
                    "confidence": format!("{:?}", c.confidence),
                })).collect::<Vec<_>>(),
            }))
        }
        "diff_ini_backup" => {
            let folder_path = req_str(&req.arguments, "folder_path")?;
            let contained = require_contained_mod_str(config.inner(), &req.game_id, &folder_path)?;
            let file_name = require_safe_relative_filename(&req_str(&req.arguments, "file_name")?)?;
            let generation = req
                .arguments
                .get("generation")
                .and_then(Value::as_u64)
                .ok_or_else(|| AppError::Validation("Missing integer 'generation'".to_string()))?
                as u32;
            let diff = crate::modules::history::adapters::tauri::diff_ini_backup(
                config,
                req.game_id.clone(),
                contained,
                file_name,
                generation,
            )
            .await?;
            Ok(serde_json::to_value(diff)?)
        }
        "dup_scan_internal_assets" => {
            let res = crate::modules::duplicates::adapters::tauri::tauri::dup_scan_internal_assets(
                app.clone(),
                req.game_id.clone(),
                pool,
            )
            .await?;
            Ok(serde_json::to_value(res)?)
        }
        "preview_mod_merge" => {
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
            let res =
                crate::modules::library::adapters::tauri::mod_tooling_cmds::preview_mod_merge(
                    config,
                    req.game_id.clone(),
                    source_folders,
                    output_name,
                    cycle_key,
                )
                .await?;
            Ok(serde_json::to_value(res)?)
        }
        "preview_auto_variant" => {
            let rules = parse_arg(&req.arguments, "rules")?;
            let res =
                crate::modules::library::adapters::tauri::mod_tooling_cmds::preview_auto_variant(
                    config,
                    req.game_id.clone(),
                    rules,
                )
                .await?;
            Ok(serde_json::to_value(res)?)
        }
        "glossy_skin_status" => {
            let mod_path = require_contained_mod_str(
                config.inner(),
                &req.game_id,
                &req_str(&req.arguments, "mod_path")?,
            )?;
            let op_lock = app.state::<MutationCoordinator>();
            let res =
                crate::modules::library::adapters::tauri::glossy_skin_cmds::glossy_skin_status(
                    config,
                    op_lock,
                    req.game_id.clone(),
                    mod_path,
                )
                .await?;
            Ok(serde_json::to_value(res)?)
        }
        "body_shape_status" => {
            let mod_path = require_contained_mod_str(
                config.inner(),
                &req.game_id,
                &req_str(&req.arguments, "mod_path")?,
            )?;
            let op_lock = app.state::<MutationCoordinator>();
            let res = crate::modules::library::adapters::tauri::body_shape_cmds::body_shape_status(
                config,
                op_lock,
                req.game_id.clone(),
                mod_path,
            )
            .await?;
            Ok(serde_json::to_value(res)?)
        }
        "texture_tools_preview_batch" => {
            let target_path = require_contained_mod_str(
                config.inner(),
                &req.game_id,
                &req_str(&req.arguments, "target_path")?,
            )?;
            let max_dimension = req
                .arguments
                .get("max_dimension")
                .and_then(Value::as_u64)
                .ok_or_else(|| {
                    AppError::Validation("Missing integer 'max_dimension'".to_string())
                })? as u32;
            let res = crate::modules::library::adapters::tauri::texture_tools_cmds::texture_tools_preview_batch(
                config,
                req.game_id.clone(),
                target_path,
                max_dimension,
            )
            .await?;
            Ok(serde_json::to_value(res)?)
        }
        "bisect_get_session" => {
            let res = crate::modules::library::adapters::tauri::bisect_cmds::bisect_get_session(
                app.clone(),
                req.game_id.clone(),
            )
            .await?;
            Ok(serde_json::to_value(res)?)
        }
        "preview_modpack_export" => {
            let request = parse_arg(&req.arguments, "request")?;
            let res =
                crate::modules::library::adapters::tauri::export_cmds::preview_modpack_export(
                    request, config, pool,
                )
                .await?;
            Ok(serde_json::to_value(res)?)
        }
        "discover_check_mod_updates" => {
            let mod_ids = req.arguments.get("mod_ids").and_then(|v| {
                v.as_array().map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(ToString::to_string)
                        .collect()
                })
            });
            let force = req.arguments.get("force").and_then(Value::as_bool);
            let res = crate::modules::discover::adapters::tauri::discover_check_mod_updates(
                app.clone(),
                pool,
                req.game_id.clone(),
                mod_ids,
                force,
            )
            .await?;
            Ok(serde_json::to_value(res)?)
        }
        "get_keyviewer_preview" => {
            let res =
                crate::modules::settings::adapters::tauri::settings_cmds::get_keyviewer_preview(
                    req.game_id.clone(),
                    pool,
                    config,
                )
                .await?;
            Ok(serde_json::to_value(res)?)
        }
        "get_keyviewer_runtime_diagnostics" => {
            let res = crate::modules::settings::adapters::tauri::settings_cmds::get_keyviewer_runtime_diagnostics(
                req.game_id.clone(),
                config,
            )?;
            Ok(serde_json::to_value(res)?)
        }
        "get_overlay_state" => {
            let res = crate::modules::automation::adapters::tauri::overlay_cmds::get_overlay_state(
                config,
            )?;
            Ok(serde_json::to_value(res)?)
        }
        "get_overlay_keybinds" => {
            let res =
                crate::modules::automation::adapters::tauri::overlay_cmds::get_overlay_keybinds(
                    req.game_id.clone(),
                    pool,
                    config,
                )
                .await?;
            Ok(serde_json::to_value(res)?)
        }
        "get_reload_key" => {
            let key =
                crate::modules::automation::adapters::tauri::hotkey_cmds::get_reload_key(config)
                    .await?;
            Ok(json!({ "reload_key": key }))
        }
        "get_pending_game_reload" => {
            let pending = app.state::<std::sync::Arc<crate::modules::automation::application::hotkeys::deferred_reload::PendingReloadState>>();
            let is_pending =
                crate::modules::automation::adapters::tauri::hotkey_cmds::get_pending_game_reload(
                    pending,
                    req.game_id.clone(),
                );
            Ok(json!({ "game_id": req.game_id, "pending": is_pending }))
        }
        // ── Wave H: 3D Snapshots, Thumbnails & Gallery Queries ──
        "get_mod_3d_snapshot_path" => {
            let folder_path = require_contained_mod_str(
                config.inner(),
                &req.game_id,
                &req_str(&req.arguments, "folder_path")?,
            )?;
            let fingerprint = req_str(&req.arguments, "fingerprint")?;
            let preset_id = req_str(&req.arguments, "preset_id")?;
            let path =
                crate::modules::library::adapters::tauri::mod3d_cmds::get_mod_3d_snapshot_path_cmd(
                    app.clone(),
                    config,
                    req.game_id.clone(),
                    folder_path,
                    fingerprint,
                    preset_id,
                )
                .await?;
            Ok(json!({ "snapshot_path": path }))
        }
        "get_mod_3d_base_assets_cache_stats" => {
            let stats = crate::modules::library::adapters::tauri::mod3d_cmds::get_mod_3d_base_assets_cache_stats_cmd(
                app.clone(),
            )
            .await?;
            Ok(serde_json::to_value(stats)?)
        }
        "get_mod_thumbnail" => {
            let folder_path = require_contained_mod_str(
                config.inner(),
                &req.game_id,
                &req_str(&req.arguments, "folder_path")?,
            )?;
            let path = crate::modules::library::adapters::tauri::thumbnail_cmds::get_mod_thumbnail(
                app.clone(),
                config,
                pool,
                req.game_id.clone(),
                folder_path,
            )
            .await?;
            Ok(json!({ "thumbnail_path": path }))
        }
        "list_mod_preview_images" => {
            let folder_path = require_contained_mod_str(
                config.inner(),
                &req.game_id,
                &req_str(&req.arguments, "folder_path")?,
            )?;
            let images = crate::modules::library::adapters::tauri::preview_cmds::list_mod_preview_images_with_visibility(
                config,
                req.game_id.clone(),
                folder_path,
            )
            .await?;
            Ok(serde_json::to_value(images)?)
        }
        "preview_optimize_plan" => {
            let opt_cfg = parse_arg(&req.arguments, "config")?;
            let plan =
                crate::modules::library::adapters::tauri::preview_cmds::preview_optimize_plan(
                    app.clone(),
                    pool,
                    opt_cfg,
                )
                .await?;
            Ok(serde_json::to_value(plan)?)
        }
        "test_ai_connection" => {
            let credentials =
                app.state::<crate::platform::security::credential_store::CredentialStore>();
            crate::modules::settings::adapters::tauri::settings_cmds::test_ai_connection(
                credentials,
                config,
            )
            .await?;
            Ok(json!({ "reachable": true }))
        }
        "list_daily_snapshots" => {
            let snaps =
                crate::modules::system::adapters::tauri::backup_cmds::list_daily_snapshots_cmd(
                    app.clone(),
                )
                .await?;
            Ok(serde_json::to_value(snaps)?)
        }
        "scan_empty_mod_folders" => {
            let folders =
                crate::modules::library::adapters::tauri::trash_cmds::scan_empty_mod_folders(
                    app.clone(),
                    req.game_id.clone(),
                )
                .await?;
            Ok(serde_json::to_value(folders)?)
        }
        other => Err(AppError::Validation(format!(
            "Unsupported MCP query tool: {other}"
        ))),
    }
}
