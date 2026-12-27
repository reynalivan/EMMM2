use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use super::snapshot::{
    apply_snapshot_payload_tx, daily_backup_dir, decompress_json, sanitize_snapshot_filename,
    ApplySnapshotOptions, ProfileSnapshotPayload,
};
use crate::platform::fs::file_utils::is_reparse_or_symlink;
use crate::shared::errors::AppError;

pub const PENDING_RESTORE_MARKER: &str = "pending-profile-restore.json";
const MAX_MARKER_BYTES: u64 = 4 * 1024;
const MAX_SNAPSHOT_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingRestoreMarker {
    pub snapshot_filename: String,
    pub sha256: String,
    pub requested_at_utc: String,
}

pub struct PendingRestorePlan {
    marker_path: PathBuf,
    payload: ProfileSnapshotPayload,
    #[cfg_attr(not(test), allow(dead_code))]
    safety_backup_dir: Option<PathBuf>,
}

use crate::shared::sha256::sha256_hex;

fn read_contained_snapshot_bytes(
    app_data_dir: &Path,
    filename: &str,
) -> Result<(String, Vec<u8>), AppError> {
    let clean_name = sanitize_snapshot_filename(filename)?.to_string();
    let backup_dir = daily_backup_dir(app_data_dir);
    let backup_dir_canon = fs::canonicalize(&backup_dir).map_err(|_| {
        AppError::NotFound(format!("Snapshot directory missing for '{clean_name}'"))
    })?;
    let target = backup_dir.join(&clean_name);
    if !target.exists() {
        return Err(AppError::NotFound(format!("Snapshot '{clean_name}'")));
    }
    if is_reparse_or_symlink(&fs::symlink_metadata(&target)?) {
        return Err(AppError::Security(
            "Snapshot path cannot be a symlink or reparse point".to_string(),
        ));
    }
    let target_canon = fs::canonicalize(&target)?;
    if !target_canon.starts_with(&backup_dir_canon) {
        return Err(AppError::Security(
            "Snapshot path escapes the daily backup directory".to_string(),
        ));
    }
    let meta = fs::metadata(&target_canon)?;
    if !meta.is_file() {
        return Err(AppError::Validation(
            "Snapshot path is not a file".to_string(),
        ));
    }
    if meta.len() > MAX_SNAPSHOT_BYTES {
        return Err(AppError::Validation(
            "Snapshot exceeds the 32 MiB scheduled restore limit".to_string(),
        ));
    }
    let bytes = fs::read(&target_canon)?;
    Ok((clean_name, bytes))
}

/// Schedule a daily snapshot to be verified and applied on next startup before `ConfigService` init.
pub fn schedule_daily_snapshot_restore(
    app_data_dir: &Path,
    filename: &str,
) -> Result<String, AppError> {
    let (clean_name, bytes) = read_contained_snapshot_bytes(app_data_dir, filename)?;
    let _payload: ProfileSnapshotPayload = decompress_json(&bytes)?;
    let marker = PendingRestoreMarker {
        snapshot_filename: clean_name.clone(),
        sha256: sha256_hex(&bytes),
        requested_at_utc: Utc::now().to_rfc3339(),
    };
    let marker_json = serde_json::to_vec(&marker)?;
    if (marker_json.len() as u64) > MAX_MARKER_BYTES {
        return Err(AppError::Validation(
            "Pending restore marker exceeds 4 KiB limit".to_string(),
        ));
    }
    let marker_path = app_data_dir.join(PENDING_RESTORE_MARKER);
    let tmp_path = app_data_dir.join(format!("{PENDING_RESTORE_MARKER}.tmp"));
    fs::write(&tmp_path, &marker_json)?;
    fs::rename(&tmp_path, &marker_path)?;
    Ok(clean_name)
}

