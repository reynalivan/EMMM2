use crate::modules::ingestion::application::import_batch::types::{
    AnalysisResult, CanonicalSuggestion, CategorySuggestion, ConfidenceTier, DestinationKind,
    DestinationSuggestion, ImportBatch, ImportBatchStatus, ImportContentKind, ImportDecision,
    ImportDiagnostic, ImportFlow, ImportItem, ImportItemStatus, ImportMatchStatus,
    ImportPackageShape, ImportSourceKind, MatchEvidence, PayloadManifestSummary, ReviewGate,
    ReviewReasonCode, SourceFingerprint, StableCategory, TargetComparison, TargetComparisonOutcome,
    TargetMode,
};
use sqlx::{QueryBuilder, Row, Sqlite, SqliteConnection, SqlitePool};
use std::path::Path;
use std::str::FromStr;

#[derive(Debug, Clone)]
pub struct CreateImportBatchRecord {
    pub id: String,
    pub game_id: String,
    pub flow: ImportFlow,
    pub target_mode: TargetMode,
    pub target_object_id: Option<String>,
    pub target_subpath: Option<String>,
    pub source_archive_path: Option<String>,
}

#[derive(Debug, Clone)]
pub struct NewImportItemRecord {
    pub id: String,
    pub source_kind: ImportSourceKind,
    pub source_path: String,
    pub staging_path: Option<String>,
    pub planned_name: String,
}

pub(super) fn decode_error(message: String) -> sqlx::Error {
    sqlx::Error::Decode(message.into())
}

pub async fn create_batch(
    db: &SqlitePool,
    batch: &CreateImportBatchRecord,
    items: &[NewImportItemRecord],
) -> Result<(), sqlx::Error> {
    let mut tx = db.begin().await?;
    insert_batch_records(&mut tx, batch, items).await?;
    tx.commit().await
}

