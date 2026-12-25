//! Lightweight 3-generation rotating preview image & metadata snapshots per game.
//! Stored strictly inside `<app_data_dir>/backups/preview-meta/<game_id>/` using the same
//! gzip-JSON + BLAKE3 envelope pattern as `bundle.rs` / `snapshot.rs`.

use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

use base64::Engine as _;
use serde::{Deserialize, Serialize};

use crate::modules::system::application::backup::snapshot::{compress_json, decompress_json};
use crate::platform::fs::atomic_file::atomic_write;
use crate::platform::fs::file_utils::{
    is_reparse_or_symlink as is_symlink_or_reparse, is_reserved_windows_name,
};
use crate::shared::errors::AppError;

const MAX_GENERATIONS: usize = 3;
const BACKUP_FORMAT_VERSION: u32 = 1;
const MAX_PREVIEW_FILE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_ARCHIVE_BYTES: u64 = 250 * 1024 * 1024;
const MAX_TOTAL_RESTORE_BYTES: u64 = 500 * 1024 * 1024;

static ROTATION_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PreviewBackupEntry {
    rel_path: String,
    sha256: String,
    bytes: u64,
    data_b64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PreviewBackupPayload {
    format_version: u32,
    game_id: String,
    created_at_utc: String,
    entries: Vec<PreviewBackupEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PreviewBackupEnvelope {
    format_version: u32,
    payload_blake3: String,
    payload: PreviewBackupPayload,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct PreviewBackupSummaryDto {
    pub filename: String,
    pub game_id: String,
    pub created_at_utc: String,
    pub file_count: u32,
    #[specta(type = f64)]
    pub archive_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct PreviewBackupRestoreReportDto {
    pub restored_count: u32,
    pub skipped_missing: Vec<String>,
    pub skipped_invalid: Vec<String>,
}

fn sanitize_game_id(game_id: &str) -> Result<String, AppError> {
    let cleaned: String = game_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.trim_matches('_').is_empty() {
        return Err(AppError::Validation("Invalid game ID for backup".into()));
    }
    Ok(cleaned)
}

pub fn preview_backup_dir(app_data_dir: &Path, game_id: &str) -> Result<PathBuf, AppError> {
    Ok(app_data_dir
        .join("backups")
        .join("preview-meta")
        .join(sanitize_game_id(game_id)?))
}

fn is_allowed_preview_ext(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "webp" | "gif"
            )
        })
}

fn is_preview_or_meta_file(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    if lower == "info.json" {
        return true;
    }
    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
        return false;
    };
    let stem_lower = stem.to_ascii_lowercase();
    let is_preview_stem = stem_lower == "preview"
        || stem_lower.starts_with("preview_")
        || stem_lower.starts_with("minitile")
        || stem_lower.starts_with("catprev")
        || stem_lower.starts_with("catmini");
    is_preview_stem && is_allowed_preview_ext(path)
}

fn validate_relative_path(raw: &str) -> Result<PathBuf, AppError> {
    if raw.is_empty() || raw.contains('\\') || raw.contains('\0') || raw.starts_with('/') {
        return Err(AppError::Security("Invalid backup entry path".into()));
    }
    let path = Path::new(raw);
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(seg) => {
                let s = seg
                    .to_str()
                    .ok_or_else(|| AppError::Security("Non-UTF8 backup entry path".into()))?;
                if s.is_empty() || is_reserved_windows_name(s) {
                    return Err(AppError::Security("Reserved path segment in backup".into()));
                }
                out.push(seg);
            }
            _ => {
                return Err(AppError::Security(
                    "Traversal segment in backup path".into(),
                ))
            }
        }
    }
    if out.as_os_str().is_empty() {
        return Err(AppError::Security("Empty backup entry path".into()));
    }
    Ok(out)
}

use crate::shared::sha256::sha256_hex;

fn blake3_payload_hex(payload: &PreviewBackupPayload) -> Result<String, AppError> {
    let bytes = serde_json::to_vec(payload)
        .map_err(|err| AppError::Internal(format!("Serialize backup payload failed: {err}")))?;
    Ok(blake3::hash(&bytes).to_hex().to_string())
}