fn mark_marker_failed(marker_path: &Path) {
    let ts = Utc::now().format("%Y%m%d%H%M%S");
    let failed_path = marker_path.with_extension(format!("json.failed-{ts}"));
    if let Err(err) = fs::rename(marker_path, &failed_path) {
        log::warn!(
            "Could not rename failed restore marker {}: {err}",
            marker_path.display()
        );
    }
}

fn copy_pre_restore_db_safety_backup(app_data_dir: &Path) -> Result<Option<PathBuf>, AppError> {
    let db_files = ["app.db", "app.db-wal", "app.db-shm"];
    if !db_files
        .iter()
        .any(|name| app_data_dir.join(name).is_file())
    {
        return Ok(None);
    }
    let ts = Utc::now().format("%Y%m%d%H%M%S");
    let safety_dir = app_data_dir
        .join("backups")
        .join(format!("pre-restore-{ts}"));
    fs::create_dir_all(&safety_dir)?;
    for name in db_files {
        let src = app_data_dir.join(name);
        if src.is_file() {
            fs::copy(&src, safety_dir.join(name))?;
        }
    }
    Ok(Some(safety_dir))
}

fn verify_and_prepare(app_data_dir: &Path) -> Result<Option<PendingRestorePlan>, AppError> {
    let marker_path = app_data_dir.join(PENDING_RESTORE_MARKER);
    if !marker_path.exists() {
        return Ok(None);
    }
    if is_reparse_or_symlink(&fs::symlink_metadata(&marker_path)?) {
        return Err(AppError::Security(
            "Pending restore marker cannot be a symlink or reparse point".to_string(),
        ));
    }
    let meta = fs::metadata(&marker_path)?;
    if !meta.is_file() || meta.len() > MAX_MARKER_BYTES {
        return Err(AppError::Validation(
            "Pending restore marker is missing or exceeds 4 KiB".to_string(),
        ));
    }
    let marker_bytes = fs::read(&marker_path)?;
    let marker: PendingRestoreMarker = serde_json::from_slice(&marker_bytes)?;
    let (_name, snapshot_bytes) =
        read_contained_snapshot_bytes(app_data_dir, &marker.snapshot_filename)?;
    let actual_digest = sha256_hex(&snapshot_bytes);
    if !actual_digest.eq_ignore_ascii_case(marker.sha256.trim()) {
        return Err(AppError::Security(
            "Scheduled snapshot SHA-256 digest mismatch".to_string(),
        ));
    }
    let payload: ProfileSnapshotPayload = decompress_json(&snapshot_bytes)?;
    let safety_backup_dir = copy_pre_restore_db_safety_backup(app_data_dir)?;
    Ok(Some(PendingRestorePlan {
        marker_path,
        payload,
        safety_backup_dir,
    }))
}

/// Return the currently scheduled pending restore marker filename, if any.
pub fn get_pending_daily_snapshot_restore(app_data_dir: &Path) -> Option<String> {
    let marker_path = app_data_dir.join(PENDING_RESTORE_MARKER);
    if !marker_path.is_file() {
        return None;
    }
    let meta = fs::metadata(&marker_path).ok()?;
    if meta.len() > MAX_MARKER_BYTES {
        return None;
    }
    let bytes = fs::read(&marker_path).ok()?;
    let marker: PendingRestoreMarker = serde_json::from_slice(&bytes).ok()?;
    Some(marker.snapshot_filename)
}

/// Cancel a scheduled pending restore by removing the marker file.
pub fn cancel_pending_daily_snapshot_restore(app_data_dir: &Path) -> Result<bool, AppError> {
    let marker_path = app_data_dir.join(PENDING_RESTORE_MARKER);
    if !marker_path.exists() {
        return Ok(false);
    }
    fs::remove_file(&marker_path)?;
    Ok(true)
}

