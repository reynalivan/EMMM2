use super::{decode_error, insert_batch_records, CreateImportBatchRecord, NewImportItemRecord};
use crate::modules::ingestion::application::import_batch::types::{
    ImportItemStatus, ImportSourceKind,
};
use sqlx::{Row, SqlitePool};
use std::str::FromStr;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModInboxHistoryRow {
    pub source_group_id: String,
    pub source_path: String,
    pub source_kind: ImportSourceKind,
    pub processed_source_path: Option<String>,
    pub source_processed_at: String,
    pub source_deleted_at: Option<String>,
    pub destination_object_id: Option<String>,
    pub object_name: Option<String>,
    pub placed_path: String,
    pub planned_name: String,
    pub status: ImportItemStatus,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveModInboxSource {
    pub source_path: String,
    pub batch_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModInboxSourceProcessingState {
    pub processed_source_path: Option<String>,
    pub source_processed_at: Option<String>,
}

pub async fn create_mod_inbox_batch_if_sources_available(
    db: &SqlitePool,
    batch: &CreateImportBatchRecord,
    items: &[NewImportItemRecord],
) -> Result<Option<ActiveModInboxSource>, sqlx::Error> {
    let mut conn = db.acquire().await?;
    sqlx::query("BEGIN IMMEDIATE").execute(&mut *conn).await?;
    let operation = async {
        for item_chunk in items.chunks(ACTIVE_SOURCE_PATH_BATCH_SIZE) {
            let placeholders = std::iter::repeat_n("?", item_chunk.len())
                .collect::<Vec<_>>()
                .join(", ");
            let sql = format!(
                "SELECT j.source_path, b.id AS batch_id
                 FROM import_jobs j
                 JOIN import_batches b ON b.id = j.batch_id
                 WHERE b.game_id = ? AND b.flow = 'ready_to_move'
                   AND b.status NOT IN ('done', 'failed', 'cancelled')
                   AND j.source_path COLLATE NOCASE IN ({placeholders})
                 ORDER BY b.updated_at DESC
                 LIMIT 1"
            );
            let mut query = sqlx::query(&sql).bind(&batch.game_id);
            for item in item_chunk {
                query = query.bind(&item.source_path);
            }
            if let Some(row) = query.fetch_optional(&mut *conn).await? {
                return Ok(Some(ActiveModInboxSource {
                    source_path: row.try_get("source_path")?,
                    batch_id: row.try_get("batch_id")?,
                }));
            }
        }
        insert_batch_records(&mut conn, batch, items).await?;
        Ok(None)
    }
    .await;

    match operation {
        Ok(None) => {
            sqlx::query("COMMIT").execute(&mut *conn).await?;
            Ok(None)
        }
        Ok(Some(conflict)) => {
            sqlx::query("ROLLBACK").execute(&mut *conn).await?;
            Ok(Some(conflict))
        }
        Err(error) => {
            let _ = sqlx::query("ROLLBACK").execute(&mut *conn).await;
            Err(error)
        }
    }
}

pub async fn list_mod_inbox_history_rows(
    db: &SqlitePool,
    game_id: &str,
) -> Result<Vec<ModInboxHistoryRow>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT COALESCE(j.source_group_id, j.id) AS source_group_id,
                j.source_path, j.source_kind, j.processed_source_path,
                j.source_processed_at, j.source_deleted_at,
                COALESCE(m.object_id, j.destination_object_id, j.match_object_id)
                    AS destination_object_id,
                o.name AS object_name, COALESCE(m.folder_path, j.placed_path) AS placed_path,
                j.planned_name, j.status
         FROM import_jobs j
         JOIN import_batches b ON b.id = j.batch_id
         LEFT JOIN mods m ON m.id = j.destination_mod_id
         LEFT JOIN objects o ON o.id = COALESCE(m.object_id, j.destination_object_id, j.match_object_id)
         WHERE j.game_id = ? AND b.game_id = j.game_id AND b.flow = 'ready_to_move'
           AND j.source_processed_at IS NOT NULL AND j.placed_path IS NOT NULL
         ORDER BY j.source_processed_at DESC, source_group_id, j.created_at, j.id",
    )
    .bind(game_id)
    .fetch_all(db)
    .await?;

    rows.into_iter()
        .map(|row| {
            Ok(ModInboxHistoryRow {
                source_group_id: row.try_get("source_group_id")?,
                source_path: row.try_get("source_path")?,
                source_kind: ImportSourceKind::from_str(row.try_get::<&str, _>("source_kind")?)
                    .map_err(decode_error)?,
                processed_source_path: row.try_get("processed_source_path")?,
                source_processed_at: row.try_get("source_processed_at")?,
                source_deleted_at: row.try_get("source_deleted_at")?,
                destination_object_id: row.try_get("destination_object_id")?,
                object_name: row.try_get("object_name")?,
                placed_path: row.try_get("placed_path")?,
                planned_name: row.try_get("planned_name")?,
                status: ImportItemStatus::from_str(row.try_get::<&str, _>("status")?)
                    .map_err(decode_error)?,
            })
        })
        .collect()
}

