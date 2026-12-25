use std::collections::HashSet;
use std::path::Path;

use chrono::{DateTime, Utc};
use sqlx::{Row, SqlitePool};

use crate::modules::duplicates::application::cold_storage::archive::validate_relative_entry_path;
use crate::modules::duplicates::domain::cold_storage::{
    ColdStorageArchiveDto, ColdStorageCandidateDto, ColdStorageState,
};
use crate::shared::errors::AppError;

pub struct ColdArchiveRecord {
    pub dto: ColdStorageArchiveDto,
    pub archive_blake3: Option<String>,
}

fn row_to_archive_record(row: &sqlx::sqlite::SqliteRow) -> Result<ColdArchiveRecord, sqlx::Error> {
    let is_safe: i64 = row.try_get("is_safe")?;
    let original_bytes: i64 = row.try_get("original_bytes")?;
    let compressed_bytes: i64 = row.try_get("compressed_bytes")?;
    let file_count: i64 = row.try_get("file_count")?;
    let state_raw: String = row.try_get("storage_state")?;
    Ok(ColdArchiveRecord {
        dto: ColdStorageArchiveDto {
            mod_id: row.try_get("mod_id")?,
            game_id: row.try_get("game_id")?,
            mod_name: row.try_get("mod_name")?,
            original_rel_path: row.try_get("original_rel_path")?,
            archive_rel_path: row.try_get("archive_rel_path")?,
            is_safe: is_safe != 0,
            original_bytes: original_bytes.max(0) as u64,
            compressed_bytes: compressed_bytes.max(0) as u64,
            file_count: file_count.max(0) as u32,
            storage_state: ColdStorageState::from_db(&state_raw),
            archived_at: row.try_get("updated_at")?,
        },
        archive_blake3: row.try_get("archive_blake3")?,
    })
}

pub struct UpsertColdArchive<'a> {
    pub mod_id: &'a str,
    pub game_id: &'a str,
    pub mod_name: &'a str,
    pub is_safe: bool,
    pub original_rel_path: &'a str,
    pub archive_rel_path: &'a str,
    pub storage_state: ColdStorageState,
    pub disabled_at: Option<&'a str>,
    pub original_bytes: u64,
    pub compressed_bytes: u64,
    pub file_count: u32,
    pub archive_blake3: Option<&'a str>,
    pub updated_at: &'a str,
}

fn idle_days_since(raw: Option<&str>) -> u32 {
    let Some(text) = raw else {
        return 0;
    };
    let parsed = DateTime::parse_from_rfc3339(text)
        .map(|dt| dt.with_timezone(&Utc))
        .ok()
        .or_else(|| {
            chrono::NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S")
                .ok()
                .map(|naive| naive.and_utc())
        });
    let Some(dt) = parsed else {
        return 0;
    };
    let days = Utc::now().signed_duration_since(dt).num_days();
    days.max(0) as u32
}

/// Ensures disabled mods have a stable `disabled_at` baseline and clears it on enabled mods.
pub async fn backfill_disabled_at(db: &SqlitePool, game_id: &str) -> Result<(), AppError> {
    sqlx::query(
        r#"
        UPDATE mods
        SET disabled_at = CASE
            WHEN status = 0 THEN COALESCE(updated_at, CURRENT_TIMESTAMP)
            ELSE NULL
        END
        WHERE game_id = ?
          AND ((status = 0 AND disabled_at IS NULL) OR (status = 1 AND disabled_at IS NOT NULL))
        "#,
    )
    .bind(game_id)
    .execute(db)
    .await?;
    Ok(())
}