/// Validate a scheduled restore marker before `try_init_pool`.
/// Skips silently when `readonly_audit` mode is active and never crashes startup on bad markers.
pub fn prepare_pending_restore_if_present(app_data_dir: &Path) -> Option<PendingRestorePlan> {
    if crate::modules::system::application::app::readonly_audit::is_active() {
        return None;
    }
    let marker_path = app_data_dir.join(PENDING_RESTORE_MARKER);
    if !marker_path.exists() {
        return None;
    }
    match verify_and_prepare(app_data_dir) {
        Ok(plan) => plan,
        Err(err) => {
            log::warn!("Scheduled backup restore skipped due to validation failure: {err}");
            mark_marker_failed(&marker_path);
            None
        }
    }
}

/// Apply a previously verified restore plan atomically before `ConfigService::init`.
pub async fn apply_pending_restore_plan(
    pool: &SqlitePool,
    plan: PendingRestorePlan,
) -> Result<(), AppError> {
    let empty_remaps = BTreeMap::new();
    let result = apply_snapshot_payload_tx(
        pool,
        &plan.payload,
        ApplySnapshotOptions {
            apply_settings: true,
            apply_games: true,
            apply_collections: true,
            replace_collections: true,
            apply_gb_links: true,
            remaps: &empty_remaps,
        },
    )
    .await;
    match result {
        Ok(()) => {
            if let Err(err) = fs::remove_file(&plan.marker_path) {
                log::warn!(
                    "Scheduled restore succeeded, but removing marker '{}' failed: {err}",
                    plan.marker_path.display()
                );
            }
            Ok(())
        }
        Err(err) => {
            mark_marker_failed(&plan.marker_path);
            Err(err)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::system::application::backup::snapshot::compress_json;
    use tempfile::tempdir;

    fn sample_snapshot(dir: &Path, filename: &str) -> PathBuf {
        let backup_dir = daily_backup_dir(dir);
        fs::create_dir_all(&backup_dir).unwrap();
        let payload = ProfileSnapshotPayload {
            format_version: 1,
            created_at_utc: Utc::now().to_rfc3339(),
            app_version: "2.0.2".to_string(),
            app_settings: None,
            games: Some(Vec::new()),
            collections: Some(Vec::new()),
            gb_links: Some(Vec::new()),
        };
        let bytes = compress_json(&payload).unwrap();
        let path = backup_dir.join(filename);
        fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn schedule_and_prepare_verified_restore_creates_safety_copy() {
        let temp = tempdir().unwrap();
        let filename = "emmm-snapshot-2026-12-20.json.gz";
        sample_snapshot(temp.path(), filename);
        fs::write(temp.path().join("app.db"), b"dummy-sqlite").unwrap();

        let scheduled = schedule_daily_snapshot_restore(temp.path(), filename).unwrap();
        assert_eq!(scheduled, filename);

        let plan = prepare_pending_restore_if_present(temp.path()).expect("plan should verify");
        let safety_dir = plan.safety_backup_dir.expect("safety copy expected");
        assert!(safety_dir.join("app.db").is_file());
    }

    #[test]
    fn rejects_tampered_sha256_and_renames_marker_failed() {
        let temp = tempdir().unwrap();
        let filename = "emmm-snapshot-2026-12-20.json.gz";
        let path = sample_snapshot(temp.path(), filename);
        schedule_daily_snapshot_restore(temp.path(), filename).unwrap();

        let mut bytes = fs::read(&path).unwrap();
        bytes.push(0xAA);
        fs::write(&path, bytes).unwrap();

        assert!(prepare_pending_restore_if_present(temp.path()).is_none());
        assert!(!temp.path().join(PENDING_RESTORE_MARKER).exists());
        let has_failed_marker = fs::read_dir(temp.path())
            .unwrap()
            .filter_map(Result::ok)
            .any(|e| e.file_name().to_string_lossy().contains(".failed-"));
        assert!(has_failed_marker);
    }

    #[test]
    fn rejects_traversal_filename() {
        let temp = tempdir().unwrap();
        assert!(schedule_daily_snapshot_restore(temp.path(), "../secret.json.gz").is_err());
    }
}
