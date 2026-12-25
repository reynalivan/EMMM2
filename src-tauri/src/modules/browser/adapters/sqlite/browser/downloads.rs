//! `browser_downloads` persistence.

use crate::modules::browser::domain::browser::{
    BrowserDownloadDto, BrowserGameBananaProvenance, DiscoverDownloadMeta,
};
use sqlx::{Row, SqlitePool};

/// Completed download record eligible for opt-in LRU disk-cache pruning.
pub struct PrunableDownloadRow {
    pub id: String,
    pub file_path: String,
}

/// Terminal download metadata retained for an explicit retry request.
pub struct RetryableDownloadRow {
    pub game_id: String,
    pub session_id: Option<String>,
    pub filename: String,
    pub file_path: Option<String>,
    pub status: String,
    pub error_msg: Option<String>,
    pub source_url: Option<String>,
    pub origin_page_url: Option<String>,
    pub gamebanana_item_type: Option<String>,
    pub gamebanana_item_id: Option<i64>,
    pub discover_meta_json: Option<String>,
    pub tab_label: Option<String>,
}

/// Persist a WebView2 operation state. Unlike the fallback worker, an
/// interrupted native operation may remain resumable while its WebView lives.
#[allow(clippy::too_many_arguments)]
pub async fn update_native_status(
    db: &SqlitePool,
    download_id: &str,
    status: &str,
    bytes_received: Option<i64>,
    bytes_total: Option<i64>,
    error_msg: Option<&str>,
    file_path: Option<&str>,
    can_resume: bool,
    finished_at: Option<String>,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        r#"UPDATE browser_downloads SET
            status         = ?,
            bytes_received = COALESCE(?, bytes_received),
            bytes_total    = COALESCE(?, bytes_total),
            error_msg      = ?,
            can_resume     = ?,
            file_path      = COALESCE(?, file_path),
            finished_at    = ?
          WHERE id = ? AND status NOT IN ('finished', 'canceled', 'imported')
            AND (status != 'failed' OR can_resume = 1)"#,
    )
    .bind(status)
    .bind(bytes_received)
    .bind(bytes_total)
    .bind(error_msg)
    .bind(i64::from(can_resume))
    .bind(file_path)
    .bind(finished_at)
    .bind(download_id)
    .execute(db)
    .await?;
    Ok(result.rows_affected() > 0)
}

pub async fn mark_downloaded_sources_imported(
    db: &SqlitePool,
    source_paths: &[String],
) -> Result<Vec<(String, String)>, sqlx::Error> {
    if source_paths.is_empty() {
        return Ok(Vec::new());
    }
    let mut variants = Vec::with_capacity(source_paths.len() * 2);
    for source_path in source_paths {
        let backslash = source_path.replace('/', "\\");
        let slash = source_path.replace('\\', "/");
        if !variants.contains(&backslash) {
            variants.push(backslash);
        }
        if !variants.contains(&slash) {
            variants.push(slash);
        }
    }

    let mut tx = db.begin().await?;
    let mut updated = Vec::new();
    for chunk in variants.chunks(200) {
        let placeholders = std::iter::repeat_n("?", chunk.len())
            .collect::<Vec<_>>()
            .join(", ");
        let select_sql = format!(
            "SELECT id, game_id
               FROM browser_downloads
              WHERE status = 'finished'
                AND file_path IN ({placeholders}) COLLATE NOCASE"
        );
        let mut select_query = sqlx::query(&select_sql);
        for variant in chunk {
            select_query = select_query.bind(variant);
        }
        let rows = select_query.fetch_all(&mut *tx).await?;
        if rows.is_empty() {
            continue;
        }
        let ids: Vec<(String, String)> = rows
            .into_iter()
            .filter_map(|row| {
                Some((
                    row.try_get::<String, _>("id").ok()?,
                    row.try_get::<String, _>("game_id").ok()?,
                ))
            })
            .collect();
        let id_placeholders = std::iter::repeat_n("?", ids.len())
            .collect::<Vec<_>>()
            .join(", ");
        let update_sql = format!(
            "UPDATE browser_downloads
                SET status = 'imported'
              WHERE status = 'finished'
                AND id IN ({id_placeholders})"
        );
        let mut update_query = sqlx::query(&update_sql);
        for (id, _) in &ids {
            update_query = update_query.bind(id);
        }
        let res = update_query.execute(&mut *tx).await?;
        if res.rows_affected() > 0 {
            updated.extend(ids);
        }
    }
    tx.commit().await?;
    Ok(updated)
}

