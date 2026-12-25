use std::collections::{HashMap, HashSet};
use std::path::Path;

use sqlx::{Row, SqlitePool};

use crate::modules::discover::domain::{
    LocalModProvenance, ModUpdateCheckDto, ModUpdateConfidence, ModUpdateDiffDto, ModUpdateStatus,
};
use crate::shared::errors::AppError;

pub struct UpsertModUpdateRow<'a> {
    pub mod_id: &'a str,
    pub game_id: &'a str,
    pub gb_item_id: u64,
    pub local_file_id: Option<u64>,
    pub local_file_md5: Option<&'a str>,
    pub local_date_added: Option<u64>,
    pub local_version: Option<&'a str>,
    pub remote_date_modified: Option<u64>,
    pub remote_version: Option<&'a str>,
    pub diff: &'a ModUpdateDiffDto,
    pub status: ModUpdateStatus,
    pub confidence: ModUpdateConfidence,
    pub last_checked_at: &'a str,
    pub last_error: Option<&'a str>,
}

pub struct StoredCheckState {
    pub status: ModUpdateStatus,
    pub remote_date_modified: Option<u64>,
    pub diff_json: String,
    pub last_checked_at: String,
    pub baseline_content_mtime: Option<u64>,
    pub baseline_ini_hash: Option<String>,
    pub accepted_local_mtime: Option<u64>,
    pub accepted_local_ini_hash: Option<String>,
    pub ignored_signature: Option<String>,
    pub prearmed_next_update: bool,
    pub dropped_archive_md5: Option<String>,
}

pub(super) fn to_opt_u64(value: Option<i64>) -> Option<u64> {
    value.and_then(|v| (v >= 0).then_some(v as u64))
}

/// Normalizes a mod folder path for provenance matching across:
/// - Windows/POSIX slashes
/// - Case differences
/// - `DISABLED ` toggles on the final folder segment
/// - Relative vs absolute paths anchored at `mods_root`
pub fn normalize_mod_match_key(raw: &str, mods_root: Option<&Path>) -> String {
    let mut normalized = raw.trim().replace('\\', "/");
    if let Some(root) = mods_root {
        let root_norm = root
            .to_string_lossy()
            .trim()
            .replace('\\', "/")
            .trim_end_matches('/')
            .to_ascii_lowercase();
        let lower_norm = normalized.to_ascii_lowercase();
        if !root_norm.is_empty() && lower_norm.starts_with(&root_norm) {
            let rest = &normalized[root_norm.len()..];
            if rest.is_empty() || rest.starts_with('/') {
                normalized = rest.trim_start_matches('/').to_string();
            }
        }
    }
    let trimmed = normalized.trim_matches('/');
    let mut segments: Vec<String> = trimmed
        .split('/')
        .filter(|seg| !seg.is_empty())
        .map(|seg| seg.to_ascii_lowercase())
        .collect();
    if let Some(last) = segments.last_mut() {
        if let Some(stripped) = last.strip_prefix("disabled ") {
            *last = stripped.to_string();
        }
    }
    segments.join("/")
}

pub async fn prune_orphaned_mod_updates(db: &SqlitePool, game_id: &str) -> Result<u64, AppError> {
    let res = sqlx::query(
        r#"
        DELETE FROM mod_update_checks
        WHERE game_id = ?
          AND mod_id NOT IN (SELECT id FROM mods WHERE game_id = ?)
        "#,
    )
    .bind(game_id)
    .bind(game_id)
    .execute(db)
    .await?;
    Ok(res.rows_affected())
}

struct ProvenanceTemplate {
    gb_item_id: u64,
    local_file_id: Option<u64>,
    local_file_md5: Option<String>,
    local_date_added: Option<u64>,
    local_date_modified: Option<u64>,
    local_version: Option<String>,
}

