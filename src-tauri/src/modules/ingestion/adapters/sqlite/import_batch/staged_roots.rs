use super::decode_error;
use sqlx::{Row, SqlitePool};
#[derive(Debug, Clone)]
pub struct StagedRootRecord {
    pub id: String,
    pub staging_path: String,
    pub planned_name: String,
}

pub async fn replace_archive_item_with_roots(
    db: &SqlitePool,
    item_id: &str,
    roots: &[StagedRootRecord],
) -> Result<bool, sqlx::Error> {
    if roots.is_empty() {
        return Ok(false);
    }
    let mut tx = db.begin().await?;
    let Some(source) = sqlx::query(
        "SELECT batch_id, game_id, download_id, source_kind, source_path, source_group_id,
                archive_path, source_order
         FROM import_jobs WHERE id = ? AND status = 'discovered'",
    )
    .bind(item_id)
    .fetch_optional(&mut *tx)
    .await?
    else {
        return Ok(false);
    };
    let batch_id: String = source.try_get("batch_id")?;
    let game_id: Option<String> = source.try_get("game_id")?;
    let download_id: Option<String> = source.try_get("download_id")?;
    let source_kind: String = source.try_get("source_kind")?;
    let source_path: Option<String> = source.try_get("source_path")?;
    let source_group_id: Option<String> = source.try_get("source_group_id")?;
    let archive_path: Option<String> = source.try_get("archive_path")?;
    let source_order: i64 = source.try_get("source_order")?;

    sqlx::query(
        "UPDATE import_jobs
         SET staging_path = ?, planned_name = ?, root_order = 0, status = 'staged', updated_at = CURRENT_TIMESTAMP
         WHERE id = ? AND status = 'discovered'",
    )
    .bind(&roots[0].staging_path)
    .bind(&roots[0].planned_name)
    .bind(item_id)
    .execute(&mut *tx)
    .await?;

    for (root_order, root) in roots[1..].iter().enumerate() {
        sqlx::query(
            "INSERT INTO import_jobs
             (id, batch_id, download_id, game_id, archive_path, source_kind, source_path,
              source_group_id, staging_path, planned_name, status, match_confidence,
              confidence_tier, decision, source_order, root_order)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 'staged', 0, 'no_match', 'pending', ?, ?)",
        )
        .bind(&root.id)
        .bind(&batch_id)
        .bind(&download_id)
        .bind(&game_id)
        .bind(&archive_path)
        .bind(&source_kind)
        .bind(&source_path)
        .bind(&source_group_id)
        .bind(&root.staging_path)
        .bind(&root.planned_name)
        .bind(source_order)
        .bind(
            i64::try_from(root_order + 1).map_err(|_| {
                decode_error("root order exceeds supported integer range".to_string())
            })?,
        )
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(true)
}

pub async fn list_terminal_batch_ids_for_staging_cleanup(
    db: &SqlitePool,
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT id FROM import_batches WHERE status IN ('done', 'cancelled') ORDER BY updated_at",
    )
    .fetch_all(db)
    .await
}

/// Returns paths that must survive startup staging cleanup because a resumable
/// import batch still references them.
pub async fn list_active_staging_paths(db: &SqlitePool) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT j.staging_path
         FROM import_jobs j
         JOIN import_batches b ON b.id = j.batch_id
         WHERE b.status NOT IN ('done', 'cancelled')
           AND j.staging_path IS NOT NULL
           AND j.staging_path <> ''",
    )
    .fetch_all(db)
    .await
}
