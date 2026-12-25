use sqlx::SqlitePool;
use std::collections::HashMap;

/// Load persisted conflict-hash cache payloads keyed by `cache_key` (`game_id::folder_path_key`).
pub async fn fetch_conflict_hashes_cache(
    pool: &SqlitePool,
    game_id: &str,
) -> Result<HashMap<String, String>, sqlx::Error> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT cache_key, payload_json FROM mod_conflict_hashes_cache WHERE game_id = ?",
    )
    .bind(game_id)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().collect())
}

/// Persist refreshed conflict-hash cache entries in chunked multi-row statements inside one transaction.
pub async fn upsert_conflict_hashes_cache_batch(
    pool: &SqlitePool,
    game_id: &str,
    entries: &[(String, String)],
) -> Result<(), sqlx::Error> {
    if entries.is_empty() {
        return Ok(());
    }
    const CHUNK_SIZE: usize = 150;
    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let mut tx = pool.begin().await?;
    for chunk in entries.chunks(CHUNK_SIZE) {
        let mut builder = sqlx::QueryBuilder::new(
            "INSERT INTO mod_conflict_hashes_cache (cache_key, game_id, payload_json, updated_at) ",
        );
        builder.push_values(chunk, |mut b, (cache_key, payload_json)| {
            b.push_bind(cache_key)
                .push_bind(game_id)
                .push_bind(payload_json)
                .push_bind(now_secs);
        });
        builder.push(
            " ON CONFLICT(cache_key) DO UPDATE SET \
                payload_json = excluded.payload_json, \
                updated_at = excluded.updated_at",
        );
        builder.build().execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}
