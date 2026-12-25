use sqlx::{Row, SqlitePool};

pub struct EnabledOverlayModRow {
    pub object_name: String,
    pub object_folder_path: String,
    pub actual_name: String,
    pub folder_path: String,
    pub is_safe: i64,
    pub safety_source: String,
}

pub async fn list_enabled_overlay_mod_rows(
    pool: &SqlitePool,
    game_id: &str,
) -> Result<Vec<EnabledOverlayModRow>, sqlx::Error> {
    let rows = sqlx::query(
        r#"
        SELECT COALESCE(o.name, '') AS object_name,
               COALESCE(o.folder_path, '') AS object_folder_path,
               m.actual_name,
               m.folder_path,
               COALESCE(m.is_safe, 1) AS is_safe,
               COALESCE(m.safety_source, 'unknown') AS safety_source
        FROM mods m
        LEFT JOIN objects o ON m.object_id = o.id
        WHERE m.game_id = ? AND m.status = 1
        ORDER BY object_name COLLATE NOCASE, m.actual_name COLLATE NOCASE
        "#,
    )
    .bind(game_id)
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|row| EnabledOverlayModRow {
            object_name: row.get("object_name"),
            object_folder_path: row.get("object_folder_path"),
            actual_name: row.get("actual_name"),
            folder_path: row.get("folder_path"),
            is_safe: row.get("is_safe"),
            safety_source: row.get("safety_source"),
        })
        .collect())
}
