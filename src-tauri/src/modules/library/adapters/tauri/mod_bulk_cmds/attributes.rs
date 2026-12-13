use super::*;

enum BulkMetadataOp {
    UpdateInfo(Box<info_json::ModInfoUpdate>),
    SetSafety(bool),
    ToggleFavorite(bool),
    Pin(bool),
}

#[allow(clippy::too_many_arguments)]
async fn run_bulk_metadata_mutation(
    app: &AppHandle,
    config: &ConfigService,
    pool: &sqlx::SqlitePool,
    watcher: &WatcherState,
    disk_reconcile: &crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState,
    op_lock: &MutationCoordinator,
    game_id: &str,
    paths: &[String],
    expected_identities: Option<&[(String, String)]>,
    op: BulkMetadataOp,
) -> Result<bulk::BulkResult, AppError> {
    validate_bulk_size(paths)?;
    if let BulkMetadataOp::UpdateInfo(ref update) = op {
        if update.is_safe.is_some() {
            return Err(AppError::Validation(
                "Safety changes must use bulk_set_mod_safety".to_string(),
            ));
        }
    }
    if let BulkMetadataOp::SetSafety(true) = op {
        if config.get_settings().safety.runtime_safe_mode_for(game_id) {
            return Err(AppError::Validation(
                "Cannot mark mods as safe while Safe Mode is active".to_string(),
            ));
        }
    }
    let validated = crate::platform::fs::guard::validate_paths(config, game_id, paths)?;
    crate::modules::reconciliation::application::disk_reconcile::emit::ensure_mutation_preflight_for_paths(
        app,
        pool,
        game_id,
        Some(paths),
    )
    .await?;

    let game_guard =
        acquire_snapshot_game_guard(disk_reconcile, game_id, expected_identities).await?;
    let lock = op_lock
        .acquire_exempt(crate::modules::mutation::coordinator::MutationExemption::LibraryMetadata)
        .await?;

    let mut result = match op {
        BulkMetadataOp::UpdateInfo(update) => {
            let _suppression = watcher
                .suppressor
                .suppress_paths(validated.iter().map(AsRef::<std::path::Path>::as_ref));
            bulk::bulk_update_info(&validated, *update).await?
        }
        BulkMetadataOp::SetSafety(safe) => {
            let resolved = bulk::resolve_safety_targets(pool, game_id, &validated).await?;
            let _suppression = watcher.suppressor.suppress_paths(
                resolved
                    .targets
                    .iter()
                    .map(|target| std::path::Path::new(&target.disk_path)),
            );
            bulk::bulk_set_safety(pool, game_id, resolved, safe).await?
        }
        BulkMetadataOp::ToggleFavorite(favorite) => {
            let _suppression = watcher
                .suppressor
                .suppress_paths(validated.iter().map(AsRef::<std::path::Path>::as_ref));
            bulk::bulk_toggle_favorite(pool, game_id.to_string(), &validated, favorite).await?
        }
        BulkMetadataOp::Pin(pin) => {
            let _suppression = watcher
                .suppressor
                .suppress_paths(validated.iter().map(AsRef::<std::path::Path>::as_ref));
            bulk::bulk_pin(pool, game_id.to_string(), &validated, pin).await?
        }
    };

    drop(lock);
    drop(game_guard);

    if !result.success.is_empty() {
        let settlement = crate::modules::reconciliation::application::disk_reconcile::emit::settle_committed_reconcile(
            crate::modules::reconciliation::application::disk_reconcile::emit::run_internal_disk_reconcile(
                app,
                pool,
                game_id,
                result.success.clone(),
            )
            .await,
        );
        apply_committed_reconcile(&mut result, settlement);
    }
    Ok(result)
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn bulk_update_info_from_snapshot(
    app: AppHandle,
    config: State<'_, ConfigService>,
    pool: State<'_, sqlx::SqlitePool>,
    watcher: State<'_, WatcherState>,
    disk_reconcile: State<'_, crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState>,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
    paths: Vec<String>,
    update: info_json::ModInfoUpdate,
    expected_identities: Vec<(String, String)>,
) -> Result<bulk::BulkResult, AppError> {
    run_bulk_metadata_mutation(
        &app,
        &config,
        pool.inner(),
        &watcher,
        disk_reconcile.inner(),
        &op_lock,
        &game_id,
        &paths,
        Some(&expected_identities),
        BulkMetadataOp::UpdateInfo(Box::new(update)),
    )
    .await
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)] // Tauri boundary: injected states plus the bulk payload.
pub async fn bulk_set_mod_safety(
    app: AppHandle,
    config: State<'_, ConfigService>,
    pool: State<'_, sqlx::SqlitePool>,
    watcher: State<'_, WatcherState>,
    disk_reconcile: State<'_, crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState>,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
    paths: Vec<String>,
    safe: bool,
) -> Result<bulk::BulkResult, AppError> {
    run_bulk_metadata_mutation(
        &app,
        &config,
        pool.inner(),
        &watcher,
        disk_reconcile.inner(),
        &op_lock,
        &game_id,
        &paths,
        None,
        BulkMetadataOp::SetSafety(safe),
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn bulk_set_mod_safety_from_snapshot(
    app: AppHandle,
    config: State<'_, ConfigService>,
    pool: State<'_, sqlx::SqlitePool>,
    watcher: State<'_, WatcherState>,
    disk_reconcile: State<'_, crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState>,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
    paths: Vec<String>,
    safe: bool,
    expected_identities: Vec<(String, String)>,
) -> Result<bulk::BulkResult, AppError> {
    run_bulk_metadata_mutation(
        &app,
        &config,
        pool.inner(),
        &watcher,
        disk_reconcile.inner(),
        &op_lock,
        &game_id,
        &paths,
        Some(&expected_identities),
        BulkMetadataOp::SetSafety(safe),
    )
    .await
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)] // Tauri boundary: injected states plus the bulk payload.
pub async fn bulk_toggle_favorite(
    app: AppHandle,
    config: State<'_, ConfigService>,
    pool: tauri::State<'_, sqlx::SqlitePool>,
    watcher: State<'_, WatcherState>,
    disk_reconcile: State<'_, crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState>,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
    folder_paths: Vec<String>,
    favorite: bool,
) -> Result<bulk::BulkResult, AppError> {
    run_bulk_metadata_mutation(
        &app,
        &config,
        pool.inner(),
        &watcher,
        disk_reconcile.inner(),
        &op_lock,
        &game_id,
        &folder_paths,
        None,
        BulkMetadataOp::ToggleFavorite(favorite),
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn bulk_toggle_favorite_from_snapshot(
    app: AppHandle,
    config: State<'_, ConfigService>,
    pool: tauri::State<'_, sqlx::SqlitePool>,
    watcher: State<'_, WatcherState>,
    disk_reconcile: State<'_, crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState>,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
    folder_paths: Vec<String>,
    favorite: bool,
    expected_identities: Vec<(String, String)>,
) -> Result<bulk::BulkResult, AppError> {
    run_bulk_metadata_mutation(
        &app,
        &config,
        pool.inner(),
        &watcher,
        disk_reconcile.inner(),
        &op_lock,
        &game_id,
        &folder_paths,
        Some(&expected_identities),
        BulkMetadataOp::ToggleFavorite(favorite),
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn bulk_pin_mods_from_snapshot(
    app: AppHandle,
    config: State<'_, ConfigService>,
    pool: tauri::State<'_, sqlx::SqlitePool>,
    watcher: State<'_, WatcherState>,
    disk_reconcile: State<'_, crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState>,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
    folder_paths: Vec<String>,
    pin: bool,
    expected_identities: Vec<(String, String)>,
) -> Result<bulk::BulkResult, AppError> {
    run_bulk_metadata_mutation(
        &app,
        &config,
        pool.inner(),
        &watcher,
        disk_reconcile.inner(),
        &op_lock,
        &game_id,
        &folder_paths,
        Some(&expected_identities),
        BulkMetadataOp::Pin(pin),
    )
    .await
}