fn collect_backup_entries(
    mods_root: &Path,
    unsafe_roots: &HashSet<PathBuf>,
) -> Result<Vec<PreviewBackupEntry>, AppError> {
    let canonical_root = mods_root
        .canonicalize()
        .map_err(|err| AppError::Io(format!("Failed to resolve mods root: {err}")))?;
    let mut entries = Vec::new();
    let mut total_bytes = 0u64;
    let mut stack = vec![canonical_root.clone()];

    while let Some(dir) = stack.pop() {
        let Ok(read_dir) = fs::read_dir(&dir) else {
            continue;
        };
        for item in read_dir.flatten() {
            let path = item.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if is_symlink_or_reparse(&meta) {
                continue;
            }
            if meta.is_dir() {
                if path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with('.'))
                {
                    continue;
                }
                if let Ok(canon) = path.canonicalize() {
                    if canon.starts_with(&canonical_root) && !unsafe_roots.contains(&canon) {
                        stack.push(canon);
                    }
                }
                continue;
            }
            if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_PREVIEW_FILE_BYTES {
                continue;
            }
            if !is_preview_or_meta_file(&path) {
                continue;
            }
            total_bytes = total_bytes.saturating_add(meta.len());
            if total_bytes > MAX_TOTAL_RESTORE_BYTES {
                break;
            }
            let Ok(rel) = path.strip_prefix(&canonical_root) else {
                continue;
            };
            let rel_posix = rel.to_string_lossy().replace('\\', "/");
            if validate_relative_path(&rel_posix).is_err() {
                continue;
            }
            let Ok(bytes) = fs::read(&path) else {
                continue;
            };
            let digest = sha256_hex(&bytes);
            let data_b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
            entries.push(PreviewBackupEntry {
                rel_path: rel_posix,
                sha256: digest,
                bytes: bytes.len() as u64,
                data_b64,
            });
        }
    }
    Ok(entries)
}

fn rotate_generations(dir: &Path, temp_file: &Path) -> Result<PathBuf, AppError> {
    let gen_path = |idx: usize| dir.join(format!("preview-meta-{idx}.json.gz"));
    let oldest = gen_path(MAX_GENERATIONS);
    if oldest.exists() {
        fs::remove_file(&oldest)?;
    }
    for idx in (1..MAX_GENERATIONS).rev() {
        let src = gen_path(idx);
        let dst = gen_path(idx + 1);
        if src.exists() {
            fs::rename(&src, &dst)?;
        }
    }
    let newest = gen_path(1);
    fs::rename(temp_file, &newest)?;
    Ok(newest)
}

pub(crate) async fn load_unsafe_roots(
    pool: &sqlx::SqlitePool,
    mods_root: &Path,
    game_id: &str,
) -> Result<HashSet<PathBuf>, AppError> {
    let mut conn = pool.acquire().await?;
    let rows = crate::modules::library::api::sqlite::mods::get_all_mods_id_and_paths_tx(
        &mut conn, game_id,
    )
    .await?;
    let mut out = HashSet::new();
    for (_id, folder_path, is_safe) in rows {
        if is_safe {
            continue;
        }
        if let Ok(canon) = folder_path.resolve(mods_root).canonicalize() {
            out.insert(canon);
        }
    }
    Ok(out)
}

pub fn create_backup(
    app_data_dir: &Path,
    game_id: &str,
    mods_root: &Path,
    safe_mode_active: bool,
) -> Result<PreviewBackupSummaryDto, AppError> {
    if safe_mode_active {
        return Err(AppError::Validation(
            "Safe Mode preview backup requires pre-resolved unsafe mod roots".into(),
        ));
    }
    create_backup_with_unsafe_roots(app_data_dir, game_id, mods_root, &HashSet::new())
}

pub fn create_backup_with_unsafe_roots(
    app_data_dir: &Path,
    game_id: &str,
    mods_root: &Path,
    unsafe_roots: &HashSet<PathBuf>,
) -> Result<PreviewBackupSummaryDto, AppError> {
    let _guard = crate::shared::sync::lock(&ROTATION_LOCK);
    let backup_dir = preview_backup_dir(app_data_dir, game_id)?;
    fs::create_dir_all(&backup_dir)?;

    let entries = collect_backup_entries(mods_root, unsafe_roots)?;
    let created_at_utc = chrono::Utc::now().to_rfc3339();
    let payload = PreviewBackupPayload {
        format_version: BACKUP_FORMAT_VERSION,
        game_id: game_id.to_string(),
        created_at_utc: created_at_utc.clone(),
        entries,
    };
    let file_count = payload.entries.len() as u32;
    let payload_blake3 = blake3_payload_hex(&payload)?;
    let envelope = PreviewBackupEnvelope {
        format_version: BACKUP_FORMAT_VERSION,
        payload_blake3,
        payload,
    };
    let compressed = compress_json(&envelope)?;
    if compressed.len() as u64 > MAX_ARCHIVE_BYTES {
        return Err(AppError::Validation(
            "Preview backup exceeds maximum archive size".into(),
        ));
    }

    let tmp_path = backup_dir.join(format!(
        ".preview-meta-tmp-{}.json.gz",
        uuid::Uuid::new_v4()
    ));
    atomic_write(&tmp_path, &compressed)?;
    let final_path = match rotate_generations(&backup_dir, &tmp_path) {
        Ok(p) => p,
        Err(err) => {
            let _ = fs::remove_file(&tmp_path);
            return Err(err);
        }
    };
    let archive_bytes = fs::metadata(&final_path)
        .map(|m| m.len())
        .unwrap_or(compressed.len() as u64);
    Ok(PreviewBackupSummaryDto {
        filename: final_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("preview-meta-1.json.gz")
            .to_string(),
        game_id: game_id.to_string(),
        created_at_utc,
        file_count,
        archive_bytes,
    })
}

