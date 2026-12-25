use crate::modules::library::application::ini::write::{
    list_ini_backups_for_file, restore_ini_backup_file, IniBackupEntry,
};
use crate::modules::library::application::mods::preview_ops::{
    read_mod_ini_documents_inner, resolve_ini_path, validate_ini_filename,
    write_mod_ini_locked_inner, IniDocumentEntry, IniLineUpdate,
};
use crate::modules::mutation::coordinator::{MutationCoordinator, MutationExemption};
use crate::modules::reconciliation::api::disk_reconcile::types::CommittedMutationResult;
use crate::modules::settings::api::config::ConfigService;
use crate::modules::workspace::api::scanner::watcher::WatcherState;
use crate::platform::fs::guard::{validate_mod_target_path, validate_path, ModFolderIdentityProof};
use crate::shared::errors::AppError;
use tauri::{Manager, State};

pub(crate) enum IniMutationOp {
    Write {
        file_name: String,
        expected_source_hash: String,
        line_updates: Vec<IniLineUpdate>,
    },
    Restore {
        generation: u32,
        expected_live_hash: Option<String>,
    },
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_settled_ini_mutation(
    app: &tauri::AppHandle,
    config: &ConfigService,
    pool: &sqlx::SqlitePool,
    op_lock: &MutationCoordinator,
    watcher: &WatcherState,
    game_id: &str,
    folder_path: &str,
    file_name: &str,
    op: IniMutationOp,
) -> Result<CommittedMutationResult, AppError> {
    run_settled_ini_mutation_with_hash(
        app,
        config,
        pool,
        op_lock,
        watcher,
        game_id,
        folder_path,
        file_name,
        op,
    )
    .await
    .map(|(res, _)| res)
}

#[allow(clippy::too_many_arguments)]
async fn run_settled_ini_mutation_with_hash(
    app: &tauri::AppHandle,
    config: &ConfigService,
    pool: &sqlx::SqlitePool,
    op_lock: &MutationCoordinator,
    watcher: &WatcherState,
    game_id: &str,
    folder_path: &str,
    file_name: &str,
    op: IniMutationOp,
) -> Result<(CommittedMutationResult, Option<String>), AppError> {
    validate_ini_filename(file_name)?;
    let mod_root = validate_mod_target_path(config, game_id, folder_path)?;
    let folder_proof = ModFolderIdentityProof::capture(config, &mod_root)?;
    let preflight_paths = [mod_root.to_string_lossy().to_string()];
    crate::modules::reconciliation::api::disk_reconcile::emit::ensure_mutation_preflight_for_paths(
        app,
        pool,
        game_id,
        Some(&preflight_paths),
    )
    .await?;
    let disk_reconcile_state = app.state::<
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    >();
    let game_guard = disk_reconcile_state.game_lock(game_id).lock_owned().await;
    let op_guard = op_lock
        .acquire_exempt(MutationExemption::PreviewFile)
        .await?;
    disk_reconcile_state.ensure_core_ready_for_mutation(game_id)?;
    folder_proof.validate(config)?;
    let ini_path = resolve_ini_path(&mod_root, file_name)?;
    let changed_path = ini_path.to_string_lossy().to_string();
    let session = config
        .mods_root_for(game_id)
        .and_then(|root| watcher.current_session_for_root(&root));
    let guard = watcher.suppressor.suppress_paths([mod_root.as_ref()]);
    let post_write_hash = match op {
        IniMutationOp::Write {
            file_name,
            expected_source_hash,
            line_updates,
        } => {
            write_mod_ini_locked_inner(
                op_guard.op_guard(),
                &mod_root,
                &file_name,
                &expected_source_hash,
                line_updates,
            )
            .await?;
            let target_ini = ini_path.clone();
            tokio::task::spawn_blocking(move || {
                let bytes = std::fs::read(&target_ini)?;
                Ok::<_, AppError>(
                    crate::modules::library::application::ini::encoding::source_fingerprint(&bytes),
                )
            })
            .await
            .map_err(|error| AppError::Io(error.to_string()))??
            .into()
        }
        IniMutationOp::Restore {
            generation,
            expected_live_hash,
        } => {
            let target_ini = ini_path.clone();
            tokio::task::spawn_blocking(move || {
                restore_ini_backup_file(
                    &target_ini,
                    generation as usize,
                    expected_live_hash.as_deref(),
                )
            })
            .await
            .map_err(|error| AppError::Io(error.to_string()))??;
            None
        }
    };
    if let Some(session) = session.as_ref() {
        watcher
            .suppressor
            .commit_scoped_echoes(session, [&changed_path]);
    }
    drop(guard);
    let mutation_lease =
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskMutationLease::from_exempt_guard(
            game_guard,
            op_guard,
        );
    let settlement = crate::modules::reconciliation::api::disk_reconcile::emit::settle_committed_reconcile(
        crate::modules::reconciliation::api::disk_reconcile::emit::run_internal_disk_reconcile_with_path_hints_under_lease(
            app,
            pool,
            game_id,
            vec![changed_path],
            Vec::new(),
            &mutation_lease,
        )
        .await,
    );
    drop(mutation_lease);
    Ok((
        CommittedMutationResult {
            sync_warning: settlement.sync_warning,
        },
        post_write_hash,
    ))
}

#[specta::specta]
#[tauri::command]
pub async fn read_mod_ini_documents(
    config: State<'_, ConfigService>,
    game_id: String,
    folder_path: String,
) -> Result<Vec<IniDocumentEntry>, AppError> {
    let mod_root = validate_path(&config, &game_id, &folder_path)?;
    tokio::task::spawn_blocking(move || read_mod_ini_documents_inner(&mod_root)).await?
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)] // Tauri command boundary keeps the existing IPC payload stable.
pub async fn write_mod_ini(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    pool: State<'_, sqlx::SqlitePool>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    folder_path: String,
    file_name: String,
    expected_source_hash: String,
    line_updates: Vec<IniLineUpdate>,
) -> Result<CommittedMutationResult, AppError> {
    let op = IniMutationOp::Write {
        file_name: file_name.clone(),
        expected_source_hash,
        line_updates,
    };
    let (res, post_write_hash) = run_settled_ini_mutation_with_hash(
        &app,
        &config,
        pool.inner(),
        &op_lock,
        &watcher,
        &game_id,
        &folder_path,
        &file_name,
        op,
    )
    .await?;
    if let Err(err) = crate::modules::history::api::supersede_prior_ini_write_history(
        pool.inner(),
        &game_id,
        &folder_path,
        &file_name,
    )
    .await
    {
        log::warn!("Failed to supersede prior write-mod-ini history rows: {err}");
    }
    let mut before_payload = serde_json::json!({
        "file_name": file_name,
        "generation": 0,
    });
    if let Some(hash) = post_write_hash {
        before_payload["expected_live_hash"] = serde_json::Value::String(hash);
    }
    let _ = crate::modules::history::api::record_best_effort(
        pool.inner(),
        crate::modules::history::api::NewHistoryRecord::undoable(
            game_id,
            crate::modules::history::api::HistoryCategory::Tooling,
            "write-mod-ini",
            format!("Edited INI file {file_name}"),
        )
        .with_params(serde_json::json!({ "file": file_name }).to_string())
        .with_delegated_rollback("restore_ini_backup")
        .with_step(
            crate::modules::history::api::NewHistoryStep::tool("ini", None, Some(folder_path))
                .with_before_json(Some(before_payload.to_string())),
        ),
    )
    .await;
    Ok(res)
}