pub async fn list_active_mod_inbox_sources(
    db: &SqlitePool,
    game_id: &str,
) -> Result<Vec<ActiveModInboxSource>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT j.source_path, b.id AS batch_id
         FROM import_jobs j
         JOIN import_batches b ON b.id = j.batch_id
         WHERE b.game_id = ? AND b.flow = 'ready_to_move'
           AND b.status NOT IN ('done', 'failed', 'cancelled')
         GROUP BY j.source_path, b.id
         ORDER BY b.updated_at DESC",
    )
    .bind(game_id)
    .fetch_all(db)
    .await?;
    rows.into_iter()
        .map(|row| {
            Ok(ActiveModInboxSource {
                source_path: row.try_get("source_path")?,
                batch_id: row.try_get("batch_id")?,
            })
        })
        .collect()
}

/// SQLite permits a limited number of bind parameters per statement. Keep the
/// game id plus selected source paths safely below the commonly configured 999.
const ACTIVE_SOURCE_PATH_BATCH_SIZE: usize = 900;

pub async fn list_active_mod_inbox_sources_for_paths(
    db: &SqlitePool,
    game_id: &str,
    source_paths: &[String],
) -> Result<Vec<ActiveModInboxSource>, sqlx::Error> {
    let mut sources = Vec::new();
    for path_chunk in source_paths.chunks(ACTIVE_SOURCE_PATH_BATCH_SIZE) {
        let placeholders = std::iter::repeat_n("?", path_chunk.len())
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!(
            "SELECT j.source_path, b.id AS batch_id
             FROM import_jobs j
             JOIN import_batches b ON b.id = j.batch_id
             WHERE b.game_id = ? AND b.flow = 'ready_to_move'
               AND b.status NOT IN ('done', 'failed', 'cancelled')
               AND j.source_path COLLATE NOCASE IN ({placeholders})
             GROUP BY j.source_path, b.id
             ORDER BY b.updated_at DESC"
        );
        let mut query = sqlx::query(&sql).bind(game_id);
        for path in path_chunk {
            query = query.bind(path);
        }
        let rows = query.fetch_all(db).await?;
        for row in rows {
            sources.push(ActiveModInboxSource {
                source_path: row.try_get("source_path")?,
                batch_id: row.try_get("batch_id")?,
            });
        }
    }
    Ok(sources)
}

#[cfg(test)]
pub async fn mark_mod_inbox_source_processed(
    db: &SqlitePool,
    batch_id: &str,
    source_path: &str,
    processed_source_path: Option<&str>,
) -> Result<u64, sqlx::Error> {
    complete_mod_inbox_source_processing(db, batch_id, source_path, processed_source_path).await
}

pub async fn plan_mod_inbox_source_processing(
    db: &SqlitePool,
    batch_id: &str,
    source_path: &str,
    processed_source_path: &str,
) -> Result<u64, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE import_jobs
         SET processed_source_path = ?,
             updated_at = CURRENT_TIMESTAMP
         WHERE batch_id = ? AND source_path = ? AND source_processed_at IS NULL",
    )
    .bind(processed_source_path)
    .bind(batch_id)
    .bind(source_path)
    .execute(db)
    .await?;
    Ok(result.rows_affected())
}

pub async fn complete_mod_inbox_source_processing(
    db: &SqlitePool,
    batch_id: &str,
    source_path: &str,
    processed_source_path: Option<&str>,
) -> Result<u64, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE import_jobs
         SET processed_source_path = COALESCE(?, processed_source_path),
             source_processed_at = COALESCE(source_processed_at, CURRENT_TIMESTAMP),
             updated_at = CURRENT_TIMESTAMP
         WHERE batch_id = ? AND source_path = ?",
    )
    .bind(processed_source_path)
    .bind(batch_id)
    .bind(source_path)
    .execute(db)
    .await?;
    Ok(result.rows_affected())
}

pub async fn get_mod_inbox_source_processing_state(
    db: &SqlitePool,
    batch_id: &str,
    source_path: &str,
) -> Result<Option<ModInboxSourceProcessingState>, sqlx::Error> {
    sqlx::query(
        "SELECT MAX(processed_source_path) AS processed_source_path,
                MAX(source_processed_at) AS source_processed_at
         FROM import_jobs WHERE batch_id = ? AND source_path = ?",
    )
    .bind(batch_id)
    .bind(source_path)
    .fetch_optional(db)
    .await?
    .map(|row| {
        Ok(ModInboxSourceProcessingState {
            processed_source_path: row.try_get("processed_source_path")?,
            source_processed_at: row.try_get("source_processed_at")?,
        })
    })
    .transpose()
}

pub async fn mark_mod_inbox_source_deleted_tx(
    conn: &mut sqlx::SqliteConnection,
    game_id: &str,
    source_group_id: &str,
) -> Result<u64, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE import_jobs
         SET source_deleted_at = COALESCE(source_deleted_at, CURRENT_TIMESTAMP),
             updated_at = CURRENT_TIMESTAMP
         WHERE COALESCE(source_group_id, id) = ?
           AND processed_source_path IS NOT NULL
           AND batch_id IN (SELECT id FROM import_batches WHERE game_id = ? AND flow = 'ready_to_move')",
    )
    .bind(source_group_id)
    .bind(game_id)
    .execute(conn)
    .await?;
    Ok(result.rows_affected())
}

#[allow(dead_code)]
pub async fn mark_mod_inbox_source_deleted(
    db: &SqlitePool,
    game_id: &str,
    source_group_id: &str,
) -> Result<u64, sqlx::Error> {
    let mut conn = db.acquire().await?;
    mark_mod_inbox_source_deleted_tx(&mut conn, game_id, source_group_id).await
}