fn push_provenance_matches(
    out: &mut Vec<LocalModProvenance>,
    seen: &mut HashSet<String>,
    matches: &[(String, String)],
    template: ProvenanceTemplate,
) {
    for (mod_id, g_id) in matches {
        if !seen.insert(mod_id.clone()) {
            continue;
        }
        out.push(LocalModProvenance {
            mod_id: mod_id.clone(),
            game_id: g_id.clone(),
            gb_item_id: template.gb_item_id,
            local_file_id: template.local_file_id,
            local_file_md5: template.local_file_md5.clone(),
            local_date_added: template.local_date_added,
            local_date_modified: template.local_date_modified,
            local_version: template.local_version.clone(),
        });
    }
}

pub async fn list_mods_with_gb_provenance(
    db: &SqlitePool,
    game_id: &str,
    mods_root: Option<&Path>,
    mod_ids: Option<&[String]>,
) -> Result<Vec<LocalModProvenance>, AppError> {
    let filter_set: Option<HashSet<&str>> =
        mod_ids.map(|ids| ids.iter().map(String::as_str).collect());

    let mod_rows = sqlx::query(
        r#"
        SELECT id, game_id, folder_path
        FROM mods
        WHERE game_id = ?
        "#,
    )
    .bind(game_id)
    .fetch_all(db)
    .await?;

    let mut mods_by_key: HashMap<String, Vec<(String, String)>> = HashMap::new();
    let mut valid_mod_ids: HashSet<String> = HashSet::new();
    for row in mod_rows {
        let mod_id: String = row.try_get("id")?;
        if let Some(allowed) = &filter_set {
            if !allowed.contains(mod_id.as_str()) {
                continue;
            }
        }
        let g_id: String = row.try_get("game_id")?;
        let folder_path: String = row.try_get("folder_path")?;
        let key = normalize_mod_match_key(&folder_path, mods_root);
        valid_mod_ids.insert(mod_id.clone());
        mods_by_key.entry(key).or_default().push((mod_id, g_id));
    }

    let job_rows = sqlx::query(
        r#"
        SELECT
            placed_path,
            CAST(json_extract(source_metadata_json, '$.gamebanana.itemId') AS INTEGER) AS gb_item_id,
            CAST(json_extract(source_metadata_json, '$.gamebanana.fileId') AS INTEGER) AS gb_file_id,
            json_extract(source_metadata_json, '$.gamebanana.fileMd5') AS gb_file_md5,
            CAST(json_extract(source_metadata_json, '$.gamebanana.dateAdded') AS INTEGER) AS gb_date_added,
            CAST(json_extract(source_metadata_json, '$.gamebanana.dateModified') AS INTEGER) AS gb_date_modified,
            json_extract(source_metadata_json, '$.gamebanana.version') AS gb_version,
            updated_at AS job_updated_at
        FROM import_jobs
        WHERE game_id = ?
          AND placed_path IS NOT NULL
          AND json_extract(source_metadata_json, '$.gamebanana.itemId') IS NOT NULL
        ORDER BY updated_at DESC
        "#,
    )
    .bind(game_id)
    .fetch_all(db)
    .await?;

    let link_rows = sqlx::query(
        r#"
        SELECT mod_path_key, gb_item_id, gb_file_id, profile_url, source, updated_at
        FROM mod_gb_links
        WHERE game_id = ?
        "#,
    )
    .bind(game_id)
    .fetch_all(db)
    .await?;

    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut unlinked_keys: HashSet<String> = HashSet::new();

    for row in link_rows {
        let key: String = row.try_get("mod_path_key")?;
        let source: String = row.try_get("source")?;
        if source == "unlinked" {
            unlinked_keys.insert(key.clone());
            if let Some(matches) = mods_by_key.get(&key) {
                for (mod_id, _) in matches {
                    seen.insert(mod_id.clone());
                }
            }
            continue;
        }
        let Some(matches) = mods_by_key.get(&key) else {
            continue;
        };
        let Some(gb_item_id) = to_opt_u64(row.try_get::<Option<i64>, _>("gb_item_id")?) else {
            continue;
        };
        if gb_item_id == 0 {
            continue;
        }
        let local_file_id = to_opt_u64(row.try_get("gb_file_id")?);
        let updated_at: Option<String> = row.try_get("updated_at")?;
        let modified = updated_at
            .as_deref()
            .and_then(|raw| chrono::DateTime::parse_from_rfc3339(raw).ok())
            .map(|dt| dt.timestamp().max(0) as u64);

        push_provenance_matches(
            &mut out,
            &mut seen,
            matches,
            ProvenanceTemplate {
                gb_item_id,
                local_file_id,
                local_file_md5: None,
                local_date_added: None,
                local_date_modified: modified,
                local_version: None,
            },
        );
    }

    for row in job_rows {
        let placed_path: String = row.try_get("placed_path")?;
        let key = normalize_mod_match_key(&placed_path, mods_root);
        if unlinked_keys.contains(&key) {
            continue;
        }
        let Some(matches) = mods_by_key.get(&key) else {
            continue;
        };
        let Some(gb_item_id) = to_opt_u64(row.try_get::<Option<i64>, _>("gb_item_id")?) else {
            continue;
        };
        if gb_item_id == 0 {
            continue;
        }
        let local_file_id = to_opt_u64(row.try_get("gb_file_id")?);
        let local_file_md5: Option<String> = row.try_get("gb_file_md5")?;
        let local_date_added = to_opt_u64(row.try_get("gb_date_added")?);
        let local_date_modified = to_opt_u64(row.try_get("gb_date_modified")?);
        let local_version: Option<String> = row.try_get("gb_version")?;
        let fallback_modified = row
            .try_get::<Option<String>, _>("job_updated_at")?
            .and_then(|raw| chrono::DateTime::parse_from_rfc3339(&raw).ok())
            .map(|dt| dt.timestamp().max(0) as u64);

        push_provenance_matches(
            &mut out,
            &mut seen,
            matches,
            ProvenanceTemplate {
                gb_item_id,
                local_file_id,
                local_file_md5,
                local_date_added,
                local_date_modified: local_date_modified.or(fallback_modified),
                local_version,
            },
        );
    }

    // Fallback: retain previously tracked mods even if their import_jobs record was cleared.
    let cached_rows = sqlx::query(
        r#"
        SELECT mod_id, game_id, gb_item_id, local_file_id, local_file_md5,
               local_date_added, local_version
        FROM mod_update_checks
        WHERE game_id = ?
        "#,
    )
    .bind(game_id)
    .fetch_all(db)
    .await?;

    for row in cached_rows {
        let mod_id: String = row.try_get("mod_id")?;
        if !valid_mod_ids.contains(&mod_id) {
            continue;
        }
        let Some(gb_item_id) = to_opt_u64(row.try_get::<Option<i64>, _>("gb_item_id")?) else {
            continue;
        };
        if gb_item_id == 0 {
            continue;
        }
        let cached_game_id: String = row.try_get("game_id")?;
        push_provenance_matches(
            &mut out,
            &mut seen,
            &[(mod_id, cached_game_id)],
            ProvenanceTemplate {
                gb_item_id,
                local_file_id: to_opt_u64(row.try_get("local_file_id")?),
                local_file_md5: row.try_get("local_file_md5")?,
                local_date_added: to_opt_u64(row.try_get("local_date_added")?),
                local_date_modified: None,
                local_version: row.try_get("local_version")?,
            },
        );
    }

    Ok(out)
}

