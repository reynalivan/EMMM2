use serde::{Deserialize, Serialize};
use sqlx::{Executor, QueryBuilder, Row, Sqlite, SqliteConnection, SqlitePool};

use crate::modules::games::domain::models::GameType;

fn default_standalone_launch_target() -> String {
    "direct_exe".to_string()
}

/// Game configuration row stored in the `games` table.
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct GameRow {
    pub id: String,
    pub name: String,
    pub game_type: crate::modules::games::domain::models::GameType,
    pub path: String,
    pub mods_path: Option<String>,
    pub ready_to_move_path: Option<String>,
    pub game_exe: Option<String>,
    pub launcher_path: Option<String>,
    pub loader_exe: Option<String>,
    pub launch_mode: String,
    pub xxmi_launcher_exe: Option<String>,
    pub launch_args: Option<String>,
    #[serde(default)]
    pub pre_launch_json: Option<String>,
    #[serde(default = "default_standalone_launch_target")]
    pub standalone_launch_target: String,
    #[serde(default)]
    pub official_launcher_exe: Option<String>,
}

// ── Games CRUD ──────────────────────────────────────────────

/// Get all configured games.
pub async fn get_all_games(pool: &SqlitePool) -> Result<Vec<GameRow>, sqlx::Error> {
    let rows = sqlx::query(
        r#"SELECT
            id,
            name,
            game_type,
            path,
            mods_path,
            ready_to_move_path,
            game_exe,
            launcher_path,
            loader_exe,
            launch_mode,
            xxmi_launcher_exe,
            launch_args,
            pre_launch_json,
            standalone_launch_target,
            official_launcher_exe
        FROM games
        ORDER BY name"#,
    )
    .fetch_all(pool)
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let gt_raw: i64 = r.try_get("game_type")?;
        let Some(game_type) = GameType::from_repr(gt_raw as i32) else {
            continue;
        };
        out.push(GameRow {
            id: r.try_get("id")?,
            name: r.try_get("name")?,
            game_type,
            path: r.try_get("path")?,
            mods_path: r.try_get("mods_path")?,
            ready_to_move_path: r.try_get("ready_to_move_path")?,
            game_exe: r.try_get("game_exe")?,
            launcher_path: r.try_get("launcher_path")?,
            loader_exe: r.try_get("loader_exe")?,
            launch_mode: r.try_get("launch_mode")?,
            xxmi_launcher_exe: r.try_get("xxmi_launcher_exe")?,
            launch_args: r.try_get("launch_args")?,
            pre_launch_json: r.try_get("pre_launch_json").ok().flatten(),
            standalone_launch_target: r
                .try_get("standalone_launch_target")
                .unwrap_or_else(|_| default_standalone_launch_target()),
            official_launcher_exe: r.try_get("official_launcher_exe").ok().flatten(),
        });
    }
    Ok(out)
}

/// Upsert a game row.
///
/// # Safety invariant
/// Uses `INSERT ... ON CONFLICT(id) DO UPDATE SET` (true UPSERT).
/// **NEVER** use `INSERT OR REPLACE` here — SQLite implements that as
/// DELETE + INSERT, which triggers `ON DELETE CASCADE` on `objects` and
/// `mods` tables, permanently wiping all child rows.
pub async fn upsert_game<'e, E>(executor: E, game: &GameRow) -> Result<(), sqlx::Error>
where
    E: Executor<'e, Database = Sqlite>,
{
    sqlx::query(
        "INSERT INTO games (id, name, game_type, path, mods_path, ready_to_move_path, game_exe, launcher_path, loader_exe, launch_mode, xxmi_launcher_exe, launch_args, pre_launch_json, standalone_launch_target, official_launcher_exe, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, CURRENT_TIMESTAMP)
         ON CONFLICT(id) DO UPDATE SET
           name = excluded.name,
           game_type = excluded.game_type,
           path = excluded.path,
           mods_path = excluded.mods_path,
           ready_to_move_path = excluded.ready_to_move_path,
           game_exe = excluded.game_exe,
           launcher_path = excluded.launcher_path,
           loader_exe = excluded.loader_exe,
           launch_mode = excluded.launch_mode,
           xxmi_launcher_exe = excluded.xxmi_launcher_exe,
           launch_args = excluded.launch_args,
           pre_launch_json = excluded.pre_launch_json,
           standalone_launch_target = excluded.standalone_launch_target,
           official_launcher_exe = excluded.official_launcher_exe",
    )
    .bind(&game.id)
    .bind(&game.name)
    .bind(game.game_type as i32)
    .bind(&game.path)
    .bind(&game.mods_path)
    .bind(&game.ready_to_move_path)
    .bind(&game.game_exe)
    .bind(&game.launcher_path)
    .bind(&game.loader_exe)
    .bind(&game.launch_mode)
    .bind(&game.xxmi_launcher_exe)
    .bind(&game.launch_args)
    .bind(&game.pre_launch_json)
    .bind(&game.standalone_launch_target)
    .bind(&game.official_launcher_exe)
    .execute(executor)
    .await?;
    Ok(())
}

