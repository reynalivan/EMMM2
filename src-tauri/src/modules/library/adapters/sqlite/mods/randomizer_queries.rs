use std::collections::HashMap;

use sqlx::{QueryBuilder, Sqlite, SqlitePool};

fn push_randomizer_scope(
    query: &mut QueryBuilder<'_, Sqlite>,
    category_names: &[&'static str],
    include_unclassified: bool,
) {
    query.push(" AND (");
    if !category_names.is_empty() {
        query.push("o.object_type IN (");
        {
            let mut separated = query.separated(", ");
            for category in category_names {
                separated.push_bind(*category);
            }
        }
        query.push(")");
    }
    if include_unclassified {
        if !category_names.is_empty() {
            query.push(" OR ");
        }
        query.push("COALESCE(o.object_type, '') NOT IN ('Character', 'Weapon', 'UI', 'Other')");
    }
    query.push(")");
}

/// All scoped Object mods for one game, in one query. Randomizer eligibility
/// that depends on path semantics is applied by the application layer.
pub async fn get_randomizer_candidates(
    pool: &SqlitePool,
    game_id: &str,
    category_names: &[&'static str],
    include_unclassified: bool,
) -> Result<Vec<super::super::types::RandomizerModCandidate>, sqlx::Error> {
    let mut query = QueryBuilder::<Sqlite>::new(
        "SELECT m.id, m.object_id, o.name AS object_name, m.actual_name, m.folder_path, \
                NULLIF(o.object_type, '') AS object_type, o.randomizer_mode, m.status, COALESCE(m.is_safe, 1) AS is_safe \
         FROM mods m \
         INNER JOIN objects o ON o.id = m.object_id AND o.game_id = m.game_id \
         WHERE m.game_id = ",
    );
    query.push_bind(game_id);
    push_randomizer_scope(&mut query, category_names, include_unclassified);
    query.push(" ORDER BY o.name, m.folder_path_key");
    query
        .build_query_as::<super::super::types::RandomizerModCandidate>()
        .fetch_all(pool)
        .await
}

/// Randomizer candidates selected by id, constrained to the active game and
/// scope. Dynamic placeholders are bound, never interpolated.
pub async fn get_randomizer_candidates_by_ids(
    pool: &SqlitePool,
    game_id: &str,
    mod_ids: &[String],
    category_names: &[&'static str],
    include_unclassified: bool,
) -> Result<Vec<super::super::types::RandomizerModCandidate>, sqlx::Error> {
    if mod_ids.is_empty() {
        return Ok(Vec::new());
    }

    let mut query = sqlx::QueryBuilder::<sqlx::Sqlite>::new(
        "SELECT m.id, m.object_id, o.name AS object_name, m.actual_name, m.folder_path, \
                NULLIF(o.object_type, '') AS object_type, o.randomizer_mode, m.status, COALESCE(m.is_safe, 1) AS is_safe \
         FROM mods m \
         INNER JOIN objects o ON o.id = m.object_id AND o.game_id = m.game_id \
         WHERE m.game_id = ",
    );
    query.push_bind(game_id);
    push_randomizer_scope(&mut query, category_names, include_unclassified);
    query.push(" AND m.id IN (");
    {
        let mut separated = query.separated(", ");
        for mod_id in mod_ids {
            separated.push_bind(mod_id);
        }
    }
    query.push(") ORDER BY o.name, m.folder_path_key");

    query
        .build_query_as::<super::super::types::RandomizerModCandidate>()
        .fetch_all(pool)
        .await
}

pub async fn get_recent_randomizer_history(
    pool: &SqlitePool,
    game_id: &str,
) -> Result<HashMap<String, Vec<String>>, sqlx::Error> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT object_id, mod_id FROM (
             SELECT object_id, mod_id,
                    ROW_NUMBER() OVER (PARTITION BY object_id ORDER BY applied_at DESC, rowid DESC) AS position
             FROM randomizer_applied_history WHERE game_id = ?
         ) WHERE position <= 3 ORDER BY object_id, position",
    )
    .bind(game_id)
    .fetch_all(pool)
    .await?;
    let mut history = HashMap::<String, Vec<String>>::new();
    for (object_id, mod_id) in rows {
        history.entry(object_id).or_default().push(mod_id);
    }
    Ok(history)
}

pub async fn record_randomizer_history(
    pool: &SqlitePool,
    game_id: &str,
    selections: &[(String, String)],
) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    for (object_id, mod_id) in selections {
        sqlx::query(
            "DELETE FROM randomizer_applied_history
             WHERE game_id = ? AND object_id = ? AND mod_id = ?",
        )
        .bind(game_id)
        .bind(object_id)
        .bind(mod_id)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO randomizer_applied_history (game_id, object_id, mod_id, applied_at)
             VALUES (?, ?, ?, strftime('%Y-%m-%d %H:%M:%f', 'now'))",
        )
        .bind(game_id)
        .bind(object_id)
        .bind(mod_id)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "DELETE FROM randomizer_applied_history
             WHERE game_id = ? AND object_id = ? AND mod_id NOT IN (
                 SELECT mod_id FROM randomizer_applied_history
                 WHERE game_id = ? AND object_id = ?
                 ORDER BY applied_at DESC, rowid DESC LIMIT 3
             )",
        )
        .bind(game_id)
        .bind(object_id)
        .bind(game_id)
        .bind(object_id)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await
}
