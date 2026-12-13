use crate::modules::ingestion::application::import_batch::types::{
    AnalyzeImportBatchOptions, CommitImportBatchInput, CreateImportBatchInput, ImportBatch,
    ImportBatchReport, ImportSourcePreview, RenameImportItemInput,
    SetImportItemClassificationInput, SetImportItemDecisionInput,
};
use crate::modules::library::application::mods::archive::{ExtractionEvent, StagingExtractOptions};
use crate::shared::errors::AppError;
use tauri::ipc::Channel;
use tauri::{Manager, State};

pub(super) fn capture_ingestion_telemetry(
    app: &tauri::AppHandle,
) -> Option<crate::modules::system::application::telemetry::TelemetryStore> {
    app.try_state::<crate::modules::system::application::telemetry::TelemetryStore>()
        .map(|store| store.inner().capture())
}

pub(super) async fn record_ingestion_operation(
    telemetry: &Option<crate::modules::system::application::telemetry::TelemetryStore>,
    operation: crate::modules::system::application::telemetry::TelemetryOperation,
    succeeded: bool,
    started_at: std::time::Instant,
) {
    if !succeeded {
        return;
    }
    let Some(telemetry) = telemetry else {
        return;
    };
    let event = crate::modules::system::application::telemetry::TelemetryEvent::new(
        operation,
        crate::modules::system::application::telemetry::TelemetryOutcome::Success,
        crate::modules::system::application::telemetry::TelemetryErrorCode::None,
    )
    .with_duration(started_at.elapsed());
    let _ = telemetry
        .record_rollup(env!("CARGO_PKG_VERSION"), event, chrono::Utc::now())
        .await;
}

pub(super) async fn record_ingestion_outcome(
    telemetry: &Option<crate::modules::system::application::telemetry::TelemetryStore>,
    operation: crate::modules::system::application::telemetry::TelemetryOperation,
    outcome: crate::modules::system::application::telemetry::TelemetryOutcome,
) {
    let Some(telemetry) = telemetry else {
        return;
    };
    let event = crate::modules::system::application::telemetry::TelemetryEvent::new(
        operation,
        outcome,
        crate::modules::system::application::telemetry::TelemetryErrorCode::None,
    );
    let _ = telemetry
        .record_rollup(env!("CARGO_PKG_VERSION"), event, chrono::Utc::now())
        .await;
}

