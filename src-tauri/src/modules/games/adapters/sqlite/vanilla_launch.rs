use serde::{Deserialize, Serialize};
use sqlx::{Row, SqlitePool};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VanillaLaunchRow {
    pub game_id: String,
    pub snapshot_json: String,
    pub previous_collection_id: Option<String>,
    pub status: String,
    pub started_at: String,
}

pub async fn upsert_state(
    pool: &SqlitePool,
    game_id: &str,
    snapshot_json: &str,
    previous_collection_id: Option<&str>,
    status: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"INSERT INTO vanilla_launch_state (game_id, snapshot_json, previous_collection_id, status, started_at)
           VALUES (?, ?, ?, ?, CURRENT_TIMESTAMP)
           ON CONFLICT(game_id) DO UPDATE SET
             snapshot_json = excluded.snapshot_json,
             previous_collection_id = excluded.previous_collection_id,
             status = excluded.status,
             started_at = CURRENT_TIMESTAMP"#,
    )
    .bind(game_id)
    .bind(snapshot_json)
    .bind(previous_collection_id)
    .bind(status)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn get_state(
    pool: &SqlitePool,
    game_id: &str,
) -> Result<Option<VanillaLaunchRow>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT game_id, snapshot_json, previous_collection_id, status, started_at
         FROM vanilla_launch_state
         WHERE game_id = ?",
    )
    .bind(game_id)
    .fetch_optional(pool)
    .await?;

    Ok(row.map(|r| VanillaLaunchRow {
        game_id: r.get("game_id"),
        snapshot_json: r.get("snapshot_json"),
        previous_collection_id: r.get("previous_collection_id"),
        status: r.get("status"),
        started_at: r.get("started_at"),
    }))
}

pub async fn list_all_states(pool: &SqlitePool) -> Result<Vec<VanillaLaunchRow>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT game_id, snapshot_json, previous_collection_id, status, started_at
         FROM vanilla_launch_state",
    )
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|r| VanillaLaunchRow {
            game_id: r.get("game_id"),
            snapshot_json: r.get("snapshot_json"),
            previous_collection_id: r.get("previous_collection_id"),
            status: r.get("status"),
            started_at: r.get("started_at"),
        })
        .collect())
}

pub async fn set_status(pool: &SqlitePool, game_id: &str, status: &str) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE vanilla_launch_state SET status = ? WHERE game_id = ?")
        .bind(status)
        .bind(game_id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn delete_state(pool: &SqlitePool, game_id: &str) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM vanilla_launch_state WHERE game_id = ?")
        .bind(game_id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn load_enabled_mod_entries(
    pool: &SqlitePool,
    game_id: &str,
) -> Result<Vec<(String, bool)>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT folder_path, is_safe FROM mods WHERE game_id = ? AND status = 1 ORDER BY LENGTH(folder_path) ASC",
    )
    .bind(game_id)
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|r| {
            let folder_path: String = r.get("folder_path");
            let is_safe: i64 = r.get("is_safe");
            (folder_path, is_safe != 0)
        })
        .collect())
}
