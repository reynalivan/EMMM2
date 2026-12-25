use crate::modules::library::application::mods::metadata;
use crate::modules::mutation::coordinator::MutationCoordinator;
use crate::modules::settings::api::config::ConfigService;
use crate::modules::workspace::api::scanner::watcher::WatcherState;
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
    crate::modules::reconciliation::api::disk_reconcile::types::CommittedMutationResult,
    AppError,
> {
    if safe && config.get_settings().safety.runtime_safe_mode_for(&game_id) {
        return Err(AppError::Validation(
            "Cannot mark mods as safe while Safe Mode is active".to_string(),
        ));
    }
    let folder = validate_path(&config, &game_id, &folder_path)?;
    if !safe && config.get_settings().safety.runtime_safe_mode_for(&game_id) {
        let root_opt = config.mods_root_for(&game_id);
        let target_key = crate::shared::path_key::folder_path_key(
            &folder.to_string_lossy(),
            root_opt.as_deref().and_then(|p| p.to_str()),
        );
        if crate::modules::library::adapters::sqlite::mods::any_enabled_mod_in_subtrees(
            pool.inner(),
            &game_id,
            std::slice::from_ref(&target_key),
        )
        .await?
        {
            return Err(AppError::Validation(
                "Disable active mods before marking them unsafe while Safe Mode is active"
                    .to_string(),
            ));
        }
    }
    let source_proof = crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&folder)?;
    let diagnostics_enabled = config.get_settings().diagnostics.telemetry_enabled;
    let telemetry = app
        .state::<crate::modules::system::api::telemetry::TelemetryStore>()
        .inner()
        .capture();
    let started_at = std::time::Instant::now();
    let root = config.require_mods_root(&game_id)?;
    let root_proof = crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&root)?;
    let info_path = folder.join("info.json");
    let changed_path = info_path.to_string_lossy().to_string();
    crate::modules::reconciliation::api::disk_reconcile::emit::ensure_mutation_preflight_for_paths(
        &app,
        pool.inner(),
        &game_id,
        Some(std::slice::from_ref(&changed_path)),
    )
    .await?;
    let disk_reconcile = app.state::<crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState>();
    let game_guard = disk_reconcile.game_lock(&game_id).lock_owned().await;
    let lock = op_lock
        .acquire_exempt(crate::modules::mutation::coordinator::MutationExemption::LibraryMetadata)
        .await?;
    disk_reconcile.ensure_core_ready_for_mutation(&game_id)?;
    root_proof.validate(&config.require_mods_root(&game_id)?)?;
    source_proof.validate(&folder)?;
    validate_path(&config, &game_id, &folder.to_string_lossy())?;
    let safe_mode_active = config.get_settings().safety.runtime_safe_mode_for(&game_id);
    if safe && safe_mode_active {
        return Err(AppError::Validation(
            "Cannot mark mods as safe while Safe Mode is active".to_string(),
        ));
    }
    if !safe && safe_mode_active {
        let locked_target_key =
            crate::shared::path_key::folder_path_key(&folder.to_string_lossy(), root.to_str());
        if crate::modules::library::adapters::sqlite::mods::any_enabled_mod_in_subtrees(
            pool.inner(),
            &game_id,
            std::slice::from_ref(&locked_target_key),
        )
        .await?
        {
            return Err(AppError::Validation(
                "Disable active mods before marking them unsafe while Safe Mode is active"
                    .to_string(),
            ));
        }
    }
    let folder_key_for_history =
        crate::shared::path_key::folder_path_key(&folder.to_string_lossy(), root.to_str());
    let before_safety_row: Option<(String, i64, String)> = sqlx::query_as(
        "SELECT id, is_safe, COALESCE(safety_source, 'manual') FROM mods WHERE game_id = ? AND folder_path_key = ? LIMIT 1",
    )
    .bind(&game_id)
    .bind(&folder_key_for_history)
    .fetch_optional(pool.inner())
    .await
    .ok()
    .flatten();
    let session = watcher.current_session_for_root(&root);
    let suppression = watcher.suppressor.suppress_paths([folder.as_ref()]);
    metadata::toggle_mod_safe(pool.inner(), &game_id, &folder, safe).await?;
    if let Some(session) = session.as_ref() {
        watcher
            .suppressor
            .commit_scoped_echoes(session, [&info_path]);
    }
    drop(suppression);
    let mutation_lease =
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskMutationLease::from_exempt_guard(
            game_guard,
            lock,
        );
    let settlement = crate::modules::reconciliation::api::disk_reconcile::emit::settle_committed_reconcile(
        crate::modules::reconciliation::api::disk_reconcile::emit::run_internal_disk_reconcile_with_path_hints_under_lease(
            &app,
            pool.inner(),
            &game_id,
            vec![changed_path],
            Vec::new(),
            &mutation_lease,
        )
        .await,
    );
    drop(mutation_lease);
    let result =
        crate::modules::reconciliation::api::disk_reconcile::types::CommittedMutationResult {
            sync_warning: settlement.sync_warning,
        };
    if diagnostics_enabled {
        let event = crate::modules::system::api::telemetry::TelemetryEvent::new(
            crate::modules::system::api::telemetry::TelemetryOperation::Toggle,
            crate::modules::system::api::telemetry::TelemetryOutcome::Success,
            crate::modules::system::api::telemetry::TelemetryErrorCode::None,
        )
        .with_duration(started_at.elapsed());
        let _ = telemetry
            .record_rollup(env!("CARGO_PKG_VERSION"), event, chrono::Utc::now())
            .await;
    }
    let history_record = if let Some((mod_id, prev_safe, prev_src)) = before_safety_row {
        let before_json = serde_json::json!({
            "mod_id": mod_id,
            "is_safe": prev_safe != 0,
            "safety_source": prev_src,
        })
        .to_string();
        let after_json = serde_json::json!({
            "mod_id": mod_id,
            "is_safe": safe,
            "safety_source": "manual",
        })
        .to_string();
        crate::modules::history::api::NewHistoryRecord::undoable(
            game_id,
            crate::modules::history::api::HistoryCategory::Classification,
            "mod-safety-toggle",
            format!("Marked mod as {}", if safe { "safe" } else { "unsafe" }),
        )
        .with_params(serde_json::json!({ "safe": safe }).to_string())
        .with_step(
            crate::modules::history::api::NewHistoryStep::simple(
                0,
                "mod_metadata",
                "mod",
                None,
                Some(folder_path),
            )
            .with_before_json(Some(before_json))
            .with_after_json(Some(after_json)),
        )
    } else {
        crate::modules::history::api::NewHistoryRecord::info_only(
            game_id,
            crate::modules::history::api::HistoryCategory::Classification,
            "mod-safety-toggle",
            format!("Marked mod as {}", if safe { "safe" } else { "unsafe" }),
        )
        .with_params(serde_json::json!({ "safe": safe }).to_string())
        .with_step(crate::modules::history::api::NewHistoryStep::simple(
            0,
            "metadata",
            "mod",
            None,
            Some(folder_path),
        ))
    };
    let _ = crate::modules::history::api::record_best_effort(pool.inner(), history_record).await;
    Ok(result)
}
