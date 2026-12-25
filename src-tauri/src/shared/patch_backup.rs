//! Minimal byte-exact backup & restore archive helper for in-place mod patchers.
//!
//! Stores **only** the files about to be mutated plus a `manifest.json` recording
//! normalized relative paths, byte lengths, and SHA-256 digests. Restore validates
//! every archive entry before touching disk and rolls back from an in-memory
//! snapshot if any write fails.

use std::collections::{BTreeSet, HashMap};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::platform::fs::atomic_file::atomic_write;
use crate::platform::fs::file_utils::ensure_non_symlink_within;
use crate::shared::errors::AppError;
use crate::shared::sha256::sha256_hex;

pub const DEFAULT_BACKUP_ARCHIVE_NAME: &str = ".emmm-patch-backup.zip";
const MANIFEST_ENTRY_NAME: &str = "manifest.json";
const MANIFEST_FORMAT_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BackupFileEntry {
    pub path: String,
    pub length: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BackupManifest {
    pub format_version: u32,
    pub created_at_utc: String,
    pub files: Vec<BackupFileEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatchBackupInspection {
    pub backup_path: PathBuf,
    pub exists: bool,
    pub is_valid: bool,
    pub files: Vec<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatchBackupResult {
    pub backup_path: PathBuf,
    pub created: bool,
    pub file_count: usize,
}

fn normalize_relative_path(raw: &str) -> Result<String, AppError> {
    let trimmed = raw.trim().replace('\\', "/");
    let trimmed = trimmed.trim_matches('/');
    if trimmed.is_empty() {
        return Err(AppError::Security("Empty backup relative path".to_string()));
    }
    let path = Path::new(trimmed);
    if path.is_absolute() {
        return Err(AppError::Security(format!(
            "Absolute backup path is not allowed: {raw}"
        )));
    }
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(segment) => {
                let s = segment.to_str().ok_or_else(|| {
                    AppError::Security(format!("Non-UTF-8 backup path segment: {raw}"))
                })?;
                if s.is_empty() {
                    return Err(AppError::Security(format!("Invalid backup path: {raw}")));
                }
                parts.push(s);
            }
            _ => {
                return Err(AppError::Security(format!(
                    "Unsafe backup path component in: {raw}"
                )));
            }
        }
    }
    Ok(parts.join("/"))
}

fn resolve_inside_root(mod_root: &Path, relative: &str) -> Result<(String, PathBuf), AppError> {
    let normalized = normalize_relative_path(relative)?;
    let full = mod_root.join(Path::new(&normalized));
    if full.exists() || fs::symlink_metadata(&full).is_ok() {
        ensure_non_symlink_within(mod_root, &full)?;
    } else if let Some(parent) = full.parent() {
        if parent.exists() {
            ensure_non_symlink_within(mod_root, parent)?;
        }
    }
    Ok((normalized, full))
}

fn validate_manifest(manifest: &BackupManifest) -> Result<(), AppError> {
    if manifest.format_version != MANIFEST_FORMAT_VERSION {
        return Err(AppError::Validation(format!(
            "Unsupported backup manifest version: {}",
            manifest.format_version
        )));
    }
    let mut seen = BTreeSet::new();
    for entry in &manifest.files {
        let normalized = normalize_relative_path(&entry.path)?;
        if normalized != entry.path
            || normalized.eq_ignore_ascii_case(MANIFEST_ENTRY_NAME)
            || entry.sha256.len() != 64
            || !entry.sha256.bytes().all(|b| b.is_ascii_hexdigit())
            || !seen.insert(normalized.to_ascii_lowercase())
        {
            return Err(AppError::Security(format!(
                "Invalid or duplicate backup manifest entry: {}",
                entry.path
            )));
        }
    }
    Ok(())
}

fn read_manifest(archive: &mut ZipArchive<File>) -> Result<BackupManifest, AppError> {
    let mut entry = archive
        .by_name(MANIFEST_ENTRY_NAME)
        .map_err(|_| AppError::Validation("Backup archive is missing manifest.json".to_string()))?;
    let mut raw = String::new();
    entry
        .read_to_string(&mut raw)
        .map_err(|e| AppError::Io(format!("Failed to read backup manifest: {e}")))?;
    serde_json::from_str(&raw)
        .map_err(|e| AppError::Validation(format!("Invalid backup manifest JSON: {e}")))
}

/// Inspects an existing backup archive without modifying disk.
pub fn inspect_patch_backup(mod_root: &Path, archive_name: &str) -> PatchBackupInspection {
    let backup_path = mod_root.join(archive_name);
    if fs::symlink_metadata(&backup_path).is_err() {
        return PatchBackupInspection {
            backup_path,
            exists: false,
            is_valid: false,
            files: Vec::new(),
            error: None,
        };
    }

    let result = (|| -> Result<Vec<String>, AppError> {
        ensure_non_symlink_within(mod_root, &backup_path)?;
        let file = File::open(&backup_path)?;
        let mut archive = ZipArchive::new(file)
            .map_err(|e| AppError::Validation(format!("Corrupt backup archive: {e}")))?;
        let manifest = read_manifest(&mut archive)?;
        validate_manifest(&manifest)?;
        let mut files: Vec<String> = manifest.files.into_iter().map(|e| e.path).collect();
        files.sort_by_key(|p| p.to_ascii_lowercase());
        Ok(files)
    })();

    match result {
        Ok(files) => PatchBackupInspection {
            backup_path,
            exists: true,
            is_valid: true,
            files,
            error: None,
        },
        Err(err) => PatchBackupInspection {
            backup_path,
            exists: true,
            is_valid: false,
            files: Vec::new(),
            error: Some(err.to_string()),
        },
    }
}

/// Creates the backup archive atomically if it does not yet exist.
/// If a valid backup already exists, returns it without overwriting original bytes.
pub fn ensure_patch_backup(
    mod_root: &Path,
    archive_name: &str,
    relative_files: &[&str],
) -> Result<PatchBackupResult, AppError> {
    if !mod_root.is_dir() {
        return Err(AppError::NotFound(format!(
            "Mod folder not found: {}",
            mod_root.display()
        )));
    }
    let backup_path = mod_root.join(archive_name);
    if fs::symlink_metadata(&backup_path).is_ok() {
        let existing = inspect_patch_backup(mod_root, archive_name);
        if !existing.is_valid {
            return Err(AppError::Validation(format!(
                "Existing backup archive is invalid: {}",
                existing
                    .error
                    .unwrap_or_else(|| "unknown error".to_string())
            )));
        }
        return Ok(PatchBackupResult {
            backup_path,
            created: false,
            file_count: existing.files.len(),
        });
    }

    let mut unique_paths = BTreeSet::new();
    for raw in relative_files {
        let (normalized, full) = resolve_inside_root(mod_root, raw)?;
        if !full.is_file() {
            return Err(AppError::NotFound(format!(
                "Source file required for backup not found: {normalized}"
            )));
        }
        unique_paths.insert(normalized);
    }

    let mut entries = Vec::with_capacity(unique_paths.len());
    let mut payloads: Vec<(String, Vec<u8>)> = Vec::with_capacity(unique_paths.len());
    for rel in unique_paths {
        let (_, full) = resolve_inside_root(mod_root, &rel)?;
        let bytes = fs::read(&full)?;
        entries.push(BackupFileEntry {
            path: rel.clone(),
            length: bytes.len() as u64,
            sha256: sha256_hex(&bytes),
        });
        payloads.push((rel, bytes));
    }

    let manifest = BackupManifest {
        format_version: MANIFEST_FORMAT_VERSION,
        created_at_utc: Utc::now().to_rfc3339(),
        files: entries,
    };
    let manifest_bytes = serde_json::to_vec_pretty(&manifest)
        .map_err(|e| AppError::Internal(format!("Failed to serialize backup manifest: {e}")))?;

    let tmp_path = mod_root.join(format!("{archive_name}.tmp-{}", Uuid::new_v4().simple()));
    let write_res = (|| -> Result<(), AppError> {
        let file = File::create(&tmp_path)?;
        let mut writer = ZipWriter::new(file);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

        writer
            .start_file(MANIFEST_ENTRY_NAME, opts)
            .map_err(|e| AppError::Io(format!("Failed to write manifest entry: {e}")))?;
        writer.write_all(&manifest_bytes)?;

        for (rel, bytes) in &payloads {
            writer
                .start_file(rel.as_str(), opts)
                .map_err(|e| AppError::Io(format!("Failed to write backup entry {rel}: {e}")))?;
            writer.write_all(bytes)?;
        }
        writer
            .finish()
            .map_err(|e| AppError::Io(format!("Failed to finalize backup archive: {e}")))?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(err) = fs::rename(&tmp_path, &backup_path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(AppError::Io(format!(
            "Failed to commit backup archive {}: {err}",
            backup_path.display()
        )));
    }

    Ok(PatchBackupResult {
        backup_path,
        created: true,
        file_count: payloads.len(),
    })
}

/// Validates every entry's SHA-256 and length, snapshots current files in memory,
/// restores the original bytes atomically, and rolls back if any write fails.
/// The backup archive is preserved so users can repeat test/restore cycles.
pub fn restore_patch_backup(mod_root: &Path, archive_name: &str) -> Result<Vec<String>, AppError> {
    let backup_path = mod_root.join(archive_name);
    if !backup_path.is_file() {
        return Err(AppError::NotFound(format!(
            "Backup archive not found: {}",
            backup_path.display()
        )));
    }
    ensure_non_symlink_within(mod_root, &backup_path)?;

    let file = File::open(&backup_path)?;
    let mut archive = ZipArchive::new(file)
        .map_err(|e| AppError::Validation(format!("Corrupt backup archive: {e}")))?;
    let manifest = read_manifest(&mut archive)?;
    validate_manifest(&manifest)?;

    // Verify all entries in memory BEFORE touching disk.
    let mut verified_payloads: Vec<(String, PathBuf, Vec<u8>)> =
        Vec::with_capacity(manifest.files.len());
    for entry in &manifest.files {
        let (rel, target) = resolve_inside_root(mod_root, &entry.path)?;
        let zip_entry = archive.by_name(&rel).map_err(|_| {
            AppError::Validation(format!("Backup archive is missing file entry: {rel}"))
        })?;
        let mut bytes = Vec::with_capacity(entry.length.min(64 * 1024 * 1024) as usize);
        zip_entry
            .take(entry.length.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(|e| AppError::Io(format!("Failed to read backup entry {rel}: {e}")))?;
        let actual_sha = sha256_hex(&bytes);
        if bytes.len() as u64 != entry.length || !actual_sha.eq_ignore_ascii_case(&entry.sha256) {
            return Err(AppError::Validation(format!(
                "Backup integrity check failed for {rel}"
            )));
        }
        verified_payloads.push((rel, target, bytes));
    }

    // Snapshot current state for best-effort rollback.
    let mut previous_state: HashMap<PathBuf, Option<Vec<u8>>> = HashMap::new();
    for (_, target, _) in &verified_payloads {
        let prev = if target.is_file() {
            Some(fs::read(target)?)
        } else {
            None
        };
        previous_state.insert(target.clone(), prev);
    }

    let mut restored = Vec::with_capacity(verified_payloads.len());
    let apply_result = (|| -> Result<(), AppError> {
        for (rel, target, bytes) in &verified_payloads {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            atomic_write(target, bytes)?;
            restored.push(rel.clone());
        }
        Ok(())
    })();

    if let Err(err) = apply_result {
        for (target, prev) in previous_state {
            match prev {
                Some(bytes) => {
                    let _ = atomic_write(&target, &bytes);
                }
                None => {
                    let _ = fs::remove_file(&target);
                }
            }
        }
        return Err(err);
    }

    Ok(restored)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn ensure_is_idempotent_and_restores_byte_exact() {
        let dir = TempDir::new().expect("tempdir");
        let ini = dir.path().join("mod.ini");
        let original = b"; header\r\n[TextureOverrideBody]\r\nhash = abcdef01\r\n";
        fs::write(&ini, original).expect("write original");

        let first =
            ensure_patch_backup(dir.path(), DEFAULT_BACKUP_ARCHIVE_NAME, &["mod.ini"]).unwrap();
        assert!(first.created);
        assert_eq!(first.file_count, 1);

        // Mutate file and call ensure again: must keep original backup intact.
        fs::write(&ini, b"patched").expect("write patched");
        let second =
            ensure_patch_backup(dir.path(), DEFAULT_BACKUP_ARCHIVE_NAME, &["mod.ini"]).unwrap();
        assert!(!second.created);

        let inspection = inspect_patch_backup(dir.path(), DEFAULT_BACKUP_ARCHIVE_NAME);
        assert!(inspection.exists && inspection.is_valid);
        assert_eq!(inspection.files, vec!["mod.ini".to_string()]);

        let restored = restore_patch_backup(dir.path(), DEFAULT_BACKUP_ARCHIVE_NAME).unwrap();
        assert_eq!(restored, vec!["mod.ini".to_string()]);
        assert_eq!(fs::read(&ini).unwrap(), original);
        // Archive remains available for future restores.
        assert!(dir.path().join(DEFAULT_BACKUP_ARCHIVE_NAME).is_file());
    }

    #[test]
    fn rejects_path_traversal_in_backup_request() {
        let dir = TempDir::new().expect("tempdir");
        let err = ensure_patch_backup(dir.path(), DEFAULT_BACKUP_ARCHIVE_NAME, &["../secret.ini"])
            .unwrap_err();
        assert!(matches!(err, AppError::Security(_)));
    }

    #[test]
    fn rejects_tampered_backup_entry_hash() {
        let dir = TempDir::new().expect("tempdir");
        let backup_path = dir.path().join(DEFAULT_BACKUP_ARCHIVE_NAME);
        let file = File::create(&backup_path).unwrap();
        let mut writer = ZipWriter::new(file);
        let opts = SimpleFileOptions::default();
        let manifest = BackupManifest {
            format_version: MANIFEST_FORMAT_VERSION,
            created_at_utc: Utc::now().to_rfc3339(),
            files: vec![BackupFileEntry {
                path: "mod.ini".to_string(),
                length: 4,
                sha256: "0".repeat(64),
            }],
        };
        writer.start_file(MANIFEST_ENTRY_NAME, opts).unwrap();
        writer
            .write_all(&serde_json::to_vec(&manifest).unwrap())
            .unwrap();
        writer.start_file("mod.ini", opts).unwrap();
        writer.write_all(b"evil").unwrap();
        writer.finish().unwrap();

        let err = restore_patch_backup(dir.path(), DEFAULT_BACKUP_ARCHIVE_NAME).unwrap_err();
        assert!(err.to_string().contains("integrity check failed"));
    }
}
