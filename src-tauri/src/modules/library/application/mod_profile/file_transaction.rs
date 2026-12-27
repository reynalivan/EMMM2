//! Shared atomic file-staging, `.bak` backup, and reverse-rollback transaction
//! for Mod Studio mutators (`glossy_skin`, `body_shape`, `variants`).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::shared::errors::AppError;

static TMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// One committed file write that can be reversed atomically if a later write fails.
#[derive(Debug, Clone)]
pub struct CommittedFileWrite {
    pub live_path: PathBuf,
    pub bak_path: PathBuf,
    pub out_path: PathBuf,
    pub created_bak: bool,
    pub prev_out_bytes: Option<Vec<u8>>,
}

/// Write `bytes` atomically via a sibling temporary file + rename.
pub fn write_bytes_atomic(path: &Path, bytes: &[u8]) -> Result<(), AppError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let seq = TMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!(
        ".{}.emmm_tmp_{}_{}",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("file"),
        std::process::id(),
        seq
    );
    let tmp_path = path.with_file_name(tmp_name);
    fs::write(&tmp_path, bytes)?;
    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err.into());
    }
    Ok(())
}

/// Reverse a sequence of committed writes in LIFO order, restoring newly-created
/// `.bak` backups or previous output bytes and removing freshly created files.
pub fn rollback_file_writes(committed: Vec<CommittedFileWrite>) {
    for item in committed.into_iter().rev() {
        if item.created_bak {
            if fs::rename(&item.bak_path, &item.live_path).is_err() {
                if let Ok(bytes) = fs::read(&item.bak_path) {
                    let _ = write_bytes_atomic(&item.live_path, &bytes);
                }
                let _ = fs::remove_file(&item.bak_path);
            }
        } else if let Some(prev) = item.prev_out_bytes {
            let _ = write_bytes_atomic(&item.out_path, &prev);
        } else {
            let _ = fs::remove_file(&item.out_path);
        }
    }
}

/// Stage and atomically commit a batch of `(live_path, bak_path, out_path, bytes)`
/// writes, rolling back all prior writes on error and invalidating all mod-scoped
/// caches on success.
pub struct ModFileTransaction {
    mod_root: PathBuf,
    committed: Vec<CommittedFileWrite>,
}

impl ModFileTransaction {
    pub fn new(mod_root: PathBuf) -> Self {
        Self {
            mod_root,
            committed: Vec::new(),
        }
    }

    pub fn write_with_backup(
        &mut self,
        live_path: PathBuf,
        bak_path: PathBuf,
        out_path: PathBuf,
        bytes: &[u8],
    ) -> Result<(), AppError> {
        let in_place = out_path == live_path;
        let created_bak = if in_place && !bak_path.exists() && live_path.exists() {
            fs::copy(&live_path, &bak_path)?;
            true
        } else {
            false
        };
        let prev_out_bytes = if !created_bak && out_path.exists() {
            Some(fs::read(&out_path)?)
        } else {
            None
        };
        if let Err(err) = write_bytes_atomic(&out_path, bytes) {
            if created_bak {
                let _ = fs::remove_file(&bak_path);
            }
            return Err(err);
        }
        self.committed.push(CommittedFileWrite {
            live_path,
            bak_path,
            out_path,
            created_bak,
            prev_out_bytes,
        });
        Ok(())
    }

    pub fn rollback(mut self) {
        let committed = std::mem::take(&mut self.committed);
        rollback_file_writes(committed);
    }

    pub fn commit(mut self) {
        self.committed.clear();
        super::invalidate_mod_caches(Some(&self.mod_root));
    }
}

#[derive(Debug, Default)]
pub struct RevertSummary {
    pub restored: u32,
    pub failed: u32,
    pub errors: Vec<String>,
}

/// Walks `mod_root`, restores every file ending in `backup_suffix` back to its
/// original filename via `fs::rename`, and removes the optional metadata JSON.
pub fn revert_backed_up_files(
    mod_root: &Path,
    backup_suffix: &str,
    max_depth: usize,
    max_files: usize,
    meta_filename: Option<&str>,
) -> RevertSummary {
    let mut summary = RevertSummary::default();
    let mut backups = Vec::new();

    for entry in walkdir::WalkDir::new(mod_root)
        .max_depth(max_depth)
        .into_iter()
        .filter_map(Result::ok)
        .take(max_files)
    {
        if !entry.file_type().is_file() || entry.file_type().is_symlink() {
            continue;
        }
        let path = entry.path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.ends_with(backup_suffix) {
            backups.push(path.to_path_buf());
        }
    }

    for bak_path in backups {
        let Some(name) = bak_path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(orig_name) = name.strip_suffix(backup_suffix) else {
            continue;
        };
        let orig_path = bak_path.with_file_name(orig_name);
        if let Err(e) = fs::rename(&bak_path, &orig_path) {
            summary.failed += 1;
            summary
                .errors
                .push(format!("Restore failed for {orig_name}: {e}"));
            continue;
        }
        summary.restored += 1;
    }

    if let Some(meta_name) = meta_filename {
        let meta_path = mod_root.join(meta_name);
        if meta_path.is_file() {
            if let Err(e) = fs::remove_file(&meta_path) {
                summary
                    .errors
                    .push(format!("Cleanup failed for {meta_name}: {e}"));
            }
        }
    }

    summary
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rollback_restores_original_file_and_removes_new_backup() {
        let dir = tempfile::tempdir().unwrap();
        let live = dir.path().join("body.dds");
        let bak = dir.path().join("body.dds.bak");
        fs::write(&live, b"original-bytes").unwrap();

        let mut tx = ModFileTransaction::new(dir.path().to_path_buf());
        tx.write_with_backup(live.clone(), bak.clone(), live.clone(), b"modified-bytes")
            .unwrap();
        assert_eq!(fs::read(&live).unwrap(), b"modified-bytes");
        assert_eq!(fs::read(&bak).unwrap(), b"original-bytes");

        tx.rollback();
        assert_eq!(fs::read(&live).unwrap(), b"original-bytes");
        assert!(!bak.exists());
    }
}
