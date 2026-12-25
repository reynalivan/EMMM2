use crate::shared::errors::AppError;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use std::fs;
use std::path::{Component, Path, PathBuf};
use walkdir::WalkDir;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ShaderFixCandidate {
    pub rel_path: String,
    pub sha256: String,
    #[specta(type = f64)]
    pub size_bytes: u64,
    pub conflicts_existing: bool,
    pub identical_existing: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ShaderFixInstallReport {
    pub installed_count: u32,
    pub skipped_identical: u32,
    pub skipped_conflicts: u32,
    pub installed_paths: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ShaderFixUninstallReport {
    pub removed_count: u32,
    pub retained_shared: Vec<String>,
    pub retained_modified: Vec<String>,
}

fn sha256_file(path: &Path) -> Result<String, AppError> {
    Ok(crate::shared::sha256::sha256_file_hex(path)?)
}

fn safe_rel_path(raw: &str) -> Result<PathBuf, AppError> {
    let normalized = raw.replace('\\', "/");
    let path = PathBuf::from(&normalized);
    if path.is_absolute()
        || path
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(AppError::Security(format!(
            "Unsafe ShaderFixes relative path: {raw}"
        )));
    }
    Ok(path)
}

fn ensure_not_symlink(path: &Path) -> Result<(), AppError> {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if crate::platform::fs::file_utils::is_reparse_or_symlink(&meta) {
            return Err(AppError::Security(format!(
                "Refusing to access ShaderFixes symlink or reparse point: {}",
                path.display()
            )));
        }
    }
    Ok(())
}

/// Scans `<mod_root>/ShaderFixes/` (case-insensitive) without modifying disk.
pub fn detect_mod_shaderfixes(
    mod_root: &Path,
    importer_root: &Path,
) -> Result<Vec<ShaderFixCandidate>, AppError> {
    let Ok(entries) = fs::read_dir(mod_root) else {
        return Ok(Vec::new());
    };
    let Some(sf_dir) = entries
        .flatten()
        .find(|e| {
            e.file_type()
                .is_ok_and(|ft| ft.is_dir() && !ft.is_symlink())
                && e.file_name()
                    .to_string_lossy()
                    .eq_ignore_ascii_case("shaderfixes")
        })
        .map(|e| e.path())
    else {
        return Ok(Vec::new());
    };

    let target_sf = importer_root.join("ShaderFixes");
    let mut results = Vec::new();
    for entry in WalkDir::new(&sf_dir)
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let rel = entry
            .path()
            .strip_prefix(&sf_dir)
            .map_err(|e| AppError::Io(e.to_string()))?;
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        let meta = entry.metadata().map_err(|e| AppError::Io(e.to_string()))?;
        let sha256 = sha256_file(entry.path())?;
        let dest = target_sf.join(rel);
        let (conflicts_existing, identical_existing) = if dest.is_file() {
            let dest_sha = sha256_file(&dest).unwrap_or_default();
            (dest_sha != sha256, dest_sha == sha256)
        } else {
            (false, false)
        };
        results.push(ShaderFixCandidate {
            rel_path: rel_str,
            sha256,
            size_bytes: meta.len(),
            conflicts_existing,
            identical_existing,
        });
    }
    results.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    Ok(results)
}

