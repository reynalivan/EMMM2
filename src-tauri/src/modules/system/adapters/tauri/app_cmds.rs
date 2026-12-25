use crate::modules::games::api::domain::models::ConfigStatus;
use crate::modules::settings::api::config::ConfigService;
use crate::shared::errors::AppError;
use serde::Serialize;
use tauri::{Manager, State};

#[derive(Serialize, specta::Type)]
pub struct PendingCrashReportSummary {
    pub error_code: String,
}

/// Holds one pending deep-link intent captured on cold-start or single-instance wake before frontend readiness.
#[derive(Default)]
pub struct PendingDeepLinkState(
    std::sync::Mutex<
        Option<crate::modules::system::application::app::deep_link::DeepLinkIntentDto>,
    >,
);

impl PendingDeepLinkState {
    pub fn set(
        &self,
        intent: crate::modules::system::application::app::deep_link::DeepLinkIntentDto,
    ) {
        *crate::shared::sync::lock(&self.0) = Some(intent);
    }

    pub fn take(
        &self,
    ) -> Option<crate::modules::system::application::app::deep_link::DeepLinkIntentDto> {
        crate::shared::sync::lock(&self.0).take()
    }
}

#[specta::specta]
#[tauri::command]
pub fn take_pending_deep_link(
    state: State<'_, PendingDeepLinkState>,
) -> Option<crate::modules::system::application::app::deep_link::DeepLinkIntentDto> {
    state.take()
}

/// Records an IPC failure after the shared frontend command boundary has
/// reduced it to bounded enums. Raw error text is never accepted here.
#[specta::specta]
#[tauri::command]
pub async fn record_native_error_metric(
    operation: String,
    error_code: String,
    expected_revision: Option<u64>,
    config: tauri::State<'_, crate::modules::settings::api::config::ConfigService>,
    telemetry: tauri::State<'_, crate::modules::system::application::telemetry::TelemetryStore>,
) -> Result<(), AppError> {
    record_native_error_metric_inner(
        &operation,
        &error_code,
        expected_revision,
        config.inner(),
        telemetry.inner(),
    )
    .await;
    Ok(())
}

async fn record_native_error_metric_inner(
    operation: &str,
    error_code: &str,
    expected_revision: Option<u64>,
    config: &crate::modules::settings::api::config::ConfigService,
    telemetry: &crate::modules::system::application::telemetry::TelemetryStore,
) {
    let telemetry = telemetry.capture();
    let settings = config.get_settings();
    if expected_revision != Some(settings.revision) || !settings.diagnostics.telemetry_enabled {
        return;
    }
    let event = crate::modules::system::application::telemetry::TelemetryEvent::new(
        crate::modules::system::application::telemetry::TelemetryOperation::from_label(operation),
        crate::modules::system::application::telemetry::TelemetryOutcome::Failed,
        crate::modules::system::application::telemetry::TelemetryErrorCode::from_label(error_code),
    );
    let _ = telemetry
        .record_rollup(env!("CARGO_PKG_VERSION"), event, chrono::Utc::now())
        .await;
}

/// Returns a single privacy-safe indication that the last session did not
/// close normally. The underlying report never contains the panic message.
#[specta::specta]
#[tauri::command]
pub async fn get_pending_crash_report(
    telemetry: tauri::State<'_, crate::modules::system::application::telemetry::TelemetryStore>,
) -> Result<Option<PendingCrashReportSummary>, AppError> {
    telemetry
        .pending_crash()
        .await
        .map(|report| {
            report.map(|report| PendingCrashReportSummary {
                error_code: report.fingerprint.error_code.as_str().to_string(),
            })
        })
        .map_err(|_| AppError::Db("Could not read the local crash report".to_string()))
}

/// Discard the local abnormal-exit marker without uploading it.
#[specta::specta]
#[tauri::command]
pub async fn discard_pending_crash_report(
    telemetry: tauri::State<'_, crate::modules::system::application::telemetry::TelemetryStore>,
) -> Result<(), AppError> {
    telemetry
        .clear_pending_crash()
        .await
        .map_err(|_| AppError::Db("Could not discard the local crash report".to_string()))
}

/// Exit the application successfully.
#[specta::specta]
#[tauri::command]
pub fn exit_app(app: tauri::AppHandle) -> Result<(), AppError> {
    app.exit(0);
    Ok(())
}

/// Check if the app has any games configured (determines which screen to show on startup).
#[specta::specta]
#[tauri::command]
pub async fn check_config_status(
    pool: tauri::State<'_, sqlx::SqlitePool>,
    config: tauri::State<'_, ConfigService>,
) -> Result<ConfigStatus, AppError> {
    check_config_status_with_config(pool.inner(), config.inner()).await
}

