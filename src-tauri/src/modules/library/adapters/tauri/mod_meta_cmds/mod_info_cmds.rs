use crate::modules::library::application::mods::{info_json, metadata};
use crate::modules::mutation::coordinator::MutationCoordinator;
use crate::modules::settings::application::config::ConfigService;
use crate::modules::workspace::application::scanner::watcher::WatcherState;
use crate::platform::fs::guard::validate_path;
use crate::shared::errors::AppError;

pub(super) async fn object_absolute_path(
    pool: &sqlx::SqlitePool,
    game_id: &str,
    object_id: &str,
) -> Result<String, AppError> {
    let object =
        crate::modules::catalog::adapters::sqlite::object::get_game_object_by_id(pool, object_id)
            .await?
            .filter(|object| object.game_id == game_id)
            .ok_or_else(|| AppError::NotFound(format!("Object not found: {object_id}")))?;
    let mods_path = crate::modules::games::adapters::sqlite::game::get_mod_path(pool, game_id)
        .await?
        .ok_or_else(|| AppError::NotFound("Game mods path not found".to_string()))?;
    Ok(std::path::Path::new(&mods_path)
        .join(object.folder_path)
        .to_string_lossy()
        .to_string())
}

#[specta::specta]
#[tauri::command]
pub async fn read_mod_info(
    config: tauri::State<'_, ConfigService>,
    game_id: String,
    folder_path: String,
) -> Result<Option<info_json::ModInfo>, AppError> {
    let path = validate_path(&config, &game_id, &folder_path)?;
    Ok(info_json::read_info_json(&path)?)
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)] // Tauri boundary: injected states plus the mutation payload.
pub async fn update_mod_info(
    app: tauri::AppHandle,
    config: tauri::State<'_, ConfigService>,
    pool: tauri::State<'_, sqlx::SqlitePool>,
    state: tauri::State<'_, WatcherState>,
    op_lock: tauri::State<'_, MutationCoordinator>,
    game_id: String,
    folder_path: String,
    update: info_json::ModInfoUpdate,
) -> Result<info_json::ModInfo, AppError> {
    if update.is_safe.is_some() {
        return Err(AppError::Validation(
            "Safety changes must use toggle_mod_safe".to_string(),
        ));
    }
    let path = validate_path(&config, &game_id, &folder_path)?;
    let source_proof = crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&path)?;
    let root = config
        .mods_root_for(&game_id)
        .ok_or_else(|| AppError::NotFound("Game mods path not found".into()))?;
    let root_proof = crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&root)?;
    crate::modules::reconciliation::application::disk_reconcile::emit::ensure_initial_recovery_allows_mutation(
        &app,
        &game_id,
    )?;
    let info_path = path.join("info.json");
    let changed_path = info_path.to_string_lossy().to_string();
    let lock = op_lock
        .acquire_exempt(crate::modules::mutation::coordinator::MutationExemption::LibraryMetadata)
        .await?;
    crate::modules::reconciliation::application::disk_reconcile::emit::ensure_initial_recovery_allows_mutation(&app, &game_id)?;
    let guard = state.suppressor.suppress_paths([path.as_ref()]);
    root_proof.validate(
        &config
            .mods_root_for(&game_id)
            .ok_or_else(|| AppError::NotFound("Game mods path not found".into()))?,
    )?;
    source_proof.validate(&path)?;
    root_proof.validate(&root)?;
    validate_path(&config, &game_id, &path.to_string_lossy())?;
    let info = info_json::update_info_json(&path, &update)?;
    drop(guard);
    drop(lock);
    let reconcile = crate::modules::reconciliation::application::disk_reconcile::emit::run_internal_disk_reconcile(
        &app,
        pool.inner(),
        &game_id,
        vec![changed_path],
    )
    .await;
    let failure = match reconcile {
        Ok(result) if result.status.applied() => None,
        Ok(result) => Some(AppError::Io(result.error_message.unwrap_or_else(|| {
            format!(
                "Metadata reconcile was blocked with status {:?}",
                result.status
            )
        }))),
        Err(error) => Some(error),
    };
    if let Some(failure) = failure {
        return Err(AppError::Io(format!(
            "Metadata was saved on disk, but synchronization is pending: {failure}. Refresh to retry synchronization; do not repeat the edit."
        )));
    }

    Ok(info)
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)] // Tauri boundary: injected states plus the mutation payload.
pub async fn set_mod_category(
    app: tauri::AppHandle,
    config: tauri::State<'_, ConfigService>,
    pool: tauri::State<'_, sqlx::SqlitePool>,
    disk_reconcile_state: tauri::State<
        '_,
        crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    op_lock: tauri::State<'_, MutationCoordinator>,
    game_id: String,
    folder_path: String,
    category: String,
) -> Result<(), AppError> {
    let folder = validate_path(&config, &game_id, &folder_path)?;
    let preflight_paths = [folder.to_string_lossy().to_string()];
    crate::modules::reconciliation::application::disk_reconcile::emit::ensure_mutation_preflight_for_paths(
        &app,
        pool.inner(),
        &game_id,
        Some(&preflight_paths),
    )
    .await?;
    let game_lock = disk_reconcile_state.game_lock(&game_id);
    let game_guard = game_lock.lock().await;
    disk_reconcile_state.ensure_core_ready_for_mutation(&game_id)?;
    let operation_guard = op_lock
        .acquire_exempt(crate::modules::mutation::coordinator::MutationExemption::LibraryMetadata)
        .await?;
    metadata::set_mod_category(&pool, &game_id, &folder, &category).await?;
    drop(operation_guard);
    drop(game_guard);
    let runtime_effects = crate::modules::system::api::app::runtime_effects::settle_committed_runtime_effects(
        disk_reconcile_state.inner(),
        crate::modules::system::api::app::runtime_effects::RuntimeSideEffects {
            pool: &pool,
            config: &config,
            game_id: &game_id,
            collections_dirty: false,
            overlay_refresh: true,
            overlay_cause: crate::modules::system::api::app::post_apply::OverlaySyncCause::EffectiveModsChanged,
            overlay_roots: None,
        },
    )
    .await;
    if let Some(warning) = runtime_effects.warning {
        log::warn!("Metadata category update committed with pending runtime effects: {warning}");
    }

    Ok(())
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)] // Tauri boundary: injected states plus the mutation payload.
pub async fn set_object_mods_category(
    app: tauri::AppHandle,
    config: tauri::State<'_, ConfigService>,
    pool: tauri::State<'_, sqlx::SqlitePool>,
    disk_reconcile_state: tauri::State<
        '_,
        crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    op_lock: tauri::State<'_, MutationCoordinator>,
    game_id: String,
    object_id: String,
    category: String,
) -> Result<usize, AppError> {
    let preflight_paths = [object_absolute_path(pool.inner(), &game_id, &object_id).await?];
    crate::modules::reconciliation::application::disk_reconcile::emit::ensure_mutation_preflight_for_paths(
        &app,
        pool.inner(),
        &game_id,
        Some(&preflight_paths),
    )
    .await?;
    let game_lock = disk_reconcile_state.game_lock(&game_id);
    let game_guard = game_lock.lock().await;
    disk_reconcile_state.ensure_core_ready_for_mutation(&game_id)?;
    let operation_guard = op_lock
        .acquire_exempt(crate::modules::mutation::coordinator::MutationExemption::LibraryMetadata)
        .await?;
    let updated =
        crate::modules::catalog::application::objects::mutate::set_object_and_mods_category(
            pool.inner(),
            &game_id,
            &object_id,
            &category,
        )
        .await?;
    drop(operation_guard);
    drop(game_guard);

    let runtime_effects = crate::modules::system::api::app::runtime_effects::settle_committed_runtime_effects(
        disk_reconcile_state.inner(),
        crate::modules::system::api::app::runtime_effects::RuntimeSideEffects {
            pool: pool.inner(),
            config: &config,
            game_id: &game_id,
            collections_dirty: true,
            overlay_refresh: true,
            overlay_cause: crate::modules::system::api::app::post_apply::OverlaySyncCause::EffectiveModsChanged,
            overlay_roots: None,
        },
    )
    .await;
    if let Some(warning) = runtime_effects.warning {
        log::warn!("Object metadata update committed with pending runtime effects: {warning}");
    }

    Ok(updated)
}
