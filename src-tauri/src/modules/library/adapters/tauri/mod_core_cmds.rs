use crate::modules::mutation::api::{FOLDER_CREATE_OPERATION_KIND, FOLDER_CREATE_STAGE_PREFIX};
use crate::modules::mutation::coordinator::MutationCoordinator;
use crate::modules::settings::application::config::ConfigService;
use crate::modules::workspace::application::scanner::watcher::WatcherState;
use crate::platform::fs::guard::{validate_mod_target_path, validate_path};
use crate::shared::errors::AppError;
use std::path::{Component, Path, PathBuf};
use tauri::State;
use uuid::Uuid;

pub use crate::modules::library::application::mods::core_ops::{standardize_prefix, RenameResult};

use crate::platform::fs::owned_folder_create::PreparedFolderCreate;

fn prepare_folder_create(
    parent: &Path,
    folder_name: &str,
) -> Result<PreparedFolderCreate, AppError> {
    crate::modules::library::application::mods::core_ops::validate_folder_name_component(
        folder_name,
    )?;
    if !parent.is_dir() {
        return Err(AppError::Validation(format!(
            "Folder parent is not a directory: {}",
            parent.display()
        )));
    }

    let duplicate =
        std::fs::read_dir(parent)?.try_fold(false, |found, entry| -> Result<bool, AppError> {
            if found {
                return Ok(true);
            }
            let entry = entry?;
            Ok(entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(folder_name))
        })?;
    if duplicate {
        return Err(AppError::Validation(format!(
            "A folder named '{folder_name}' already exists in this location"
        )));
    }

    let target = parent.join(folder_name);
    let stage = parent.join(format!(
        "{FOLDER_CREATE_STAGE_PREFIX}{}",
        Uuid::new_v4().simple()
    ));
    PreparedFolderCreate::new(stage, target)
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)] // Tauri command boundary keeps the IPC payload explicit.
pub async fn create_mod_folder(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    pool: State<'_, sqlx::SqlitePool>,
    watcher: State<'_, WatcherState>,
    disk_reconcile_state: State<
        '_,
        crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    op_lock: State<'_, MutationCoordinator>,
    parent_path: String,
    folder_name: String,
    game_id: String,
) -> Result<String, AppError> {
    let _admission = crate::modules::mutation::api::admit_immutable_mutation(
        &game_id,
        crate::modules::mutation::api::ImmutableMutationKind::StructuralMutation,
    )?;
    let parent = validate_path(&config, &game_id, &parent_path)?;
    if !parent.is_dir() {
        return Err(AppError::Validation(
            "Folder parent is not a directory".to_string(),
        ));
    }
    let root = config
        .mods_root_for(&game_id)
        .ok_or_else(|| AppError::NotFound("Game Mods root not configured".to_string()))?;
    let root_proof = crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&root)?;
    let canonical_root = root.canonicalize()?;
    let mut prepared = prepare_folder_create(&parent, &folder_name)?;
    prepared.namespace_proof = Some(
        crate::platform::fs::file_utils::FilesystemNamespaceProof::capture(
            &canonical_root,
            &[prepared.stage.clone(), prepared.target.clone()],
        )?,
    );
    let preflight_paths = [parent.to_string_lossy().to_string()];
    crate::modules::reconciliation::application::disk_reconcile::emit::ensure_mutation_preflight_for_paths(
        &app,
        pool.inner(),
        &game_id,
        Some(&preflight_paths),
    )
    .await?;

    let game_guard = disk_reconcile_state.game_lock(&game_id).lock_owned().await;
    disk_reconcile_state.ensure_core_ready_for_mutation(&game_id)?;
    let watcher_guard = watcher
        .suppressor
        .suppress_paths([&prepared.stage, &prepared.target]);
    let operation_guard = match op_lock
        .acquire_prepared_operation(|| {
            root_proof.validate(&root)?;
            root_proof.validate(&config.mods_root_for(&game_id).ok_or_else(|| {
                AppError::NotFound("Game Mods root not configured".to_string())
            })?)?;
            disk_reconcile_state.ensure_core_ready_for_mutation(&game_id)?;
            prepared.prepare()?;
            Ok(crate::modules::mutation::api::OperationPlan::new(
                FOLDER_CREATE_OPERATION_KIND,
                &game_id,
                vec![prepared.journal_step()?],
            )
            .with_source_epoch(root_proof.identity().to_string()))
        })
        .await
    {
        Ok(guard) => guard,
        Err(error) => {
            prepared.rollback()?;
            return Err(error);
        }
    };
    let mutation_lease = match crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskMutationLease::from_ready_durable_guard(
        disk_reconcile_state.inner(),
        &game_id,
        game_guard,
        operation_guard,
    ) {
        Ok(lease) => lease,
        Err(error) => {
            prepared.rollback()?;
            return Err(error);
        }
    };
    let promotion = config
        .mods_root_for(&game_id)
        .ok_or_else(|| AppError::NotFound("Game Mods root not configured".to_string()))
        .and_then(|current_root| root_proof.validate(&current_root))
        .and_then(|()| root_proof.validate(&root))
        .and_then(|()| prepared.promote());
    if let Err(error) = promotion {
        mutation_lease.begin_rollback()?;
        prepared.rollback()?;
        mutation_lease.mark_step_rolled_back(0)?;
        mutation_lease.finish_rollback()?;
        return Err(error);
    }
    mutation_lease.mark_step_applied(0)?;
    drop(watcher_guard);

    let changed_paths = vec![prepared.target.to_string_lossy().to_string()];
    let reconcile = crate::modules::reconciliation::application::disk_reconcile::emit::run_internal_disk_reconcile_with_path_hints_under_lease(
        &app,
        pool.inner(),
        &game_id,
        changed_paths.clone(),
        Vec::new(),
        &mutation_lease,
    )
    .await;
    let reconcile_error = match reconcile {
        Ok(result) if result.status.applied() => {
            mutation_lease.mark_db_committed()?;
            mutation_lease.commit()?;
            return Ok(prepared.target.to_string_lossy().to_string());
        }
        Ok(result) => AppError::Io(format!(
            "Folder create reconcile requires attention: {:?}",
            result.status
        )),
        Err(error) => error,
    };
    mutation_lease.begin_rollback()?;
    if let Err(rollback_error) = prepared.rollback() {
        let combined = format!("{reconcile_error}; folder rollback failed: {rollback_error}");
        mutation_lease.fail(combined.clone())?;
        return Err(AppError::Io(combined));
    }
    mutation_lease.mark_step_rolled_back(0)?;
    if let Err(rollback_reconcile_error) = crate::modules::reconciliation::application::disk_reconcile::emit::run_internal_disk_reconcile_with_path_hints_under_lease(
        &app,
        pool.inner(),
        &game_id,
        changed_paths,
        Vec::new(),
        &mutation_lease,
    )
    .await
    .and_then(crate::modules::reconciliation::application::disk_reconcile::emit::require_applied_reconcile)
    {
        let combined = format!(
            "{reconcile_error}; folder rollback reconcile failed: {rollback_reconcile_error}"
        );
        mutation_lease.fail(combined.clone())?;
        return Err(AppError::Io(combined));
    }
    mutation_lease.finish_rollback()?;
    Err(reconcile_error)
}

