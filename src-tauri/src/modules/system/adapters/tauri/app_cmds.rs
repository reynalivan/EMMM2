use crate::modules::games::domain::models::ConfigStatus;
use crate::modules::settings::api::config::ConfigService;
use crate::shared::errors::AppError;
use serde::Serialize;
use tauri::State;

#[derive(Serialize, specta::Type)]
pub struct PendingCrashReportSummary {
    pub error_code: String,
}

/// Records an IPC failure after the shared frontend command boundary has
/// reduced it to bounded enums. Raw error text is never accepted here.
#[specta::specta]
#[tauri::command]
pub async fn record_native_error_metric(
    operation: String,
    error_code: String,
    expected_revision: Option<u64>,
    config: tauri::State<'_, crate::modules::settings::application::config::ConfigService>,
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
    config: &crate::modules::settings::application::config::ConfigService,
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
) -> Result<ConfigStatus, AppError> {
    crate::modules::system::application::app::app_service::check_config_status(pool.inner()).await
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
    config: tauri::State<'_, crate::modules::settings::application::config::ConfigService>,
    credentials: tauri::State<'_, crate::platform::security::credential_store::CredentialStore>,
    telemetry: tauri::State<'_, crate::modules::system::application::telemetry::TelemetryStore>,
) -> Result<(), AppError> {
    use tauri::Manager;
    let app_data_dir = app.path().app_data_dir()?;

    let change = telemetry.begin_consent_change(false).await;
    change
        .purge()
        .await
        .map_err(|_| AppError::Db("Could not clear queued diagnostics during reset".to_string()))?;
    config.reset_database(&app_data_dir)?;
    crate::modules::system::api::sync_asset_protocol_scope(&app);
    change.commit(false);
    credentials.delete_ai_api_key()?;
    config.set_ai_key_status(false);
    Ok(())
}

#[derive(serde::Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ConfiguredPathTarget {
    ModViewerExecutable,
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
        ConfiguredPathTarget::ModViewerExecutable => settings
            .external_tools
            .mod_viewer_executable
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

#[cfg(test)]
#[path = "tests/app_cmds_tests.rs"]
mod tests;
