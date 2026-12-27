use std::path::Path;

use sqlx::SqlitePool;
use tauri::{AppHandle, Manager};

use crate::modules::history::application::undo_helpers::ensure_under_mods_root;
use crate::modules::history::domain::ActionHistoryStep;
use crate::modules::settings::api::config::ConfigService;
use crate::shared::errors::AppError;

/// Returns `true` when the delegated handler manages its own `game_lock` / `op_lock`
/// acquisition (so the caller must release outer locks first to avoid deadlock).
pub(super) fn delegated_handler_acquires_own_locks(delegated_ref: &str) -> bool {
    matches!(
        delegated_ref,
        "discover_restore_mod_backup"
            | "restore_ini_backup"
            | "cold_storage_restore_mod"
            | "cold_storage_compress_mods"
    )
}

pub(super) async fn dispatch_delegated_rollback(
    app: &AppHandle,
    pool: &SqlitePool,
    config: &ConfigService,
    game_id: &str,
    delegated_ref: &str,
    steps: &[ActionHistoryStep],
) -> Result<(), AppError> {
    let target_path = steps
        .first()
        .and_then(|s| s.new_path.as_deref().or(s.old_path.as_deref()))
        .unwrap_or_default();
    let before_json: Option<serde_json::Value> = steps
        .first()
        .and_then(|s| s.before_json.as_deref())
        .and_then(|raw| serde_json::from_str(raw).ok());
    let json_str = |key: &str| {
        before_json
            .as_ref()
            .and_then(|v| v.get(key).and_then(|x| x.as_str()).map(ToOwned::to_owned))
    };

    let _delegated_watcher_guard = app
        .try_state::<crate::modules::workspace::api::scanner::watcher::WatcherState>()
        .and_then(|watcher| {
            let mods_root = config.mods_root_for(game_id)?;
            let suppress_target = if target_path.is_empty() {
                mods_root
            } else {
                ensure_under_mods_root(config, game_id, target_path).unwrap_or(mods_root)
            };
            Some(watcher.suppressor.suppress_paths([&suppress_target]))
        });

    match delegated_ref {
        "restore_quick_ini_patch" => {
            let folder = ensure_under_mods_root(config, game_id, target_path)?;
            tokio::task::spawn_blocking(move || {
                crate::modules::library::api::ini_patchers::restore_quick_ini_patch(&folder)
            })
            .await
            .map_err(|e| AppError::Io(e.to_string()))??;
            Ok(())
        }
        "remove_auto_variant" => {
            let folder = ensure_under_mods_root(config, game_id, target_path)?;
            tokio::task::spawn_blocking(move || {
                crate::modules::library::api::auto_variant::remove_auto_variant(&folder)
            })
            .await
            .map_err(|e| AppError::Io(e.to_string()))??;
            Ok(())
        }
        "texture_tools_restore_backups" => {
            let folder = ensure_under_mods_root(config, game_id, target_path)?;
            tokio::task::spawn_blocking(move || {
                crate::modules::library::api::texture_tools::restore_texture_backups(&folder)
            })
            .await
            .map_err(|e| AppError::Io(e.to_string()))??;
            Ok(())
        }
        "glossy_skin_revert" => {
            let folder = ensure_under_mods_root(config, game_id, target_path)?;
            tokio::task::spawn_blocking(move || {
                crate::modules::library::api::glossy_skin::revert_glossy_skin(&folder)
            })
            .await
            .map_err(|e| AppError::Io(e.to_string()))??;
            Ok(())
        }
        "body_shape_revert" => {
            let folder = ensure_under_mods_root(config, game_id, target_path)?;
            tokio::task::spawn_blocking(move || {
                crate::modules::library::api::body_shape::revert_body_shape(&folder)
            })
            .await
            .map_err(|e| AppError::Io(e.to_string()))??;
            Ok(())
        }
        "restore_safe_ini_repair" => {
            let mods_root = config
                .mods_root_for(game_id)
                .ok_or_else(|| AppError::NotFound("Game mods path not found".into()))?;
            let rel_ini = json_str("relative_ini_path").unwrap_or_else(|| target_path.to_string());
            tokio::task::spawn_blocking(move || {
                crate::modules::library::api::mod_health::ini_repair::restore_safe_ini_repair(
                    &mods_root, &rel_ini,
                )
            })
            .await
            .map_err(|e| AppError::Io(e.to_string()))??;
            Ok(())
        }
        "rollback_mod_merge" => {
            let mods_root = config
                .mods_root_for(game_id)
                .ok_or_else(|| AppError::NotFound("Game mods path not found".into()))?;
            let merged_rel = Path::new(target_path)
                .strip_prefix(&mods_root)
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|_| target_path.to_string());
            tokio::task::spawn_blocking(move || {
                crate::modules::library::api::mod_merger::rollback_mod_merge(
                    &mods_root,
                    &merged_rel,
                )
            })
            .await
            .map_err(|e| AppError::Io(e.to_string()))??;
            Ok(())
        }
        "uninstall_mod_shaderfixes_cmd" => {
            let mod_id = json_str("mod_id").ok_or_else(|| {
                AppError::Validation("Missing mod_id for ShaderFixes uninstall".into())
            })?;
            let importer_root = config.with_settings(|settings| {
                settings
                    .games
                    .iter()
                    .find(|g| g.id == game_id)
                    .filter(|g| !g.instance_path.as_os_str().is_empty())
                    .map(|g| g.instance_path.clone())
                    .ok_or_else(|| {
                        AppError::NotFound(format!(
                            "Importer root not configured for game: {game_id}"
                        ))
                    })
            })?;
            crate::modules::library::api::shaderfixes::uninstall_mod_shaderfixes(
                pool,
                game_id,
                &mod_id,
                &importer_root,
            )
            .await?;
            Ok(())
        }
        "discover_restore_mod_backup" => {
            let backup_id = json_str("backup_id").ok_or_else(|| {
                AppError::Validation("Missing backup_id for mod backup restore".into())
            })?;
            let watcher =
                app.state::<crate::modules::workspace::api::scanner::watcher::WatcherState>();
            let op_lock = app.state::<crate::modules::mutation::coordinator::MutationCoordinator>();
            crate::modules::discover::api::update_installer::restore_mod_backup(
                app,
                pool,
                config,
                watcher.inner(),
                op_lock.inner(),
                game_id,
                &backup_id,
            )
            .await?;
            Ok(())
        }
        "restore_ini_backup" => {
            let file_name = json_str("file_name").ok_or_else(|| {
                AppError::Validation("Missing file_name for INI backup restore".into())
            })?;
            let generation = before_json
                .as_ref()
                .and_then(|v| v.get("generation").and_then(|n| n.as_u64()))
                .unwrap_or(0) as u32;
            let expected_hash = json_str("expected_live_hash");
            let watcher =
                app.state::<crate::modules::workspace::api::scanner::watcher::WatcherState>();
            let op_lock = app.state::<crate::modules::mutation::coordinator::MutationCoordinator>();
            crate::modules::library::api::run_settled_ini_mutation(
                app,
                config,
                pool,
                op_lock.inner(),
                watcher.inner(),
                game_id,
                target_path,
                &file_name,
                crate::modules::library::api::IniMutationOp::Restore {
                    generation,
                    expected_live_hash: expected_hash,
                },
            )
            .await?;
            Ok(())
        }
        "cold_storage_restore_mod" => {
            let mod_id = json_str("mod_id").ok_or_else(|| {
                AppError::Validation("Missing mod_id for Cold Storage restore".into())
            })?;
            let enable_after = before_json
                .as_ref()
                .and_then(|v| v.get("enable_after").and_then(|b| b.as_bool()))
                .unwrap_or(false);
            let watcher =
                app.state::<crate::modules::workspace::api::scanner::watcher::WatcherState>();
            let disk_reconcile = app.state::<crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState>();
            let op_lock = app.state::<crate::modules::mutation::coordinator::MutationCoordinator>();
            crate::modules::duplicates::api::cold_storage::restore_mod(
                app,
                pool,
                watcher.inner(),
                disk_reconcile.inner(),
                op_lock.inner(),
                config,
                game_id,
                &mod_id,
                enable_after,
            )
            .await?;
            Ok(())
        }
        "cold_storage_compress_mods" => {
            let mod_ids: Vec<String> = before_json
                .as_ref()
                .and_then(|v| v.get("mod_ids").and_then(|arr| arr.as_array()))
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(ToOwned::to_owned))
                        .collect()
                })
                .or_else(|| json_str("mod_id").map(|id| vec![id]))
                .unwrap_or_default();
            if mod_ids.is_empty() {
                return Err(AppError::Validation(
                    "Missing mod_ids for Cold Storage compress undo".into(),
                ));
            }
            let watcher =
                app.state::<crate::modules::workspace::api::scanner::watcher::WatcherState>();
            let disk_reconcile = app.state::<crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState>();
            let op_lock = app.state::<crate::modules::mutation::coordinator::MutationCoordinator>();
            crate::modules::duplicates::api::cold_storage::compress_mods(
                app,
                pool,
                watcher.inner(),
                disk_reconcile.inner(),
                op_lock.inner(),
                config,
                game_id,
                &mod_ids,
                crate::modules::duplicates::api::domain::cold_storage::ColdCompressionPreset::Fast,
            )
            .await?;
            Ok(())
        }
        other => Err(AppError::Validation(format!(
            "Unsupported delegated rollback handler: {other}"
        ))),
    }
}
