use super::*;

pub async fn set_item_failure(
    db: &SqlitePool,
    item_id: &str,
    message: &str,
) -> Result<(), sqlx::Error> {
    let diagnostics_json = serde_json::to_string(&[failure_diagnostic(message)])
        .map_err(|error| decode_error(format!("could not encode import diagnostic: {error}")))?;
    sqlx::query(
        "UPDATE import_jobs
         SET status = 'failed', error_msg = ?, diagnostics_json = ?, updated_at = CURRENT_TIMESTAMP
         WHERE id = ? AND status NOT IN ('done', 'cancelled')",
    )
    .bind(message)
    .bind(diagnostics_json)
    .bind(item_id)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn restore_item_after_rollback(
    db: &SqlitePool,
    item_id: &str,
    message: &str,
) -> Result<(), sqlx::Error> {
    let result = sqlx::query(
        "UPDATE import_jobs
         SET status = 'ready', placed_path = NULL, result = 'rolled_back',
             error_msg = ?, updated_at = CURRENT_TIMESTAMP
         WHERE id = ? AND status IN ('committing', 'reconciling')",
    )
    .bind(message)
    .bind(item_id)
    .execute(db)
    .await?;
    if result.rows_affected() == 0 {
        return Err(sqlx::Error::RowNotFound);
    }
    Ok(())
}

pub async fn begin_batch_commit(
    db: &SqlitePool,
    batch_id: &str,
    item_ids: &[String],
) -> Result<bool, sqlx::Error> {
    if item_ids.is_empty() {
        return Ok(false);
    }
    let mut tx = db.begin().await?;
    let batch = sqlx::query(
        "UPDATE import_batches SET status = 'committing'
         WHERE id = ?
           AND status IN ('awaiting_review', 'ready', 'partial')
           AND review_started_at IS NOT NULL",
    )
    .bind(batch_id)
    .execute(&mut *tx)
    .await?;
    if batch.rows_affected() == 0 {
        return Ok(false);
    }
    let unique_ids = dedup_item_ids(item_ids);
    for chunk in unique_ids.chunks(200) {
        let mut builder = sqlx::QueryBuilder::new(
            "UPDATE import_jobs SET status = 'committing', error_msg = NULL, updated_at = CURRENT_TIMESTAMP WHERE batch_id = ",
        );
        builder.push_bind(batch_id);
        builder.push(
            " AND status = 'ready' AND analysis_revision > 0 AND ((identity_match_status = 'auto_matched' AND json_array_length(review_gate_json, '$.reasons') = 0) OR analysis_ack_revision = analysis_revision) AND id IN (",
        );
        let mut separated = builder.separated(", ");
        for item_id in chunk {
            separated.push_bind(*item_id);
        }
        separated.push_unseparated(")");
        let item = builder.build().execute(&mut *tx).await?;
        if item.rows_affected() != chunk.len() as u64 {
            tx.rollback().await?;
            return Ok(false);
        }
    }
    tx.commit().await?;
    Ok(true)
}

pub async fn set_commit_item_state(
    db: &SqlitePool,
    item_id: &str,
    status: ImportItemStatus,
    destination_path: Option<&str>,
    result: Option<&str>,
    error: Option<&str>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE import_jobs
         SET status = ?, destination_path = COALESCE(?, destination_path),
             placed_path = COALESCE(?, placed_path), result = ?, error_msg = ?,
             updated_at = CURRENT_TIMESTAMP
         WHERE id = ?",
    )
    .bind(status.as_str())
    .bind(destination_path)
    .bind(destination_path)
    .bind(result)
    .bind(error)
    .bind(item_id)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn bind_reconciled_destination(
    db: &SqlitePool,
    item_id: &str,
    object_id: &str,
    mod_id: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE import_jobs
         SET match_object_id = ?, destination_mod_id = ?, updated_at = CURRENT_TIMESTAMP
         WHERE id = ?",
    )
    .bind(object_id)
    .bind(mod_id)
    .bind(item_id)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn prepare_items_for_recovery(
    db: &SqlitePool,
    batch_id: &str,
    item_ids: &[String],
) -> Result<bool, sqlx::Error> {
    if item_ids.is_empty() {
        return Ok(false);
    }
    let mut tx = db.begin().await?;
    let batch = sqlx::query(
        "UPDATE import_batches SET status = 'committing', updated_at = CURRENT_TIMESTAMP
         WHERE id = ? AND status IN ('partial', 'committing', 'awaiting_review', 'ready')",
    )
    .bind(batch_id)
    .execute(&mut *tx)
    .await?;
    if batch.rows_affected() != 1 {
        return Ok(false);
    }
    let unique_ids = dedup_item_ids(item_ids);
    for chunk in unique_ids.chunks(200) {
        let mut builder = sqlx::QueryBuilder::new(
            "UPDATE import_jobs
             SET status = CASE
                 WHEN status IN ('partial', 'reconciling') THEN 'reconciling'
                 WHEN status IN ('metadata_pending', 'finalizing_metadata') THEN 'finalizing_metadata'
                 ELSE status END,
                 error_msg = NULL, updated_at = CURRENT_TIMESTAMP
             WHERE batch_id = ",
        );
        builder.push_bind(batch_id);
        builder.push(
            " AND status IN ('partial', 'reconciling', 'metadata_pending', 'finalizing_metadata') AND id IN (",
        );
        let mut separated = builder.separated(", ");
        for item_id in chunk {
            separated.push_bind(*item_id);
        }
        separated.push_unseparated(")");
        let item = builder.build().execute(&mut *tx).await?;
        if item.rows_affected() != chunk.len() as u64 {
            tx.rollback().await?;
            return Ok(false);
        }
    }
    tx.commit().await?;
    Ok(true)
}

/// Makes every crash-interrupted import phase visible and resumable again.
///
/// A Mod Inbox source is deliberately left `partial/archive_pending` when
/// its children reached `done` before source finalization/history completed.
/// The commit coordinator can then idempotently finish the inbox operation.
pub async fn recover_interrupted_batch_states(db: &SqlitePool) -> Result<u64, sqlx::Error> {
    let mut tx = db.begin().await?;
    let metadata = sqlx::query(
        "UPDATE import_jobs SET status = 'metadata_pending',
                result = 'metadata_pending',
                error_msg = COALESCE(error_msg, 'Interrupted while finalizing metadata'),
                updated_at = CURRENT_TIMESTAMP
         WHERE status = 'finalizing_metadata'",
    )
    .execute(&mut *tx)
    .await?
    .rows_affected();
    let completed_metadata = sqlx::query(
        "UPDATE import_jobs
         SET error_msg = NULL, result = COALESCE(result, 'done'), updated_at = CURRENT_TIMESTAMP
         WHERE status = 'done' AND error_msg = 'Interrupted while finalizing metadata'",
    )
    .execute(&mut *tx)
    .await?
    .rows_affected();
    let archive_pending = sqlx::query(
        "UPDATE import_jobs
         SET status = 'partial', result = 'archive_pending',
             error_msg = COALESCE(error_msg, 'ReadyToMove archive finalization was interrupted'),
             updated_at = CURRENT_TIMESTAMP
         WHERE status = 'done'
           AND batch_id IN (
             SELECT id FROM import_batches
             WHERE flow = 'ready_to_move' AND status = 'committing'
           )",
    )
    .execute(&mut *tx)
    .await?
    .rows_affected();
    let analyzing = sqlx::query(
        "UPDATE import_batches SET status = 'partial', updated_at = CURRENT_TIMESTAMP
         WHERE status = 'analyzing'",
    )
    .execute(&mut *tx)
    .await?
    .rows_affected();
    let metadata_batches = sqlx::query(
        "UPDATE import_batches SET status = 'partial', updated_at = CURRENT_TIMESTAMP
         WHERE status = 'committing'
           AND id IN (
             SELECT DISTINCT batch_id FROM import_jobs
             WHERE status IN ('metadata_pending', 'partial')
           )",
    )
    .execute(&mut *tx)
    .await?
    .rows_affected();
    let completed = sqlx::query(
        "UPDATE import_batches SET status = 'done', updated_at = CURRENT_TIMESTAMP
         WHERE status = 'committing'
           AND EXISTS (SELECT 1 FROM import_jobs WHERE batch_id = import_batches.id)
           AND NOT EXISTS (
             SELECT 1 FROM import_jobs
             WHERE batch_id = import_batches.id AND status <> 'done'
           )",
    )
    .execute(&mut *tx)
    .await?
    .rows_affected();
    tx.commit().await?;
    Ok(metadata + completed_metadata + archive_pending + analyzing + metadata_batches + completed)
}

pub async fn reset_failed_item_for_staging(
    db: &SqlitePool,
    item_id: &str,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE import_jobs
         SET status = 'discovered', staging_path = NULL, error_msg = NULL,
             result = NULL, updated_at = CURRENT_TIMESTAMP
         WHERE id = ? AND status = 'failed'",
    )
    .bind(item_id)
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn mark_ready_to_move_archive_pending(
    db: &SqlitePool,
    batch_id: &str,
    message: &str,
) -> Result<u64, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE import_jobs
         SET status = 'partial', result = 'archive_pending', error_msg = ?,
             updated_at = CURRENT_TIMESTAMP
         WHERE batch_id = ? AND staging_path IS NOT NULL
           AND source_processed_at IS NULL
           AND (status = 'done' OR (status = 'partial' AND result = 'archive_pending'))",
    )
    .bind(message)
    .bind(batch_id)
    .execute(db)
    .await?;
    set_batch_status(db, batch_id, ImportBatchStatus::Partial).await?;
    Ok(result.rows_affected())
}

