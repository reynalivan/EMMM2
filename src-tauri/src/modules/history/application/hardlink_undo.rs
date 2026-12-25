//! Unlink-by-copy undo for hardlinked duplicate files (`dup_hardlink_internal_asset`
//! and `dup_resolve_batch` Hardlink steps).
//!
//! Verifies keeper BLAKE3 integrity and shared `filesystem_identity`, streams a new
//! independent copy to a sibling temp file, verifies the copy's BLAKE3 digest, and
//! atomically replaces the hardlinked path so editing either file no longer mutates both.

use std::fs;
use std::io::Write;
use std::path::Path;

use uuid::Uuid;

use crate::platform::fs::file_utils::{filesystem_identity, is_reparse_or_symlink};
use crate::shared::errors::AppError;

fn blake3_file_hex(path: &Path) -> Result<String, AppError> {
    use std::io::Read;
    let mut file = fs::File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

fn ensure_regular_non_reparse_file(path: &Path, role: &str) -> Result<(), AppError> {
    let meta = fs::symlink_metadata(path).map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            AppError::NotFound(format!("Hardlink {role} file missing: {}", path.display()))
        } else {
            AppError::Io(format!(
                "Failed to inspect hardlink {role} file '{}': {err}",
                path.display()
            ))
        }
    })?;
    if is_reparse_or_symlink(&meta) {
        return Err(AppError::Security(format!(
            "Hardlink {role} path must not be a symlink or reparse point: {}",
            path.display()
        )));
    }
    if !meta.is_file() {
        return Err(AppError::NotFound(format!(
            "Hardlink {role} file missing: {}",
            path.display()
        )));
    }
    Ok(())
}

pub fn check_hardlink_undoable(
    keeper_path: &Path,
    target_path: &Path,
    expected_blake3: &str,
) -> Result<(), AppError> {
    ensure_regular_non_reparse_file(keeper_path, "keeper")?;
    ensure_regular_non_reparse_file(target_path, "target")?;
    let keeper_id = filesystem_identity(keeper_path);
    let target_id = filesystem_identity(target_path);
    if keeper_id.is_none() || keeper_id != target_id {
        return Err(AppError::Validation(format!(
            "Target is no longer hardlinked to keeper: {}",
            target_path.display()
        )));
    }
    let actual_hash = blake3_file_hex(keeper_path)?;
    if !expected_blake3.is_empty() && actual_hash != expected_blake3 {
        return Err(AppError::Validation(format!(
            "Keeper file hash changed since hardlink (expected {expected_blake3}, got {actual_hash})"
        )));
    }
    Ok(())
}

pub fn unlink_hardlink_by_copy(
    keeper_path: &Path,
    target_path: &Path,
    expected_blake3: &str,
) -> Result<(), AppError> {
    check_hardlink_undoable(keeper_path, target_path, expected_blake3)?;
    let parent = target_path.parent().ok_or_else(|| {
        AppError::Validation("Hardlink target has no parent directory".to_string())
    })?;
    let tmp_path = parent.join(format!(".emmm-unlink-{}.tmp", Uuid::new_v4().simple()));

    let copy_result = (|| -> Result<String, AppError> {
        let mut src = fs::File::open(keeper_path)?;
        let mut dst = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)?;
        std::io::copy(&mut src, &mut dst)?;
        dst.flush()?;
        dst.sync_all()?;
        drop(dst);
        blake3_file_hex(&tmp_path)
    })();

    let copied_hash = match copy_result {
        Ok(hash) => hash,
        Err(err) => {
            let _ = fs::remove_file(&tmp_path);
            return Err(err);
        }
    };

    if !expected_blake3.is_empty() && copied_hash != expected_blake3 {
        let _ = fs::remove_file(&tmp_path);
        return Err(AppError::Io(
            "Copied unlink file failed BLAKE3 verification".to_string(),
        ));
    }

    // Re-check target immediately before replacing to reject symlink/reparse swaps.
    if let Err(err) = ensure_regular_non_reparse_file(target_path, "target") {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    // Rename replaces the directory entry (breaking the hardlink) without modifying the keeper inode.
    if let Err(err) = fs::rename(&tmp_path, target_path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(AppError::Io(format!(
            "Failed to replace hardlink with independent copy: {err}"
        )));
    }
    Ok(())
}