pub(crate) fn validate_explorer_dir_target(
    config: &ConfigService,
    game_id: &str,
    path: &str,
) -> Result<crate::platform::fs::guard::ValidatedPath, AppError> {
    let mods_root = config.mods_root_for(game_id).ok_or_else(|| {
        AppError::Validation(format!("Mods path not configured for game: {game_id}"))
    })?;
    let resolved_path = resolve_open_explorer_target(&mods_root, Path::new(path));
    let canonical_path = validate_path(config, game_id, &resolved_path.to_string_lossy())?;
    if !canonical_path.is_dir() {
        return Err(AppError::Validation(
            "Target path must be a directory".to_string(),
        ));
    }
    Ok(canonical_path)
}

#[specta::specta]
#[tauri::command]
pub async fn open_in_explorer(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    pool: State<'_, sqlx::SqlitePool>,
    game_id: String,
    path: String,
) -> Result<(), AppError> {
    let canonical_path = validate_explorer_dir_target(&config, &game_id, &path)?;
    ensure_path_can_be_opened(&app, pool.inner(), &game_id, &canonical_path).await?;
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(&*canonical_path)
            .spawn()
            .map_err(|e| AppError::Io(format!("Failed to open explorer: {}", e)))?;
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    Err(AppError::Io(
        "Open in explorer only supported on Windows".to_string(),
    ))
}

fn resolve_open_explorer_target(mods_root: &Path, requested: &Path) -> PathBuf {
    let absolute = if requested.is_absolute() {
        requested.to_path_buf()
    } else {
        mods_root.join(requested)
    };
    crate::modules::library::application::mods::core_ops::resolve_existing_runtime_variant(
        mods_root, &absolute, false,
    )
    .unwrap_or(absolute)
}

