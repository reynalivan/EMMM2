use std::path::Path;

use sqlx::{Row, SqlitePool};

use super::{normalize_mod_match_key, to_opt_u64};
use crate::modules::discover::domain::ModGbLinkDto;
use crate::shared::errors::AppError;

pub async fn upsert_mod_gb_link(
    db: &SqlitePool,
    game_id: &str,
    mod_path_key: &str,
    gb_item_id: u64,
    gb_file_id: Option<u64>,
    profile_url: Option<&str>,
    source: &str,
) -> Result<ModGbLinkDto, AppError> {
    let now = chrono::Utc::now().to_rfc3339();
    sqlx::query(
        r#"
        INSERT INTO mod_gb_links (game_id, mod_path_key, gb_item_id, gb_file_id, profile_url, source, updated_at)
        VALUES (?, ?, ?, ?, ?, ?, ?)
        ON CONFLICT(game_id, mod_path_key) DO UPDATE SET
            gb_item_id = excluded.gb_item_id,
            gb_file_id = excluded.gb_file_id,
            profile_url = excluded.profile_url,
            source = excluded.source,
            updated_at = excluded.updated_at
        "#,
    )
    .bind(game_id)
    .bind(mod_path_key)
    .bind(gb_item_id as i64)
    .bind(gb_file_id.map(|v| v as i64))
    .bind(profile_url)
    .bind(source)
    .bind(&now)
    .execute(db)
    .await?;

    Ok(ModGbLinkDto {
        game_id: game_id.to_string(),
        mod_path_key: mod_path_key.to_string(),
        gb_item_id: Some(gb_item_id),
        gb_file_id,
        profile_url: profile_url.map(ToOwned::to_owned),
        source: source.to_string(),
        updated_at: now,
    })
}