pub async fn install_mod_shaderfixes(
    pool: &SqlitePool,
    game_id: &str,
    mod_id: &str,
    mod_root: &Path,
    importer_root: &Path,
    allow_overwrite_conflicts: bool,
) -> Result<ShaderFixInstallReport, AppError> {
    let mod_root_owned = mod_root.to_path_buf();
    let importer_root_owned = importer_root.to_path_buf();
    let (report, rows_to_upsert) = tokio::task::spawn_blocking(move || {
        let candidates = detect_mod_shaderfixes(&mod_root_owned, &importer_root_owned)?;
        let mut report = ShaderFixInstallReport::default();
        if candidates.is_empty() {
            return Ok::<_, AppError>((report, Vec::new()));
        }

        let source_sf = fs::read_dir(&mod_root_owned)?
            .flatten()
            .find(|e| {
                e.file_type()
                    .is_ok_and(|ft| ft.is_dir() && !ft.is_symlink())
                    && e.file_name()
                        .to_string_lossy()
                        .eq_ignore_ascii_case("shaderfixes")
            })
            .map(|e| e.path())
            .ok_or_else(|| AppError::NotFound("Mod ShaderFixes folder disappeared".into()))?;
        let dest_sf = importer_root_owned.join("ShaderFixes");
        ensure_not_symlink(&dest_sf)?;
        fs::create_dir_all(&dest_sf)?;

        let mut rows_to_upsert = Vec::with_capacity(candidates.len());
        for item in candidates {
            let rel = safe_rel_path(&item.rel_path)?;
            let src = source_sf.join(&rel);
            let dst = dest_sf.join(&rel);
            if item.conflicts_existing && !allow_overwrite_conflicts {
                report.skipped_conflicts += 1;
                continue;
            }
            if !item.identical_existing {
                ensure_not_symlink(&dst)?;
                if let Some(parent) = dst.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::copy(&src, &dst)?;
                report.installed_count += 1;
                report.installed_paths.push(item.rel_path.clone());
            } else {
                report.skipped_identical += 1;
            }
            rows_to_upsert.push((item.rel_path, item.sha256));
        }

        Ok((report, rows_to_upsert))
    })
    .await
    .map_err(|e| AppError::Io(e.to_string()))??;

    if !rows_to_upsert.is_empty() {
        let now = Utc::now().to_rfc3339();
        for chunk in rows_to_upsert.chunks(150) {
            let mut qb = sqlx::QueryBuilder::<sqlx::Sqlite>::new(
                "INSERT INTO mod_shaderfixes_files (game_id, mod_id, rel_path, sha256, installed_at) ",
            );
            qb.push_values(chunk, |mut b, (rel_path, sha256)| {
                b.push_bind(game_id)
                    .push_bind(mod_id)
                    .push_bind(rel_path)
                    .push_bind(sha256)
                    .push_bind(&now);
            });
            qb.push(
                " ON CONFLICT(game_id, rel_path, mod_id) DO UPDATE SET sha256 = excluded.sha256, installed_at = excluded.installed_at",
            );
            qb.build()
                .execute(pool)
                .await
                .map_err(|e| AppError::Db(e.to_string()))?;
        }
    }

    Ok(report)
}