#[specta::specta]
#[tauri::command]
pub async fn open_ini_in_editor(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    pool: State<'_, sqlx::SqlitePool>,
    game_id: String,
    folder_path: String,
    file_name: String,
) -> Result<(), AppError> {
    let canonical_folder = validate_path(&config, &game_id, &folder_path)?;
    let canonical_ini = resolve_ini_editor_path(&canonical_folder, &file_name)?;
    ensure_path_can_be_opened(&app, pool.inner(), &game_id, &canonical_ini).await?;
    crate::platform::process::open_path(&canonical_ini)
}

fn resolve_ini_editor_path(folder: &Path, file_name: &str) -> Result<PathBuf, AppError> {
    if file_name.trim().is_empty() {
        return Err(AppError::Validation(
            "INI editor path must be a relative file path".to_string(),
        ));
    }

    let requested = Path::new(file_name);
    if requested.is_absolute()
        || requested
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err(AppError::Validation(
            "INI editor path must be a relative file path".to_string(),
        ));
    }
    if !requested
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("ini"))
    {
        return Err(AppError::Validation(
            "Only .ini files can be opened from the INI editor".to_string(),
        ));
    }

    let canonical_folder = folder.canonicalize()?;
    let canonical_ini = canonical_folder.join(requested).canonicalize()?;
    if !canonical_ini.is_file() {
        return Err(AppError::Validation(format!(
            "INI editor target is not a file: {}",
            canonical_ini.display()
        )));
    }

    if !canonical_ini.starts_with(&canonical_folder) {
        return Err(AppError::Security(
            "INI editor target escaped the selected mod folder".to_string(),
        ));
    }

    Ok(canonical_ini)
}

#[specta::specta]
#[tauri::command]
pub async fn reveal_object_in_explorer(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    pool: tauri::State<'_, sqlx::SqlitePool>,
    game_id: String,
    object_id: String,
    object_name: String,
) -> Result<String, AppError> {
    let mods_path =
        crate::modules::games::adapters::sqlite::game::get_mod_path(pool.inner(), &game_id)
            .await?
            .ok_or_else(|| AppError::NotFound("Game not found".to_string()))?;

    if let Some(path_str) =
        resolve_and_heal_db_path(pool.inner(), &object_id, Path::new(&mods_path)).await
    {
        let canonical = validate_path(&config, &game_id, &path_str)?;
        ensure_path_can_be_opened(&app, pool.inner(), &game_id, &canonical).await?;
        return open_explorer_select(&canonical.to_string_lossy());
    }

    let candidate_path = find_fallback_path(&mods_path, &object_name)?;
    let canonical = validate_path(&config, &game_id, &candidate_path)?;
    ensure_path_can_be_opened(&app, pool.inner(), &game_id, &canonical).await?;
    open_explorer_select(&canonical.to_string_lossy())
}

async fn ensure_path_can_be_opened(
    app: &tauri::AppHandle,
    _pool: &sqlx::SqlitePool,
    game_id: &str,
    path: &Path,
) -> Result<(), AppError> {
    crate::modules::reconciliation::application::disk_reconcile::emit::ensure_open_path_preflight(
        app, game_id, path,
    )
    .await
}

async fn resolve_and_heal_db_path(
    pool: &sqlx::SqlitePool,
    object_id: &str,
    mods_root: &Path,
) -> Option<String> {
    crate::modules::library::application::mods::stale_mod_service::resolve_mod_path_for_object(
        pool, object_id, mods_root,
    )
    .await
}

fn find_fallback_path(mods_path: &str, object_name: &str) -> Result<String, AppError> {
    let mods_dir = Path::new(mods_path);
    if !mods_dir.exists() || !mods_dir.is_dir() {
        return Err(AppError::Io(
            "Could not find any folder to reveal".to_string(),
        ));
    }

    let candidate = mods_dir.join(object_name);
    if candidate.exists() {
        return Ok(candidate.to_string_lossy().to_string());
    }

    let disabled_candidate = mods_dir.join(standardize_prefix(object_name, false));
    if disabled_candidate.exists() {
        return Ok(disabled_candidate.to_string_lossy().to_string());
    }

    Ok(mods_path.to_string())
}

fn open_explorer_select(path: &str) -> Result<String, AppError> {
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .args(["/select,", path])
            .spawn()
            .map_err(|e| AppError::Io(format!("Failed to open explorer: {}", e)))?;
        Ok(path.to_string())
    }
    #[cfg(not(target_os = "windows"))]
    Err(AppError::Io(
        "Reveal in explorer only supported on Windows".to_string(),
    ))
}

