//! Reads of canonical member tables (`collection_mods` / `collection_objects`),
//! both pool-based and inside an open transaction.

use sqlx::sqlite::SqliteRow;
use sqlx::{Row, SqliteConnection, SqlitePool};

use super::mapping::parse_warnings_json;
use crate::modules::collections::domain::collection::{CollectionMod, CollectionObject};
use crate::shared::errors::CollectionError;

const MOD_MEMBERS_QUERY: &str = r#"SELECT cm.collection_id, cm.mod_id, cm.mod_path, cm.mod_path_key,
    COALESCE(cm.object_id, cm.object_ref_key) AS effective_object_id,
    cm.preview_path, cm.node_type, cm.warnings_json,
    COALESCE(m_id.is_safe, m_key.is_safe, cm.is_safe) AS is_safe,
    COALESCE(m_id.safety_source, m_key.safety_source, cm.safety_source) AS safety_source,
    COALESCE(m_id.actual_name, m_key.actual_name) AS display_name
    FROM collection_mods cm JOIN collections c ON c.id = cm.collection_id
    LEFT JOIN mods m_id ON m_id.game_id = c.game_id AND m_id.id = cm.mod_id
    LEFT JOIN mods m_key ON m_key.game_id = c.game_id
        AND m_id.id IS NULL
        AND m_key.folder_path_key = cm.mod_path_key
    WHERE cm.collection_id = ?"#;

fn optional_string_column(
    row: &SqliteRow,
    column: &'static str,
) -> Result<Option<String>, sqlx::Error> {
    match row.try_get(column) {
        Ok(value) => Ok(value),
        Err(sqlx::Error::ColumnNotFound(_)) => Ok(None),
        Err(error) => Err(error),
    }
}

fn map_mod_row(row: &SqliteRow) -> Result<CollectionMod, CollectionError> {
    Ok(CollectionMod {
        kind: crate::modules::collections::domain::collection::MemberKind::Mod,
        collection_id: row.try_get("collection_id")?,
        mod_id: row.try_get("mod_id")?,
        mod_path: row.try_get("mod_path")?,
        mod_path_key: row.try_get("mod_path_key")?,
        object_id: row.try_get("effective_object_id")?,
        display_name: optional_string_column(row, "display_name")?,
        preview_path: row.try_get("preview_path")?,
        node_type: row.try_get("node_type")?,
        warnings: parse_warnings_json(row.try_get("warnings_json")?)
            .map_err(|error| CollectionError::Db(format!("Invalid warnings JSON: {error}")))?,
        is_enabled: true,
        is_safe: row.try_get::<i32, _>("is_safe")? != 0,
        safety_source: optional_string_column(row, "safety_source")?,
    })
}

fn map_object_row(row: &SqliteRow) -> Result<CollectionObject, sqlx::Error> {
    Ok(CollectionObject {
        kind: crate::modules::collections::domain::collection::MemberKind::Object,
        collection_id: row.try_get("collection_id")?,
        object_id: row.try_get("effective_object_id")?,
        is_enabled: row.try_get::<i32, _>("is_enabled")? != 0,
        display_name: optional_string_column(row, "display_name")?,
        path_key: optional_string_column(row, "path_key")?,
    })
}

pub async fn get_mods(
    pool: &SqlitePool,
    collection_id: &str,
) -> Result<Vec<CollectionMod>, CollectionError> {
    let rows = sqlx::query(MOD_MEMBERS_QUERY)
        .bind(collection_id)
        .fetch_all(pool)
        .await?;

    rows.iter().map(map_mod_row).collect()
}

pub async fn get_objects(
    pool: &SqlitePool,
    collection_id: &str,
) -> Result<Vec<CollectionObject>, CollectionError> {
    let rows = sqlx::query(
        r#"SELECT co.collection_id,
                  COALESCE(co.object_id, co.object_ref_key) AS effective_object_id,
                  co.is_enabled,
                  COALESCE(o.name, co.object_display_name) as display_name,
                  COALESCE(o.folder_path, co.object_ref_key) as path_key
           FROM collection_objects co
           LEFT JOIN objects o ON co.object_id = o.id
           WHERE co.collection_id = ?"#,
    )
    .bind(collection_id)
    .fetch_all(pool)
    .await?;

    Ok(rows
        .iter()
        .map(map_object_row)
        .collect::<Result<Vec<_>, _>>()?)
}