pub async fn uninstall_mod_shaderfixes(
    pool: &SqlitePool,
    game_id: &str,
    mod_id: &str,
    importer_root: &Path,
) -> Result<ShaderFixUninstallReport, AppError> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT rel_path, sha256 FROM mod_shaderfixes_files WHERE game_id = ? AND mod_id = ?",
    )
    .bind(game_id)
    .bind(mod_id)
    .fetch_all(pool)
    .await
    .map_err(|e| AppError::Db(e.to_string()))?;

    if rows.is_empty() {
        return Ok(ShaderFixUninstallReport::default());
    }

    let mut shared_paths = std::collections::HashSet::<String>::new();
    for chunk in rows.chunks(500) {
        let mut qb = sqlx::QueryBuilder::<sqlx::Sqlite>::new(
            "SELECT rel_path, COUNT(*) FROM mod_shaderfixes_files WHERE game_id = ",
        );
        qb.push_bind(game_id);
        qb.push(" AND mod_id != ");
        qb.push_bind(mod_id);
        qb.push(" AND rel_path IN (");
        let mut sep = qb.separated(", ");
        for (rel_path, _) in chunk {
            sep.push_bind(rel_path);
        }
        qb.push(") GROUP BY rel_path");
        let counts: Vec<(String, i64)> = qb
            .build_query_as()
            .fetch_all(pool)
            .await
            .map_err(|e| AppError::Db(e.to_string()))?;
        for (rel_path, count) in counts {
            if count > 0 {
                shared_paths.insert(rel_path);
            }
        }
    }

    let mut report = ShaderFixUninstallReport::default();
    let mut unshared = Vec::new();
    for (rel_path, recorded_sha) in rows {
        if shared_paths.contains(&rel_path) {
            report.retained_shared.push(rel_path);
        } else {
            unshared.push((rel_path, recorded_sha));
        }
    }

    let dest_sf = importer_root.join("ShaderFixes");
    let (removed_count, retained_modified) = tokio::task::spawn_blocking(move || {
        let mut removed_count = 0_u32;
        let mut retained_modified = Vec::new();
        for (rel_path, recorded_sha) in unshared {
            let Ok(rel) = safe_rel_path(&rel_path) else {
                continue;
            };
            let target = dest_sf.join(rel);
            ensure_not_symlink(&target)?;
            if target.is_file() {
                let current_sha = sha256_file(&target).unwrap_or_default();
                if current_sha != recorded_sha {
                    retained_modified.push(rel_path);
                } else {
                    trash::delete(&target)
                        .map_err(|e| AppError::Io(format!("Failed to trash ShaderFix: {e}")))?;
                    removed_count += 1;
                }
            }
        }
        Ok::<_, AppError>((removed_count, retained_modified))
    })
    .await
    .map_err(|e| AppError::Io(e.to_string()))??;
    report.removed_count = removed_count;
    report.retained_modified = retained_modified;

    sqlx::query("DELETE FROM mod_shaderfixes_files WHERE game_id = ? AND mod_id = ?")
        .bind(game_id)
        .bind(mod_id)
        .execute(pool)
        .await
        .map_err(|e| AppError::Db(e.to_string()))?;

    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn detects_new_identical_and_conflicting_shaderfixes() {
        let dir = TempDir::new().unwrap();
        let mod_root = dir.path().join("ModA");
        let importer = dir.path().join("Importer");
        fs::create_dir_all(mod_root.join("ShaderFixes")).unwrap();
        fs::create_dir_all(importer.join("ShaderFixes")).unwrap();

        fs::write(mod_root.join("ShaderFixes/new.hlsl"), b"new").unwrap();
        fs::write(mod_root.join("ShaderFixes/same.hlsl"), b"same").unwrap();
        fs::write(importer.join("ShaderFixes/same.hlsl"), b"same").unwrap();
        fs::write(mod_root.join("ShaderFixes/clash.hlsl"), b"v2").unwrap();
        fs::write(importer.join("ShaderFixes/clash.hlsl"), b"v1").unwrap();

        let list = detect_mod_shaderfixes(&mod_root, &importer).unwrap();
        assert_eq!(list.len(), 3);
        let by_name = |name: &str| list.iter().find(|c| c.rel_path == name).unwrap();
        assert!(!by_name("new.hlsl").conflicts_existing && !by_name("new.hlsl").identical_existing);
        assert!(by_name("same.hlsl").identical_existing);
        assert!(by_name("clash.hlsl").conflicts_existing);
    }

    #[tokio::test]
    async fn uninstall_preserves_shared_and_modified_files() {
        let dir = TempDir::new().unwrap();
        let mod_a = dir.path().join("ModA");
        let mod_b = dir.path().join("ModB");
        let importer = dir.path().join("Importer");
        fs::create_dir_all(mod_a.join("ShaderFixes")).unwrap();
        fs::create_dir_all(mod_b.join("ShaderFixes")).unwrap();
        fs::create_dir_all(importer.join("ShaderFixes")).unwrap();

        fs::write(mod_a.join("ShaderFixes/shared.hlsl"), b"shared").unwrap();
        fs::write(mod_b.join("ShaderFixes/shared.hlsl"), b"shared").unwrap();
        fs::write(mod_a.join("ShaderFixes/edited.hlsl"), b"orig").unwrap();

        let pool = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::query(include_str!(
            "../../../../../migrations/20261220010000_mod_shaderfixes_files.sql"
        ))
        .execute(&pool)
        .await
        .unwrap();

        install_mod_shaderfixes(&pool, "g1", "mA", &mod_a, &importer, false)
            .await
            .unwrap();
        install_mod_shaderfixes(&pool, "g1", "mB", &mod_b, &importer, false)
            .await
            .unwrap();
        // Simulate external modification after install.
        fs::write(importer.join("ShaderFixes/edited.hlsl"), b"user-edited").unwrap();

        let report = uninstall_mod_shaderfixes(&pool, "g1", "mA", &importer)
            .await
            .unwrap();
        assert_eq!(report.retained_shared, vec!["shared.hlsl".to_string()]);
        assert_eq!(report.retained_modified, vec!["edited.hlsl".to_string()]);
        assert!(importer.join("ShaderFixes/shared.hlsl").is_file());
        assert!(importer.join("ShaderFixes/edited.hlsl").is_file());
    }
}