pub(crate) fn plan_rename_target_name(source_name: &str, new_name: &str) -> String {
    standardize_prefix(
        new_name,
        !crate::modules::workspace::domain::normalizer::is_disabled_folder(source_name),
    )
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)] // Tauri command boundary keeps the existing IPC payload stable.
pub async fn rename_mod_folder(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    pool: tauri::State<'_, sqlx::SqlitePool>,
    state: State<'_, WatcherState>,
    disk_reconcile_state: State<
        '_,
        crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    op_lock: State<'_, MutationCoordinator>,
    folder_path: String,
    new_name: String,
    game_id: String,
    recovery_id: Option<String>,
) -> Result<RenameResult, AppError> {
    let _admission = crate::modules::mutation::api::admit_immutable_mutation(
        &game_id,
        crate::modules::mutation::api::ImmutableMutationKind::StructuralMutation,
    )?;
    let folder = validate_mod_target_path(&config, &game_id, &folder_path)?;
    if let Some(recovery_id) = &recovery_id {
        crate::modules::system::api::validate_file_lock_recovery(recovery_id, &folder)?;
    }
    let source_proof = crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&folder)?;
    let root = config
        .mods_root_for(&game_id)
        .ok_or_else(|| AppError::NotFound("Game mods path not found".into()))?;
    let root_proof = crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&root)?;
    let preflight_paths = [folder.to_string_lossy().to_string()];
    crate::modules::reconciliation::application::disk_reconcile::emit::ensure_mutation_preflight_for_paths(
        &app,
        pool.inner(),
        &game_id,
        Some(&preflight_paths),
    )
    .await?;
    let source_name = folder
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| AppError::Validation("Mod folder has no valid UTF-8 name".to_string()))?;
    let target_name = plan_rename_target_name(source_name, &new_name);
    let target = folder.with_file_name(target_name);
    let game_guard = disk_reconcile_state.game_lock(&game_id).lock_owned().await;
    root_proof.validate(&root)?;
    root_proof.validate(
        &config
            .mods_root_for(&game_id)
            .ok_or_else(|| AppError::NotFound("Game mods path not found".into()))?,
    )?;
    source_proof.validate(&folder)?;
    disk_reconcile_state.ensure_core_ready_for_mutation(&game_id)?;
    let operation_guard = op_lock
        .acquire_operation(
            crate::modules::mutation::api::OperationPlan::new(
                "rename-mod-folder",
                game_id.clone(),
                vec![crate::modules::mutation::api::PlannedStep::rename(
                    0,
                    folder.to_path_buf(),
                    target.clone(),
                )
                .with_expected_identity(Some(source_proof.identity().to_string()))],
            )
            .with_source_epoch(root_proof.identity().to_string()),
        )
        .await?;
    let mutation_lease = crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskMutationLease::from_ready_durable_guard(
        disk_reconcile_state.inner(),
        &game_id,
        game_guard,
        operation_guard,
    )?;
    if let Err(error) = root_proof
        .validate(
            &config
                .mods_root_for(&game_id)
                .ok_or_else(|| AppError::NotFound("Game mods path not found".into()))?,
        )
        .and_then(|()| root_proof.validate(&root))
        .and_then(|()| source_proof.validate(&folder))
        .and_then(|()| match &recovery_id {
            Some(id) => crate::modules::system::api::validate_file_lock_recovery(id, &folder),
            None => Ok(()),
        })
    {
        mutation_lease.abort_unapplied()?;
        return Err(error);
    }
    let expected_echo_evidence = state.current_session_for_root(&root).map(|session| {
        state.suppressor.expect_rename_echoes(
            &game_id,
            &session,
            [crate::modules::workspace::application::scanner::watcher::ExpectedRenameEcho {
                old_path: folder.to_path_buf(),
                new_path: target.clone(),
                expected_identity: source_proof.identity().to_string(),
            }],
        )
    });
    let pre_rename_info_json = std::fs::read(folder.join("info.json")).ok();
    let mut result =
        match crate::modules::library::application::mods::core_ops::rename_mod_folder_inner_service(
            &config,
            pool.inner(),
            &state,
            mutation_lease.operation_guard(),
            &folder,
            new_name.clone(),
            &game_id,
        )
        .await
        {
            Ok(result) => result,
            Err(error) => {
                if let Some(evidence) = &expected_echo_evidence {
                    state.suppressor.discard_expected_rename_echoes(evidence);
                }
                mutation_lease.abort_unapplied()?;
                return Err(error);
            }
        };
    mutation_lease.mark_step_applied(0)?;

    let reconcile = match crate::modules::reconciliation::application::disk_reconcile::emit::run_internal_disk_reconcile_with_path_hints_under_lease(
        &app,
        pool.inner(),
        &game_id,
        vec![result.old_path.clone(), result.new_path.clone()],
        Vec::new(),
        &mutation_lease,
    )
    .await
    .and_then(crate::modules::reconciliation::application::disk_reconcile::emit::require_applied_reconcile)
    {
        Ok(reconcile) => {
            if let Some(evidence) = &expected_echo_evidence {
                state.suppressor.commit_expected_rename_echoes(evidence);
            }
            reconcile
        }
        Err(reconcile_error) => {
            if let Some(evidence) = &expected_echo_evidence {
                state.suppressor.discard_expected_rename_echoes(evidence);
            }
            mutation_lease.begin_rollback()?;
            let rollback_result = {
                let _suppression =
                    crate::modules::workspace::application::scanner::watcher::SuppressionGuard::new(
                        &state.suppressor,
                    );
                rollback_renamed_mod_folder(
                    std::path::PathBuf::from(&result.new_path),
                    std::path::PathBuf::from(&result.old_path),
                    root.clone(),
                    source_proof.clone(),
                    root_proof.clone(),
                    pre_rename_info_json,
                )
                .await
            };
            if let Err(rollback_error) = rollback_result {
                let combined =
                    format!("{reconcile_error}; rename rollback failed: {rollback_error}");
                mutation_lease.fail(combined.clone())?;
                return Err(AppError::Io(combined));
            }
            mutation_lease.mark_step_rolled_back(0)?;
            if let Err(rb_reconcile_error) = crate::modules::reconciliation::application::disk_reconcile::emit::run_internal_disk_reconcile_with_path_hints_under_lease(
                &app,
                pool.inner(),
                &game_id,
                vec![result.old_path.clone(), result.new_path.clone()],
                Vec::new(),
                &mutation_lease,
            )
            .await
            .and_then(crate::modules::reconciliation::application::disk_reconcile::emit::require_applied_reconcile)
            {
                let combined = format!(
                    "{reconcile_error}; rename rollback reconcile failed: {rb_reconcile_error}"
                );
                mutation_lease.fail(combined.clone())?;
                return Err(AppError::Io(combined));
            }
            mutation_lease.finish_rollback()?;
            return Err(reconcile_error);
        }
    };
    result.sync_warning = crate::modules::reconciliation::application::disk_reconcile::emit::settle_committed_reconcile(Ok(reconcile.clone())).sync_warning;
    result
        .collection_impact
        .merge(reconcile.collection_reference_impact);
    mutation_lease.mark_db_committed()?;
    mutation_lease.commit()?;

    Ok(result)
}

