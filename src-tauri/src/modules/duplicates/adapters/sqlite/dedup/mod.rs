use crate::modules::duplicates::domain::dup_scan::{DupScanGroup, DupScanReport};
use crate::modules::workspace::api::domain::conflicts::WhitelistEntry;
use crate::shared::errors::ScannerError;
use crate::shared::path_key::exact_location_key_for_path;
use sqlx::{Row, SqlitePool};
use std::path::Path;

pub mod cache;

pub async fn persist_completed_report(
    pool: &SqlitePool,
    report: &DupScanReport,
) -> Result<(), ScannerError> {
    let mut transaction = pool.begin().await?;
    sqlx::query("DELETE FROM dedup_jobs WHERE game_id = ?")
        .bind(&report.game_id)
        .execute(&mut *transaction)
        .await?;
    sqlx::query(
        "INSERT INTO dedup_jobs (id, game_id, root_path, status, completed_at) \
         VALUES (?, ?, ?, 'completed', CURRENT_TIMESTAMP)",
    )
    .bind(&report.scan_id)
    .bind(&report.game_id)
    .bind(&report.root_path)
    .execute(&mut *transaction)
    .await?;

    let mut group_rows: Vec<(&str, String)> = Vec::with_capacity(report.groups.len());
    let mut member_rows: Vec<(String, &str, &str, String, bool)> = Vec::new();
    for group in &report.groups {
        group_rows.push((&group.group_id, serde_json::to_string(group)?));
        for (index, member) in group.members.iter().enumerate() {
            let Some(mod_id) = member.mod_id.as_deref() else {
                continue;
            };
            member_rows.push((
                uuid::Uuid::new_v4().to_string(),
                &group.group_id,
                mod_id,
                serde_json::to_string(member)?,
                index == 0,
            ));
        }
    }

    for chunk in group_rows.chunks(200) {
        let mut qb = sqlx::QueryBuilder::<sqlx::Sqlite>::new(
            "INSERT INTO dedup_groups (id, job_id, reasons_json, resolution_status) ",
        );
        qb.push_values(chunk, |mut b, (group_id, group_json)| {
            b.push_bind(*group_id)
                .push_bind(&report.scan_id)
                .push_bind(group_json)
                .push("'pending'");
        });
        qb.build().execute(&mut *transaction).await?;
    }

    for chunk in member_rows.chunks(150) {
        let mut qb = sqlx::QueryBuilder::<sqlx::Sqlite>::new(
            "INSERT INTO dedup_group_members (id, group_id, folder_id, signals_json, is_primary) ",
        );
        qb.push_values(
            chunk,
            |mut b, (id, group_id, mod_id, signals_json, is_primary)| {
                b.push_bind(id)
                    .push_bind(*group_id)
                    .push_bind(*mod_id)
                    .push_bind(signals_json)
                    .push_bind(*is_primary);
            },
        );
        qb.build().execute(&mut *transaction).await?;
    }

    transaction.commit().await?;
    Ok(())
}

pub async fn load_latest_completed_report(
    pool: &SqlitePool,
    game_id: &str,
) -> Result<Option<DupScanReport>, ScannerError> {
    let row: Option<(String, Option<String>, String)> = sqlx::query_as(
        "SELECT jobs.id, jobs.root_path, games.mods_path \
         FROM dedup_jobs jobs \
         JOIN games ON games.id = jobs.game_id \
         WHERE jobs.game_id = ? AND jobs.status = 'completed' \
         ORDER BY jobs.completed_at DESC, jobs.started_at DESC LIMIT 1",
    )
    .bind(game_id)
    .fetch_optional(pool)
    .await?;
    let Some((scan_id, stored_root_path, configured_root_path)) = row else {
        return Ok(None);
    };
    if !report_root_matches_current_root(stored_root_path.as_deref(), &configured_root_path) {
        return Ok(None);
    }
    let Some(root_path) = stored_root_path else {
        return Ok(None);
    };

    let group_rows: Vec<String> = sqlx::query_scalar(
        "SELECT reasons_json FROM dedup_groups \
         WHERE job_id = ? AND resolution_status = 'pending' ORDER BY created_at, id",
    )
    .bind(&scan_id)
    .fetch_all(pool)
    .await?;
    let groups: Vec<DupScanGroup> = group_rows
        .into_iter()
        .map(|json| serde_json::from_str(&json))
        .collect::<Result<_, _>>()?;
    let total_members = groups.iter().map(|group| group.members.len()).sum();

    Ok(Some(DupScanReport {
        scan_id,
        game_id: game_id.to_string(),
        root_path,
        total_groups: groups.len(),
        total_members,
        groups,
    }))
}