pub fn list_backups(
    app_data_dir: &Path,
    game_id: &str,
) -> Result<Vec<PreviewBackupSummaryDto>, AppError> {
    let backup_dir = preview_backup_dir(app_data_dir, game_id)?;
    let Ok(dir_meta) = fs::symlink_metadata(&backup_dir) else {
        return Ok(Vec::new());
    };
    if !dir_meta.is_dir() || is_symlink_or_reparse(&dir_meta) {
        return Err(AppError::Security(
            "Preview backup directory must not be a symlink or reparse point".into(),
        ));
    }
    let Ok(canonical_dir) = backup_dir.canonicalize() else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for idx in 1..=MAX_GENERATIONS {
        let filename = format!("preview-meta-{idx}.json.gz");
        let path = backup_dir.join(&filename);
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.is_file() || is_symlink_or_reparse(&meta) || meta.len() > MAX_ARCHIVE_BYTES {
            continue;
        }
        let Ok(canonical_path) = path.canonicalize() else {
            continue;
        };
        if !canonical_path.starts_with(&canonical_dir) {
            continue;
        }
        let Ok(bytes) = fs::read(&canonical_path) else {
            continue;
        };
        let Ok(env) = decompress_json::<PreviewBackupEnvelope>(&bytes) else {
            continue;
        };
        out.push(PreviewBackupSummaryDto {
            filename,
            game_id: env.payload.game_id,
            created_at_utc: env.payload.created_at_utc,
            file_count: env.payload.entries.len() as u32,
            archive_bytes: meta.len(),
        });
    }
    Ok(out)
}