/// Member mods and their current safety classification inside one transaction.
pub async fn get_mods_tx(
    conn: &mut SqliteConnection,
    collection_id: &str,
) -> Result<Vec<CollectionMod>, CollectionError> {
    let rows = sqlx::query(MOD_MEMBERS_QUERY)
        .bind(collection_id)
        .fetch_all(&mut *conn)
        .await?;

    rows.iter().map(map_mod_row).collect()
}

/// Member objects inside an open transaction (no objects join).
pub async fn get_objects_tx(
    conn: &mut SqliteConnection,
    collection_id: &str,
) -> Result<Vec<CollectionObject>, CollectionError> {
    let rows = sqlx::query(
        "SELECT collection_id, COALESCE(object_id, object_ref_key) AS effective_object_id, is_enabled, object_display_name AS display_name, object_ref_key AS path_key FROM collection_objects WHERE collection_id = ?",
    )
    .bind(collection_id)
    .fetch_all(&mut *conn)
    .await?;

    Ok(rows
        .iter()
        .map(map_object_row)
        .collect::<Result<Vec<_>, _>>()?)
}

pub async fn count_missing_mods_tx(
    conn: &mut SqliteConnection,
    game_id: &str,
    collection_id: &str,
) -> Result<usize, CollectionError> {
    let count: i64 = sqlx::query_scalar(
        r#"
        SELECT COUNT(*)
        FROM collection_mods cm
        WHERE cm.collection_id = ?
          AND NOT EXISTS (
              SELECT 1
              FROM mods m
              WHERE m.game_id = ?
                AND m.folder_path_key = cm.mod_path_key
          )
        "#,
    )
    .bind(collection_id)
    .bind(game_id)
    .fetch_one(&mut *conn)
    .await?;

    Ok(count.max(0) as usize)
}

#[derive(Debug, Clone)]
pub struct CollectionMemberIniSyncRow {
    pub mod_path: String,
    pub live_folder_path: Option<String>,
    pub ini_preferences_json: Option<String>,
}

#[derive(Debug, Clone)]
pub struct CollectionSyncSettings {
    pub sync_ini_preferences: bool,
    pub swaplock_mode: Option<String>,
}

pub async fn get_collection_sync_settings(
    pool: &SqlitePool,
    game_id: &str,
    collection_id: &str,
) -> Result<CollectionSyncSettings, CollectionError> {
    let row: Option<(i64, Option<String>)> = sqlx::query_as(
        "SELECT COALESCE(sync_ini_preferences, 1), swaplock_mode FROM collections WHERE id = ? AND game_id = ?",
    )
    .bind(collection_id)
    .bind(game_id)
    .fetch_optional(pool)
    .await?;
    Ok(match row {
        Some((sync_ini, swaplock_mode)) => CollectionSyncSettings {
            sync_ini_preferences: sync_ini != 0,
            swaplock_mode,
        },
        None => CollectionSyncSettings {
            sync_ini_preferences: true,
            swaplock_mode: None,
        },
    })
}

/// Batched non-fanout read of collection members joined with their live `mods.folder_path`,
/// eliminating per-member fallback SQL queries in `ini_sync`.
pub async fn get_collection_ini_sync_members(
    pool: &SqlitePool,
    game_id: &str,
    collection_id: &str,
    only_with_prefs: bool,
) -> Result<Vec<CollectionMemberIniSyncRow>, CollectionError> {
    let rows = sqlx::query(
        r#"
        SELECT
            cm.mod_path,
            COALESCE(m_id.folder_path, m_key.folder_path) AS live_folder_path,
            cm.ini_preferences_json
        FROM collection_mods cm
        INNER JOIN collections c ON c.id = cm.collection_id
        LEFT JOIN mods m_id
            ON m_id.game_id = c.game_id
           AND m_id.id = cm.mod_id
        LEFT JOIN mods m_key
            ON m_key.game_id = c.game_id
           AND m_id.id IS NULL
           AND m_key.folder_path_key = cm.mod_path_key
        WHERE cm.collection_id = ?
          AND c.game_id = ?
          AND (? = 0 OR cm.ini_preferences_json IS NOT NULL)
        "#,
    )
    .bind(collection_id)
    .bind(game_id)
    .bind(if only_with_prefs { 1i64 } else { 0i64 })
    .fetch_all(pool)
    .await?;

    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        out.push(CollectionMemberIniSyncRow {
            mod_path: row.try_get("mod_path")?,
            live_folder_path: row.try_get("live_folder_path")?,
            ini_preferences_json: row.try_get("ini_preferences_json")?,
        });
    }
    Ok(out)
}

