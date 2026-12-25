use crate::shared::errors::AppError;
use sqlx::{Row, SqlitePool};
use std::collections::{BTreeSet, HashMap};
use std::path::Path;

pub const MAX_LEARNED_HASHES_PER_MOD: usize = 64;

fn is_valid_hash(hash: &str) -> bool {
    hash.len() == 8 && hash.bytes().all(|b| b.is_ascii_hexdigit())
}

fn normalize_hashes(hashes: &[String]) -> Vec<String> {
    let mut unique = BTreeSet::new();
    for raw in hashes {
        let lower = raw.trim().to_ascii_lowercase();
        if is_valid_hash(&lower) {
            unique.insert(lower);
            if unique.len() >= MAX_LEARNED_HASHES_PER_MOD {
                break;
            }
        }
    }
    unique.into_iter().collect()
}

/// Upserts up to `MAX_LEARNED_HASHES_PER_MOD` valid 8-hex INI hashes associated with
/// `(game_id, object_id)`, incrementing `hit_count` on repeat confirmations.
pub async fn record_learned_hashes(
    pool: &SqlitePool,
    game_id: &str,
    object_id: &str,
    hashes: &[String],
) -> Result<usize, AppError> {
    let normalized = normalize_hashes(hashes);
    if normalized.is_empty() {
        return Ok(0);
    }

    let mut tx = pool.begin().await?;
    for hash in &normalized {
        sqlx::query(
            r#"
            INSERT INTO learned_object_hashes (game_id, hash, object_id, hit_count, updated_at)
            VALUES (?, ?, ?, 1, CURRENT_TIMESTAMP)
            ON CONFLICT(game_id, hash, object_id) DO UPDATE SET
                hit_count = hit_count + 1,
                updated_at = CURRENT_TIMESTAMP
            "#,
        )
        .bind(game_id)
        .bind(hash)
        .bind(object_id)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(normalized.len())
}

/// Extracts bounded INI texture/buffer hashes from `mod_dir` and persists them for `(game_id, object_id)`.
pub async fn record_learned_hashes_for_mod_dir(
    pool: &SqlitePool,
    game_id: &str,
    object_id: &str,
    mod_dir: &Path,
) -> Result<usize, AppError> {
    let dir = mod_dir.to_path_buf();
    let hashes = tokio::task::spawn_blocking(move || {
        crate::modules::library::api::ini::skin_inference::collect_ini_hashes_bounded(&dir)
    })
    .await
    .map_err(|err| AppError::Io(format!("Failed collecting mod INI hashes: {err}")))?;

    if hashes.is_empty() {
        return Ok(0);
    }
    record_learned_hashes(pool, game_id, object_id, &hashes).await
}

/// Loads `hash -> Vec<canonical object name>` once per scan/preview batch for a game.
pub async fn load_learned_hash_map(
    pool: &SqlitePool,
    game_id: &str,
) -> Result<HashMap<String, Vec<String>>, AppError> {
    let rows = sqlx::query(
        r#"
        SELECT l.hash, o.name
        FROM learned_object_hashes l
        JOIN objects o ON o.id = l.object_id
        WHERE l.game_id = ?
        ORDER BY l.hit_count DESC, o.name ASC
        "#,
    )
    .bind(game_id)
    .fetch_all(pool)
    .await?;

    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    for row in rows {
        let hash: String = row.try_get("hash")?;
        let name: String = row.try_get("name")?;
        let entry = map.entry(hash.to_ascii_lowercase()).or_default();
        if !entry
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(&name))
        {
            entry.push(name);
        }
    }
    Ok(map)
}

pub async fn count_learned_hashes(pool: &SqlitePool, game_id: &str) -> Result<i64, AppError> {
    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM learned_object_hashes WHERE game_id = ?")
            .bind(game_id)
            .fetch_one(pool)
            .await?;
    Ok(count)
}

pub async fn clear_learned_hashes(pool: &SqlitePool, game_id: &str) -> Result<u64, AppError> {
    let result = sqlx::query("DELETE FROM learned_object_hashes WHERE game_id = ?")
        .bind(game_id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::games::api::domain::models::GameType;
    use crate::test_utils::{init_test_db, insert_test_game, TestGameFixture};

    async fn seed_object(pool: &SqlitePool, id: &str, game_id: &str, name: &str) {
        sqlx::query(
            "INSERT INTO objects (id, game_id, name, folder_path, status) VALUES (?, ?, ?, ?, 1)",
        )
        .bind(id)
        .bind(game_id)
        .bind(name)
        .bind(name)
        .execute(pool)
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn records_increments_caps_loads_clears_and_cascades_on_object_delete() {
        let ctx = init_test_db().await;
        insert_test_game(
            &ctx.pool,
            &TestGameFixture {
                id: "g1",
                name: "WWMI",
                game_type: GameType::Wwmi,
                path: "E:/WWMI",
                mods_path: Some("E:/WWMI/Mods"),
            },
        )
        .await
        .unwrap();
        seed_object(&ctx.pool, "obj-1", "g1", "Zani").await;
        seed_object(&ctx.pool, "obj-2", "g1", "Phoebe").await;

        let mut excessive: Vec<String> = (0..80).map(|i| format!("{i:08x}")).collect();
        excessive.push("not_a_hash".to_string());
        let recorded = record_learned_hashes(&ctx.pool, "g1", "obj-1", &excessive)
            .await
            .unwrap();
        assert_eq!(recorded, MAX_LEARNED_HASHES_PER_MOD);

        record_learned_hashes(&ctx.pool, "g1", "obj-1", &["0000000a".to_string()])
            .await
            .unwrap();
        let hit_count: i64 = sqlx::query_scalar(
            "SELECT hit_count FROM learned_object_hashes WHERE game_id = 'g1' AND hash = '0000000a' AND object_id = 'obj-1'",
        )
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
        assert_eq!(hit_count, 2);

        record_learned_hashes(&ctx.pool, "g1", "obj-2", &["0000000a".to_string()])
            .await
            .unwrap();

        let map = load_learned_hash_map(&ctx.pool, "g1").await.unwrap();
        let owners = map.get("0000000a").unwrap();
        assert_eq!(owners.len(), 2);
        assert!(owners.contains(&"Zani".to_string()));
        assert!(owners.contains(&"Phoebe".to_string()));
        assert_eq!(count_learned_hashes(&ctx.pool, "g1").await.unwrap(), 65);

        // CASCADE delete on object deletion removes obj-1 associations.
        sqlx::query("DELETE FROM objects WHERE id = 'obj-1'")
            .execute(&ctx.pool)
            .await
            .unwrap();
        assert_eq!(count_learned_hashes(&ctx.pool, "g1").await.unwrap(), 1);

        let cleared = clear_learned_hashes(&ctx.pool, "g1").await.unwrap();
        assert_eq!(cleared, 1);
        assert_eq!(count_learned_hashes(&ctx.pool, "g1").await.unwrap(), 0);
    }
}