#[specta::specta]
#[tauri::command]
pub async fn list_ini_backups(
    config: State<'_, ConfigService>,
    game_id: String,
    folder_path: String,
    file_name: String,
) -> Result<Vec<IniBackupEntry>, AppError> {
    validate_ini_filename(&file_name)?;
    let mod_root = validate_path(&config, &game_id, &folder_path)?;
    tokio::task::spawn_blocking(move || {
        let ini_path = resolve_ini_path(&mod_root, &file_name)?;
        list_ini_backups_for_file(&ini_path)
    })
    .await
    .map_err(|error| AppError::Io(error.to_string()))?
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn restore_ini_backup(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    pool: State<'_, sqlx::SqlitePool>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    folder_path: String,
    file_name: String,
    generation: u32,
    expected_live_hash: Option<String>,
) -> Result<CommittedMutationResult, AppError> {
    let res = run_settled_ini_mutation(
        &app,
        &config,
        pool.inner(),
        &op_lock,
        &watcher,
        &game_id,
        &folder_path,
        &file_name,
        IniMutationOp::Restore {
            generation,
            expected_live_hash,
        },
    )
    .await?;
    let _ = crate::modules::history::api::record_best_effort(
        pool.inner(),
        crate::modules::history::api::NewHistoryRecord::info_only(
            game_id,
            crate::modules::history::api::HistoryCategory::Backup,
            "restore-ini-backup",
            format!("Restored INI backup for {file_name}"),
        )
        .with_params(
            serde_json::json!({ "file": file_name, "generation": generation }).to_string(),
        ),
    )
    .await;
    Ok(res)
}

#[specta::specta]
#[tauri::command]
pub async fn analyze_mod_components_cmd(
    config: State<'_, ConfigService>,
    game_id: String,
    folder_path: String,
) -> Result<crate::modules::library::application::ini::components::ModComponentsAnalysis, AppError>
{
    let mod_root = validate_path(&config, &game_id, &folder_path)?;
    tokio::task::spawn_blocking(move || {
        crate::modules::library::application::ini::components::analyze_mod_components(&mod_root)
    })
    .await
    .map_err(|error| AppError::Io(error.to_string()))?
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn rekey_cycle_var_cmd(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    pool: State<'_, sqlx::SqlitePool>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    folder_path: String,
    var_name: String,
    key_input: String,
) -> Result<crate::modules::library::application::ini::rekey::RekeyCycleResult, AppError> {
    let mod_root = validate_mod_target_path(&config, &game_id, &folder_path)?;
    let var_for_work = var_name.clone();
    let key_for_work = key_input.clone();
    let result = super::run_exempt_suppressed_folder_mutation(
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
            let value = crate::modules::library::application::ini::rekey::rekey_cycle_var_in_mod(
                root,
                &var_for_work,
                &key_for_work,
            )?;
            let echo_paths = value
                .changed_files
                .iter()
                .map(|rel| root.join(rel))
                .collect();
            Ok(super::FolderMutationOutput { value, echo_paths })
        },
    )
    .await?;

    if !result.changed_files.is_empty() {
        let sync_root = config
            .mods_root_for(&game_id)
            .map(|root| {
                crate::shared::path_key::relative_to_root(&mod_root.to_string_lossy(), &root)
            })
            .unwrap_or_else(|| folder_path.clone());
        crate::modules::reconciliation::api::enqueue_runtime_sync_scoped(
            &app,
            pool.inner(),
            &game_id,
            crate::modules::reconciliation::api::RuntimeSyncCause::EffectiveModsChanged,
            crate::modules::reconciliation::api::runtime_sync_request_for_roots(&[sync_root]),
        );
        let _ = crate::modules::history::api::record_best_effort(
            pool.inner(),
            crate::modules::history::api::NewHistoryRecord::info_only(
                game_id,
                crate::modules::history::api::HistoryCategory::Tooling,
                "rekey-cycle-var",
                format!(
                    "Rebound {var_name} to {} ({} file(s))",
                    result.new_key,
                    result.changed_files.len()
                ),
            )
            .with_params(
                serde_json::json!({
                    "var": var_name,
                    "old_key": result.old_key,
                    "new_key": result.new_key,
                    "files": result.changed_files,
                })
                .to_string(),
            ),
        )
        .await;
    }

    Ok(result)
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn apply_keybind_scope_cmd(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    pool: State<'_, sqlx::SqlitePool>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    folder_path: String,
    options: crate::modules::library::application::ini::keybind_scope::SlotGuardOptions,
) -> Result<crate::modules::library::application::ini::keybind_scope::KeybindScopeModResult, AppError>
{
    let mod_root = validate_mod_target_path(&config, &game_id, &folder_path)?;
    let opts_for_work = options.clone();
    let result = super::run_exempt_suppressed_folder_mutation(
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
            let value =
                crate::modules::library::application::ini::keybind_scope::apply_keybind_scope_in_mod(
                    root,
                    &opts_for_work,
                )?;
            let echo_paths = value
                .changed_files
                .iter()
                .map(|rel| root.join(rel))
                .collect();
            Ok(super::FolderMutationOutput { value, echo_paths })
        },
    )
    .await?;

    if !result.changed_files.is_empty() {
        let sync_root = config
            .mods_root_for(&game_id)
            .map(|root| {
                crate::shared::path_key::relative_to_root(&mod_root.to_string_lossy(), &root)
            })
            .unwrap_or_else(|| folder_path.clone());
        crate::modules::reconciliation::api::enqueue_runtime_sync_scoped(
            &app,
            pool.inner(),
            &game_id,
            crate::modules::reconciliation::api::RuntimeSyncCause::EffectiveModsChanged,
            crate::modules::reconciliation::api::runtime_sync_request_for_roots(&[sync_root]),
        );
        let _ = crate::modules::history::api::record_best_effort(
            pool.inner(),
            crate::modules::history::api::NewHistoryRecord::info_only(
                game_id,
                crate::modules::history::api::HistoryCategory::Tooling,
                "apply-keybind-scope",
                format!(
                    "Applied keybind/$object_detected guard ({} file(s), {} key section(s))",
                    result.changed_files.len(),
                    result.scoped_key_sections
                ),
            )
            .with_params(
                serde_json::json!({
                    "inject_object_detected": options.inject_object_detected,
                    "scope_keybinds": options.scope_keybinds,
                    "slot_guard_expr": options.slot_guard_expr,
                    "files": result.changed_files,
                })
                .to_string(),
            ),
        )
        .await;
    }

    Ok(result)
}