/// Recovers rows left in `compressing` / `restoring` after an interrupted run or crash.
pub async fn recover_stuck_rows(
    db: &SqlitePool,
    mods_root: &Path,
    game_id: &str,
) -> Result<(), AppError> {
    let rows = sqlx::query(
        r#"
        SELECT mod_id, original_rel_path, archive_rel_path
        FROM mod_cold_storage
        WHERE game_id = ? AND storage_state IN ('compressing', 'restoring')
        "#,
    )
    .bind(game_id)
    .fetch_all(db)
    .await?;

    let now = Utc::now().to_rfc3339();
    for row in rows {
        let mod_id: String = row.try_get("mod_id")?;
        let orig_rel: String = row.try_get("original_rel_path")?;
        let arch_rel: String = row.try_get("archive_rel_path")?;
        let orig_exists = match validate_relative_entry_path(&orig_rel) {
            Ok(clean) => mods_root.join(clean).is_dir(),
            Err(err) => {
                log::warn!(
                    "Invalid original_rel_path in cold storage recovery for game '{game_id}', mod '{mod_id}': {err}"
                );
                false
            }
        };
        let arch_exists = match validate_relative_entry_path(&arch_rel) {
            Ok(clean) => mods_root.join(clean).is_file(),
            Err(err) => {
                log::warn!(
                    "Invalid archive_rel_path in cold storage recovery for game '{game_id}', mod '{mod_id}': {err}"
                );
                false
            }
        };

        if orig_exists {
            delete_archive(db, game_id, &mod_id).await?;
        } else if arch_exists {
            set_storage_state(db, game_id, &mod_id, ColdStorageState::Cold, &now).await?;
        } else {
            delete_archive(db, game_id, &mod_id).await?;
        }
    }
    Ok(())
}

/// Returns normalized lowercase mod paths referenced in the game's active collection.
pub async fn list_active_collection_mod_paths(
    db: &SqlitePool,
    game_id: &str,
) -> Result<HashSet<String>, AppError> {
    let rows = sqlx::query(
        r#"
        SELECT cm.mod_path
        FROM collection_runtime_state crs
        INNER JOIN collection_mods cm ON cm.collection_id = crs.active_collection_id
        WHERE crs.game_id = ?
        "#,
    )
    .bind(game_id)
    .fetch_all(db)
    .await?;

    let mut set = HashSet::with_capacity(rows.len());
    for row in rows {
        let mod_path: String = row.try_get("mod_path")?;
        set.insert(mod_path.replace('\\', "/").to_ascii_lowercase());
    }
    Ok(set)
}