pub(crate) async fn check_config_status_with_config(
    pool: &sqlx::SqlitePool,
    config: &ConfigService,
) -> Result<ConfigStatus, AppError> {
    config.ensure_authoritative()?;
    crate::modules::system::application::app::app_service::check_config_status(pool).await
}

/// Read the last N lines of the application log.
#[specta::specta]
#[tauri::command]
pub async fn get_logs(
    app: tauri::AppHandle,
    limit: Option<usize>,
    count: Option<usize>,
) -> Result<Vec<String>, AppError> {
    use tauri::Manager;
    let log_dir = app.path().app_log_dir()?;
    let log_path = log_dir.join("emmm.log");

    let lines = limit
        .or(count)
        .unwrap_or(200)
        .min(crate::modules::system::application::app::log_service::MAX_LOG_LINES);
    tokio::task::spawn_blocking(move || {
        crate::modules::system::application::app::log_service::read_last_n_lines(&log_path, lines)
    })
    .await
    .map_err(|error| AppError::Internal(format!("Log read task failed: {error}")))?
}

/// Open the logs directory in the OS file explorer.
#[specta::specta]
#[tauri::command]
pub async fn open_log_folder(app: tauri::AppHandle) -> Result<(), AppError> {
    use tauri::Manager;
    let log_dir = app.path().app_log_dir()?;

    crate::modules::system::application::app::log_service::open_log_folder_service(&log_dir)
}

/// Reset the application setup by clearing all data from the database.
/// Before clearing, a backup copy of `app.db` is saved to the trash folder.
/// No mod files or folders on disk are deleted — only database records are cleared.
#[specta::specta]
#[tauri::command]
pub async fn reset_database(
    app: tauri::AppHandle,
    config: tauri::State<'_, crate::modules::settings::api::config::ConfigService>,
    credentials: tauri::State<'_, crate::platform::security::credential_store::CredentialStore>,
    telemetry: tauri::State<'_, crate::modules::system::application::telemetry::TelemetryStore>,
    disk_reconcile_state: tauri::State<
        '_,
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    watcher: tauri::State<'_, crate::modules::workspace::api::scanner::watcher::WatcherState>,
) -> Result<(), AppError> {
    use tauri::Manager;
    let _activation_guard = disk_reconcile_state.activation_guard().await;
    let app_data_dir = app.path().app_data_dir()?;

    let change = telemetry.begin_consent_change(false).await;
    change
        .purge()
        .await
        .map_err(|_| AppError::Db("Could not clear queued diagnostics during reset".to_string()))?;
    config.reset_database(&app_data_dir)?;
    watcher.invalidate_session();
    *crate::shared::sync::lock(&watcher.watcher) = None;
    crate::modules::system::api::sync_asset_protocol_scope(&app);
    change.commit(false);
    credentials.delete_ai_api_key()?;
    config.set_ai_key_status(false);
    Ok(())
}

#[derive(serde::Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ConfiguredPathTarget {
    Mod3dBaseAssetsDir,
    GameModsRoot { game_id: String },
}

fn is_unc_path(path: &str) -> bool {
    path.starts_with("\\\\") || path.starts_with("//")
}

/// Check if a configured path (mod viewer executable or game mods root) exists on disk.
/// Resolves the target from `ConfigService` server-side instead of exposing an arbitrary path oracle.
#[specta::specta]
#[tauri::command]
pub fn check_configured_path_exists_cmd(
    target: ConfiguredPathTarget,
    config: State<'_, ConfigService>,
) -> bool {
    check_configured_path_exists_with_config(target, config.inner())
}

pub(crate) fn check_configured_path_exists_with_config(
    target: ConfiguredPathTarget,
    config: &ConfigService,
) -> bool {
    let resolved = config.with_settings(|settings| match target {
        ConfiguredPathTarget::Mod3dBaseAssetsDir => settings
            .external_tools
            .mod_3d_base_assets_dir
            .as_deref()
            .map(std::path::PathBuf::from),
        ConfiguredPathTarget::GameModsRoot { game_id } => settings
            .games
            .iter()
            .find(|game| game.id == game_id)
            .map(|game| game.mod_path.clone()),
    });
    match resolved {
        Some(path) => {
            let text = path.to_string_lossy();
            let trimmed = text.trim();
            !trimmed.is_empty() && !is_unc_path(trimmed) && std::path::Path::new(trimmed).exists()
        }
        None => false,
    }
}

#[specta::specta]
#[tauri::command]
pub async fn run_custom_external_tool(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    op_lock: State<'_, crate::modules::mutation::coordinator::MutationCoordinator>,
    game_id: String,
    tool_id: String,
    target_path: Option<String>,
) -> Result<
    crate::modules::system::application::external_tools::CustomExternalToolLaunchResult,
    AppError,
