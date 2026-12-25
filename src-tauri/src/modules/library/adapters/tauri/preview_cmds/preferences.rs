use super::{join_blocking_io, run_exempt_suppressed_folder_mutation, FolderMutationOutput};
use crate::modules::mutation::coordinator::{MutationCoordinator, MutationExemption};
use crate::modules::settings::api::config::ConfigService;
use crate::modules::workspace::api::scanner::watcher::WatcherState;
use crate::platform::fs::guard::{
    validate_mod_target_path, validate_path, ModFolderIdentityProof, ValidatedPath,
};
use crate::shared::errors::AppError;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::{Manager, State};

struct ModsRootMutationOutput<T> {
    value: T,
    echo_paths: Vec<PathBuf>,
    should_reload: bool,
}

fn game_runtime_paths(
    config: &ConfigService,
    game_id: &str,
) -> (
    Option<PathBuf>,
    Option<crate::modules::games::api::domain::models::GameType>,
) {
    config.with_settings(|s| {
        s.games
            .iter()
            .find(|g| g.id == game_id)
            .map(|g| (Some(g.instance_path.clone()), Some(g.game_type)))
            .unwrap_or((None, None))
    })
}

#[allow(clippy::too_many_arguments)]
async fn run_exempt_suppressed_mods_root_mutation<T, W>(
    app: &tauri::AppHandle,
    config: &ConfigService,
    pool: &sqlx::SqlitePool,
    op_lock: &MutationCoordinator,
    watcher: &WatcherState,
    game_id: &str,
    work: W,
) -> Result<T, AppError>
where
    T: Send + 'static,
    W: FnOnce(&Path) -> Result<ModsRootMutationOutput<T>, AppError> + Send + 'static,
{
    let mods_path = config.require_mods_root(game_id)?;
    crate::modules::reconciliation::api::disk_reconcile::emit::ensure_mutation_preflight_for_paths(
        app, pool, game_id, None,
    )
    .await?;
    let lock = op_lock
        .acquire_exempt(MutationExemption::PreviewFile)
        .await?;
    crate::modules::reconciliation::api::disk_reconcile::emit::ensure_initial_recovery_allows_mutation(
        app, game_id,
    )?;
    let session = watcher.current_session_for_root(&mods_path);
    let guard = watcher.suppressor.suppress_paths([mods_path.as_path()]);
    let mods_path_owned = mods_path.clone();
    let output =
        join_blocking_io(tokio::task::spawn_blocking(move || work(&mods_path_owned)).await)?;
    if let Some(session) = session.as_ref() {
        if !output.echo_paths.is_empty() {
            watcher
                .suppressor
                .commit_scoped_echoes(session, &output.echo_paths);
        }
    }
    drop(guard);
    drop(lock);
    if output.should_reload {
        crate::modules::automation::api::hotkeys::deferred_reload::mark_pending_reload_if_enabled(
            app, game_id,
        );
    }
    Ok(output.value)
}

pub(super) async fn run_serialized_user_ini_op<T, W>(
    op_lock: &MutationCoordinator,
    work: W,
) -> Result<T, AppError>
where
    T: Send + 'static,
    W: FnOnce() -> Result<T, AppError> + Send + 'static,
{
    let lock = op_lock
        .acquire_exempt(MutationExemption::PreviewFile)
        .await?;
    let result = join_blocking_io(tokio::task::spawn_blocking(work).await);
    drop(lock);
    result
}

#[specta::specta]
#[tauri::command]
pub async fn get_mod_preferences(
    config: State<'_, ConfigService>,
    game_id: String,
    folder_path: String,
) -> Result<crate::modules::library::application::ini::mod_preferences::ModPreferencesDto, AppError>
{
    let mods_path = config.require_mods_root(&game_id)?;
    let instance_path = config.with_settings(|s| {
        s.games
            .iter()
            .find(|g| g.id == game_id)
            .map(|g| g.instance_path.clone())
    });
    let mod_root = validate_path(&config, &game_id, &folder_path)?;
    tokio::task::spawn_blocking(move || {
        crate::modules::library::application::ini::mod_preferences::inspect_mod_preferences(
            instance_path.as_deref(),
            &mods_path,
            mod_root.as_ref(),
        )
    })
    .await
    .map_err(|error| AppError::Io(error.to_string()))?
}

