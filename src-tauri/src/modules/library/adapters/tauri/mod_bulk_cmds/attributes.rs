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
    disk_reconcile: &crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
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
    if paths.is_empty() {
        return Ok(bulk::BulkResult::new(Vec::new(), Vec::new()));
    }
    let validated = crate::platform::fs::guard::validate_paths(config, game_id, paths)?;
    let info_paths: Vec<String> = validated
        .iter()
        .map(|path| {
            path.as_ref()
                .join("info.json")
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    crate::modules::reconciliation::api::disk_reconcile::emit::ensure_mutation_preflight_for_paths(
        app,
        pool,
        game_id,
        Some(&info_paths),
    )
    .await?;

    let game_guard =
        acquire_snapshot_game_guard(disk_reconcile, game_id, expected_identities).await?;
    let lock = op_lock
        .acquire_exempt(crate::modules::mutation::coordinator::MutationExemption::LibraryMetadata)
        .await?;

    let (history_action_kind, history_label) = match &op {
        BulkMetadataOp::UpdateInfo(_) => ("bulk-info-update", "Updated metadata"),
        BulkMetadataOp::SetSafety(true) => ("bulk-safety-safe", "Marked safe"),
        BulkMetadataOp::SetSafety(false) => ("bulk-safety-unsafe", "Marked unsafe"),
        BulkMetadataOp::ToggleFavorite(true) => ("bulk-favorite-add", "Favorited"),
        BulkMetadataOp::ToggleFavorite(false) => ("bulk-favorite-remove", "Unfavorited"),
        BulkMetadataOp::Pin(true) => ("bulk-pin", "Pinned"),
        BulkMetadataOp::Pin(false) => ("bulk-unpin", "Unpinned"),
    };
    let (_suppression, mut result) = match op {
        BulkMetadataOp::UpdateInfo(update) => {
            let suppression = watcher
                .suppressor
                .suppress_paths(validated.iter().map(AsRef::<std::path::Path>::as_ref));
            let res = bulk::bulk_update_info(&validated, *update).await?;
            (suppression, res)
        }
        BulkMetadataOp::SetSafety(safe) => {
            let resolved = bulk::resolve_safety_targets(pool, game_id, &validated).await?;
            if !safe && config.get_settings().safety.runtime_safe_mode_for(game_id) {
                let root_opt = config.mods_root_for(game_id);
                let root_str = root_opt.as_ref().map(|p| p.to_string_lossy());
                let keys: Vec<String> = resolved
                    .targets
                    .iter()
                    .map(|target| {
                        crate::shared::path_key::folder_path_key(
                            &target.disk_path,
                            root_str.as_deref(),
                        )
                    })
                    .collect();
                if crate::modules::library::adapters::sqlite::mods::any_enabled_mod_in_subtrees(
                    pool, game_id, &keys,
                )
                .await?
                {
                    return Err(AppError::Validation(
                        "Disable active mods before marking them unsafe while Safe Mode is active"
                            .to_string(),
                    ));
                }
            }
            let suppression = watcher.suppressor.suppress_paths(
                resolved
                    .targets
                    .iter()
                    .map(|target| std::path::Path::new(&target.disk_path)),
            );
            let res = bulk::bulk_set_safety(pool, game_id, resolved, safe).await?;
            (suppression, res)
        }
        BulkMetadataOp::ToggleFavorite(favorite) => {
            let suppression = watcher
                .suppressor
                .suppress_paths(validated.iter().map(AsRef::<std::path::Path>::as_ref));
            let res =
                bulk::bulk_toggle_favorite(pool, game_id.to_string(), &validated, favorite).await?;
            (suppression, res)
        }
        BulkMetadataOp::Pin(pin) => {
            let suppression = watcher
                .suppressor
                .suppress_paths(validated.iter().map(AsRef::<std::path::Path>::as_ref));
            let res = bulk::bulk_pin(pool, game_id.to_string(), &validated, pin).await?;
            (suppression, res)
        }
    };

    if !result.success.is_empty() {
        let info_echo_paths: Vec<String> = result
            .success
            .iter()
            .map(|path| {
                std::path::Path::new(path)
                    .join("info.json")
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        if let Some(session) = config
            .mods_root_for(game_id)
            .and_then(|root| watcher.current_session_for_root(&root))
        {
            watcher
                .suppressor
                .commit_scoped_echoes(&session, &info_echo_paths);
        }
        drop(_suppression);
        let mutation_lease =
            crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskMutationLease::from_exempt_guard(
                game_guard,
                lock,
            );
        let settlement = crate::modules::reconciliation::api::disk_reconcile::emit::settle_committed_reconcile(
            crate::modules::reconciliation::api::disk_reconcile::emit::run_internal_disk_reconcile_with_path_hints_under_lease(
                app,
                pool,
                game_id,
                info_echo_paths,
                Vec::new(),
                &mutation_lease,
            )
            .await,
        );
        drop(mutation_lease);
        apply_committed_reconcile(&mut result, settlement);
    } else {
        drop(_suppression);
        drop(lock);
        drop(game_guard);
    }
    if !result.success.is_empty() {
        let _ = crate::modules::history::api::record_best_effort(
            pool,
            crate::modules::history::api::NewHistoryRecord::info_only(
                game_id,
                crate::modules::history::api::HistoryCategory::Classification,
                history_action_kind,
                format!("{history_label} ({} mod(s))", result.success.len()),
            )
            .with_params(
                serde_json::json!({
                    "count": result.success.len(),
                    "failed": result.failures.len(),
                })
                .to_string(),
            ),
        )
        .await;
    }
    Ok(result)
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn bulk_update_info_from_snapshot(
    app: AppHandle,
    config: State<'_, ConfigService>,
    pool: State<'_, sqlx::SqlitePool>,
    watcher: State<'_, WatcherState>,
    disk_reconcile: State<
        '_,
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    >,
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
    disk_reconcile: State<
        '_,
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    >,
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
    disk_reconcile: State<
        '_,
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    >,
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
    disk_reconcile: State<
        '_,
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    >,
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
    disk_reconcile: State<
        '_,
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    >,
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
    disk_reconcile: State<
        '_,
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    >,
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
