//! Maintains the `object_runtime_projection` read-model table (pure SQL).
//!
//! This is a DB-only projection derived from `objects` + `mods`; it never
//! touches the filesystem. Writers of those tables (mutations, reconcile,
//! workspace switch) must call a refresh here after a successful change.

use sqlx::SqlitePool;
use std::collections::HashSet;
use std::sync::LazyLock;

use crate::shared::safety_constants::SAFETY_SOURCE_UNKNOWN;

/// Counts only explicitly classified mods. Unknown mods remain visible in All
/// and are intentionally absent from both Safe and Unsafe filters.
fn classification_matches(is_safe: u8) -> String {
    format!(
        "COALESCE(m.is_safe, 1) = {is_safe}
            AND COALESCE(m.safety_source, '{SAFETY_SOURCE_UNKNOWN}') \
!= '{SAFETY_SOURCE_UNKNOWN}'"
    )
}

/// Built once: the classification predicate appeared six times as inline SQL with the
/// source names hardcoded, so a change to the rule had to land in six places.
static INSERT_PROJECTION_SQL: LazyLock<String> = LazyLock::new(|| {
    let safe_visible = classification_matches(1);
    let unsafe_visible = classification_matches(0);
    format!(
        r#"
INSERT INTO object_runtime_projection (
    game_id,
    object_id,
    object_type,
    mod_count_safe,
    mod_count_unsafe,
    enabled_count_safe,
    enabled_count_unsafe,
    is_object_disabled,
    has_naming_conflict,
    active_mod_paths_safe_json,
    active_mod_paths_unsafe_json,
    updated_at
)
SELECT
    o.game_id,
    o.id,
    o.object_type,
    COALESCE(agg.mod_count_safe, 0),
    COALESCE(agg.mod_count_unsafe, 0),
    COALESCE(agg.enabled_count_safe, 0),
    COALESCE(agg.enabled_count_unsafe, 0),
    CASE
        WHEN o.status = 0 THEN 1
        ELSE 0
    END AS is_object_disabled,
    0 AS has_naming_conflict,
    COALESCE(agg.active_mod_paths_safe_json, '[]'),
    COALESCE(agg.active_mod_paths_unsafe_json, '[]'),
    CURRENT_TIMESTAMP
FROM objects o
LEFT JOIN (
    SELECT
        m.object_id,
        SUM(CASE WHEN ({safe_visible}) THEN 1 ELSE 0 END) AS mod_count_safe,
        SUM(CASE WHEN ({unsafe_visible}) THEN 1 ELSE 0 END) AS mod_count_unsafe,
        SUM(CASE WHEN m.status = 1 AND ({safe_visible}) THEN 1 ELSE 0 END) AS enabled_count_safe,
        SUM(CASE WHEN m.status = 1 AND ({unsafe_visible}) THEN 1 ELSE 0 END) AS enabled_count_unsafe,
        COALESCE(
            json_group_array(CASE WHEN m.status = 1 AND ({safe_visible}) THEN m.folder_path ELSE NULL END)
            FILTER (WHERE m.status = 1 AND ({safe_visible})),
            '[]'
        ) AS active_mod_paths_safe_json,
        COALESCE(
            json_group_array(CASE WHEN m.status = 1 AND ({unsafe_visible}) THEN m.folder_path ELSE NULL END)
            FILTER (WHERE m.status = 1 AND ({unsafe_visible})),
            '[]'
        ) AS active_mod_paths_unsafe_json
    FROM mods m
    WHERE m.game_id = ? AND m.object_id IS NOT NULL
    GROUP BY m.object_id
) agg ON agg.object_id = o.id
WHERE o.game_id = ?
"#
    )
});

pub async fn rebuild_game_projection(pool: &SqlitePool, game_id: &str) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    rebuild_game_projection_tx(&mut tx, game_id).await?;
    tx.commit().await?;
    Ok(())
}