/// Batched fallback lookup of `mods.folder_path` by `folder_path_key` (zero N+1).
pub async fn lookup_live_folder_paths_by_keys(
    pool: &SqlitePool,
    game_id: &str,
    keys: &[String],
) -> Result<std::collections::HashMap<String, String>, CollectionError> {
    if keys.is_empty() {
        return Ok(std::collections::HashMap::new());
    }
    let mut builder =
        sqlx::QueryBuilder::new("SELECT folder_path_key, folder_path FROM mods WHERE game_id = ");
    builder.push_bind(game_id);
    builder.push(" AND folder_path_key IN (");
    let mut separated = builder.separated(", ");
    for key in keys {
        separated.push_bind(key);
    }
    separated.push_unseparated(")");
    let rows = builder.build().fetch_all(pool).await?;
    let mut map = std::collections::HashMap::with_capacity(rows.len());
    for row in rows {
        let key: String = row.try_get("folder_path_key")?;
        let path: String = row.try_get("folder_path")?;
        map.entry(key).or_insert(path);
    }
    Ok(map)
}

pub async fn update_member_ini_preferences_batch(
    pool: &SqlitePool,
    collection_id: &str,
    updates: &[(String, String)],
) -> Result<(), CollectionError> {
    if updates.is_empty() {
        return Ok(());
    }
    let mut tx = pool.begin().await?;
    for (mod_path, json) in updates {
        sqlx::query(
            "UPDATE collection_mods SET ini_preferences_json = ? WHERE collection_id = ? AND mod_path = ?",
        )
        .bind(json)
        .bind(collection_id)
        .bind(mod_path)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn mod_mapper_rejects_missing_required_columns() {
        let test_db = crate::test_utils::init_test_db().await;
        let incomplete_row = sqlx::query("SELECT 'collection-1' AS collection_id")
            .fetch_one(&test_db.pool)
            .await
            .expect("query incomplete row");

        let error = map_mod_row(&incomplete_row).expect_err("required columns must not default");

        assert!(matches!(
            error,
            CollectionError::Db(message) if message.contains("no column found")
        ));
    }

    #[tokio::test]
    async fn mod_mapper_rejects_invalid_warnings_json() {
        let test_db = crate::test_utils::init_test_db().await;
        let corrupt_row = sqlx::query(
            r#"SELECT 'collection-1' AS collection_id, NULL AS mod_id,
               'AINOZ/Blue' AS mod_path, NULL AS mod_path_key,
               'object-1' AS effective_object_id,
               NULL AS display_name, NULL AS preview_path, NULL AS node_type,
               1 AS is_safe, NULL AS safety_source,
               'not-json' AS warnings_json"#,
        )
        .fetch_one(&test_db.pool)
        .await
        .expect("query corrupt row");

        let error = map_mod_row(&corrupt_row).expect_err("invalid JSON must not default");

        assert!(matches!(
            error,
            CollectionError::Db(message) if message.contains("Invalid warnings JSON")
        ));
    }

    #[tokio::test]
    async fn mod_members_query_uses_indexed_joins_without_table_scan() {
        let pool = sqlx::SqlitePool::connect(":memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();

        let rows: Vec<(i64, i64, i64, String)> =
            sqlx::query_as(&format!("EXPLAIN QUERY PLAN {MOD_MEMBERS_QUERY}"))
                .bind("col-1")
                .fetch_all(&pool)
                .await
                .unwrap();

        let plan = rows
            .into_iter()
            .map(|(_, _, _, detail)| detail)
            .collect::<Vec<_>>()
            .join("\n");

        assert!(
            !plan.contains("SCAN m_id") && !plan.contains("SCAN m_key"),
            "MOD_MEMBERS_QUERY must use indexed lookups for mods joins, got:\n{plan}"
        );
    }
}