pub async fn list_stored_check_states(
    db: &SqlitePool,
    game_id: &str,
) -> Result<HashMap<String, StoredCheckState>, AppError> {
    let rows = sqlx::query(
        r#"
        SELECT mod_id, status, remote_date_modified, diff_json, last_checked_at,
               baseline_content_mtime, baseline_ini_hash,
               accepted_local_mtime, accepted_local_ini_hash,
               ignored_signature, prearmed_next_update, dropped_archive_md5
        FROM mod_update_checks
        WHERE game_id = ?
        "#,
    )
    .bind(game_id)
    .fetch_all(db)
    .await?;

    let mut map = HashMap::with_capacity(rows.len());
    for row in rows {
        let mod_id: String = row.try_get("mod_id")?;
        let status_raw: String = row.try_get("status")?;
        map.insert(
            mod_id,
            StoredCheckState {
                status: ModUpdateStatus::from_db(&status_raw),
                remote_date_modified: to_opt_u64(row.try_get("remote_date_modified")?),
                diff_json: row.try_get("diff_json")?,
                last_checked_at: row.try_get("last_checked_at")?,
                baseline_content_mtime: to_opt_u64(row.try_get("baseline_content_mtime")?),
                baseline_ini_hash: row.try_get("baseline_ini_hash")?,
                accepted_local_mtime: to_opt_u64(row.try_get("accepted_local_mtime")?),
                accepted_local_ini_hash: row.try_get("accepted_local_ini_hash")?,
                ignored_signature: row.try_get("ignored_signature")?,
                prearmed_next_update: row.try_get::<i64, _>("prearmed_next_update").unwrap_or(0)
                    != 0,
                dropped_archive_md5: row.try_get("dropped_archive_md5")?,
            },
        );
    }
    Ok(map)
}