/// Insert a new `requested` download record.
pub struct NewDownloadRow<'a> {
    pub id: &'a str,
    pub game_id: &'a str,
    pub session_id: Option<&'a str>,
    pub filename: &'a str,
    pub source_url: &'a str,
    pub file_path: &'a str,
    pub queue_order: i64,
    pub started_at: &'a str,
    pub tab_label: Option<&'a str>,
    pub origin_page_url: Option<&'a str>,
    pub gamebanana_item_type: Option<&'a str>,
    pub gamebanana_item_id: Option<u64>,
    pub discover_meta_json: Option<&'a str>,
}

pub async fn insert_download(
    db: &SqlitePool,
    download: NewDownloadRow<'_>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"INSERT INTO browser_downloads
           (id, game_id, session_id, filename, file_path, source_url, status, bytes_received, can_resume, queue_order, started_at, tab_label,
            origin_page_url, gamebanana_item_type, gamebanana_item_id, discover_meta_json)
           VALUES (?, ?, ?, ?, ?, ?, 'requested', 0, 0, ?, ?, ?, ?, ?, ?, ?)"#,
    )
    .bind(download.id)
    .bind(download.game_id)
    .bind(download.session_id)
    .bind(download.filename)
    .bind(download.file_path)
    .bind(download.source_url)
    .bind(download.queue_order)
    .bind(download.started_at)
    .bind(download.tab_label)
    .bind(download.origin_page_url)
    .bind(download.gamebanana_item_type)
    .bind(download.gamebanana_item_id.map(|value| value as i64))
    .bind(download.discover_meta_json)
    .execute(db)
    .await?;
    Ok(())
}

/// Return provenance only for a finished Discover source whose current size and
/// content hash still match the completed browser download.
pub async fn find_gamebanana_provenance_for_source_path(
    db: &SqlitePool,
    game_id: &str,
    source_path: &str,
    source_size_bytes: i64,
    source_sha256: &str,
) -> Result<Option<BrowserGameBananaProvenance>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT origin_page_url, gamebanana_item_type, gamebanana_item_id, discover_meta_json
           FROM browser_downloads
          WHERE game_id = ?
            AND file_path = ? COLLATE NOCASE
            AND origin_page_url IS NOT NULL
            AND gamebanana_item_type IS NOT NULL
            AND gamebanana_item_id IS NOT NULL
            AND status = 'finished'
            AND bytes_received = ?
            AND gamebanana_content_sha256 = ?
          ORDER BY started_at DESC, queue_order DESC
          LIMIT 1",
    )
    .bind(game_id)
    .bind(source_path)
    .bind(source_size_bytes)
    .bind(source_sha256)
    .fetch_optional(db)
    .await?;

    row.map(|row| {
        let item_id = row.try_get::<i64, _>("gamebanana_item_id")?;
        Ok(BrowserGameBananaProvenance {
            origin_page_url: row.try_get("origin_page_url")?,
            item_type: row.try_get("gamebanana_item_type")?,
            item_id: u64::try_from(item_id).map_err(|_| {
                sqlx::Error::Decode("negative GameBanana item id in browser download".into())
            })?,
            discover_meta_json: row.try_get("discover_meta_json")?,
        })
    })
    .transpose()
}

/// Save the completed content hash only for a verified GameBanana download.
pub async fn store_gamebanana_content_hash(
    db: &SqlitePool,
    download_id: &str,
    content_sha256: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE browser_downloads
            SET gamebanana_content_sha256 = ?
          WHERE id = ?
            AND status = 'finished'
            AND origin_page_url IS NOT NULL
            AND gamebanana_item_type IS NOT NULL
            AND gamebanana_item_id IS NOT NULL",
    )
    .bind(content_sha256)
    .bind(download_id)
    .execute(db)
    .await?;
    Ok(())
}

/// Update status plus optional progress columns. `finished_at` is only applied
/// when `Some` (the caller decides which statuses are terminal).
#[allow(clippy::too_many_arguments)]
pub async fn cancel_non_terminal_status(
    db: &SqlitePool,
    download_id: &str,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE browser_downloads
         SET status = 'canceled', error_msg = NULL, can_resume = 0
         WHERE id = ? AND status IN ('requested', 'in_progress', 'paused')",
    )
    .bind(download_id)
    .execute(db)
    .await?;
    Ok(result.rows_affected() > 0)
}

#[allow(clippy::too_many_arguments)]
pub async fn update_status(
    db: &SqlitePool,
    download_id: &str,
    status: &str,
    bytes_received: Option<i64>,
    bytes_total: Option<i64>,
    error_msg: Option<&str>,
    file_path: Option<&str>,
    finished_at: Option<String>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"UPDATE browser_downloads SET
            status         = ?,
            bytes_received = COALESCE(?, bytes_received),
            bytes_total    = COALESCE(?, bytes_total),
            error_msg      = ?,
            can_resume     = 0,
            file_path      = COALESCE(?, file_path),
            finished_at    = COALESCE(?, finished_at)
          WHERE id = ?"#,
    )
    .bind(status)
    .bind(bytes_received)
    .bind(bytes_total)
    .bind(error_msg)
    .bind(file_path)
    .bind(finished_at)
    .bind(download_id)
    .execute(db)
    .await?;
    Ok(())
}