pub(super) async fn insert_batch_records(
    conn: &mut SqliteConnection,
    batch: &CreateImportBatchRecord,
    items: &[NewImportItemRecord],
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO import_batches
         (id, game_id, flow, target_mode, target_object_id, target_subpath, source_archive_path, status)
         VALUES (?, ?, ?, ?, ?, ?, ?, 'draft')",
    )
    .bind(&batch.id)
    .bind(&batch.game_id)
    .bind(batch.flow.as_str())
    .bind(batch.target_mode.as_str())
    .bind(&batch.target_object_id)
    .bind(&batch.target_subpath)
    .bind(&batch.source_archive_path)
    .execute(&mut *conn)
    .await?;

    for (chunk_index, item_chunk) in items.chunks(IMPORT_JOB_INSERT_BATCH_SIZE).enumerate() {
        let indexed_items = item_chunk
            .iter()
            .enumerate()
            .map(|(chunk_offset, item)| {
                let source_order = chunk_index * IMPORT_JOB_INSERT_BATCH_SIZE + chunk_offset;
                i64::try_from(source_order)
                    .map(|source_order| (source_order, item))
                    .map_err(|_| {
                        decode_error("source order exceeds supported integer range".to_string())
                    })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut query = QueryBuilder::<Sqlite>::new(
            "INSERT INTO import_jobs
             (id, batch_id, game_id, archive_path, source_kind, source_path, source_group_id,
              staging_path, planned_name, source_order, root_order, status, match_confidence,
              confidence_tier, decision) ",
        );
        query.push_values(indexed_items, |mut row, (source_order, item)| {
            row.push_bind(&item.id)
                .push_bind(&batch.id)
                .push_bind(&batch.game_id)
                .push_bind(&item.source_path)
                .push_bind(item.source_kind.as_str())
                .push_bind(&item.source_path)
                .push_bind(&item.id)
                .push_bind(&item.staging_path)
                .push_bind(&item.planned_name)
                .push_bind(source_order)
                .push("0, 'discovered', 0, 'no_match', 'pending'");
        });
        query.build().execute(&mut *conn).await?;
    }
    Ok(())
}

/// Ten bound values per item; 90 rows stay below SQLite's traditional 999
/// parameter limit while reducing per-row SQL execution overhead.
const IMPORT_JOB_INSERT_BATCH_SIZE: usize = 90;

/// Creates a Mod Inbox batch while holding SQLite's write reservation.
///
/// The active-source check and inserts share one `BEGIN IMMEDIATE` transaction,
/// so two callers cannot reserve the same source from stale snapshots.
pub async fn transition_item_status(
    db: &SqlitePool,
    item_id: &str,
    expected: ImportItemStatus,
    next: ImportItemStatus,
) -> Result<bool, sqlx::Error> {
    if !expected.can_transition_to(next) {
        return Ok(false);
    }
    let result = sqlx::query(
        "UPDATE import_jobs SET status = ?, updated_at = CURRENT_TIMESTAMP
         WHERE id = ? AND status = ?",
    )
    .bind(next.as_str())
    .bind(item_id)
    .bind(expected.as_str())
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

const IMPORT_BATCH_COLUMNS: &str =
    "id, game_id, flow, target_mode, target_object_id, target_subpath,
     source_archive_path, status, created_at, updated_at";

const IMPORT_ITEM_COLUMNS: &str =
    "id, batch_id, source_kind, source_path, archive_path, staging_path, planned_name,
     status, match_category, match_sub_category, classification_metadata, source_metadata_json,
     category_suggestions_json, canonical_suggestions_json, destination_suggestions_json,
     match_entry_key, match_alias_name, destination_object_id, match_object_id,
     destination_path, placed_path, match_confidence, confidence_tier, evidence_json,
     decision, source_fingerprint, archive_sha256, payload_manifest_json,
     duplicate_of_item_id, target_comparison_json, analysis_revision,
     analysis_ack_revision, review_gate_json, identity_match_status, diagnostics_json,
     content_kind, package_shape, result, error_msg";

pub async fn get_item(db: &SqlitePool, item_id: &str) -> Result<Option<ImportItem>, sqlx::Error> {
    let sql = format!("SELECT {IMPORT_ITEM_COLUMNS} FROM import_jobs WHERE id = ?");
    let row = sqlx::query(&sql).bind(item_id).fetch_optional(db).await?;
    row.map(map_item_row).transpose()
}

pub async fn list_batches(
    db: &SqlitePool,
    game_id: Option<&str>,
) -> Result<Vec<ImportBatch>, sqlx::Error> {
    let batch_rows = if let Some(game_id) = game_id {
        let sql = format!(
            "SELECT {IMPORT_BATCH_COLUMNS} FROM import_batches WHERE game_id = ? ORDER BY updated_at DESC LIMIT 100"
        );
        sqlx::query(&sql).bind(game_id).fetch_all(db).await?
    } else {
        let sql = format!(
            "SELECT {IMPORT_BATCH_COLUMNS} FROM import_batches ORDER BY updated_at DESC LIMIT 100"
        );
        sqlx::query(&sql).fetch_all(db).await?
    };
    if batch_rows.is_empty() {
        return Ok(Vec::new());
    }

    let mut batch_ids = Vec::with_capacity(batch_rows.len());
    for row in &batch_rows {
        batch_ids.push(row.try_get::<String, _>("id")?);
    }
    let placeholders = std::iter::repeat_n("?", batch_ids.len())
        .collect::<Vec<_>>()
        .join(", ");
    let items_sql = format!(
        "SELECT {IMPORT_ITEM_COLUMNS} FROM import_jobs WHERE batch_id IN ({placeholders}) ORDER BY source_order, root_order, id"
    );
    let mut items_query = sqlx::query(&items_sql);
    for id in &batch_ids {
        items_query = items_query.bind(id);
    }
    let item_rows = items_query.fetch_all(db).await?;
    let mut items_by_batch: std::collections::HashMap<String, Vec<ImportItem>> =
        std::collections::HashMap::with_capacity(batch_rows.len());
    for item_row in item_rows {
        let item = map_item_row(item_row)?;
        items_by_batch
            .entry(item.batch_id.clone())
            .or_default()
            .push(item);
    }

    let mut batches = Vec::with_capacity(batch_rows.len());
    for row in batch_rows {
        let id: String = row.try_get("id")?;
        let items = items_by_batch.remove(&id).unwrap_or_default();
        batches.push(map_batch_row(row, items)?);
    }
    Ok(batches)
}

pub async fn set_batch_status(
    db: &SqlitePool,
    batch_id: &str,
    status: ImportBatchStatus,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE import_batches SET status = ? WHERE id = ?")
        .bind(status.as_str())
        .bind(batch_id)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn has_batch_review_started(
    db: &SqlitePool,
    batch_id: &str,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS(
            SELECT 1 FROM import_batches
            WHERE id = ? AND review_started_at IS NOT NULL
        )",
    )
    .bind(batch_id)
    .fetch_one(db)
    .await
}

pub async fn mark_batch_review_started(
    db: &SqlitePool,
    batch_id: &str,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE import_batches
         SET review_started_at = COALESCE(review_started_at, CURRENT_TIMESTAMP)
         WHERE id = ?",
    )
    .bind(batch_id)
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn cancel_batch(db: &SqlitePool, batch_id: &str) -> Result<bool, sqlx::Error> {
    let mut tx = db.begin().await?;
    let batch = sqlx::query(
        "UPDATE import_batches SET status = 'cancelled'
         WHERE id = ?
           AND status NOT IN ('committing', 'done', 'cancelled')
           AND NOT EXISTS (
               SELECT 1 FROM import_jobs
               WHERE batch_id = ?
                 AND status IN ('committing', 'reconciling', 'metadata_pending', 'finalizing_metadata', 'partial', 'done')
           )",
    )
    .bind(batch_id)
    .bind(batch_id)
    .execute(&mut *tx)
    .await?;
    if batch.rows_affected() == 0 {
        return Ok(false);
    }
    sqlx::query(
        "UPDATE import_jobs SET status = 'cancelled', updated_at = CURRENT_TIMESTAMP
         WHERE batch_id = ? AND status NOT IN ('done', 'cancelled')",
    )
    .bind(batch_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(true)
}

pub async fn get_batch(
    db: &SqlitePool,
    batch_id: &str,
) -> Result<Option<ImportBatch>, sqlx::Error> {
    let batch_sql = format!("SELECT {IMPORT_BATCH_COLUMNS} FROM import_batches WHERE id = ?");
    let Some(row) = sqlx::query(&batch_sql)
        .bind(batch_id)
        .fetch_optional(db)
        .await?
    else {
        return Ok(None);
    };

    let items = load_batch_items(db, batch_id).await?;
    Ok(Some(map_batch_row(row, items)?))
}

pub async fn get_latest_resumable_batch(
    db: &SqlitePool,
    game_id: &str,
) -> Result<Option<ImportBatch>, sqlx::Error> {
    let batch_sql = format!(
        "SELECT {IMPORT_BATCH_COLUMNS}
         FROM import_batches
         WHERE game_id = ? AND status NOT IN ('done', 'cancelled')
         ORDER BY updated_at DESC
         LIMIT 1"
    );
    let Some(row) = sqlx::query(&batch_sql)
        .bind(game_id)
        .fetch_optional(db)
        .await?
    else {
        return Ok(None);
    };
    let batch_id: String = row.try_get("id")?;
    let items = load_batch_items(db, &batch_id).await?;
    Ok(Some(map_batch_row(row, items)?))
}

async fn load_batch_items(db: &SqlitePool, batch_id: &str) -> Result<Vec<ImportItem>, sqlx::Error> {
    let items_sql = format!(
        "SELECT {IMPORT_ITEM_COLUMNS} FROM import_jobs WHERE batch_id = ? ORDER BY source_order, root_order, id"
    );
    let item_rows = sqlx::query(&items_sql).bind(batch_id).fetch_all(db).await?;
    let mut items = Vec::with_capacity(item_rows.len());
    for item_row in item_rows {
        items.push(map_item_row(item_row)?);
    }
    Ok(items)
}

#[cfg(test)]
mod active_source_tests;

#[cfg(test)]
mod tests;

mod mod_inbox;
mod staged_roots;
pub use mod_inbox::*;
pub use staged_roots::*;
mod analysis;
mod commit_recovery;
mod decisions;
mod mapping;
pub use analysis::*;
pub use commit_recovery::*;
pub use decisions::*;
use mapping::*;