pub async fn load_pending_group(
    pool: &SqlitePool,
    game_id: &str,
    group_id: &str,
) -> Result<Option<DupScanGroup>, ScannerError> {
    let row: Option<(String, Option<String>, String)> = sqlx::query_as(
        "SELECT groups.reasons_json, jobs.root_path, games.mods_path \
         FROM dedup_groups groups \
         JOIN dedup_jobs jobs ON jobs.id = groups.job_id \
         JOIN games ON games.id = jobs.game_id \
         WHERE groups.id = ? AND jobs.game_id = ? \
           AND jobs.status = 'completed' AND groups.resolution_status = 'pending'",
    )
    .bind(group_id)
    .bind(game_id)
    .fetch_optional(pool)
    .await?;

    let Some((group_json, stored_root_path, configured_root_path)) = row else {
        return Ok(None);
    };
    if !report_root_matches_current_root(stored_root_path.as_deref(), &configured_root_path) {
        return Ok(None);
    }
    Ok(Some(serde_json::from_str(&group_json)?))
}

fn report_root_matches_current_root(stored_root: Option<&str>, configured_root: &str) -> bool {
    stored_root.is_some_and(|root| {
        !root.is_empty()
            && !configured_root.is_empty()
            && exact_location_key_for_path(Path::new(root))
                == exact_location_key_for_path(Path::new(configured_root))
    })
}

pub async fn get_duplicate_whitelist_pairs(
    pool: &SqlitePool,
    game_id: &str,
) -> Result<Vec<(String, String)>, sqlx::Error> {
    sqlx::query_as("SELECT folder_a_id, folder_b_id FROM duplicate_whitelist WHERE game_id = ?")
        .bind(game_id)
        .fetch_all(pool)
        .await
}

pub async fn get_whitelist_detailed(
    pool: &SqlitePool,
    game_id: &str,
) -> Result<Vec<WhitelistEntry>, sqlx::Error> {
    let rows = sqlx::query(
        r#"
        SELECT 
            w.id,
            w.folder_a_id,
            w.folder_b_id,
            m1.actual_name as folder_a_name,
            m2.actual_name as folder_b_name,
            w.reason,
            w.ignored_at
        FROM duplicate_whitelist w
        JOIN mods m1 ON w.folder_a_id = m1.id
        JOIN mods m2 ON w.folder_b_id = m2.id
        WHERE w.game_id = ?
        ORDER BY w.ignored_at DESC
        "#,
    )
    .bind(game_id)
    .fetch_all(pool)
    .await?;
    rows.iter()
        .map(|row| {
            Ok(WhitelistEntry {
                id: row.try_get("id")?,
                folder_a_id: row.try_get("folder_a_id")?,
                folder_b_id: row.try_get("folder_b_id")?,
                folder_a_name: row.try_get("folder_a_name")?,
                folder_b_name: row.try_get("folder_b_name")?,
                reason: row.try_get("reason")?,
                ignored_at: row.try_get("ignored_at")?,
            })
        })
        .collect()
}

pub async fn delete_whitelist_entry(pool: &SqlitePool, entry_id: &str) -> Result<u64, sqlx::Error> {
    let result = sqlx::query("DELETE FROM duplicate_whitelist WHERE id = ?")
        .bind(entry_id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected())
}

pub async fn insert_whitelist_pair(
    executor: impl sqlx::SqliteExecutor<'_>,
    game_id: &str,
    canonical_a: &str,
    canonical_b: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT OR IGNORE INTO duplicate_whitelist (id, game_id, folder_a_id, folder_b_id, reason)
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(uuid::Uuid::new_v4().to_string())
    .bind(game_id)
    .bind(canonical_a)
    .bind(canonical_b)
    .bind("Manual duplicate ignore")
    .execute(executor)
    .await?;
    Ok(())
}

pub async fn update_group_status(
    executor: impl sqlx::SqliteExecutor<'_>,
    group_id: &str,
    status: &str,
    set_resolved_at: bool,
) -> Result<u64, sqlx::Error> {
    let query = if set_resolved_at {
        "UPDATE dedup_groups SET resolution_status = ?, resolved_at = CURRENT_TIMESTAMP WHERE id = ?"
    } else {
        "UPDATE dedup_groups SET resolution_status = ? WHERE id = ?"
    };

    let result = sqlx::query(query)
        .bind(status)
        .bind(group_id)
        .execute(executor)
        .await?;

    Ok(result.rows_affected())
}

#[derive(Debug, Clone)]
pub struct CollectionModRef {
    pub collection_name: String,
    pub mod_id: Option<String>,
    pub mod_path: String,
    pub mod_path_key: Option<String>,
}

pub async fn load_game_collection_mod_refs(
    pool: &SqlitePool,
    game_id: &str,
) -> Result<Vec<CollectionModRef>, ScannerError> {
    let rows: Vec<(String, Option<String>, String, Option<String>)> = sqlx::query_as(
        "SELECT c.name, cm.mod_id, cm.mod_path, cm.mod_path_key \
         FROM collection_mods cm \
         JOIN collections c ON c.id = cm.collection_id \
         WHERE c.game_id = ? \
         ORDER BY c.name COLLATE NOCASE ASC",
    )
    .bind(game_id)
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(
            |(collection_name, mod_id, mod_path, mod_path_key)| CollectionModRef {
                collection_name,
                mod_id,
                mod_path,
                mod_path_key,
            },
        )
        .collect())
}

#[cfg(test)]
mod tests;