/// Fail every transfer left in flight: the reqwest stream dies with the process
/// and nothing resumes it, so those rows would otherwise sit in `in_progress`
/// forever. Returns the number of rows recovered.
pub async fn fail_interrupted_downloads(db: &SqlitePool) -> Result<u64, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE browser_downloads
            SET status = 'failed',
                error_msg = COALESCE(error_msg, 'Interrupted by app restart'),
                can_resume = 0,
                finished_at = COALESCE(finished_at, strftime('%Y-%m-%dT%H:%M:%S', 'now'))
          WHERE status IN ('requested', 'in_progress', 'paused')",
    )
    .execute(db)
    .await?;
    Ok(result.rows_affected())
}

fn parse_discover_summary(raw: Option<String>) -> (Option<String>, Option<String>) {
    let Some(meta) = raw
        .as_deref()
        .and_then(|json| serde_json::from_str::<DiscoverDownloadMeta>(json).ok())
    else {
        return (None, None);
    };
    let thumb = meta.local_thumbnail_path.or(meta.thumbnail_url);
    let cat = meta.gb_category_name.or(meta.mapped_category);
    (thumb, cat)
}

fn map_download_row(row: &sqlx::sqlite::SqliteRow) -> Result<BrowserDownloadDto, sqlx::Error> {
    let discover_meta_raw: Option<String> = row.try_get("discover_meta_json")?;
    let (thumbnail_path, category_name) = parse_discover_summary(discover_meta_raw);
    Ok(BrowserDownloadDto {
        id: row.try_get("id")?,
        game_id: row.try_get("game_id")?,
        session_id: row.try_get("session_id")?,
        filename: row.try_get("filename")?,
        file_path: row.try_get("file_path")?,
        source_url: row.try_get("source_url")?,
        status: row.try_get("status")?,
        bytes_total: row.try_get("bytes_total")?,
        bytes_received: row.try_get("bytes_received")?,
        error_msg: row.try_get("error_msg")?,
        can_resume: Some(row.try_get("can_resume")?),
        tab_label: row.try_get("tab_label")?,
        queue_order: row.try_get("queue_order")?,
        started_at: row.try_get("started_at")?,
        finished_at: row.try_get("finished_at")?,
        gamebanana_item_id: row.try_get("gamebanana_item_id")?,
        thumbnail_path,
        category_name,
        file_missing: false,
    })
}

/// List the 200 most recent downloads.
pub async fn list_downloads(
    db: &SqlitePool,
    game_id: &str,
) -> Result<Vec<BrowserDownloadDto>, sqlx::Error> {
    let rows = sqlx::query(
        r#"SELECT id, game_id, session_id, filename, file_path, source_url,
                  status, bytes_total, bytes_received, error_msg, can_resume, tab_label, queue_order,
                  started_at, finished_at, gamebanana_item_id, discover_meta_json
           FROM browser_downloads WHERE game_id = ?
           ORDER BY started_at DESC, queue_order DESC
           LIMIT 200"#,
    )
    .bind(game_id)
    .fetch_all(db)
    .await?;
    rows.iter().map(map_download_row).collect()
}

pub async fn get_download_by_id(
    db: &SqlitePool,
    download_id: &str,
) -> Result<Option<BrowserDownloadDto>, sqlx::Error> {
    let row = sqlx::query(
        r#"SELECT id, game_id, session_id, filename, file_path, source_url,
                  status, bytes_total, bytes_received, error_msg, can_resume, tab_label, queue_order,
                  started_at, finished_at, gamebanana_item_id, discover_meta_json
           FROM browser_downloads WHERE id = ?"#,
    )
    .bind(download_id)
    .fetch_optional(db)
    .await?;
    row.as_ref().map(map_download_row).transpose()
}

