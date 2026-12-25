use crate::shared::errors::ScannerError;
use sqlx::{QueryBuilder, Sqlite, SqlitePool};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedFileHash {
    pub file_size: u64,
    pub modified_ns: i64,
    pub partial_blake3: Option<String>,
    pub full_blake3: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedFileHashUpdate {
    pub path_key: String,
    pub file_size: u64,
    pub modified_ns: i64,
    pub partial_blake3: Option<String>,
    pub full_blake3: Option<String>,
}

pub async fn load_file_hash_cache(
    pool: &SqlitePool,
) -> Result<HashMap<String, CachedFileHash>, ScannerError> {
    type FileHashCacheRow = (String, i64, i64, Option<String>, Option<String>);
    let rows: Vec<FileHashCacheRow> = sqlx::query_as(
        "SELECT path_key, file_size, modified_ns, partial_blake3, full_blake3 \
         FROM dedup_file_hash_cache",
    )
    .fetch_all(pool)
    .await?;

    let mut map = HashMap::with_capacity(rows.len());
    for (path_key, file_size, modified_ns, partial_blake3, full_blake3) in rows {
        if file_size < 0 {
            continue;
        }
        map.insert(
            path_key,
            CachedFileHash {
                file_size: file_size as u64,
                modified_ns,
                partial_blake3,
                full_blake3,
            },
        );
    }
    Ok(map)
}

pub async fn upsert_file_hash_cache(
    pool: &SqlitePool,
    updates: &[CachedFileHashUpdate],
) -> Result<(), ScannerError> {
    if updates.is_empty() {
        return Ok(());
    }
    let mut tx = pool.begin().await?;
    // SQLite default max host parameters is 32,766; 100 rows * 5 cols stays safely under limits.
    for chunk in updates.chunks(100) {
        let mut builder: QueryBuilder<'_, Sqlite> = QueryBuilder::new(
            "INSERT INTO dedup_file_hash_cache (path_key, file_size, modified_ns, partial_blake3, full_blake3) ",
        );
        builder.push_values(chunk, |mut row, entry| {
            row.push_bind(&entry.path_key)
                .push_bind(entry.file_size.min(i64::MAX as u64) as i64)
                .push_bind(entry.modified_ns)
                .push_bind(&entry.partial_blake3)
                .push_bind(&entry.full_blake3);
        });
        builder.push(
            " ON CONFLICT(path_key) DO UPDATE SET \
             file_size = excluded.file_size, \
             modified_ns = excluded.modified_ns, \
             partial_blake3 = COALESCE(excluded.partial_blake3, dedup_file_hash_cache.partial_blake3), \
             full_blake3 = COALESCE(excluded.full_blake3, dedup_file_hash_cache.full_blake3), \
             updated_at = CURRENT_TIMESTAMP",
        );
        builder.build().execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Removes stale cache rows under `root_prefix` that no longer exist in `seen_keys`,
/// plus orphaned rows untouched for 30+ days so the cache table stays bounded.
pub async fn prune_stale_file_hash_cache(
    pool: &SqlitePool,
    root_prefix: &str,
    seen_keys: &HashSet<String>,
) -> Result<u64, ScannerError> {
    let prefix = if root_prefix.ends_with('/') {
        root_prefix.to_string()
    } else {
        format!("{root_prefix}/")
    };
    let like_pattern = format!("{prefix}%");
    let existing_keys: Vec<String> =
        sqlx::query_scalar("SELECT path_key FROM dedup_file_hash_cache WHERE path_key LIKE ?")
            .bind(&like_pattern)
            .fetch_all(pool)
            .await?;

    let missing: Vec<String> = existing_keys
        .into_iter()
        .filter(|key| !seen_keys.contains(key))
        .collect();

    let mut deleted = 0_u64;
    let mut tx = pool.begin().await?;
    for chunk in missing.chunks(200) {
        let mut builder: QueryBuilder<'_, Sqlite> =
            QueryBuilder::new("DELETE FROM dedup_file_hash_cache WHERE path_key IN (");
        {
            let mut separated = builder.separated(", ");
            for key in chunk {
                separated.push_bind(key);
            }
        }
        builder.push(")");
        deleted += builder.build().execute(&mut *tx).await?.rows_affected();
    }
    deleted += sqlx::query(
        "DELETE FROM dedup_file_hash_cache WHERE updated_at < datetime('now', '-30 days')",
    )
    .execute(&mut *tx)
    .await?
    .rows_affected();
    tx.commit().await?;
    Ok(deleted)
}
