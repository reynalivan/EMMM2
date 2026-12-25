use super::ResolutionRequest;
use crate::modules::library::api::mods::trash;
use crate::shared::errors::ScannerError;
use sqlx::SqlitePool;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub(super) fn canonical_request_paths(
    request: &ResolutionRequest,
) -> Result<(PathBuf, PathBuf), ScannerError> {
    let left = canonical_folder_path(&request.folder_a)?;
    let right = canonical_folder_path(&request.folder_b)?;
    if left == right {
        return Err(ScannerError::Validation(
            "Duplicate resolution requires two distinct physical folders".to_string(),
        ));
    }
    Ok((left, right))
}

pub(super) fn group_member_paths(
    group: &crate::modules::duplicates::domain::dup_scan::DupScanGroup,
) -> Result<Vec<PathBuf>, ScannerError> {
    group
        .members
        .iter()
        .map(|member| canonical_folder_path(&member.folder_path))
        .collect()
}

pub(super) fn canonical_folder_path(folder_path: &str) -> Result<PathBuf, ScannerError> {
    std::fs::canonicalize(folder_path).map_err(|error| {
        ScannerError::Io(format!(
            "failed to resolve duplicate folder '{folder_path}': {error}"
        ))
    })
}

pub(super) fn verify_full_folder_match(left: &str, right: &str) -> Result<(), ScannerError> {
    let left_manifest = full_folder_manifest(Path::new(left))?;
    let right_manifest = full_folder_manifest(Path::new(right))?;

    if left_manifest != right_manifest {
        return Err(ScannerError::Validation(
            "Folders are not full-content duplicates; rescan before resolving".to_string(),
        ));
    }

    Ok(())
}

pub(super) fn full_folder_manifest(
    folder: &Path,
) -> Result<BTreeMap<String, (u64, String)>, ScannerError> {
    if !folder.is_dir() {
        return Err(ScannerError::Validation(format!(
            "Duplicate folder does not exist: {}",
            folder.display()
        )));
    }

    let mut manifest = BTreeMap::new();
    for item in walkdir::WalkDir::new(folder)
        .follow_links(false)
        .into_iter()
        .filter_entry(|entry| {
            entry.depth() == 0
                || (!entry.file_type().is_dir()
                    || !entry.file_name().to_string_lossy().starts_with('.'))
        })
    {
        let entry = item.map_err(|error| ScannerError::Io(error.to_string()))?;
        if entry.depth() == 0 || entry.file_type().is_dir() {
            continue;
        }
        if super::super::snapshot::is_ignored_file_name(entry.file_name()) {
            continue;
        }
        if !entry.file_type().is_file() {
            return Err(ScannerError::Validation(format!(
                "Unsupported link or special file in duplicate folder: {}",
                entry.path().display()
            )));
        }

        let relative = entry
            .path()
            .strip_prefix(folder)
            .map_err(|error| ScannerError::Io(error.to_string()))?
            .to_string_lossy()
            .replace('\\', "/");
        let size = entry
            .metadata()
            .map_err(|error| ScannerError::Io(error.to_string()))?
            .len();
        let hash = super::super::hashing::full_blake3_hash(entry.path())?;
        manifest.insert(relative, (size, hash));
    }

    Ok(manifest)
}

pub(super) fn move_folder_to_trash(folder_path: &str) -> Result<(), ScannerError> {
    let source_path = Path::new(folder_path);
    trash::move_to_trash(source_path).map_err(|error| ScannerError::Io(error.to_string()))
}

pub(super) async fn persist_whitelist_pair(
    db: &SqlitePool,
    game_id: &str,
    folder_a_path: &str,
    folder_b_path: &str,
) -> Result<(), ScannerError> {
    let folder_a_id = fetch_mod_id(db, game_id, folder_a_path).await?;
    let folder_b_id = fetch_mod_id(db, game_id, folder_b_path).await?;

    if folder_a_id == folder_b_id {
        return Err(ScannerError::Validation(
            "Whitelist pair must reference two different folders".to_string(),
        ));
    }

    let (canonical_a, canonical_b) = canonicalize_pair(&folder_a_id, &folder_b_id);

    crate::modules::duplicates::adapters::sqlite::dedup::insert_whitelist_pair(
        db,
        game_id,
        canonical_a,
        canonical_b,
    )
    .await?;

    Ok(())
}

pub(super) async fn fetch_mod_id(
    db: &SqlitePool,
    game_id: &str,
    folder_path: &str,
) -> Result<String, ScannerError> {
    crate::modules::library::api::sqlite::mods::get_mod_id_and_status_by_path(
        db,
        folder_path,
        game_id,
    )
    .await?
    .map(|(id, _, _)| id)
    .ok_or_else(|| {
        ScannerError::Validation(format!(
            "mod entry not found for game '{game_id}' and folder '{folder_path}'"
        ))
    })
}

pub(super) async fn set_group_status(
    executor: impl sqlx::SqliteExecutor<'_>,
    group_id: &str,
    status: &str,
) -> Result<(), ScannerError> {
    let set_resolved_at = status == "resolved" || status == "ignored";
    let rows_affected = crate::modules::duplicates::adapters::sqlite::dedup::update_group_status(
        executor,
        group_id,
        status,
        set_resolved_at,
    )
    .await?;

    if rows_affected == 0 {
        return Err(ScannerError::Validation(format!(
            "Duplicate group is missing or stale: {group_id}"
        )));
    }

    Ok(())
}

pub(super) fn canonicalize_pair<'a>(left: &'a str, right: &'a str) -> (&'a str, &'a str) {
    if left <= right {
        (left, right)
    } else {
        (right, left)
    }
}