pub fn restore_backup(
    app_data_dir: &Path,
    game_id: &str,
    filename: &str,
    mods_root: &Path,
) -> Result<PreviewBackupRestoreReportDto, AppError> {
    let _guard = crate::shared::sync::lock(&ROTATION_LOCK);
    let allowed = matches!(
        filename,
        "preview-meta-1.json.gz" | "preview-meta-2.json.gz" | "preview-meta-3.json.gz"
    );
    if !allowed {
        return Err(AppError::Validation(
            "Invalid preview backup filename".into(),
        ));
    }
    let backup_dir = preview_backup_dir(app_data_dir, game_id)?;
    let dir_meta = fs::symlink_metadata(&backup_dir)
        .map_err(|_| AppError::NotFound(format!("Backup '{filename}' not found")))?;
    if !dir_meta.is_dir() || is_symlink_or_reparse(&dir_meta) {
        return Err(AppError::Security(
            "Preview backup directory must not be a symlink or reparse point".into(),
        ));
    }
    let canonical_dir = backup_dir
        .canonicalize()
        .map_err(|_| AppError::NotFound(format!("Backup '{filename}' not found")))?;
    let path = backup_dir.join(filename);
    let meta = fs::symlink_metadata(&path)
        .map_err(|_| AppError::NotFound(format!("Backup '{filename}' not found")))?;
    if !meta.is_file() || is_symlink_or_reparse(&meta) {
        return Err(AppError::Security(
            "Refusing to restore symlink or non-file preview backup".into(),
        ));
    }
    let canonical_path = path
        .canonicalize()
        .map_err(|_| AppError::NotFound(format!("Backup '{filename}' not found")))?;
    if !canonical_path.starts_with(&canonical_dir) {
        return Err(AppError::Security(
            "Preview backup path escapes backup directory".into(),
        ));
    }
    if meta.len() > MAX_ARCHIVE_BYTES {
        return Err(AppError::Security(
            "Preview backup archive exceeds size limit".into(),
        ));
    }
    let bytes = fs::read(&canonical_path)?;
    let env: PreviewBackupEnvelope = decompress_json(&bytes)?;
    if env.format_version != BACKUP_FORMAT_VERSION {
        return Err(AppError::Validation(
            "Unsupported preview backup version".into(),
        ));
    }
    let actual_blake3 = blake3_payload_hex(&env.payload)?;
    if actual_blake3 != env.payload_blake3 {
        return Err(AppError::Security(
            "Preview backup integrity check failed (BLAKE3 mismatch)".into(),
        ));
    }

    let canonical_root = mods_root
        .canonicalize()
        .map_err(|err| AppError::Io(format!("Failed to resolve mods root: {err}")))?;
    let mut restored_count = 0u32;
    let mut skipped_missing = Vec::new();
    let mut skipped_invalid = Vec::new();
    let mut total_restored = 0u64;

    for entry in env.payload.entries {
        let Ok(rel) = validate_relative_path(&entry.rel_path) else {
            skipped_invalid.push(entry.rel_path);
            continue;
        };
        if !is_preview_or_meta_file(&rel) {
            skipped_invalid.push(entry.rel_path);
            continue;
        }
        let target = canonical_root.join(&rel);
        let Some(parent) = target.parent() else {
            skipped_invalid.push(entry.rel_path);
            continue;
        };
        if !parent.is_dir() {
            // Never resurrect deleted mod folders during restore.
            skipped_missing.push(entry.rel_path);
            continue;
        }
        let Ok(parent_meta) = fs::symlink_metadata(parent) else {
            skipped_missing.push(entry.rel_path);
            continue;
        };
        if is_symlink_or_reparse(&parent_meta) {
            skipped_invalid.push(entry.rel_path);
            continue;
        }
        let Ok(canon_parent) = parent.canonicalize() else {
            skipped_missing.push(entry.rel_path);
            continue;
        };
        if !canon_parent.starts_with(&canonical_root) {
            skipped_invalid.push(entry.rel_path);
            continue;
        }
        let Ok(raw_bytes) = base64::engine::general_purpose::STANDARD.decode(&entry.data_b64)
        else {
            skipped_invalid.push(entry.rel_path);
            continue;
        };
        if sha256_hex(&raw_bytes) != entry.sha256 {
            return Err(AppError::Security(format!(
                "Checksum mismatch for backup entry '{}'",
                entry.rel_path
            )));
        }
        total_restored = total_restored.saturating_add(raw_bytes.len() as u64);
        if total_restored > MAX_TOTAL_RESTORE_BYTES {
            return Err(AppError::Security(
                "Restore exceeded maximum byte budget".into(),
            ));
        }
        atomic_write(&target, &raw_bytes)?;
        restored_count = restored_count.saturating_add(1);
    }

    Ok(PreviewBackupRestoreReportDto {
        restored_count,
        skipped_missing,
        skipped_invalid,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_keeps_three_generations_and_restores_skipping_missing_folders() {
        let data_dir = tempfile::tempdir().unwrap();
        let mods_dir = tempfile::tempdir().unwrap();
        let mod_a = mods_dir.path().join("Char").join("ModA");
        fs::create_dir_all(&mod_a).unwrap();
        fs::write(mod_a.join("preview.png"), b"v1-bytes").unwrap();
        fs::write(mod_a.join("skin.dds"), b"ignored-dds").unwrap();

        create_backup(data_dir.path(), "g1", mods_dir.path(), false).unwrap();
        fs::write(mod_a.join("preview.png"), b"v2-bytes").unwrap();
        create_backup(data_dir.path(), "g1", mods_dir.path(), false).unwrap();
        fs::write(mod_a.join("preview.png"), b"v3-bytes").unwrap();
        create_backup(data_dir.path(), "g1", mods_dir.path(), false).unwrap();
        fs::write(mod_a.join("preview.png"), b"v4-bytes").unwrap();
        create_backup(data_dir.path(), "g1", mods_dir.path(), false).unwrap();

        let listed = list_backups(data_dir.path(), "g1").unwrap();
        assert_eq!(listed.len(), 3);
        assert_eq!(listed[0].file_count, 1); // skin.dds excluded

        fs::write(mod_a.join("preview.png"), b"corrupted").unwrap();
        let report = restore_backup(
            data_dir.path(),
            "g1",
            "preview-meta-1.json.gz",
            mods_dir.path(),
        )
        .unwrap();
        assert_eq!(report.restored_count, 1);
        assert_eq!(fs::read(mod_a.join("preview.png")).unwrap(), b"v4-bytes");

        fs::remove_dir_all(&mod_a).unwrap();
        let missing = restore_backup(
            data_dir.path(),
            "g1",
            "preview-meta-1.json.gz",
            mods_dir.path(),
        )
        .unwrap();
        assert_eq!(missing.restored_count, 0);
        assert_eq!(missing.skipped_missing.len(), 1);
        assert!(!mod_a.exists());
    }

    #[test]
    fn rejects_traversal_and_reserved_windows_names() {
        assert!(validate_relative_path("../escape.png").is_err());
        assert!(validate_relative_path("a\\b.png").is_err());
        assert!(validate_relative_path("Char/CON.png").is_err());
        assert!(validate_relative_path("Char/Mod/preview.webp").is_ok());
    }
}