pub async fn rebuild_game_projection_tx(
    conn: &mut sqlx::SqliteConnection,
    game_id: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM object_runtime_projection WHERE game_id = ?")
        .bind(game_id)
        .execute(&mut *conn)
        .await?;
    sqlx::query(&INSERT_PROJECTION_SQL)
        .bind(game_id)
        .bind(game_id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Runtime projection is a DB read-model only.
/// Disk Reconcile owns filesystem truth, while Workspace Switch / DB-only mutations
/// must refresh projection explicitly after a successful state change.
pub async fn refresh_projection_for_object_ids(
    pool: &SqlitePool,
    game_id: &str,
    object_ids: &[String],
    fallback_full: bool,
) -> Result<(), sqlx::Error> {
    let unique_ids: Vec<String> = object_ids
        .iter()
        .filter(|value| !value.trim().is_empty())
        .cloned()
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();

    if unique_ids.is_empty() {
        if fallback_full {
            return rebuild_game_projection(pool, game_id).await;
        }

        return Ok(());
    }

    let mut tx = pool.begin().await?;
    refresh_projection_for_object_ids_tx(&mut tx, game_id, unique_ids).await?;
    tx.commit().await?;

    Ok(())
}

pub async fn refresh_projection_for_object_ids_tx(
    conn: &mut sqlx::SqliteConnection,
    game_id: &str,
    object_ids: impl IntoIterator<Item = String>,
) -> Result<(), sqlx::Error> {
    let unique_ids: Vec<String> = object_ids
        .into_iter()
        .filter(|value| !value.trim().is_empty())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    if unique_ids.is_empty() {
        return Ok(());
    }

    for chunk in unique_ids.chunks(450) {
        let placeholders = std::iter::repeat_n("?", chunk.len())
            .collect::<Vec<_>>()
            .join(", ");
        let delete_sql = format!(
            "DELETE FROM object_runtime_projection \
             WHERE game_id = ? AND object_id IN ({placeholders}) \
             AND NOT EXISTS (SELECT 1 FROM objects o WHERE o.game_id = object_runtime_projection.game_id AND o.id = object_runtime_projection.object_id)"
        );
        let mut del_query = sqlx::query(&delete_sql).bind(game_id);
        for id in chunk {
            del_query = del_query.bind(id);
        }
        del_query.execute(&mut *conn).await?;

        let scoped_insert = INSERT_PROJECTION_SQL.replacen(
            "GROUP BY m.object_id",
            &format!("AND m.object_id IN ({placeholders}) GROUP BY m.object_id"),
            1,
        );
        let upsert_sql = format!(
            "{scoped_insert} AND o.id IN ({placeholders}) \
             ON CONFLICT(game_id, object_id) DO UPDATE SET \
                object_type = excluded.object_type, \
                mod_count_safe = excluded.mod_count_safe, \
                mod_count_unsafe = excluded.mod_count_unsafe, \
                enabled_count_safe = excluded.enabled_count_safe, \
                enabled_count_unsafe = excluded.enabled_count_unsafe, \
                is_object_disabled = excluded.is_object_disabled, \
                has_naming_conflict = excluded.has_naming_conflict, \
                active_mod_paths_safe_json = excluded.active_mod_paths_safe_json, \
                active_mod_paths_unsafe_json = excluded.active_mod_paths_unsafe_json, \
                updated_at = CURRENT_TIMESTAMP \
             WHERE object_runtime_projection.object_type IS NOT excluded.object_type \
                OR object_runtime_projection.mod_count_safe != excluded.mod_count_safe \
                OR object_runtime_projection.mod_count_unsafe != excluded.mod_count_unsafe \
                OR object_runtime_projection.enabled_count_safe != excluded.enabled_count_safe \
                OR object_runtime_projection.enabled_count_unsafe != excluded.enabled_count_unsafe \
                OR object_runtime_projection.is_object_disabled != excluded.is_object_disabled \
                OR object_runtime_projection.has_naming_conflict != excluded.has_naming_conflict \
                OR object_runtime_projection.active_mod_paths_safe_json != excluded.active_mod_paths_safe_json \
                OR object_runtime_projection.active_mod_paths_unsafe_json != excluded.active_mod_paths_unsafe_json",
        );
        let mut upsert_query = sqlx::query(&upsert_sql).bind(game_id);
        for id in chunk {
            upsert_query = upsert_query.bind(id);
        }
        upsert_query = upsert_query.bind(game_id);
        for id in chunk {
            upsert_query = upsert_query.bind(id);
        }
        upsert_query.execute(&mut *conn).await?;
    }
    Ok(())
}

#[allow(dead_code)]
pub async fn refresh_object_projection(
    pool: &SqlitePool,
    game_id: &str,
    object_id: &str,
) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    refresh_projection_for_object_ids_tx(&mut tx, game_id, [object_id.to_string()]).await?;
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::refresh_projection_for_object_ids_tx;
    use sqlx::{Connection, SqliteConnection};
    use std::fs;
    use std::time::{Duration, Instant};

    const OBJECT_COUNT: usize = 1_000;
    const SAMPLE_COUNT: usize = 5;

    fn median<T: Ord + Copy>(mut samples: Vec<T>) -> T {
        samples.sort_unstable();
        samples[samples.len() / 2]
    }

    async fn total_changes(conn: &mut SqliteConnection) -> i64 {
        sqlx::query_scalar("SELECT total_changes()")
            .fetch_one(conn)
            .await
            .expect("SQLite should report total changes")
    }

    async fn refresh(
        conn: &mut SqliteConnection,
        object_ids: &[String],
    ) -> Result<(), sqlx::Error> {
        let mut tx = conn.begin().await?;
        refresh_projection_for_object_ids_tx(&mut tx, "game", object_ids.to_vec()).await?;
        tx.commit().await
    }

    #[tokio::test]
    #[ignore = "manual P2 runtime projection I/O baseline"]
    async fn benchmark_noop_projection_refresh_1000_objects() {
        let workspace = tempfile::tempdir().expect("temporary workspace should be created");
        let database_path = workspace.path().join("projection.sqlite");
        let options = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&database_path)
            .create_if_missing(true);
        let mut conn = SqliteConnection::connect_with(&options)
            .await
            .expect("temporary SQLite database should open");
        sqlx::query("PRAGMA journal_mode = WAL")
            .execute(&mut conn)
            .await
            .expect("WAL mode should be enabled");
        sqlx::query("PRAGMA wal_autocheckpoint = 0")
            .execute(&mut conn)
            .await
            .expect("automatic checkpoint should be disabled for measurement");
        sqlx::query(
            "CREATE TABLE objects (id TEXT PRIMARY KEY, game_id TEXT, object_type TEXT, status INTEGER)",
        )
        .execute(&mut conn)
        .await
        .expect("objects table should be created");
        sqlx::query(
            "CREATE TABLE mods (object_id TEXT, is_safe INTEGER, safety_source TEXT, status INTEGER, folder_path TEXT)",
        )
        .execute(&mut conn)
        .await
        .expect("mods table should be created");
        sqlx::query(
            "CREATE TABLE object_runtime_projection (game_id TEXT, object_id TEXT, object_type TEXT, mod_count_safe INTEGER, mod_count_unsafe INTEGER, enabled_count_safe INTEGER, enabled_count_unsafe INTEGER, is_object_disabled INTEGER, has_naming_conflict INTEGER, active_mod_paths_safe_json TEXT, active_mod_paths_unsafe_json TEXT, updated_at TEXT)",
        )
        .execute(&mut conn)
        .await
        .expect("projection table should be created");

        let object_ids: Vec<String> = (0..OBJECT_COUNT)
            .map(|index| format!("object-{index}"))
            .collect();
        for object_id in &object_ids {
            sqlx::query(
                "INSERT INTO objects (id, game_id, object_type, status) VALUES (?, 'game', 'Character', 1)",
            )
            .bind(object_id)
            .execute(&mut conn)
            .await
            .expect("fixture object should be inserted");
        }

        refresh(&mut conn, &object_ids)
            .await
            .expect("initial projection should be built");
        let wal_path = database_path.with_extension("sqlite-wal");
        let mut elapsed = Vec::<Duration>::with_capacity(SAMPLE_COUNT);
        let mut row_changes = Vec::<i64>::with_capacity(SAMPLE_COUNT);
        let mut wal_growth = Vec::<u64>::with_capacity(SAMPLE_COUNT);

        for _ in 0..SAMPLE_COUNT {
            let changes_before = total_changes(&mut conn).await;
            let wal_before = fs::metadata(&wal_path)
                .map(|metadata| metadata.len())
                .unwrap_or(0);
            let started = Instant::now();
            refresh(&mut conn, &object_ids)
                .await
                .expect("no-op projection refresh should succeed");
            elapsed.push(started.elapsed());
            row_changes.push(total_changes(&mut conn).await - changes_before);
            let wal_after = fs::metadata(&wal_path)
                .map(|metadata| metadata.len())
                .unwrap_or(0);
            wal_growth.push(wal_after.saturating_sub(wal_before));
        }

        assert!(row_changes
            .iter()
            .all(|changes| *changes == (OBJECT_COUNT * 2) as i64));
        eprintln!(
            "p2_projection_noop_1000: p50={:?}; max={:?}; sqlite_row_changes_per_refresh={}; wal_growth_p50={} bytes",
            median(elapsed.clone()),
            elapsed.iter().copied().max().expect("samples should exist"),
            median(row_changes),
            median(wal_growth),
        );
    }
}