async fn rollback_renamed_mod_folder(
    new_path: std::path::PathBuf,
    old_path: std::path::PathBuf,
    mods_root: std::path::PathBuf,
    source_proof: crate::platform::fs::file_utils::FilesystemIdentityProof,
    root_proof: crate::platform::fs::file_utils::FilesystemIdentityProof,
    pre_rename_info_json: Option<Vec<u8>>,
) -> Result<(), AppError> {
    if !new_path.exists() {
        return Ok(());
    }
    let mut budget = crate::platform::fs::retry::RetryBudget::default();
    budget
        .run(|| {
            let new_path = new_path.clone();
            let old_path = old_path.clone();
            let mods_root = mods_root.clone();
            let source_proof = source_proof.clone();
            let root_proof = root_proof.clone();
            let pre_rename_info_json = pre_rename_info_json.clone();
            async move {
                tokio::task::spawn_blocking(move || {
                    root_proof
                        .validate(&mods_root)
                        .map_err(|error| std::io::Error::other(error.to_string()))?;
                    source_proof
                        .validate(&new_path)
                        .map_err(|error| std::io::Error::other(error.to_string()))?;
                    crate::platform::fs::rename::rename_no_replace(&new_path, &old_path)?;
                    if let Some(bytes) = pre_rename_info_json.as_deref() {
                        crate::platform::fs::atomic_file::atomic_write(
                            &old_path.join("info.json"),
                            bytes,
                        )
                        .map_err(|error| std::io::Error::other(error.to_string()))?;
                    }
                    Ok::<(), std::io::Error>(())
                })
                .await
                .map_err(crate::platform::fs::retry::blocking_error)?
            }
        })
        .await
        .map_err(AppError::from)
}

#[cfg(test)]
#[path = "tests/mod_core_cmds_tests.rs"]
mod tests;

#[cfg(all(test, windows))]
#[path = "tests/mod_folder_create_recovery_tests.rs"]
mod folder_create_recovery_tests;