pub async fn list_known_gamebanana_mod_ids(
    db: &SqlitePool,
    game_id: &str,
) -> Result<Vec<i64>, sqlx::Error> {
    sqlx::query_scalar(
        r#"SELECT DISTINCT gamebanana_item_id
           FROM browser_downloads
          WHERE game_id = ?
            AND gamebanana_item_type = 'Mod'
            AND gamebanana_item_id IS NOT NULL
            AND status IN ('finished', 'imported')"#,
    )
    .bind(game_id)
    .fetch_all(db)
    .await
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct DownloadEventMeta {
    pub game_id: String,
    pub filename: String,
}

pub async fn get_download_event_meta(
    db: &SqlitePool,
    download_id: &str,
) -> Result<Option<DownloadEventMeta>, sqlx::Error> {
    sqlx::query_as::<_, DownloadEventMeta>(
        "SELECT game_id, filename FROM browser_downloads WHERE id = ?",
    )
    .bind(download_id)
    .fetch_optional(db)
    .await
}

#[derive(sqlx::FromRow)]
pub struct DownloadFileState {
    pub file_path: Option<String>,
    pub status: String,
    pub tab_label: Option<String>,
}

pub async fn get_file_state(
    db: &SqlitePool,
    download_id: &str,
) -> Result<Option<DownloadFileState>, sqlx::Error> {
    sqlx::query_as::<_, DownloadFileState>(
        "SELECT file_path, status, tab_label FROM browser_downloads WHERE id = ?",
    )
    .bind(download_id)
    .fetch_optional(db)
    .await
}

/// Update the display name and path after a successful filesystem rename.
pub async fn update_file_metadata(
    db: &SqlitePool,
    download_id: &str,
    filename: &str,
    file_path: &str,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE browser_downloads
            SET filename = ?, file_path = ?
          WHERE id = ?",
    )
    .bind(filename)
    .bind(file_path)
    .bind(download_id)
    .execute(db)
    .await?;
    Ok(result.rows_affected() > 0)
}

/// Persist updated FIFO `queue_order` values for queued downloads transactionally.
pub async fn update_queue_orders(
    db: &SqlitePool,
    updates: &[(String, i64)],
) -> Result<(), sqlx::Error> {
    if updates.is_empty() {
        return Ok(());
    }
    let mut tx = db.begin().await?;
    for (id, order) in updates {
        sqlx::query(
            "UPDATE browser_downloads SET queue_order = ? WHERE id = ? AND status = 'requested'",
        )
        .bind(*order)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Delete a single download record.
pub async fn delete_download(db: &SqlitePool, download_id: &str) -> Result<(), sqlx::Error> {
    sqlx::query!("DELETE FROM browser_downloads WHERE id = ?", download_id)
        .execute(db)
        .await?;
    Ok(())
}

/// Delete terminal downloads finished more than `retention_days` ago.
pub async fn delete_older_than(db: &SqlitePool, retention_days: i64) -> Result<u64, sqlx::Error> {
    let interval = format!("-{retention_days}");
    let result = sqlx::query(
        r#"DELETE FROM browser_downloads
           WHERE status IN ('finished', 'imported', 'failed', 'canceled')
             AND can_resume = 0
             AND replace(finished_at, 'T', ' ') < datetime('now', ? || ' days')"#,
    )
    .bind(interval)
    .execute(db)
    .await?;
    Ok(result.rows_affected())
}

/// List terminal, non-resumable downloads with a local file path ordered oldest-first.
pub async fn list_prunable_downloads_oldest_first(
    db: &SqlitePool,
) -> Result<Vec<PrunableDownloadRow>, sqlx::Error> {
    let rows = sqlx::query(
        r#"SELECT id, file_path
             FROM browser_downloads
            WHERE status IN ('finished', 'imported')
              AND can_resume = 0
              AND file_path IS NOT NULL
              AND TRIM(file_path) != ''
            ORDER BY replace(COALESCE(finished_at, started_at), 'T', ' ') ASC, id ASC"#,
    )
    .fetch_all(db)
    .await?;

    Ok(rows
        .into_iter()
        .map(|row| PrunableDownloadRow {
            id: row.get("id"),
            file_path: row.get("file_path"),
        })
        .collect())
}

/// Read a canceled, failed, or finished (for missing-file check) download that may be retried.
pub async fn get_retryable_download(
    db: &SqlitePool,
    download_id: &str,
) -> Result<Option<RetryableDownloadRow>, sqlx::Error> {
    use sqlx::Row;
    let row = sqlx::query(
        "SELECT game_id, session_id, filename, file_path, status, error_msg, source_url, origin_page_url, gamebanana_item_type, gamebanana_item_id, discover_meta_json, tab_label
           FROM browser_downloads
          WHERE id = ? AND status IN ('failed', 'canceled', 'finished')",
    )
    .bind(download_id)
    .fetch_optional(db)
    .await?;

    Ok(row.map(|row| RetryableDownloadRow {
        game_id: row.get("game_id"),
        session_id: row.get("session_id"),
        filename: row.get("filename"),
        file_path: row.get("file_path"),
        status: row.get("status"),
        error_msg: row.get("error_msg"),
        source_url: row.get("source_url"),
        origin_page_url: row.get("origin_page_url"),
        gamebanana_item_type: row.get("gamebanana_item_type"),
        gamebanana_item_id: row.get("gamebanana_item_id"),
        discover_meta_json: row.get("discover_meta_json"),
        tab_label: row.get("tab_label"),
    }))
}

#[cfg(test)]
#[path = "downloads_tests.rs"]
mod tests;