#[tauri::command]
#[specta::specta]
pub async fn create_import_batch(
    pool: State<'_, sqlx::SqlitePool>,
    input: CreateImportBatchInput,
) -> Result<ImportBatch, AppError> {
    crate::modules::ingestion::application::import_batch::coordinator::create_import_batch(
        pool.inner(),
        input,
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn get_import_batch(
    pool: State<'_, sqlx::SqlitePool>,
    batch_id: String,
) -> Result<ImportBatch, AppError> {
    crate::modules::ingestion::adapters::sqlite::import_batch::get_batch(pool.inner(), &batch_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Import batch '{batch_id}'")))
}

#[tauri::command]
#[specta::specta]
pub async fn list_import_batches(
    pool: State<'_, sqlx::SqlitePool>,
    game_id: Option<String>,
) -> Result<Vec<ImportBatch>, AppError> {
    Ok(
        crate::modules::ingestion::adapters::sqlite::import_batch::list_batches(
            pool.inner(),
            game_id.as_deref(),
        )
        .await?,
    )
}

#[tauri::command]
#[specta::specta]
pub async fn analyze_import_batch(
    app: tauri::AppHandle,
    pool: State<'_, sqlx::SqlitePool>,
    extraction_state: State<'_, crate::modules::ingestion::application::import_batch::extraction_state::ImportExtractionState>,
    batch_id: String,
) -> Result<ImportBatch, AppError> {
    let started_at = std::time::Instant::now();
    let telemetry = capture_ingestion_telemetry(&app);
    let lease = extraction_state.acquire(&batch_id)?;
    let result = crate::modules::ingestion::application::import_batch::analyze::analyze_import_batch_for_app_with_options(
        &app,
        pool.inner(),
        &batch_id,
        StagingExtractOptions {
            cancel_token: Some(lease.cancel_token()),
            ..Default::default()
        },
    )
    .await;
    drop(lease);
    record_ingestion_operation(
        &telemetry,
        crate::modules::system::application::telemetry::TelemetryOperation::Extract,
        result.is_ok(),
        started_at,
    )
    .await;
    result
}

#[tauri::command]
#[specta::specta]
pub async fn analyze_import_batch_with_options(
    app: tauri::AppHandle,
    pool: State<'_, sqlx::SqlitePool>,
    extraction_state: State<'_, crate::modules::ingestion::application::import_batch::extraction_state::ImportExtractionState>,
    input: AnalyzeImportBatchOptions,
    on_progress: Channel<ExtractionEvent>,
) -> Result<ImportBatch, AppError> {
    let started_at = std::time::Instant::now();
    let telemetry = capture_ingestion_telemetry(&app);
    let lease = extraction_state.acquire(&input.batch_id)?;
    let result = crate::modules::ingestion::application::import_batch::analyze::analyze_import_batch_for_app_with_options(
        &app,
        pool.inner(),
        &input.batch_id,
        StagingExtractOptions {
            password: input.password,
            cancel_token: Some(lease.cancel_token()),
            unpack_nested: input.unpack_nested.unwrap_or(true),
            on_progress: Some(on_progress),
        },
    )
    .await;
    drop(lease);
    record_ingestion_operation(
        &telemetry,
        crate::modules::system::application::telemetry::TelemetryOperation::Extract,
        result.is_ok(),
        started_at,
    )
    .await;
    result
}

#[tauri::command]
#[specta::specta]
pub async fn set_import_item_classification(
    pool: State<'_, sqlx::SqlitePool>,
    input: SetImportItemClassificationInput,
) -> Result<crate::modules::ingestion::application::import_batch::types::ImportItem, AppError> {
    crate::modules::ingestion::application::import_batch::coordinator::set_import_item_classification(pool.inner(), input)
        .await
}

#[tauri::command]
#[specta::specta]
pub async fn refresh_import_item_suggestions(
    app: tauri::AppHandle,
    pool: State<'_, sqlx::SqlitePool>,
    target_manifest_index: State<'_, crate::modules::ingestion::application::import_batch::target_manifest_index::TargetManifestIndexState>,
    item_id: String,
) -> Result<crate::modules::ingestion::application::import_batch::types::ImportItem, AppError> {
    let item =
        crate::modules::ingestion::adapters::sqlite::import_batch::get_item(pool.inner(), &item_id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("Import item '{item_id}'")))?;
    let batch = crate::modules::ingestion::adapters::sqlite::import_batch::get_batch(
        pool.inner(),
        &item.batch_id,
    )
    .await?
    .ok_or_else(|| AppError::NotFound(format!("Import batch '{}'", item.batch_id)))?;
    let game_type =
        crate::modules::games::adapters::sqlite::game::get_game_type(pool.inner(), &batch.game_id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("Game '{}'", batch.game_id)))? as i32;
    let master_db =
        crate::modules::workspace::application::scanner::master_db::get_cached(&app, game_type)
            .await?;
    let resource_dir = app.path().resource_dir().map_err(AppError::from)?;
    let filters = crate::modules::workspace::application::scanner::master_db::ini_filters(
        Some(&resource_dir),
        game_type,
    );
    crate::modules::ingestion::application::import_batch::coordinator::refresh_import_item_suggestions_with_target_index(
        pool.inner(),
        target_manifest_index.inner(),
        &item_id,
        &master_db,
        &filters,
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn preview_import_library_readiness(
    app: tauri::AppHandle,
    pool: State<'_, sqlx::SqlitePool>,
    batch_id: String,
) -> Result<
    crate::modules::ingestion::application::import_batch::coordinator::ImportLibraryReadiness,
    AppError,
> {
    let batch = crate::modules::ingestion::adapters::sqlite::import_batch::get_batch(
        pool.inner(),
        &batch_id,
    )
    .await?
    .ok_or_else(|| AppError::NotFound(format!("Import batch '{batch_id}'")))?;
    let game_type =
        crate::modules::games::adapters::sqlite::game::get_game_type(pool.inner(), &batch.game_id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("Game '{}'", batch.game_id)))? as i32;
    let master_db =
        crate::modules::workspace::application::scanner::master_db::get_cached(&app, game_type)
            .await?;
    let resource_dir = app.path().resource_dir().map_err(AppError::from)?;
    let schema = crate::modules::games::application::game::schema_loader::load_schema(
        &resource_dir,
        game_type,
    );
    let filters = crate::modules::workspace::application::scanner::master_db::ini_filters(
        Some(&resource_dir),
        game_type,
    );
    crate::modules::ingestion::application::import_batch::coordinator::preview_import_library_readiness(
        pool.inner(),
        &batch_id,
        &master_db,
        &filters,
        &schema.match_extensions,
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn refresh_import_batch_matches(
    app: tauri::AppHandle,
    pool: State<'_, sqlx::SqlitePool>,
    target_manifest_index: State<'_, crate::modules::ingestion::application::import_batch::target_manifest_index::TargetManifestIndexState>,
    batch_id: String,
) -> Result<ImportBatch, AppError> {
    let started_at = std::time::Instant::now();
    let telemetry = capture_ingestion_telemetry(&app);
    let batch = crate::modules::ingestion::adapters::sqlite::import_batch::get_batch(
        pool.inner(),
        &batch_id,
    )
    .await?
    .ok_or_else(|| AppError::NotFound(format!("Import batch '{batch_id}'")))?;
    let game_type =
        crate::modules::games::adapters::sqlite::game::get_game_type(pool.inner(), &batch.game_id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("Game '{}'", batch.game_id)))? as i32;
    let master_db =
        crate::modules::workspace::application::scanner::master_db::get_cached(&app, game_type)
            .await?;
    let resource_dir = app.path().resource_dir().map_err(AppError::from)?;
    let filters = crate::modules::workspace::application::scanner::master_db::ini_filters(
        Some(&resource_dir),
        game_type,
    );
    let result = crate::modules::ingestion::application::import_batch::coordinator::refresh_import_batch_matches_with_target_index(
        pool.inner(),
        target_manifest_index.inner(),
        &batch_id,
        &master_db,
        &filters,
    )
    .await;
    if let Ok(batch) = &result {
        for item in &batch.items {
            let outcome = match item.identity_match_status {
                crate::modules::ingestion::application::import_batch::types::ImportMatchStatus::AutoMatched => {
                    crate::modules::system::application::telemetry::TelemetryOutcome::Matched
                }
                crate::modules::ingestion::application::import_batch::types::ImportMatchStatus::NeedsReview => {
                    crate::modules::system::application::telemetry::TelemetryOutcome::NeedsReview
                }
                crate::modules::ingestion::application::import_batch::types::ImportMatchStatus::NoMatch => {
                    crate::modules::system::application::telemetry::TelemetryOutcome::Unmatched
                }
            };
            record_ingestion_outcome(
                &telemetry,
                crate::modules::system::application::telemetry::TelemetryOperation::AutoMatch,
                outcome,
            )
            .await;
        }
    } else {
        record_ingestion_operation(
            &telemetry,
            crate::modules::system::application::telemetry::TelemetryOperation::AutoMatch,
            false,
            started_at,
        )
        .await;
    }
    result
}

#[tauri::command]
#[specta::specta]
pub async fn mark_import_batch_review_started(
    pool: State<'_, sqlx::SqlitePool>,
    batch_id: String,
) -> Result<(), AppError> {
    if crate::modules::ingestion::adapters::sqlite::import_batch::mark_batch_review_started(
        pool.inner(),
        &batch_id,
    )
    .await?
    {
        Ok(())
    } else {
        Err(AppError::NotFound(format!("Import batch '{batch_id}'")))
    }
}

#[tauri::command]
#[specta::specta]
pub async fn set_import_item_decision(
    app: tauri::AppHandle,
    pool: State<'_, sqlx::SqlitePool>,
    target_manifest_index: State<'_, crate::modules::ingestion::application::import_batch::target_manifest_index::TargetManifestIndexState>,
    input: SetImportItemDecisionInput,
) -> Result<crate::modules::ingestion::application::import_batch::types::ImportItem, AppError> {
    let decision = input.decision;
    let telemetry = capture_ingestion_telemetry(&app);
    let result = crate::modules::ingestion::application::import_batch::coordinator::set_import_item_decision_with_target_index(
        pool.inner(),
        target_manifest_index.inner(),
        input,
    )
    .await;
    if result.is_ok() {
        let outcome = match decision {
            crate::modules::ingestion::application::import_batch::types::ImportDecision::Skip => {
                crate::modules::system::application::telemetry::TelemetryOutcome::Cancelled
            }
            _ => crate::modules::system::application::telemetry::TelemetryOutcome::Accepted,
        };
        record_ingestion_outcome(
            &telemetry,
            crate::modules::system::application::telemetry::TelemetryOperation::ClassificationReview,
            outcome,
        )
        .await;
    }
    result
}

#[tauri::command]
#[specta::specta]
pub async fn rename_import_item_plan(
    pool: State<'_, sqlx::SqlitePool>,
    input: RenameImportItemInput,
) -> Result<crate::modules::ingestion::application::import_batch::types::ImportItem, AppError> {
    crate::modules::ingestion::application::import_batch::coordinator::rename_import_item_plan(
        pool.inner(),
        input,
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn get_import_source_preview(
    pool: State<'_, sqlx::SqlitePool>,
    item_id: String,
) -> Result<ImportSourcePreview, AppError> {
    crate::modules::ingestion::application::import_batch::preview::get_import_source_preview(
        pool.inner(),
        &item_id,
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn reveal_import_source(
    pool: State<'_, sqlx::SqlitePool>,
    item_id: String,
) -> Result<(), AppError> {
    crate::modules::ingestion::application::import_batch::preview::reveal_import_source(
        pool.inner(),
        &item_id,
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn reveal_import_destination(
    pool: State<'_, sqlx::SqlitePool>,
    item_id: String,
) -> Result<(), AppError> {
    crate::modules::ingestion::application::import_batch::preview::reveal_import_destination(
        pool.inner(),
        &item_id,
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn cancel_import_batch(
    app: tauri::AppHandle,
    pool: State<'_, sqlx::SqlitePool>,
    extraction_state: State<'_, crate::modules::ingestion::application::import_batch::extraction_state::ImportExtractionState>,
    target_manifest_index: State<'_, crate::modules::ingestion::application::import_batch::target_manifest_index::TargetManifestIndexState>,
    batch_id: String,
) -> Result<(), AppError> {
    let cancellation = extraction_state.cancel_and_wait(&batch_id).await;
    if crate::modules::ingestion::adapters::sqlite::import_batch::cancel_batch(
        pool.inner(),
        &batch_id,
    )
    .await?
    {
        let staging_root = app
            .path()
            .app_data_dir()
            .map_err(AppError::from)?
            .join("import-staging");
        crate::modules::ingestion::application::import_batch::staging::cleanup_batch_staging(
            &staging_root,
            &batch_id,
        )?;
        target_manifest_index.clear_batch(&batch_id);
        drop(cancellation);
        Ok(())
    } else {
        Err(AppError::Validation(format!(
            "Import batch '{batch_id}' can no longer be cancelled"
        )))
    }
}

#[tauri::command]
#[specta::specta]
pub async fn commit_import_batch(
    app: tauri::AppHandle,
    pool: State<'_, sqlx::SqlitePool>,
    target_manifest_index: State<'_, crate::modules::ingestion::application::import_batch::target_manifest_index::TargetManifestIndexState>,
    input: CommitImportBatchInput,
) -> Result<ImportBatchReport, AppError> {
    let diagnostics_enabled = app
        .state::<crate::modules::settings::application::config::ConfigService>()
        .get_settings()
        .diagnostics
        .telemetry_enabled;
    let telemetry = app
        .state::<crate::modules::system::application::telemetry::TelemetryStore>()
        .inner()
        .capture();
    let started_at = std::time::Instant::now();
    let batch_id = input.batch_id.clone();
    let batch = crate::modules::ingestion::adapters::sqlite::import_batch::get_batch(
        pool.inner(),
        &batch_id,
    )
    .await?
    .ok_or_else(|| AppError::NotFound(format!("Import batch '{}'", input.batch_id)))?;
    let game_type =
        crate::modules::games::adapters::sqlite::game::get_game_type(pool.inner(), &batch.game_id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("Game '{}'", batch.game_id)))? as i32;
    let master_db =
        crate::modules::workspace::application::scanner::master_db::get_cached(&app, game_type)
            .await?;
    let report = crate::modules::mutation::application::workspace_mutation::import_commit::commit_import_batch(
        &app,
        pool.inner(),
        input,
        &master_db,
    )
    .await;
    if diagnostics_enabled {
        let event = crate::modules::system::application::telemetry::TelemetryEvent::new(
            crate::modules::system::application::telemetry::TelemetryOperation::Import,
            if report.is_ok() {
                crate::modules::system::application::telemetry::TelemetryOutcome::Success
            } else {
                crate::modules::system::application::telemetry::TelemetryOutcome::Failed
            },
            if report.is_ok() {
                crate::modules::system::application::telemetry::TelemetryErrorCode::None
            } else {
                crate::modules::system::application::telemetry::TelemetryErrorCode::Unknown
            },
        )
        .with_duration(started_at.elapsed());
        let _ = telemetry
            .record_rollup(env!("CARGO_PKG_VERSION"), event, chrono::Utc::now())
            .await;
    }
    let report = report?;
    let terminal = crate::modules::ingestion::adapters::sqlite::import_batch::get_batch(
        pool.inner(),
        &batch_id,
    )
    .await?
    .is_some_and(|current| {
        matches!(
            current.status,
            crate::modules::ingestion::application::import_batch::types::ImportBatchStatus::Done
                | crate::modules::ingestion::application::import_batch::types::ImportBatchStatus::Failed
                | crate::modules::ingestion::application::import_batch::types::ImportBatchStatus::Cancelled
        )
    });
    if terminal {
        target_manifest_index.clear_batch(&batch_id);
    }
    Ok(report)
}

pub use super::classification_cmds::*;
pub use super::mod_inbox_cmds::*;