fn dedup_item_ids(item_ids: &[String]) -> Vec<&str> {
    let mut seen = std::collections::BTreeSet::new();
    item_ids
        .iter()
        .map(String::as_str)
        .filter(|id| seen.insert(*id))
        .collect()
}

pub async fn complete_ready_to_move_archive_pending(
    db: &SqlitePool,
    batch_id: &str,
) -> Result<u64, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE import_jobs
         SET status = 'done', result = 'done', error_msg = NULL,
             updated_at = CURRENT_TIMESTAMP
         WHERE batch_id = ? AND status = 'partial' AND result = 'archive_pending'",
    )
    .bind(batch_id)
    .execute(db)
    .await?;
    Ok(result.rows_affected())
}

pub async fn finish_batch_from_items(
    db: &SqlitePool,
    batch_id: &str,
) -> Result<ImportBatchStatus, sqlx::Error> {
    let statuses =
        sqlx::query_scalar::<_, String>("SELECT status FROM import_jobs WHERE batch_id = ?")
            .bind(batch_id)
            .fetch_all(db)
            .await?;
    let all_cancelled = !statuses.is_empty() && statuses.iter().all(|status| status == "cancelled");
    let all_terminal = !statuses.is_empty()
        && statuses
            .iter()
            .all(|status| matches!(status.as_str(), "done" | "skipped" | "cancelled"));
    let has_incomplete_terminal = statuses
        .iter()
        .any(|status| matches!(status.as_str(), "failed" | "metadata_pending" | "partial"));
    let status = if all_cancelled {
        ImportBatchStatus::Cancelled
    } else if all_terminal {
        ImportBatchStatus::Done
    } else if has_incomplete_terminal {
        ImportBatchStatus::Partial
    } else {
        ImportBatchStatus::AwaitingReview
    };
    set_batch_status(db, batch_id, status).await?;
    Ok(status)
}
