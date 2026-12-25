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
                NULLIF(o.object_type, '') AS object_type, o.randomizer_mode, m.status, COALESCE(m.is_safe, 1) AS is_safe, m.safety_source, m.target_skin \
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
                NULLIF(o.object_type, '') AS object_type, o.randomizer_mode, m.status, COALESCE(m.is_safe, 1) AS is_safe, m.safety_source, m.target_skin \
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

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct RandomizerVanillaObject {
    pub object_id: String,
    pub object_name: String,
    pub object_type: Option<String>,
    pub randomizer_mode: Option<String>,
}

/// Validates and loads object rows explicitly selected for Vanilla (all mods disabled) in a randomized loadout.
pub async fn get_randomizer_vanilla_objects_by_ids(
    pool: &SqlitePool,
    game_id: &str,
    object_ids: &[String],
    category_names: &[&'static str],
    include_unclassified: bool,
) -> Result<Vec<RandomizerVanillaObject>, sqlx::Error> {
    if object_ids.is_empty() {
        return Ok(Vec::new());
    }

    let mut query = QueryBuilder::<Sqlite>::new(
        "SELECT o.id AS object_id, o.name AS object_name, NULLIF(o.object_type, '') AS object_type, o.randomizer_mode \
         FROM objects o \
         WHERE o.game_id = ",
    );
    query.push_bind(game_id);
    push_randomizer_scope(&mut query, category_names, include_unclassified);
    query.push(" AND o.id IN (");
    {
        let mut separated = query.separated(", ");
        for object_id in object_ids {
            separated.push_bind(object_id);
        }
    }
    query.push(") ORDER BY o.name");

    query
        .build_query_as::<RandomizerVanillaObject>()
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
    if selections.is_empty() {
        return Ok(());
    }
    // Deduplicate keeping last occurrence so batch inserts never hit PK conflicts
    // while preserving the exact recency ordering of repeated pairs.
    let mut seen = std::collections::HashSet::with_capacity(selections.len());
    let mut deduped: Vec<&(String, String)> = Vec::with_capacity(selections.len());
    for pair in selections.iter().rev() {
        if seen.insert((pair.0.as_str(), pair.1.as_str())) {
            deduped.push(pair);
        }
    }
    deduped.reverse();

    let mut tx = pool.begin().await?;
    for chunk in deduped.chunks(150) {
        let mut del =
            QueryBuilder::<Sqlite>::new("DELETE FROM randomizer_applied_history WHERE game_id = ");
        del.push_bind(game_id);
        del.push(" AND (");
        let mut sep = del.separated(" OR ");
        for (object_id, mod_id) in chunk {
            sep.push("(object_id = ")
                .push_bind_unseparated(object_id)
                .push_unseparated(" AND mod_id = ")
                .push_bind_unseparated(mod_id)
                .push_unseparated(")");
        }
        del.push(")");
        del.build().execute(&mut *tx).await?;

        let mut ins = QueryBuilder::<Sqlite>::new(
            "INSERT INTO randomizer_applied_history (game_id, object_id, mod_id, applied_at) ",
        );
        ins.push_values(chunk, |mut b, (object_id, mod_id)| {
            b.push_bind(game_id)
                .push_bind(object_id)
                .push_bind(mod_id)
                .push("strftime('%Y-%m-%d %H:%M:%f', 'now')");
        });
        ins.build().execute(&mut *tx).await?;
    }

    sqlx::query(
        "DELETE FROM randomizer_applied_history
         WHERE rowid IN (
             SELECT rowid FROM (
                 SELECT rowid,
                        ROW_NUMBER() OVER (
                            PARTITION BY object_id
                            ORDER BY applied_at DESC, rowid DESC
                        ) AS position
                 FROM randomizer_applied_history
                 WHERE game_id = ?
             )
             WHERE position > 3
         )",
    )
    .bind(game_id)
    .execute(&mut *tx)
    .await?;

    tx.commit().await
}