pub async fn update_mod_sizes_if_zero(
    db: &SqlitePool,
    game_id: &str,
    updates: &[(String, u64)],
) -> Result<(), AppError> {
    if updates.is_empty() {
        return Ok(());
    }
    let mut tx = db.begin().await?;
    for (mod_id, size_bytes) in updates {
        let size_i64 = i64::try_from(*size_bytes).unwrap_or(i64::MAX);
        sqlx::query(
            "UPDATE mods SET size_bytes = ? WHERE game_id = ? AND id = ? AND size_bytes = 0",
        )
        .bind(size_i64)
        .bind(game_id)
        .bind(mod_id)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

pub async fn list_disabled_candidates(
    db: &SqlitePool,
    game_id: &str,
    min_idle_days: u32,
) -> Result<Vec<ColdStorageCandidateDto>, AppError> {
    let _ = backfill_disabled_at(db, game_id).await;
    let rows = sqlx::query(
        r#"
        SELECT id, actual_name, folder_path, is_safe, size_bytes,
               COALESCE(disabled_at, updated_at) AS effective_disabled_at
        FROM mods
        WHERE game_id = ?
          AND status = 0
          AND actual_name NOT LIKE '.%'
          AND id NOT IN (SELECT mod_id FROM mod_cold_storage WHERE game_id = ?)
        ORDER BY size_bytes DESC
        "#,
    )
    .bind(game_id)
    .bind(game_id)
    .fetch_all(db)
    .await?;

    let mut out = Vec::new();
    for row in rows {
        let mod_id: String = row.try_get("id")?;
        let mod_name: String = row.try_get("actual_name")?;
        let folder_path: String = row.try_get("folder_path")?;
        let is_safe: i64 = row.try_get("is_safe")?;
        let size_bytes: i64 = row.try_get("size_bytes")?;
        let disabled_at: Option<String> = row.try_get("effective_disabled_at")?;
        let idle_days = idle_days_since(disabled_at.as_deref());
        if idle_days < min_idle_days {
            continue;
        }
        out.push(ColdStorageCandidateDto {
            mod_id,
            mod_name,
            relative_path: folder_path.replace('\\', "/"),
            folder_path,
            is_safe: is_safe != 0,
            size_bytes: size_bytes.max(0) as u64,
            disabled_at,
            idle_days,
        });
    }
    Ok(out)
}

pub async fn list_archives(
    db: &SqlitePool,
    game_id: &str,
) -> Result<Vec<ColdStorageArchiveDto>, AppError> {
    let rows = sqlx::query(
        r#"
        SELECT mod_id, game_id, mod_name, original_rel_path, archive_rel_path,
               is_safe, original_bytes, compressed_bytes, file_count, storage_state,
               archive_blake3, updated_at
        FROM mod_cold_storage
        WHERE game_id = ?
        ORDER BY updated_at DESC
        "#,
    )
    .bind(game_id)
    .fetch_all(db)
    .await?;

    rows.iter()
        .map(|row| Ok(row_to_archive_record(row)?.dto))
        .collect()
}

pub async fn get_archive(
    db: &SqlitePool,
    game_id: &str,
    mod_id: &str,
) -> Result<Option<ColdArchiveRecord>, AppError> {
    let row = sqlx::query(
        r#"
        SELECT mod_id, game_id, mod_name, is_safe, original_rel_path, archive_rel_path,
               storage_state, original_bytes, compressed_bytes, file_count, archive_blake3, updated_at
        FROM mod_cold_storage
        WHERE game_id = ? AND mod_id = ?
        "#,
    )
    .bind(game_id)
    .bind(mod_id)
    .fetch_optional(db)
    .await?;

    row.as_ref()
        .map(row_to_archive_record)
        .transpose()
        .map_err(AppError::from)
}

pub async fn upsert_archive(db: &SqlitePool, row: &UpsertColdArchive<'_>) -> Result<(), AppError> {
    let original_bytes = i64::try_from(row.original_bytes).map_err(|_| {
        AppError::Validation("Cold archive original_bytes exceeds i64 range".to_string())
    })?;
    let compressed_bytes = i64::try_from(row.compressed_bytes).map_err(|_| {
        AppError::Validation("Cold archive compressed_bytes exceeds i64 range".to_string())
    })?;
    let file_count = i64::from(row.file_count);

    sqlx::query(
        r#"
        INSERT INTO mod_cold_storage (
            mod_id, game_id, mod_name, is_safe, original_rel_path, archive_rel_path,
            storage_state, disabled_at, original_bytes, compressed_bytes,
            file_count, archive_blake3, updated_at
        )
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        ON CONFLICT(mod_id) DO UPDATE SET
            game_id = excluded.game_id,
            mod_name = excluded.mod_name,
            is_safe = excluded.is_safe,
            original_rel_path = excluded.original_rel_path,
            archive_rel_path = excluded.archive_rel_path,
            storage_state = excluded.storage_state,
            disabled_at = excluded.disabled_at,
            original_bytes = excluded.original_bytes,
            compressed_bytes = excluded.compressed_bytes,
            file_count = excluded.file_count,
            archive_blake3 = excluded.archive_blake3,
            updated_at = excluded.updated_at
        "#,
    )
    .bind(row.mod_id)
    .bind(row.game_id)
    .bind(row.mod_name)
    .bind(i64::from(row.is_safe))
    .bind(row.original_rel_path)
    .bind(row.archive_rel_path)
    .bind(row.storage_state.as_str())
    .bind(row.disabled_at)
    .bind(original_bytes)
    .bind(compressed_bytes)
    .bind(file_count)
    .bind(row.archive_blake3)
    .bind(row.updated_at)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn set_storage_state(
    db: &SqlitePool,
    game_id: &str,
    mod_id: &str,
    state: ColdStorageState,
    updated_at: &str,
) -> Result<(), AppError> {
    sqlx::query(
        r#"
        UPDATE mod_cold_storage
        SET storage_state = ?, updated_at = ?
        WHERE game_id = ? AND mod_id = ?
        "#,
    )
    .bind(state.as_str())
    .bind(updated_at)
    .bind(game_id)
    .bind(mod_id)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn delete_archive(db: &SqlitePool, game_id: &str, mod_id: &str) -> Result<(), AppError> {
    sqlx::query("DELETE FROM mod_cold_storage WHERE game_id = ? AND mod_id = ?")
        .bind(game_id)
        .bind(mod_id)
        .execute(db)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::duplicates::application::cold_storage::archive::cold_storage_dir;

    async fn setup_test_db() -> SqlitePool {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::query(
            r#"
            CREATE TABLE games (id TEXT PRIMARY KEY, name TEXT NOT NULL, path TEXT NOT NULL, game_type INTEGER NOT NULL);
            CREATE TABLE mods (
                id TEXT PRIMARY KEY,
                game_id TEXT NOT NULL,
                actual_name TEXT NOT NULL,
                folder_path TEXT NOT NULL,
                status INTEGER NOT NULL,
                is_safe INTEGER NOT NULL DEFAULT 1,
                size_bytes INTEGER NOT NULL DEFAULT 0,
                updated_at TEXT,
                disabled_at TEXT
            );
            CREATE TABLE mod_cold_storage (
                mod_id TEXT PRIMARY KEY,
                game_id TEXT NOT NULL,
                mod_name TEXT NOT NULL,
                is_safe INTEGER NOT NULL DEFAULT 1,
                original_rel_path TEXT NOT NULL,
                archive_rel_path TEXT NOT NULL,
                storage_state TEXT NOT NULL,
                disabled_at TEXT,
                original_bytes INTEGER NOT NULL,
                compressed_bytes INTEGER NOT NULL,
                file_count INTEGER NOT NULL,
                archive_blake3 TEXT,
                updated_at TEXT NOT NULL
            );
            CREATE TABLE collections (id TEXT PRIMARY KEY, game_id TEXT NOT NULL);
            CREATE TABLE collection_runtime_state (game_id TEXT PRIMARY KEY, active_collection_id TEXT);
            CREATE TABLE collection_mods (collection_id TEXT NOT NULL, mod_path TEXT NOT NULL);
            "#,
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO games VALUES ('g1', 'Genshin', 'C:/Mods', 0)")
            .execute(&pool)
            .await
            .unwrap();
        pool
    }

    #[tokio::test]
    async fn backfills_disabled_at_filters_idle_candidates_and_excludes_active_collection() {
        let pool = setup_test_db().await;
        let old_ts = (Utc::now() - chrono::Duration::days(45)).to_rfc3339();
        let fresh_ts = (Utc::now() - chrono::Duration::days(2)).to_rfc3339();

        sqlx::query(
            "INSERT INTO mods VALUES
             ('m-old', 'g1', 'Ayaka Old', 'Ayaka/DISABLED Old', 0, 1, 1024, ?, NULL),
             ('m-fresh', 'g1', 'Ayaka Fresh', 'Ayaka/DISABLED Fresh', 0, 1, 2048, ?, NULL),
             ('m-sys', 'g1', '.System', '.System', 0, 1, 4096, ?, NULL),
             ('m-enabled', 'g1', 'Active', 'Ayaka/Active', 1, 1, 4096, ?, ?)",
        )
        .bind(&old_ts)
        .bind(&fresh_ts)
        .bind(&old_ts)
        .bind(&old_ts)
        .bind(&old_ts)
        .execute(&pool)
        .await
        .unwrap();

        let candidates = list_disabled_candidates(&pool, "g1", 30).await.unwrap();
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].mod_id, "m-old");
        assert!(candidates[0].idle_days >= 44);

        let cleared: Option<String> =
            sqlx::query_scalar("SELECT disabled_at FROM mods WHERE id = 'm-enabled'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(cleared.is_none());

        sqlx::query("INSERT INTO collections VALUES ('c1', 'g1')")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO collection_runtime_state VALUES ('g1', 'c1')")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO collection_mods VALUES ('c1', 'Ayaka\\DISABLED Old')")
            .execute(&pool)
            .await
            .unwrap();
        let active_paths = list_active_collection_mod_paths(&pool, "g1").await.unwrap();
        assert!(active_paths.contains("ayaka/disabled old"));
    }

    #[tokio::test]
    async fn recovers_stuck_compressing_and_restoring_rows() {
        let pool = setup_test_db().await;
        let root = tempfile::tempdir().unwrap();
        let cold_dir = cold_storage_dir(root.path());
        std::fs::create_dir_all(&cold_dir).unwrap();
        std::fs::create_dir_all(root.path().join("Ayaka/DISABLED OnDisk")).unwrap();
        std::fs::write(cold_dir.join("restoring.emcs"), b"data").unwrap();

        let now = Utc::now().to_rfc3339();
        upsert_archive(
            &pool,
            &UpsertColdArchive {
                mod_id: "m-disk",
                game_id: "g1",
                mod_name: "OnDisk",
                is_safe: true,
                original_rel_path: "Ayaka/DISABLED OnDisk",
                archive_rel_path: ".emmm-cold/ondisk.emcs",
                storage_state: ColdStorageState::Compressing,
                disabled_at: None,
                original_bytes: 100,
                compressed_bytes: 50,
                file_count: 1,
                archive_blake3: None,
                updated_at: &now,
            },
        )
        .await
        .unwrap();
        upsert_archive(
            &pool,
            &UpsertColdArchive {
                mod_id: "m-arch",
                game_id: "g1",
                mod_name: "Restoring",
                is_safe: true,
                original_rel_path: "Ayaka/DISABLED Missing",
                archive_rel_path: ".emmm-cold/restoring.emcs",
                storage_state: ColdStorageState::Restoring,
                disabled_at: None,
                original_bytes: 100,
                compressed_bytes: 50,
                file_count: 1,
                archive_blake3: None,
                updated_at: &now,
            },
        )
        .await
        .unwrap();

        recover_stuck_rows(&pool, root.path(), "g1").await.unwrap();
        assert!(get_archive(&pool, "g1", "m-disk").await.unwrap().is_none());
        let recovered = get_archive(&pool, "g1", "m-arch").await.unwrap().unwrap();
        assert_eq!(recovered.dto.storage_state, ColdStorageState::Cold);
    }

    #[tokio::test]
    async fn recover_stuck_rows_ignores_traversal_paths_and_upsert_rejects_overflow() {
        let pool = setup_test_db().await;
        let root = tempfile::tempdir().unwrap();
        let now = Utc::now().to_rfc3339();

        upsert_archive(
            &pool,
            &UpsertColdArchive {
                mod_id: "m-bad",
                game_id: "g1",
                mod_name: "Bad",
                is_safe: true,
                original_rel_path: "../outside",
                archive_rel_path: "/etc/passwd",
                storage_state: ColdStorageState::Restoring,
                disabled_at: None,
                original_bytes: 10,
                compressed_bytes: 5,
                file_count: 1,
                archive_blake3: None,
                updated_at: &now,
            },
        )
        .await
        .unwrap();
        recover_stuck_rows(&pool, root.path(), "g1").await.unwrap();
        assert!(get_archive(&pool, "g1", "m-bad").await.unwrap().is_none());

        let overflow = upsert_archive(
            &pool,
            &UpsertColdArchive {
                mod_id: "m-overflow",
                game_id: "g1",
                mod_name: "Overflow",
                is_safe: true,
                original_rel_path: "Ayaka/Mod",
                archive_rel_path: ".emmm-cold/mod.emcs",
                storage_state: ColdStorageState::Cold,
                disabled_at: None,
                original_bytes: u64::MAX,
                compressed_bytes: 1,
                file_count: 1,
                archive_blake3: None,
                updated_at: &now,
            },
        )
        .await;
        assert!(overflow.is_err());
    }
}
