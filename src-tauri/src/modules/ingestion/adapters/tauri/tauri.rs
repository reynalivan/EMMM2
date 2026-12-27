use crate::modules::ingestion::application::import_batch::types::{
    AnalyzeImportBatchOptions, CommitImportBatchInput, CreateImportBatchInput, ImportBatch,
    ImportBatchReport, ImportSourcePreview, RenameImportItemInput, SetImportBatchDecisionsInput,
    SetImportItemClassificationInput, SetImportItemDecisionInput,
};
use crate::modules::library::api::mods::archive::{ExtractionEvent, StagingExtractOptions};
use crate::shared::errors::AppError;
use tauri::ipc::Channel;
use tauri::{Manager, State};

pub(super) fn capture_ingestion_telemetry(
    app: &tauri::AppHandle,
) -> Option<crate::modules::system::api::telemetry::TelemetryStore> {
    let diagnostics_enabled = app
        .try_state::<crate::modules::settings::api::config::ConfigService>()
        .is_some_and(|cfg| cfg.get_settings().diagnostics.telemetry_enabled);
    if !diagnostics_enabled {
        return None;
    }
    app.try_state::<crate::modules::system::api::telemetry::TelemetryStore>()
        .map(|store| store.inner().capture())
}

pub(super) async fn record_ingestion_operation(
    telemetry: &Option<crate::modules::system::api::telemetry::TelemetryStore>,
    operation: crate::modules::system::api::telemetry::TelemetryOperation,
    succeeded: bool,
    started_at: std::time::Instant,
) {
    let Some(telemetry) = telemetry else {
        return;
    };
    let (outcome, error_code) = if succeeded {
        (
            crate::modules::system::api::telemetry::TelemetryOutcome::Success,
            crate::modules::system::api::telemetry::TelemetryErrorCode::None,
        )
    } else {
        (
            crate::modules::system::api::telemetry::TelemetryOutcome::Failed,
            crate::modules::system::api::telemetry::TelemetryErrorCode::Unknown,
        )
    };
    let event =
        crate::modules::system::api::telemetry::TelemetryEvent::new(operation, outcome, error_code)
            .with_duration(started_at.elapsed());
    let _ = telemetry
        .record_rollup(env!("CARGO_PKG_VERSION"), event, chrono::Utc::now())
        .await;
}