pub struct PolicyStatePatch<'a> {
    pub baseline_content_mtime: Option<u64>,
    pub baseline_ini_hash: Option<&'a str>,
    pub clear_accepted: bool,
    pub ignored_signature: Option<&'a str>,
    pub prearmed_next_update: bool,
    pub modified_locally: bool,
    pub available_newer_files_json: &'a str,
    pub clear_dropped_md5: bool,
}

pub async fn persist_update_policy_state(
    db: &SqlitePool,
    mod_id: &str,
    patch: &PolicyStatePatch<'_>,
) -> Result<(), AppError> {
    sqlx::query(
        r#"
        UPDATE mod_update_checks
        SET baseline_content_mtime = COALESCE(?, baseline_content_mtime),
            baseline_ini_hash = COALESCE(?, baseline_ini_hash),
            accepted_local_mtime = CASE WHEN ? THEN NULL ELSE accepted_local_mtime END,
            accepted_local_ini_hash = CASE WHEN ? THEN NULL ELSE accepted_local_ini_hash END,
            ignored_signature = ?,
            prearmed_next_update = ?,
            modified_locally = ?,
            available_newer_files_json = ?,
            dropped_archive_md5 = CASE WHEN ? THEN NULL ELSE dropped_archive_md5 END
        WHERE mod_id = ?
        "#,
    )
    .bind(patch.baseline_content_mtime.map(|v| v as i64))
    .bind(patch.baseline_ini_hash)
    .bind(if patch.clear_accepted { 1_i32 } else { 0_i32 })
    .bind(if patch.clear_accepted { 1_i32 } else { 0_i32 })
    .bind(patch.ignored_signature)
    .bind(if patch.prearmed_next_update {
        1_i32
    } else {
        0_i32
    })
    .bind(if patch.modified_locally { 1_i32 } else { 0_i32 })
    .bind(patch.available_newer_files_json)
    .bind(if patch.clear_dropped_md5 {
        1_i32
    } else {
        0_i32
    })
    .bind(mod_id)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn upsert_mod_update_check(
    db: &SqlitePool,
    entry: &UpsertModUpdateRow<'_>,
) -> Result<(), AppError> {
    let diff_json = serde_json::to_string(entry.diff)
        .map_err(|err| AppError::Internal(format!("Failed to serialize update diff: {err}")))?;

    sqlx::query(
        r#"
        INSERT INTO mod_update_checks (
            mod_id, game_id, gb_item_id,
            local_file_id, local_file_md5, local_date_added, local_version,
            remote_date_modified, remote_version, diff_json,
            status, confidence, last_checked_at, last_error
        )
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        ON CONFLICT(mod_id) DO UPDATE SET
            game_id = excluded.game_id,
            gb_item_id = excluded.gb_item_id,
            local_file_id = excluded.local_file_id,
            local_file_md5 = excluded.local_file_md5,
            local_date_added = excluded.local_date_added,
            local_version = excluded.local_version,
            remote_date_modified = excluded.remote_date_modified,
            remote_version = excluded.remote_version,
            diff_json = excluded.diff_json,
            status = excluded.status,
            confidence = excluded.confidence,
            last_checked_at = excluded.last_checked_at,
            last_error = excluded.last_error
        "#,
    )
    .bind(entry.mod_id)
    .bind(entry.game_id)
    .bind(entry.gb_item_id as i64)
    .bind(entry.local_file_id.map(|v| v as i64))
    .bind(entry.local_file_md5)
    .bind(entry.local_date_added.map(|v| v as i64))
    .bind(entry.local_version)
    .bind(entry.remote_date_modified.map(|v| v as i64))
    .bind(entry.remote_version)
    .bind(diff_json)
    .bind(entry.status.as_str())
    .bind(entry.confidence.as_str())
    .bind(entry.last_checked_at)
    .bind(entry.last_error)
    .execute(db)
    .await?;

    Ok(())
}

pub async fn list_mod_updates(
    db: &SqlitePool,
    game_id: &str,
) -> Result<Vec<ModUpdateCheckDto>, AppError> {
    let _ = prune_orphaned_mod_updates(db, game_id).await;
    let rows = sqlx::query(
        r#"
        SELECT
            u.mod_id,
            m.actual_name AS mod_name,
            m.folder_path AS folder_path,
            m.is_safe AS is_safe,
            u.gb_item_id,
            u.local_version,
            u.remote_version,
            u.remote_date_modified,
            u.status,
            u.confidence,
            u.diff_json,
            u.last_checked_at,
            u.last_error,
            u.modified_locally,
            u.prearmed_next_update,
            u.available_newer_files_json
        FROM mod_update_checks u
        INNER JOIN mods m ON m.id = u.mod_id
        WHERE u.game_id = ?
        ORDER BY
            CASE u.status
                WHEN 'available' THEN 0
                WHEN 'error' THEN 1
                WHEN 'dismissed' THEN 2
                ELSE 3
            END,
            u.last_checked_at DESC
        "#,
    )
    .bind(game_id)
    .fetch_all(db)
    .await?;

    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let diff_raw: String = row.try_get("diff_json")?;
        let diff: ModUpdateDiffDto = serde_json::from_str(&diff_raw).unwrap_or_default();
        let status_raw: String = row.try_get("status")?;
        let conf_raw: String = row.try_get("confidence")?;
        let is_safe: i64 = row.try_get("is_safe")?;
        let gb_item_id: i64 = row.try_get("gb_item_id")?;
        let modified_locally: i64 = row.try_get("modified_locally").unwrap_or(0);
        let prearmed_next_update: i64 = row.try_get("prearmed_next_update").unwrap_or(0);
        let newer_raw: String = row
            .try_get("available_newer_files_json")
            .unwrap_or_else(|_| "[]".to_string());
        let available_newer_files = serde_json::from_str(&newer_raw).unwrap_or_default();

        out.push(ModUpdateCheckDto {
            mod_id: row.try_get("mod_id")?,
            mod_name: row.try_get("mod_name")?,
            folder_path: row.try_get("folder_path")?,
            is_safe: is_safe != 0,
            gb_item_id: gb_item_id.max(0) as u64,
            local_version: row.try_get("local_version")?,
            remote_version: row.try_get("remote_version")?,
            remote_date_modified: to_opt_u64(row.try_get("remote_date_modified")?),
            status: ModUpdateStatus::from_db(&status_raw),
            confidence: ModUpdateConfidence::from_db(&conf_raw),
            diff,
            last_checked_at: row.try_get("last_checked_at")?,
            last_error: row.try_get("last_error")?,
            modified_locally: modified_locally != 0,
            prearmed_next_update: prearmed_next_update != 0,
            available_newer_files,
        });
    }
    Ok(out)
}

