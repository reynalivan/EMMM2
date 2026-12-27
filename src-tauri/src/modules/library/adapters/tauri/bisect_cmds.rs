use crate::modules::library::application::bisect::{
    abort_bisect_session, delete_session_file, finalize_bisect_session, load_session_file,
    recover_orphaned_session, save_session_file, start_bisect_session, step_bisect_session,
    undo_bisect_step, BisectScope, BisectSession, RecoveryReport, StartBisectRequest,
};
use crate::modules::mutation::coordinator::{MutationCoordinator, MutationExemption};
use crate::modules::settings::api::config::ConfigService;
use crate::modules::workspace::api::scanner::watcher::WatcherState;
use crate::platform::fs::guard::validate_path;
use crate::shared::errors::AppError;
use tauri::{Manager, State};

fn app_data(app: &tauri::AppHandle) -> Result<std::path::PathBuf, AppError> {
    app.path()
        .app_data_dir()
        .map_err(|e| AppError::Io(e.to_string()))
}

#[specta::specta]
#[tauri::command]
pub async fn bisect_get_session(
    app: tauri::AppHandle,
    game_id: String,
) -> Result<Option<BisectSession>, AppError> {
    let data_dir = app_data(&app)?;
    load_session_file(&data_dir, &game_id)
}

#[specta::specta]
#[tauri::command]
pub async fn bisect_start(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    request: StartBisectRequest,
) -> Result<BisectSession, AppError> {
    let root = match request.scope {
        BisectScope::Mod => config
            .mods_root_for(&request.game_id)
            .ok_or_else(|| AppError::NotFound("Mods root not configured".into()))?,
        BisectScope::Ini => {
            validate_path(&config, &request.game_id, &request.root_path)?.into_path_buf()
        }
    };
    let data_dir = app_data(&app)?;
    let _guard = op_lock
        .acquire_exempt(MutationExemption::LibraryMetadata)
        .await?;
    let _watcher_guard = watcher.suppressor.suppress_paths([&root]);
    let session =
        tokio::task::spawn_blocking(move || start_bisect_session(&root, request)).await??;
    save_session_file(&data_dir, &session)?;
    Ok(session)
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn bisect_submit_verdict(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    session_id: String,
    expected_version: u32,
    fixed: bool,
) -> Result<BisectSession, AppError> {
    let data_dir = app_data(&app)?;
    let _guard = op_lock
        .acquire_exempt(MutationExemption::LibraryMetadata)
        .await?;
    let mut session = load_session_file(&data_dir, &game_id)?
        .ok_or_else(|| AppError::NotFound("No active bisect session".into()))?;
    if session.session_id != session_id {
        return Err(AppError::Validation("Bisect session ID mismatch".into()));
    }
    let _watcher_guard = config
        .mods_root_for(&game_id)
        .map(|root| watcher.suppressor.suppress_paths([&root]));
    session = tokio::task::spawn_blocking(move || {
        step_bisect_session(&mut session, expected_version, fixed)?;
        Ok::<_, AppError>(session)
    })
    .await??;
    save_session_file(&data_dir, &session)?;
    Ok(session)
}

#[specta::specta]
#[tauri::command]
pub async fn bisect_undo_step(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    session_id: String,
    expected_version: u32,
) -> Result<BisectSession, AppError> {
    let data_dir = app_data(&app)?;
    let _guard = op_lock
        .acquire_exempt(MutationExemption::LibraryMetadata)
        .await?;
    let mut session = load_session_file(&data_dir, &game_id)?
        .ok_or_else(|| AppError::NotFound("No active bisect session".into()))?;
    if session.session_id != session_id {
        return Err(AppError::Validation("Bisect session ID mismatch".into()));
    }
    let _watcher_guard = config
        .mods_root_for(&game_id)
        .map(|root| watcher.suppressor.suppress_paths([&root]));
    session = tokio::task::spawn_blocking(move || {
        undo_bisect_step(&mut session, expected_version)?;
        Ok::<_, AppError>(session)
    })
    .await??;
    save_session_file(&data_dir, &session)?;
    Ok(session)
}

#[specta::specta]
#[tauri::command]
pub async fn bisect_finalize(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    session_id: String,
    keep_culprit_disabled: bool,
) -> Result<BisectSession, AppError> {
    let data_dir = app_data(&app)?;
    let _guard = op_lock
        .acquire_exempt(MutationExemption::LibraryMetadata)
        .await?;
    let mut session = load_session_file(&data_dir, &game_id)?
        .ok_or_else(|| AppError::NotFound("No active bisect session".into()))?;
    if session.session_id != session_id {
        return Err(AppError::Validation("Bisect session ID mismatch".into()));
    }
    let _watcher_guard = config
        .mods_root_for(&game_id)
        .map(|root| watcher.suppressor.suppress_paths([&root]));
    session = tokio::task::spawn_blocking(move || {
        finalize_bisect_session(&mut session, keep_culprit_disabled)?;
        Ok::<_, AppError>(session)
    })
    .await??;
    delete_session_file(&data_dir, &game_id)?;
    if let Some(pool) = Manager::try_state::<sqlx::SqlitePool>(&app) {
        let _ = crate::modules::history::api::record_best_effort(
            pool.inner(),
            crate::modules::history::api::NewHistoryRecord::info_only(
                game_id,
                crate::modules::history::api::HistoryCategory::Tooling,
                "bisect-finalize",
                if keep_culprit_disabled {
                    "Finalized bisect session (culprit kept disabled)"
                } else {
                    "Finalized bisect session (original states restored)"
                },
            )
            .with_params(
                serde_json::json!({
                    "session_id": session_id,
                    "keep_culprit_disabled": keep_culprit_disabled,
                })
                .to_string(),
            ),
        )
        .await;
    }
    Ok(session)
}

#[specta::specta]
#[tauri::command]
pub async fn bisect_abort(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    session_id: String,
) -> Result<RecoveryReport, AppError> {
    let data_dir = app_data(&app)?;
    let _guard = op_lock
        .acquire_exempt(MutationExemption::LibraryMetadata)
        .await?;
    let Some(mut session) = load_session_file(&data_dir, &game_id)? else {
        return Ok(RecoveryReport::default());
    };
    if session.session_id != session_id {
        return Err(AppError::Validation("Bisect session ID mismatch".into()));
    }
    let _watcher_guard = config
        .mods_root_for(&game_id)
        .map(|root| watcher.suppressor.suppress_paths([&root]));
    let report = tokio::task::spawn_blocking(move || {
        let rep = recover_orphaned_session(&session)?;
        abort_bisect_session(&mut session)?;
        Ok::<_, AppError>(rep)
    })
    .await??;
    delete_session_file(&data_dir, &game_id)?;
    Ok(report)
}