#[specta::specta]
#[tauri::command]
pub async fn update_mod_preferences(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
    folder_path: String,
    entries: Vec<
        crate::modules::library::application::ini::mod_preferences::ModPreferenceUpdateEntry,
    >,
) -> Result<u32, AppError> {
    let mods_path = config.require_mods_root(&game_id)?;
    let instance_path = config.require_game(&game_id, |g| g.instance_path.clone())?;
    let mod_root = validate_mod_target_path(&config, &game_id, &folder_path)?;
    let updated = run_serialized_user_ini_op(&op_lock, move || {
        crate::modules::library::application::ini::mod_preferences::apply_mod_preference_updates(
            &instance_path,
            &mods_path,
            mod_root.as_ref(),
            &entries,
        )
    })
    .await?;
    crate::modules::automation::api::hotkeys::deferred_reload::mark_pending_reload_if_enabled(
        &app, &game_id,
    );
    Ok(updated as u32)
}

async fn record_ini_pref_history(
    pool: &sqlx::SqlitePool,
    game_id: String,
    action_kind: &str,
    summary_text: String,
    target_path: Option<String>,
    summary_params_json: serde_json::Value,
) {
    let mut record = crate::modules::history::api::NewHistoryRecord::info_only(
        game_id,
        crate::modules::history::api::HistoryCategory::Tooling,
        action_kind,
        summary_text,
    )
    .with_params(summary_params_json.to_string());
    if let Some(p) = target_path {
        record = record.with_step(crate::modules::history::api::NewHistoryStep::tool(
            "ini",
            None,
            Some(p),
        ));
    }
    let _ = crate::modules::history::api::record_best_effort(pool, record).await;
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn reset_mod_user_ini_vars_cmd(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    pool: State<'_, sqlx::SqlitePool>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    folder_path: String,
) -> Result<u32, AppError> {
    let mods_path = config.require_mods_root(&game_id)?;
    let (instance_path, game_exe) = config.require_game(&game_id, |g| {
        (
            g.instance_path.clone(),
            crate::modules::games::api::executable_profiles::resolve_process_executable(
                g.game_type,
                g.game_exe.as_deref(),
            ),
        )
    })?;
    let mod_root = validate_mod_target_path(&config, &game_id, &folder_path)?;
    let settings_snapshot = config.get_settings();
    let game_running =
        crate::modules::system::api::game_detector::is_game_running(game_exe.as_deref());
    let removed = if game_running {
        let folder_proof = ModFolderIdentityProof::capture(&config, &mod_root)?;
        let mod_root_str = mod_root.to_string_lossy().to_string();
        let preflight_paths = [mod_root_str.clone()];
        crate::modules::reconciliation::api::disk_reconcile::emit::ensure_mutation_preflight_for_paths(
            &app,
            pool.inner(),
            &game_id,
            Some(&preflight_paths),
        )
        .await?;
        let disk_reconcile_state = app.state::<
            crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
        >();
        let game_guard = disk_reconcile_state.game_lock(&game_id).lock_owned().await;
        let op_guard = op_lock
            .acquire_exempt(MutationExemption::PreviewFile)
            .await?;
        disk_reconcile_state.ensure_core_ready_for_mutation(&game_id)?;
        folder_proof.validate(&config)?;
        let temp_path =
            crate::modules::library::application::ini::persist_stash::live_reload_temp_path(
                mod_root.as_ref(),
            )?;
        let temp_path_str = temp_path.to_string_lossy().to_string();
        let session = watcher.current_session_for_root(&mods_path);
        let guard = watcher
            .suppressor
            .suppress_paths([mod_root.as_ref(), temp_path.as_path()]);
        let did_rename = Arc::new(AtomicBool::new(false));
        let did_rename_worker = Arc::clone(&did_rename);
        let mod_root_path = mod_root.as_ref().to_path_buf();
        let strip_result = join_blocking_io(
            tokio::task::spawn_blocking(move || {
                let strip = || {
                    crate::modules::library::application::ini::mod_preferences::reset_preferences_to_defaults(
                        &instance_path,
                        &mods_path,
                        &mod_root_path,
                    )
                };
                crate::modules::library::application::ini::persist_stash::clear_mod_vars_live_reload_rename(
                    &mod_root_path,
                    strip,
                    || {
                        did_rename_worker.store(true, Ordering::Release);
                        crate::modules::automation::api::hotkeys::reload::trigger_reload_config(
                            &settings_snapshot,
                        )
                        .map(|_| ())
                    },
                )
            })
            .await,
        );
        if did_rename.load(Ordering::Acquire) {
            if let Some(session) = session.as_ref() {
                watcher
                    .suppressor
                    .commit_scoped_echoes(session, [&mod_root_str, &temp_path_str]);
            }
            drop(guard);
            let mutation_lease =
                crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskMutationLease::from_exempt_guard(
                    game_guard,
                    op_guard,
                );
            let settlement = crate::modules::reconciliation::api::disk_reconcile::emit::settle_committed_reconcile(
                crate::modules::reconciliation::api::disk_reconcile::emit::run_internal_disk_reconcile_with_path_hints_under_lease(
                    &app,
                    pool.inner(),
                    &game_id,
                    vec![mod_root_str, temp_path_str],
                    Vec::new(),
                    &mutation_lease,
                )
                .await,
            );
            drop(mutation_lease);
            if let Some(warning) = settlement.sync_warning {
                log::warn!("Post-reset reconcile warning for '{game_id}': {warning:?}");
            }
        } else {
            drop(guard);
            drop(op_guard);
            drop(game_guard);
        }
        strip_result?
    } else {
        run_serialized_user_ini_op(&op_lock, move || {
            crate::modules::library::application::ini::mod_preferences::reset_preferences_to_defaults(
                &instance_path,
                &mods_path,
                mod_root.as_ref(),
            )
        })
        .await?
    };
    if !game_running {
        crate::modules::automation::api::hotkeys::deferred_reload::mark_pending_reload_if_enabled(
            &app, &game_id,
        );
    }
    if removed > 0 {
        record_ini_pref_history(
            pool.inner(),
            game_id,
            "ini-reset-vars",
            format!("Reset {removed} saved INI variable(s)"),
            Some(folder_path),
            serde_json::json!({ "removed": removed }),
        )
        .await;
    }
    Ok(removed as u32)
}

#[specta::specta]
#[tauri::command]
pub async fn purge_orphaned_user_ini_vars_cmd(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
) -> Result<u32, AppError> {
    let mods_path = config.require_mods_root(&game_id)?;
    let instance_path = config.require_game(&game_id, |g| g.instance_path.clone())?;
    let removed = run_serialized_user_ini_op(&op_lock, move || {
        crate::modules::library::application::ini::mod_preferences::purge_orphans(
            &instance_path,
            &mods_path,
        )
    })
    .await?;
    if removed > 0 {
        if let Some(pool) = tauri::Manager::try_state::<sqlx::SqlitePool>(&app) {
            record_ini_pref_history(
                pool.inner(),
                game_id,
                "ini-purge-orphans",
                format!("Purged {removed} orphaned user INI variable(s)"),
                None,
                serde_json::json!({ "removed": removed }),
            )
            .await;
        }
    }
    Ok(removed as u32)
}

#[specta::specta]
#[tauri::command]
pub async fn enable_mod_ini_persist_cmd(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    pool: State<'_, sqlx::SqlitePool>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    folder_path: String,
) -> Result<
    crate::modules::library::application::ini::mod_preferences::PersistUpgradeReportDto,
    AppError,
> {
    let importer_root = config
        .mods_root_for(&game_id)
        .and_then(|m| m.parent().map(std::path::Path::to_path_buf));
    let mod_root = validate_mod_target_path(&config, &game_id, &folder_path)?;
    let report = run_exempt_suppressed_folder_mutation(
        &app,
        &config,
        pool.inner(),
        &op_lock,
        &watcher,
        &game_id,
        &mod_root,
        MutationExemption::PreviewFile,
        || Ok(()),
        move |root| {
            let (value, mut echo_paths) =
                crate::modules::library::application::ini::mod_preferences::enable_mod_ini_persist(
                    root,
                )?;
            if crate::modules::library::application::ini::persist_stash::sync_existing_live_state_helper(
                importer_root.as_deref(),
                root,
            )? {
                echo_paths.push(
                    crate::modules::library::application::ini::persist_stash::live_helper_path(
                        root,
                    ),
                );
            }
            Ok(FolderMutationOutput { value, echo_paths })
        },
    )
    .await?;
    if report.updated_vars > 0 {
        crate::modules::automation::api::hotkeys::deferred_reload::mark_pending_reload_if_enabled(
            &app, &game_id,
        );
        record_ini_pref_history(
            pool.inner(),
            game_id,
            "ini-enable-persist",
            format!(
                "Enabled INI persistence ({} variable(s))",
                report.updated_vars
            ),
            Some(folder_path),
            serde_json::json!({ "updated_vars": report.updated_vars }),
        )
        .await;
    }
    Ok(report)
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn save_mod_preferences_to_ini_cmd(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    pool: State<'_, sqlx::SqlitePool>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    folder_path: String,
    entries: Vec<
        crate::modules::library::application::ini::mod_preferences::ModPreferenceUpdateEntry,
    >,
) -> Result<u32, AppError> {
    let mods_path = config.require_mods_root(&game_id)?;
    let instance_path = config.with_settings(|s| {
        s.games
            .iter()
            .find(|g| g.id == game_id)
            .map(|g| g.instance_path.clone())
    });
    let mod_root = validate_mod_target_path(&config, &game_id, &folder_path)?;
    let updated = run_exempt_suppressed_folder_mutation(
        &app,
        &config,
        pool.inner(),
        &op_lock,
        &watcher,
        &game_id,
        &mod_root,
        MutationExemption::PreviewFile,
        || Ok(()),
        move |root| {
            let (value, echo_paths) =
                crate::modules::library::application::ini::mod_preferences::save_mod_preferences_to_ini(
                    instance_path.as_deref(),
                    &mods_path,
                    root,
                    &entries,
                )?;
            Ok(FolderMutationOutput { value, echo_paths })
        },
    )
    .await?;
    if updated > 0 {
        crate::modules::automation::api::hotkeys::deferred_reload::mark_pending_reload_if_enabled(
            &app, &game_id,
        );
        record_ini_pref_history(
            pool.inner(),
            game_id,
            "ini-save-preferences",
            format!("Saved {updated} INI preference(s)"),
            Some(folder_path),
            serde_json::json!({ "updated": updated }),
        )
        .await;
    }
    Ok(updated)
}

#[specta::specta]
#[tauri::command]
pub async fn restore_mod_ini_orig_backups_cmd(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    pool: State<'_, sqlx::SqlitePool>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    folder_path: String,
) -> Result<u32, AppError> {
    let mod_root = validate_mod_target_path(&config, &game_id, &folder_path)?;
    let restored = run_exempt_suppressed_folder_mutation(
        &app,
        &config,
        pool.inner(),
        &op_lock,
        &watcher,
        &game_id,
        &mod_root,
        MutationExemption::PreviewFile,
        || Ok(()),
        |root| {
            let (value, echo_paths) =
                crate::modules::library::application::ini::mod_preferences::restore_mod_ini_orig_backups(
                    root,
                )?;
            Ok(FolderMutationOutput { value, echo_paths })
        },
    )
    .await?;
    if restored > 0 {
        crate::modules::automation::api::hotkeys::deferred_reload::mark_pending_reload_if_enabled(
            &app, &game_id,
        );
        record_ini_pref_history(
            pool.inner(),
            game_id,
            "ini-restore-orig",
            format!("Restored {restored} original INI backup(s)"),
            Some(folder_path),
            serde_json::json!({ "restored": restored }),
        )
        .await;
    }
    Ok(restored)
}

#[specta::specta]
#[tauri::command]
pub async fn scan_unpersisted_game_mods_cmd(
    config: State<'_, ConfigService>,
    game_id: String,
) -> Result<
    crate::modules::library::application::ini::mod_preferences::BulkPersistReportDto,
    AppError,
> {
    let mods_path = config.require_mods_root(&game_id)?;
    tokio::task::spawn_blocking(move || {
        crate::modules::library::application::ini::mod_preferences::scan_unpersisted_game_mods(
            &mods_path,
        )
    })
    .await
    .map_err(|error| AppError::Io(error.to_string()))?
}

#[specta::specta]
#[tauri::command]
pub async fn enable_all_mods_persist_cmd(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    pool: State<'_, sqlx::SqlitePool>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
) -> Result<
    crate::modules::library::application::ini::mod_preferences::BulkPersistReportDto,
    AppError,
> {
    let report = run_exempt_suppressed_mods_root_mutation(
        &app,
        &config,
        pool.inner(),
        &op_lock,
        &watcher,
        &game_id,
        |mods_path| {
            let (report, echo_paths) =
                crate::modules::library::application::ini::mod_preferences::enable_all_mods_persist(
                    mods_path,
                )?;
            Ok(ModsRootMutationOutput {
                should_reload: report.updated_vars > 0,
                value: report,
                echo_paths,
            })
        },
    )
    .await?;
    if report.updated_vars > 0 {
        record_ini_pref_history(
            pool.inner(),
            game_id,
            "ini-enable-persist-all",
            format!(
                "Enabled INI persistence across mods ({} var(s))",
                report.updated_vars
            ),
            None,
            serde_json::json!({ "updated_vars": report.updated_vars }),
        )
        .await;
    }
    Ok(report)
}

async fn resolve_optional_collection_roots(
    pool: &sqlx::SqlitePool,
    config: &ConfigService,
    game_id: &str,
    collection_id: Option<&str>,
) -> Result<Option<Vec<PathBuf>>, AppError> {
    let Some(cid) = collection_id.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let roots = crate::modules::collections::api::collection::resolve_collection_member_roots(
        pool, config, game_id, cid,
    )
    .await?;
    Ok(Some(roots))
}

fn detect_game_text_namespace(
    instance_path: Option<&Path>,
    mods_path: &Path,
    game_type: Option<crate::modules::games::api::domain::models::GameType>,
) -> Option<String> {
    match (instance_path, game_type) {
        (Some(inst), Some(gt)) if !inst.as_os_str().is_empty() => {
            crate::modules::system::api::app::post_apply::detect_text_renderer_namespace(
                inst, mods_path, gt,
            )
        }
        _ => None,
    }
}

#[specta::specta]
#[tauri::command]
pub async fn scan_active_mods_save_diff_cmd(
    config: State<'_, ConfigService>,
    pool: State<'_, sqlx::SqlitePool>,
    game_id: String,
    collection_id: Option<String>,
) -> Result<
    crate::modules::library::application::ini::mod_preferences::BulkSaveStateReportDto,
    AppError,
> {
    let mods_path = config.require_mods_root(&game_id)?;
    let (instance_path, _) = game_runtime_paths(&config, &game_id);
    let target_roots = resolve_optional_collection_roots(
        pool.inner(),
        &config,
        &game_id,
        collection_id.as_deref(),
    )
    .await?;
    tokio::task::spawn_blocking(move || {
        crate::modules::library::application::ini::mod_preferences::scan_active_mods_save_diff_for_roots(
            instance_path.as_deref(),
            &mods_path,
            target_roots.as_deref(),
        )
    })
    .await
    .map_err(|error| AppError::Io(error.to_string()))?
}

#[specta::specta]
#[tauri::command]
pub async fn save_all_active_mods_preferences_cmd(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    pool: State<'_, sqlx::SqlitePool>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    collection_id: Option<String>,
) -> Result<
    crate::modules::library::application::ini::mod_preferences::BulkSaveStateReportDto,
    AppError,
> {
    let (instance_path, _) = game_runtime_paths(&config, &game_id);
    let target_roots = resolve_optional_collection_roots(
        pool.inner(),
        &config,
        &game_id,
        collection_id.as_deref(),
    )
    .await?;
    let report = run_exempt_suppressed_mods_root_mutation(
        &app,
        &config,
        pool.inner(),
        &op_lock,
        &watcher,
        &game_id,
        move |mods_path| {
            let (report, echo_paths) =
                crate::modules::library::application::ini::mod_preferences::save_all_active_mods_preferences_for_roots(
                    instance_path.as_deref(),
                    mods_path,
                    target_roots.as_deref(),
                )?;
            Ok(ModsRootMutationOutput {
                should_reload: report.updated_vars > 0,
                value: report,
                echo_paths,
            })
        },
    )
    .await?;
    if report.updated_vars > 0 {
        record_ini_pref_history(
            pool.inner(),
            game_id,
            "ini-save-preferences-all",
            format!(
                "Saved preferences across active mods ({} var(s))",
                report.updated_vars
            ),
            None,
            serde_json::json!({
                "updated_vars": report.updated_vars,
                "collection_id": collection_id,
            }),
        )
        .await;
    }
    Ok(report)
}

async fn resolve_swaplock_scope(
    pool: &sqlx::SqlitePool,
    config: &ConfigService,
    game_id: &str,
    folder_path: Option<&str>,
    collection_id: Option<&str>,
) -> Result<(Option<ValidatedPath>, Option<Vec<PathBuf>>), AppError> {
    let mod_root = folder_path
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| validate_mod_target_path(config, game_id, p))
        .transpose()?;
    let target_roots = if mod_root.is_none() {
        resolve_optional_collection_roots(pool, config, game_id, collection_id).await?
    } else {
        None
    };
    Ok((mod_root, target_roots))
}

#[specta::specta]
#[tauri::command]
pub async fn get_swaplock_status_cmd(
    config: State<'_, ConfigService>,
    pool: State<'_, sqlx::SqlitePool>,
    game_id: String,
    folder_path: Option<String>,
    collection_id: Option<String>,
) -> Result<crate::modules::library::application::ini::swaplock::SwapLockStatusDto, AppError> {
    let mods_path = config.require_mods_root(&game_id)?;
    let (instance_path, game_type) = game_runtime_paths(&config, &game_id);
    let (mod_root, target_roots) = resolve_swaplock_scope(
        pool.inner(),
        &config,
        &game_id,
        folder_path.as_deref(),
        collection_id.as_deref(),
    )
    .await?;
    tokio::task::spawn_blocking(move || {
        let text_namespace =
            detect_game_text_namespace(instance_path.as_deref(), &mods_path, game_type);
        crate::modules::library::application::ini::swaplock::inspect_swaplock_status_for_scope(
            &mods_path,
            mod_root.as_deref(),
            target_roots.as_deref(),
            text_namespace.as_deref(),
        )
    })
    .await
    .map_err(|error| AppError::Io(error.to_string()))?
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn apply_swaplock_cmd(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    pool: State<'_, sqlx::SqlitePool>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    folder_path: Option<String>,
    collection_id: Option<String>,
    input: crate::modules::library::application::ini::swaplock::SwapLockApplyInput,
) -> Result<crate::modules::library::application::ini::swaplock::SwapLockReportDto, AppError> {
    let (instance_path, game_type) = game_runtime_paths(&config, &game_id);
    let (mod_root, target_roots) = resolve_swaplock_scope(
        pool.inner(),
        &config,
        &game_id,
        folder_path.as_deref(),
        collection_id.as_deref(),
    )
    .await?;
    let report = run_exempt_suppressed_mods_root_mutation(
        &app,
        &config,
        pool.inner(),
        &op_lock,
        &watcher,
        &game_id,
        move |mods_path| {
            let text_namespace =
                detect_game_text_namespace(instance_path.as_deref(), mods_path, game_type);
            let (report, echo_paths) =
                crate::modules::library::application::ini::swaplock::apply_swaplock_for_scope(
                    mods_path,
                    mod_root.as_deref(),
                    target_roots.as_deref(),
                    &input,
                    text_namespace.as_deref(),
                )?;
            Ok(ModsRootMutationOutput {
                should_reload: report.processed_sections > 0 || report.helper_written,
                value: report,
                echo_paths,
            })
        },
    )
    .await?;
    if report.processed_sections > 0 || report.helper_written {
        record_ini_pref_history(
            pool.inner(),
            game_id,
            "swaplock-apply",
            format!(
                "Applied SwapLock ({} section(s))",
                report.processed_sections
            ),
            folder_path,
            serde_json::json!({
                "processed_sections": report.processed_sections,
                "collection_id": collection_id,
            }),
        )
        .await;
    }
    Ok(report)
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn unlock_swaplock_cmd(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    pool: State<'_, sqlx::SqlitePool>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    folder_path: Option<String>,
    collection_id: Option<String>,
) -> Result<crate::modules::library::application::ini::swaplock::SwapLockReportDto, AppError> {
    let (mod_root, target_roots) = resolve_swaplock_scope(
        pool.inner(),
        &config,
        &game_id,
        folder_path.as_deref(),
        collection_id.as_deref(),
    )
    .await?;
    let report = run_exempt_suppressed_mods_root_mutation(
        &app,
        &config,
        pool.inner(),
        &op_lock,
        &watcher,
        &game_id,
        move |mods_path| {
            let (report, echo_paths) =
                crate::modules::library::application::ini::swaplock::unlock_swaplock_for_scope(
                    mods_path,
                    mod_root.as_deref(),
                    target_roots.as_deref(),
                )?;
            Ok(ModsRootMutationOutput {
                should_reload: report.unlocked_sections > 0 || report.helper_removed,
                value: report,
                echo_paths,
            })
        },
    )
    .await?;
    if report.unlocked_sections > 0 || report.helper_removed {
        record_ini_pref_history(
            pool.inner(),
            game_id,
            "swaplock-unlock",
            format!(
                "Unlocked SwapLock ({} section(s))",
                report.unlocked_sections
            ),
            folder_path,
            serde_json::json!({
                "unlocked_sections": report.unlocked_sections,
                "collection_id": collection_id,
            }),
        )
        .await;
    }
    Ok(report)
}