pub async fn get_mod_update_gb_item(
    db: &SqlitePool,
    mod_id: &str,
) -> Result<Option<(String, u64)>, AppError> {
    let row = sqlx::query(
        r#"
        SELECT game_id, gb_item_id
        FROM mod_update_checks
        WHERE mod_id = ?
        "#,
    )
    .bind(mod_id)
    .fetch_optional(db)
    .await?;

    let Some(row) = row else {
        return Ok(None);
    };
    let game_id: String = row.try_get("game_id")?;
    let gb_item_id: i64 = row.try_get("gb_item_id")?;
    Ok((gb_item_id > 0).then_some((game_id, gb_item_id as u64)))
}

pub struct ModUpdateInstallTarget {
    pub mod_id: String,
    pub game_id: String,
    pub mod_name: String,
    pub folder_path: String,
    pub gb_item_id: u64,
    pub local_file_id: Option<u64>,
    pub local_version: Option<String>,
    pub diff: ModUpdateDiffDto,
}

pub async fn get_mod_update_target(
    db: &SqlitePool,
    mod_id: &str,
) -> Result<Option<ModUpdateInstallTarget>, AppError> {
    let row = sqlx::query(
        r#"
        SELECT
            u.mod_id,
            u.game_id,
            m.actual_name AS mod_name,
            m.folder_path AS folder_path,
            u.gb_item_id,
            u.local_file_id,
            u.local_version,
            u.diff_json
        FROM mod_update_checks u
        INNER JOIN mods m ON m.id = u.mod_id
        WHERE u.mod_id = ?
        "#,
    )
    .bind(mod_id)
    .fetch_optional(db)
    .await?;

    let Some(row) = row else {
        return Ok(None);
    };
    let gb_item_id: i64 = row.try_get("gb_item_id")?;
    if gb_item_id <= 0 {
        return Ok(None);
    }
    let diff_raw: String = row.try_get("diff_json")?;
    let diff: ModUpdateDiffDto = serde_json::from_str(&diff_raw).unwrap_or_default();

    Ok(Some(ModUpdateInstallTarget {
        mod_id: row.try_get("mod_id")?,
        game_id: row.try_get("game_id")?,
        mod_name: row.try_get("mod_name")?,
        folder_path: row.try_get("folder_path")?,
        gb_item_id: gb_item_id as u64,
        local_file_id: to_opt_u64(row.try_get("local_file_id")?),
        local_version: row.try_get("local_version")?,
        diff,
    }))
}

