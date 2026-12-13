use crate::modules::library::application::mods::metadata;
use crate::modules::mutation::coordinator::MutationCoordinator;
use crate::modules::settings::application::config::ConfigService;
use crate::modules::workspace::application::scanner::watcher::WatcherState;
use crate::platform::fs::guard::validate_path;
use crate::shared::errors::AppError;
use tauri::Manager;

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)] // Tauri boundary: injected states plus the mutation payload.
pub async fn toggle_mod_safe(
    app: tauri::AppHandle,
    config: tauri::State<'_, ConfigService>,
    pool: tauri::State<'_, sqlx::SqlitePool>,
    watcher: tauri::State<'_, WatcherState>,
    op_lock: tauri::State<'_, MutationCoordinator>,
    game_id: String,
    folder_path: String,
    safe: bool,
) -> Result<
    crate::modules::reconciliation::application::disk_reconcile::types::CommittedMutationResult,
    AppError,
> {
    if safe && config.get_settings().safety.runtime_safe_mode_for(&game_id) {
        return Err(AppError::Validation(
            "Cannot mark mods as safe while Safe Mode is active".to_string(),
        ));
    }
    let diagnostics_enabled = config.get_settings().diagnostics.telemetry_enabled;
    let telemetry = app
        .state::<crate::modules::system::application::telemetry::TelemetryStore>()
        .inner()
        .capture();
    let started_at = std::time::Instant::now();
    let folder = validate_path(&config, &game_id, &folder_path)?;
    let source_proof = crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&folder)?;
    let root = config
        .mods_root_for(&game_id)
        .ok_or_else(|| AppError::NotFound("Game mods path not found".into()))?;
    let root_proof = crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&root)?;
    crate::modules::reconciliation::application::disk_reconcile::emit::ensure_initial_recovery_allows_mutation(
        &app,
        &game_id,
    )?;
    let lock = op_lock
        .acquire_exempt(crate::modules::mutation::coordinator::MutationExemption::LibraryMetadata)
        .await?;
    crate::modules::reconciliation::application::disk_reconcile::emit::ensure_initial_recovery_allows_mutation(&app, &game_id)?;
    root_proof.validate(
        &config
            .mods_root_for(&game_id)
            .ok_or_else(|| AppError::NotFound("Game mods path not found".into()))?,
    )?;
    source_proof.validate(&folder)?;
    root_proof.validate(&root)?;
    validate_path(&config, &game_id, &folder.to_string_lossy())?;
    let suppression = watcher.suppressor.suppress_paths([folder.as_ref()]);
    metadata::toggle_mod_safe(pool.inner(), &game_id, &folder, safe).await?;
    drop(suppression);
    drop(lock);
    let settlement = crate::modules::reconciliation::application::disk_reconcile::emit::settle_committed_reconcile(
        crate::modules::reconciliation::application::disk_reconcile::emit::run_internal_disk_reconcile(
            &app,
            pool.inner(),
            &game_id,
            vec![folder.join("info.json").to_string_lossy().to_string()],
        )
        .await,
    );
    let result =
        crate::modules::reconciliation::application::disk_reconcile::types::CommittedMutationResult {
            sync_warning: settlement.sync_warning,
        };
    if diagnostics_enabled {
        let event = crate::modules::system::application::telemetry::TelemetryEvent::new(
            crate::modules::system::application::telemetry::TelemetryOperation::Toggle,
            crate::modules::system::application::telemetry::TelemetryOutcome::Success,
            crate::modules::system::application::telemetry::TelemetryErrorCode::None,
        )
        .with_duration(started_at.elapsed());
        let _ = telemetry
            .record_rollup(env!("CARGO_PKG_VERSION"), event, chrono::Utc::now())
            .await;
    }
    Ok(result)
}