pub async fn mark_mod_gb_unlinked(
    db: &SqlitePool,
    game_id: &str,
    mod_path_key: &str,
    mod_id: Option<&str>,
) -> Result<(), AppError> {
    let now = chrono::Utc::now().to_rfc3339();
    let mut tx = db.begin().await?;
    sqlx::query(
        r#"
        INSERT INTO mod_gb_links (game_id, mod_path_key, gb_item_id, gb_file_id, profile_url, source, updated_at)
        VALUES (?, ?, NULL, NULL, NULL, 'unlinked', ?)
        ON CONFLICT(game_id, mod_path_key) DO UPDATE SET
            gb_item_id = NULL,
            gb_file_id = NULL,
            profile_url = NULL,
            source = 'unlinked',
            updated_at = excluded.updated_at
        "#,
    )
    .bind(game_id)
    .bind(mod_path_key)
    .bind(&now)
    .execute(&mut *tx)
    .await?;

    if let Some(mid) = mod_id {
        sqlx::query("DELETE FROM mod_update_checks WHERE mod_id = ?")
            .bind(mid)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
pub async fn get_mod_gb_link(
    db: &SqlitePool,
    game_id: &str,
    mod_path_key: &str,
) -> Result<Option<ModGbLinkDto>, AppError> {
    let row = sqlx::query(
        r#"
        SELECT game_id, mod_path_key, gb_item_id, gb_file_id, profile_url, source, updated_at
        FROM mod_gb_links
        WHERE game_id = ? AND mod_path_key = ?
        "#,
    )
    .bind(game_id)
    .bind(mod_path_key)
    .fetch_optional(db)
    .await?;

    if let Some(row) = row {
        let source: String = row.try_get("source")?;
        if source == "unlinked" {
            return Ok(None);
        }
        return Ok(Some(ModGbLinkDto {
            game_id: row.try_get("game_id")?,
            mod_path_key: row.try_get("mod_path_key")?,
            gb_item_id: to_opt_u64(row.try_get("gb_item_id")?),
            gb_file_id: to_opt_u64(row.try_get("gb_file_id")?),
            profile_url: row.try_get("profile_url")?,
            source,
            updated_at: row.try_get("updated_at")?,
        }));
    }
    Ok(None)
}

/// Batched FS-truth hydration from `info.json` in chunks of 150 rows without overriding manual unlinks/edits.
pub async fn hydrate_gb_links_batch_tx(
    conn: &mut sqlx::SqliteConnection,
    game_id: &str,
    entries: &[(String, u64, Option<u64>, Option<String>)],
) -> Result<(), AppError> {
    const CHUNK_SIZE: usize = 150;
    let valid: Vec<&(String, u64, Option<u64>, Option<String>)> =
        entries.iter().filter(|(_, id, _, _)| *id != 0).collect();
    if valid.is_empty() {
        return Ok(());
    }
    let now = chrono::Utc::now().to_rfc3339();
    for chunk in valid.chunks(CHUNK_SIZE) {
        let mut builder = sqlx::QueryBuilder::new(
            "INSERT INTO mod_gb_links (game_id, mod_path_key, gb_item_id, gb_file_id, profile_url, source, updated_at) ",
        );
        builder.push_values(
            chunk,
            |mut b, (mod_path_key, gb_item_id, gb_file_id, profile_url)| {
                b.push_bind(game_id)
                    .push_bind(mod_path_key.as_str())
                    .push_bind(*gb_item_id as i64)
                    .push_bind(gb_file_id.map(|v| v as i64))
                    .push_bind(profile_url.as_deref())
                    .push_bind("manual")
                    .push_bind(now.as_str());
            },
        );
        builder.push(" ON CONFLICT(game_id, mod_path_key) DO NOTHING");
        builder.build().execute(&mut *conn).await?;
    }
    Ok(())
}

pub enum EffectiveModLinkLookup {
    Linked(ModGbLinkDto),
    Unlinked,
    None,
}

/// Resolve the active GameBanana provenance for a local mod using FS-first / manual override
/// priority: `mod_gb_links` (honoring `'unlinked'` tombstone) > `info.json` metadata > `import_jobs`.
pub async fn get_effective_mod_gb_link(
    db: &SqlitePool,
    game_id: &str,
    mod_path_key: &str,
    mod_dir: Option<&Path>,
    mods_root: Option<&Path>,
) -> Result<EffectiveModLinkLookup, AppError> {
    let row = sqlx::query(
        r#"
        SELECT game_id, mod_path_key, gb_item_id, gb_file_id, profile_url, source, updated_at
        FROM mod_gb_links
        WHERE game_id = ? AND mod_path_key = ?
        "#,
    )
    .bind(game_id)
    .bind(mod_path_key)
    .fetch_optional(db)
    .await?;

    if let Some(row) = row {
        let source: String = row.try_get("source")?;
        if source == "unlinked" {
            return Ok(EffectiveModLinkLookup::Unlinked);
        }
        return Ok(EffectiveModLinkLookup::Linked(ModGbLinkDto {
            game_id: row.try_get("game_id")?,
            mod_path_key: row.try_get("mod_path_key")?,
            gb_item_id: to_opt_u64(row.try_get("gb_item_id")?),
            gb_file_id: to_opt_u64(row.try_get("gb_file_id")?),
            profile_url: row.try_get("profile_url")?,
            source,
            updated_at: row.try_get("updated_at")?,
        }));
    }

    if let Some(dir) = mod_dir {
        if let Ok(Some(info)) = crate::modules::library::api::mods::info_json::read_info_json(dir) {
            let parsed_id = info
                .metadata
                .get("gamebanana_item_id")
                .and_then(|v| v.trim().parse::<u64>().ok())
                .filter(|&id| id > 0)
                .or_else(|| {
                    info.metadata.get("gamebanana_url").and_then(|u| {
                        crate::modules::discover::domain::parse_gamebanana_mod_url(u).ok()
                    })
                });
            if let Some(gb_item_id) = parsed_id {
                let gb_file_id = info
                    .metadata
                    .get("gamebanana_file_id")
                    .and_then(|v| v.trim().parse::<u64>().ok())
                    .filter(|&id| id > 0);
                let profile_url = info
                    .metadata
                    .get("gamebanana_url")
                    .cloned()
                    .filter(|s| !s.trim().is_empty())
                    .or_else(|| Some(format!("https://gamebanana.com/mods/{gb_item_id}")));
                return Ok(EffectiveModLinkLookup::Linked(ModGbLinkDto {
                    game_id: game_id.to_string(),
                    mod_path_key: mod_path_key.to_string(),
                    gb_item_id: Some(gb_item_id),
                    gb_file_id,
                    profile_url,
                    source: "info_json".to_string(),
                    updated_at: chrono::Utc::now().to_rfc3339(),
                }));
            }
        }
    }

    let job_rows = sqlx::query(
        r#"
        SELECT
            placed_path,
            CAST(json_extract(source_metadata_json, '$.gamebanana.itemId') AS INTEGER) AS gb_item_id,
            CAST(json_extract(source_metadata_json, '$.gamebanana.fileId') AS INTEGER) AS gb_file_id,
            updated_at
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

    for row in job_rows {
        let placed_path: String = row.try_get("placed_path")?;
        if normalize_mod_match_key(&placed_path, mods_root) != mod_path_key {
            continue;
        }
        if let Some(gb_item_id) = to_opt_u64(row.try_get("gb_item_id")?) {
            if gb_item_id > 0 {
                return Ok(EffectiveModLinkLookup::Linked(ModGbLinkDto {
                    game_id: game_id.to_string(),
                    mod_path_key: mod_path_key.to_string(),
                    gb_item_id: Some(gb_item_id),
                    gb_file_id: to_opt_u64(row.try_get("gb_file_id")?),
                    profile_url: Some(format!("https://gamebanana.com/mods/{gb_item_id}")),
                    source: "import_job".to_string(),
                    updated_at: row.try_get("updated_at")?,
                }));
            }
        }
    }

    Ok(EffectiveModLinkLookup::None)
}

/// Resolve `(mod_id, folder_path)` for either an explicit `mod_id` or `folder_path`.
pub async fn find_mod_folder_for_gb_link(
    db: &SqlitePool,
    game_id: &str,
    mod_id: Option<&str>,
    folder_path: Option<&str>,
    mods_root: Option<&Path>,
) -> Result<(Option<String>, String), AppError> {
    if let Some(mid) = mod_id.map(str::trim).filter(|s| !s.is_empty()) {
        let row = sqlx::query("SELECT id, folder_path FROM mods WHERE id = ? AND game_id = ?")
            .bind(mid)
            .bind(game_id)
            .fetch_optional(db)
            .await?;
        if let Some(row) = row {
            let id: String = row.try_get("id")?;
            let fp: String = row.try_get("folder_path")?;
            return Ok((Some(id), fp));
        }
        if folder_path.is_none() {
            return Err(AppError::NotFound(format!(
                "Mod '{mid}' not found in library"
            )));
        }
    }

    if let Some(fp) = folder_path.map(str::trim).filter(|s| !s.is_empty()) {
        let mods_root_str = mods_root.and_then(|root| root.to_str());
        let path_key = crate::shared::path_key::folder_path_key(fp, mods_root_str);
        if let Some(row) = sqlx::query(
            "SELECT id, folder_path FROM mods WHERE game_id = ? AND folder_path_key = ? LIMIT 1",
        )
        .bind(game_id)
        .bind(&path_key)
        .fetch_optional(db)
        .await?
        {
            let id: String = row.try_get("id")?;
            let candidate_fp: String = row.try_get("folder_path")?;
            return Ok((Some(id), candidate_fp));
        }
        return Ok((None, fp.to_string()));
    }

    Err(AppError::Validation(
        "Either mod_id or folder_path must be provided".to_string(),
    ))
}

pub async fn delete_mismatched_mod_update_checks(
    db: &SqlitePool,
    mod_id: &str,
    gb_item_id: i64,
) -> Result<(), AppError> {
    sqlx::query("DELETE FROM mod_update_checks WHERE mod_id = ? AND gb_item_id != ?")
        .bind(mod_id)
        .bind(gb_item_id)
        .execute(db)
        .await?;
    Ok(())
}

/// Migrate `mod_gb_links.mod_path_key` rows across folder renames or Object moves,
/// staging into unique temporary keys so swapped folders never hit PK collisions.
pub async fn rewrite_mod_gb_link_paths_batch_tx(
    conn: &mut sqlx::SqliteConnection,
    game_id: &str,
    rewrites: &[(String, String)],
) -> Result<(), AppError> {
    let effective: Vec<(&str, &str)> = rewrites
        .iter()
        .filter_map(|(old_key, new_key)| {
            let old_trimmed = old_key.trim();
            let new_trimmed = new_key.trim();
            (!old_trimmed.is_empty() && !new_trimmed.is_empty() && old_trimmed != new_trimmed)
                .then_some((old_trimmed, new_trimmed))
        })
        .collect();
    if effective.is_empty() {
        return Ok(());
    }

    let mut staged: Vec<(String, &str)> = Vec::new();
    for (idx, (old_key, new_key)) in effective.iter().enumerate() {
        let temp_key = format!("__emmm_stage_gb_link_{idx}_{}", uuid::Uuid::new_v4());
        let res = sqlx::query(
            "UPDATE mod_gb_links SET mod_path_key = ? WHERE game_id = ? AND mod_path_key = ?",
        )
        .bind(&temp_key)
        .bind(game_id)
        .bind(*old_key)
        .execute(&mut *conn)
        .await?;
        if res.rows_affected() > 0 {
            staged.push((temp_key, *new_key));
        }
    }

    for (temp_key, new_key) in staged {
        sqlx::query("DELETE FROM mod_gb_links WHERE game_id = ? AND mod_path_key = ?")
            .bind(game_id)
            .bind(new_key)
            .execute(&mut *conn)
            .await?;
        sqlx::query(
            "UPDATE mod_gb_links SET mod_path_key = ?, updated_at = ? WHERE game_id = ? AND mod_path_key = ?",
        )
        .bind(new_key)
        .bind(chrono::Utc::now().to_rfc3339())
        .bind(game_id)
        .bind(&temp_key)
        .execute(&mut *conn)
        .await?;
    }

    Ok(())
}

pub async fn rewrite_mod_gb_link_path_tx(
    conn: &mut sqlx::SqliteConnection,
    game_id: &str,
    old_key: &str,
    new_key: &str,
) -> Result<(), AppError> {
    if old_key.trim() == new_key.trim() {
        return Ok(());
    }
    rewrite_mod_gb_link_paths_batch_tx(conn, game_id, &[(old_key.to_string(), new_key.to_string())])
        .await
}