pub(super) async fn record_ingestion_outcome(
    telemetry: &Option<crate::modules::system::api::telemetry::TelemetryStore>,
    operation: crate::modules::system::api::telemetry::TelemetryOperation,
    outcome: crate::modules::system::api::telemetry::TelemetryOutcome,
) {
    let Some(telemetry) = telemetry else {
        return;
    };
    let event = crate::modules::system::api::telemetry::TelemetryEvent::new(
        operation,
        outcome,
        crate::modules::system::api::telemetry::TelemetryErrorCode::None,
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
pub async fn get_latest_resumable_import_batch(
    pool: State<'_, sqlx::SqlitePool>,
    game_id: String,
) -> Result<Option<ImportBatch>, AppError> {
    Ok(
        crate::modules::ingestion::adapters::sqlite::import_batch::get_latest_resumable_batch(
            pool.inner(),
            &game_id,
        )
        .await?,
    )
}

async fn load_batch_classification_context(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    batch_id: &str,
) -> Result<super::classification_cmds::ClassificationContext, AppError> {
    let batch =
        crate::modules::ingestion::adapters::sqlite::import_batch::get_batch(pool, batch_id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("Import batch '{batch_id}'")))?;
    super::classification_cmds::load_classification_context(app, pool, &batch.game_id).await
}

#[tauri::command]
#[specta::specta]
pub async fn analyze_import_batch_with_options(
    app: tauri::AppHandle,
    pool: State<'_, sqlx::SqlitePool>,
    extraction_state: State<'_, crate::modules::ingestion::application::import_batch::extraction_state::ImportExtractionState>,
    target_manifest_index: State<'_, crate::modules::ingestion::application::import_batch::target_manifest_index::TargetManifestIndexState>,
    input: AnalyzeImportBatchOptions,
    on_progress: Channel<ExtractionEvent>,
) -> Result<ImportBatch, AppError> {
    let started_at = std::time::Instant::now();
    let telemetry = capture_ingestion_telemetry(&app);
    let lease = extraction_state.acquire(&input.batch_id)?;
    let result = async {
        let ctx = load_batch_classification_context(&app, pool.inner(), &input.batch_id).await?;
        let staging_root = app
            .path()
            .app_data_dir()
            .map_err(AppError::from)?
            .join("import-staging");
        crate::modules::ingestion::application::import_batch::analyze::analyze_import_batch_with_options_and_index(
            pool.inner(),
            &input.batch_id,
            &staging_root,
            &ctx.master_db,
            &ctx.filters,
            &ctx.match_extensions,
            StagingExtractOptions {
                password: input.password,
                cancel_token: Some(lease.cancel_token()),
                unpack_nested: input.unpack_nested.unwrap_or(true),
                on_progress: Some(on_progress),
            },
            target_manifest_index.inner(),
        )
        .await
    }
    .await;
    drop(lease);
    record_ingestion_operation(
        &telemetry,
        crate::modules::system::api::telemetry::TelemetryOperation::Extract,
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
    let ctx = load_batch_classification_context(&app, pool.inner(), &item.batch_id).await?;
    crate::modules::ingestion::application::import_batch::coordinator::refresh_import_item_suggestions_with_target_index(
        pool.inner(),
        target_manifest_index.inner(),
        &item_id,
        &ctx.master_db,
        &ctx.filters,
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
    let ctx = load_batch_classification_context(&app, pool.inner(), &batch_id).await?;
    crate::modules::ingestion::application::import_batch::coordinator::preview_import_library_readiness(
        pool.inner(),
        &batch_id,
        &ctx.master_db,
        &ctx.filters,
        &ctx.match_extensions,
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
    let ctx = load_batch_classification_context(&app, pool.inner(), &batch_id).await?;
    let result = crate::modules::ingestion::application::import_batch::coordinator::refresh_import_batch_matches_with_target_index(
        pool.inner(),
        target_manifest_index.inner(),
        &batch_id,
        &ctx.master_db,
        &ctx.filters,
    )
    .await;
    if let Ok(batch) = &result {
        for item in &batch.items {
            let outcome = match item.identity_match_status {
                crate::modules::ingestion::application::import_batch::types::ImportMatchStatus::AutoMatched => {
                    crate::modules::system::api::telemetry::TelemetryOutcome::Matched
                }
                crate::modules::ingestion::application::import_batch::types::ImportMatchStatus::NeedsReview => {
                    crate::modules::system::api::telemetry::TelemetryOutcome::NeedsReview
                }
                crate::modules::ingestion::application::import_batch::types::ImportMatchStatus::NoMatch => {
                    crate::modules::system::api::telemetry::TelemetryOutcome::Unmatched
                }
            };
            record_ingestion_outcome(
                &telemetry,
                crate::modules::system::api::telemetry::TelemetryOperation::AutoMatch,
                outcome,
            )
            .await;
        }
    } else {
        record_ingestion_operation(
            &telemetry,
            crate::modules::system::api::telemetry::TelemetryOperation::AutoMatch,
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
                crate::modules::system::api::telemetry::TelemetryOutcome::Cancelled
            }
            _ => crate::modules::system::api::telemetry::TelemetryOutcome::Accepted,
        };
        record_ingestion_outcome(
            &telemetry,
            crate::modules::system::api::telemetry::TelemetryOperation::ClassificationReview,
            outcome,
        )
        .await;
    }
    result
}

#[tauri::command]
#[specta::specta]
pub async fn set_import_batch_decisions(
    app: tauri::AppHandle,
    pool: State<'_, sqlx::SqlitePool>,
    target_manifest_index: State<'_, crate::modules::ingestion::application::import_batch::target_manifest_index::TargetManifestIndexState>,
    input: SetImportBatchDecisionsInput,
) -> Result<ImportBatch, AppError> {
    let telemetry = capture_ingestion_telemetry(&app);
    let skipped_only = input.decisions.iter().all(|decision| {
        decision.decision
            == crate::modules::ingestion::application::import_batch::types::ImportDecision::Skip
    });
    let has_decisions = !input.decisions.is_empty();
    let result = crate::modules::ingestion::application::import_batch::coordinator::set_import_batch_decisions_with_target_index(
        pool.inner(),
        target_manifest_index.inner(),
        input,
    )
    .await;
    if result.is_ok() && has_decisions {
        let outcome = if skipped_only {
            crate::modules::system::api::telemetry::TelemetryOutcome::Cancelled
        } else {
            crate::modules::system::api::telemetry::TelemetryOutcome::Accepted
        };
        record_ingestion_outcome(
            &telemetry,
            crate::modules::system::api::telemetry::TelemetryOperation::ClassificationReview,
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
        let batch_id_for_cleanup = batch_id.clone();
        let cleanup_result = tokio::task::spawn_blocking(move || {
            crate::modules::ingestion::application::import_batch::staging::cleanup_batch_staging(
                &staging_root,
                &batch_id_for_cleanup,
            )
        })
        .await
        .map_err(|error| AppError::Io(format!("Staging cleanup task failed: {error}")))
        .and_then(|res| res);
        target_manifest_index.clear_batch(&batch_id);
        cleanup_result?;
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
        .state::<crate::modules::settings::api::config::ConfigService>()
        .get_settings()
        .diagnostics
        .telemetry_enabled;
    let telemetry = app
        .state::<crate::modules::system::api::telemetry::TelemetryStore>()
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
    let ctx =
        super::classification_cmds::load_classification_context(&app, pool.inner(), &batch.game_id)
            .await?;
    let report =
        crate::modules::mutation::api::workspace_mutation::import_commit::commit_import_batch(
            &app,
            pool.inner(),
            input,
            &ctx.master_db,
        )
        .await;
    if diagnostics_enabled {
        let event = crate::modules::system::api::telemetry::TelemetryEvent::new(
            crate::modules::system::api::telemetry::TelemetryOperation::Import,
            if report.is_ok() {
                crate::modules::system::api::telemetry::TelemetryOutcome::Success
            } else {
                crate::modules::system::api::telemetry::TelemetryOutcome::Failed
            },
            if report.is_ok() {
                crate::modules::system::api::telemetry::TelemetryErrorCode::None
            } else {
                crate::modules::system::api::telemetry::TelemetryErrorCode::Unknown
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
    let imported_count = report.moved + report.reallocated;
    if imported_count > 0 {
        let _ = crate::modules::history::api::record_best_effort(
            pool.inner(),
            crate::modules::history::api::NewHistoryRecord::info_only(
                batch.game_id,
                crate::modules::history::api::HistoryCategory::Import,
                "commit-import-batch",
                format!("Imported {imported_count} item(s)"),
            )
            .with_params(
                serde_json::json!({
                    "batch_id": batch_id,
                    "count": imported_count,
                    "moved": report.moved,
                    "reallocated": report.reallocated,
                })
                .to_string(),
            ),
        )
        .await;
    }
    Ok(report)
}

pub use super::classification_cmds::*;
pub use super::mod_inbox_cmds::*;