> {
    crate::modules::system::application::external_tools::run_custom_external_tool_service(
        &app,
        config.inner(),
        op_lock.inner(),
        &game_id,
        &tool_id,
        target_path.as_deref(),
    )
    .await
}

/// Scan a game's `mods_root` for bundled `.exe` helper tools, linking each to its deepest mod folder.
#[specta::specta]
#[tauri::command]
pub async fn discover_in_mod_tools_cmd(
    config: State<'_, ConfigService>,
    pool: State<'_, sqlx::SqlitePool>,
    game_id: String,
) -> Result<
    Vec<crate::modules::system::application::tool_discovery::DiscoveredInModToolDto>,
    AppError,
> {
    let mods_root = config
        .mods_root_for(&game_id)
        .ok_or_else(|| AppError::NotFound(format!("Mods folder not found for game: {game_id}")))?;
    let raw_blacklist =
        crate::modules::games::api::sqlite::game::get_tool_blacklist_json(pool.inner(), &game_id)
            .await?;
    let blacklist: Vec<String> = raw_blacklist
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_default();
    let tools = tokio::task::spawn_blocking(move || {
        crate::modules::system::application::tool_discovery::discover_in_mod_tools(
            &mods_root, &blacklist,
        )
    })
    .await
    .map_err(|e| AppError::Io(e.to_string()))?;
    Ok(tools)
}

/// Reports whether the current process is running with elevated Windows
/// Administrator privileges (which causes UIPI to block Explorer drag-and-drop).
#[specta::specta]
#[tauri::command]
pub fn get_elevation_status() -> bool {
    crate::modules::system::application::elevation::is_running_elevated()
}

/// Relaunches EMMM without Administrator elevation via `explorer.exe` and exits
/// the current elevated instance.
#[specta::specta]
#[tauri::command]
pub fn relaunch_unelevated(app: tauri::AppHandle) -> Result<(), AppError> {
    crate::modules::system::application::elevation::spawn_unelevated_relaunch()?;
    if let Some(tray_state) =
        app.try_state::<crate::modules::system::application::tray::TrayRuntimeState>()
    {
        tray_state
            .allow_exit
            .store(true, std::sync::atomic::Ordering::Release);
    }
    app.exit(0);
    Ok(())
}

/// Toggle whether a discovered in-mod `.exe` tool path is hidden in a game's blacklist.
#[specta::specta]
#[tauri::command]
pub async fn set_in_mod_tool_blacklisted_cmd(
    pool: State<'_, sqlx::SqlitePool>,
    game_id: String,
    exe_path: String,
    blacklisted: bool,
) -> Result<Vec<String>, AppError> {
    const MAX_BLACKLIST_PATH_LEN: usize = 1024;
    const MAX_BLACKLIST_ENTRIES: usize = 256;
    let norm = exe_path.trim().replace('\\', "/").to_ascii_lowercase();
    if norm.len() > MAX_BLACKLIST_PATH_LEN {
        return Err(AppError::Validation(
            "Tool path exceeds maximum allowed length".to_string(),
        ));
    }
    let list = crate::modules::games::api::sqlite::game::toggle_tool_blacklist_entry(
        pool.inner(),
        &game_id,
        &norm,
        blacklisted,
        MAX_BLACKLIST_ENTRIES,
    )
    .await?;
    Ok(list)
}

/// Determine whether a 1-click GameBanana link should install new, update an existing linked mod,
/// or inform the user the exact file ID is already installed.
#[specta::specta]
#[tauri::command]
pub async fn resolve_one_click_link_cmd(
    pool: State<'_, sqlx::SqlitePool>,
    game_id: String,
    gb_mod_id: f64,
    file_id: Option<f64>,
) -> Result<crate::modules::system::application::app::deep_link::OneClickRouteDecision, AppError> {
    let gb_id = if gb_mod_id.is_finite() && gb_mod_id > 0.0 {
        gb_mod_id as i64
    } else {
        return Ok(
            crate::modules::system::application::app::deep_link::OneClickRouteDecision::InstallNew,
        );
    };
    let req_file = file_id
        .filter(|v| v.is_finite() && *v > 0.0)
        .map(|v| v as u64);
    let row =
        crate::modules::discover::api::sqlite::mod_update_checks::find_mod_update_check_by_gb_item(
            pool.inner(),
            &game_id,
            gb_id,
        )
        .await?;
    let (linked_mod_id, installed_file_id) = match row {
        Some((m, f)) => (Some(m), f.filter(|v| *v > 0).map(|v| v as u64)),
        None => (None, None),
    };
    Ok(
        crate::modules::system::application::app::deep_link::resolve_one_click_route(
            req_file,
            linked_mod_id.as_deref(),
            installed_file_id,
        ),
    )
}

#[cfg(test)]
#[path = "tests/app_cmds_tests.rs"]
mod tests;