/// Delete only games explicitly removed from the previously loaded snapshot.
pub async fn delete_games_by_ids(
    connection: &mut SqliteConnection,
    removed_ids: &[String],
) -> Result<(), sqlx::Error> {
    if removed_ids.is_empty() {
        return Ok(());
    }

    let mut query = QueryBuilder::<Sqlite>::new("DELETE FROM games WHERE id IN (");
    {
        let mut separated = query.separated(", ");
        for id in removed_ids {
            separated.push_bind(id);
        }
    }
    query.push(")");
    query.build().execute(&mut *connection).await?;

    // Clean up cache tables that do not carry FK cascades to `games`.
    for table in [
        "mod_keybindings_cache",
        "mod_conflict_hashes_cache",
        "mod_shaderfixes_files",
    ] {
        let mut cleanup =
            QueryBuilder::<Sqlite>::new(format!("DELETE FROM {table} WHERE game_id IN ("));
        {
            let mut separated = cleanup.separated(", ");
            for id in removed_ids {
                separated.push_bind(id);
            }
        }
        cleanup.push(")");
        cleanup.build().execute(&mut *connection).await?;
    }
    Ok(())
}

/// Count total games (used for check_config_status).
pub async fn count_games(pool: &SqlitePool) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar!("SELECT COUNT(*) FROM games")
        .fetch_one(pool)
        .await
}

/// Get the mod path for a specific game by ID.
/// Raw configured `mods_path` (may be None; no fallback — `get_mod_path`
/// falls back to the game `path` when `mods_path` is unset).
pub async fn get_configured_mods_path(
    pool: &SqlitePool,
    game_id: &str,
) -> Result<Option<String>, sqlx::Error> {
    let value = sqlx::query_scalar!("SELECT mods_path FROM games WHERE id = ?", game_id)
        .fetch_optional(pool)
        .await?;
    Ok(value)
}

pub async fn get_game_type(
    pool: &SqlitePool,
    game_id: &str,
) -> Result<Option<GameType>, sqlx::Error> {
    sqlx::query_scalar!(
        r#"SELECT game_type AS "game_type: GameType" FROM games WHERE id = ?"#,
        game_id
    )
    .fetch_optional(pool)
    .await
}

pub async fn get_mod_path(pool: &SqlitePool, game_id: &str) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar!(
        r#"SELECT COALESCE(NULLIF(mods_path, ''), path) AS "mods_path!: String" FROM games WHERE id = ?"#,
        game_id
    )
    .fetch_optional(pool)
    .await
}

pub async fn get_ready_to_move_config(
    pool: &SqlitePool,
    game_id: &str,
) -> Result<Option<(String, Option<String>)>, sqlx::Error> {
    let config = sqlx::query_as!(
        ReadyToMoveConfig,
        "SELECT name, ready_to_move_path FROM games WHERE id = ?",
        game_id
    )
    .fetch_optional(pool)
    .await?;
    Ok(config.map(Into::into))
}

#[derive(Debug)]
struct ReadyToMoveConfig {
    name: String,
    ready_to_move_path: Option<String>,
}

impl From<ReadyToMoveConfig> for (String, Option<String>) {
    fn from(value: ReadyToMoveConfig) -> Self {
        (value.name, value.ready_to_move_path)
    }
}

pub async fn get_tool_blacklist_json(
    pool: &SqlitePool,
    game_id: &str,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT tool_blacklist_json FROM games WHERE id = ?")
        .bind(game_id)
        .fetch_optional(pool)
        .await
        .map(|opt| opt.flatten())
}

#[allow(dead_code)]
pub async fn set_tool_blacklist_json(
    pool: &SqlitePool,
    game_id: &str,
    encoded: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE games SET tool_blacklist_json = ? WHERE id = ?")
        .bind(encoded)
        .bind(game_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Atomically toggle one normalized entry in a game's `tool_blacklist_json` array
/// inside a `BEGIN IMMEDIATE` transaction to prevent lost updates on concurrent clicks.
pub async fn toggle_tool_blacklist_entry(
    pool: &SqlitePool,
    game_id: &str,
    normalized_path: &str,
    blacklisted: bool,
    max_entries: usize,
) -> Result<Vec<String>, sqlx::Error> {
    let mut conn = pool.acquire().await?;
    sqlx::query("BEGIN IMMEDIATE").execute(&mut *conn).await?;
    let outcome = async {
        let raw: Option<Option<String>> =
            sqlx::query_scalar("SELECT tool_blacklist_json FROM games WHERE id = ?")
                .bind(game_id)
                .fetch_optional(&mut *conn)
                .await?;
        let mut list: Vec<String> = raw
            .flatten()
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();
        list.retain(|entry| {
            entry.trim().replace('\\', "/").to_ascii_lowercase() != normalized_path
        });
        if blacklisted && !normalized_path.is_empty() && list.len() < max_entries {
            list.push(normalized_path.to_string());
        }
        let encoded = serde_json::to_string(&list).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
        sqlx::query("UPDATE games SET tool_blacklist_json = ? WHERE id = ?")
            .bind(&encoded)
            .bind(game_id)
            .execute(&mut *conn)
            .await?;
        Ok::<Vec<String>, sqlx::Error>(list)
    }
    .await;
    match outcome {
        Ok(list) => {
            sqlx::query("COMMIT").execute(&mut *conn).await?;
            Ok(list)
        }
        Err(err) => {
            let _ = sqlx::query("ROLLBACK").execute(&mut *conn).await;
            Err(err)
        }
    }
}

#[cfg(test)]
mod tests;