pub async fn mark_mod_update_failed(
    db: &SqlitePool,
    mod_id: &str,
    error_message: &str,
) -> Result<(), AppError> {
    let now = chrono::Utc::now().to_rfc3339();
    sqlx::query(
        r#"
        UPDATE mod_update_checks
        SET last_checked_at = ?, last_error = ?
        WHERE mod_id = ?
        "#,
    )
    .bind(now)
    .bind(error_message)
    .bind(mod_id)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn get_mod_folder_path_for_restore(
    db: &SqlitePool,
    game_id: &str,
    mod_id: &str,
) -> Result<Option<String>, AppError> {
    let row = sqlx::query(
        r#"
        SELECT folder_path
        FROM mods
        WHERE id = ? AND game_id = ?
        "#,
    )
    .bind(mod_id)
    .bind(game_id)
    .fetch_optional(db)
    .await?;
    Ok(row.and_then(|r| r.try_get::<String, _>("folder_path").ok()))
}

pub async fn reset_mod_update_after_restore(
    db: &SqlitePool,
    mod_id: &str,
    previous_version: Option<&str>,
) -> Result<(), AppError> {
    let now = chrono::Utc::now().to_rfc3339();
    sqlx::query(
        r#"
        UPDATE mod_update_checks
        SET local_version = ?,
            local_file_md5 = NULL,
            status = 'available',
            last_checked_at = ?,
            last_error = NULL
        WHERE mod_id = ?
        "#,
    )
    .bind(previous_version)
    .bind(now)
    .bind(mod_id)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn dismiss_mod_update(db: &SqlitePool, mod_id: &str) -> Result<bool, AppError> {
    let res = sqlx::query(
        r#"
        UPDATE mod_update_checks
        SET status = 'dismissed'
        WHERE mod_id = ?
        "#,
    )
    .bind(mod_id)
    .execute(db)
    .await?;
    Ok(res.rows_affected() > 0)
}

pub async fn find_mod_update_check_by_gb_item(
    db: &SqlitePool,
    game_id: &str,
    gb_item_id: i64,
) -> Result<Option<(String, Option<i64>)>, AppError> {
    let row = sqlx::query(
        r#"SELECT mod_id, local_file_id
           FROM mod_update_checks
           WHERE game_id = ? AND gb_item_id = ?
           LIMIT 1"#,
    )
    .bind(game_id)
    .bind(gb_item_id)
    .fetch_optional(db)
    .await?;

    match row {
        Some(r) => Ok(Some((
            r.try_get("mod_id")?,
            r.try_get("local_file_id").ok().flatten(),
        ))),
        None => Ok(None),
    }
}

pub async fn accept_mod_update_fingerprint(
    db: &SqlitePool,
    mod_id: &str,
    game_id: &str,
    content_mtime_secs: i64,
    ini_blake3: &str,
) -> Result<bool, AppError> {
    let res = sqlx::query(
        r#"UPDATE mod_update_checks
           SET accepted_local_mtime = ?, accepted_local_ini_hash = ?, modified_locally = 0
           WHERE mod_id = ? AND game_id = ?"#,
    )
    .bind(content_mtime_secs)
    .bind(ini_blake3)
    .bind(mod_id)
    .bind(game_id)
    .execute(db)
    .await?;
    Ok(res.rows_affected() > 0)
}

pub async fn set_prearmed_next_update(
    db: &SqlitePool,
    mod_id: &str,
    prearmed: bool,
) -> Result<bool, AppError> {
    let res = sqlx::query("UPDATE mod_update_checks SET prearmed_next_update = ? WHERE mod_id = ?")
        .bind(if prearmed { 1_i32 } else { 0_i32 })
        .bind(mod_id)
        .execute(db)
        .await?;
    Ok(res.rows_affected() > 0)
}

pub async fn has_mod_update_check(db: &SqlitePool, mod_id: &str) -> Result<bool, AppError> {
    let exists: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM mod_update_checks WHERE mod_id = ? LIMIT 1")
            .bind(mod_id)
            .fetch_optional(db)
            .await?;
    Ok(exists.is_some())
}

pub async fn set_dropped_archive_md5(
    db: &SqlitePool,
    mod_id: &str,
    md5: &str,
) -> Result<bool, AppError> {
    let res = sqlx::query("UPDATE mod_update_checks SET dropped_archive_md5 = ? WHERE mod_id = ?")
        .bind(md5)
        .bind(mod_id)
        .execute(db)
        .await?;
    Ok(res.rows_affected() > 0)
}

mod links;
#[cfg(test)]
pub(crate) use links::get_mod_gb_link;
pub use links::{
    delete_mismatched_mod_update_checks, find_mod_folder_for_gb_link, get_effective_mod_gb_link,
    hydrate_gb_links_batch_tx, mark_mod_gb_unlinked, rewrite_mod_gb_link_path_tx,
    rewrite_mod_gb_link_paths_batch_tx, upsert_mod_gb_link, EffectiveModLinkLookup,
};

#[cfg(test)]
mod tests;
