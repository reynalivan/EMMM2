use super::FolderConflictSummary;
use crate::shared::errors::AppError;
use std::path::Path;

pub(super) fn paths_refer_to_same_entry(canonical_path: &Path, candidate: &Path) -> bool {
    candidate
        .canonicalize()
        .is_ok_and(|canonical_candidate| canonical_candidate == canonical_path)
}

pub(super) fn conflict_group_contains_candidate(
    groups: &[crate::modules::reconciliation::api::disk_reconcile::types::FolderNameConflictGroup],
    group_id: &str,
    candidate_path: &Path,
) -> bool {
    groups
        .iter()
        .find(|group| group.group_id == group_id)
        .is_some_and(|group| {
            group.candidates.iter().any(|candidate| {
                paths_refer_to_same_entry(candidate_path, Path::new(&candidate.path))
            })
        })
}

pub(super) fn path_is_enabled(path: &Path) -> bool {
    !path.components().any(|component| {
        component
            .as_os_str()
            .to_str()
            .is_some_and(crate::modules::workspace::api::domain::normalizer::is_disabled_folder)
    })
}

pub(super) fn scan_folder_summary(
    path_str: &str,
    is_enabled: bool,
) -> Result<FolderConflictSummary, AppError> {
    let path = Path::new(path_str);
    let folder_name = folder_name_for_scan(path, path_str)?;
    let scan = scan_folder(path)?;

    Ok(FolderConflictSummary {
        path: path_str.to_string(),
        folder_name,
        is_enabled,
        total_size: scan.total_size,
        file_count: scan.file_count,
        partial: scan.partial,
        warnings: scan.warnings,
        created_at: scan.created_at,
        modified_at: scan.modified_at,
        files: scan.files,
        thumbnail_path: scan.thumbnail_path,
        content_fingerprint: None,
    })
}

pub(super) fn compute_folder_content_fingerprint(root: &Path) -> Option<String> {
    let mut files: Vec<(String, std::path::PathBuf)> = Vec::new();
    for entry in walkdir::WalkDir::new(root).follow_links(false) {
        let entry = entry.ok()?;
        if !entry.file_type().is_file() {
            continue;
        }
        let rel = entry
            .path()
            .strip_prefix(root)
            .ok()?
            .to_string_lossy()
            .replace('\\', "/");
        files.push((rel, entry.path().to_path_buf()));
    }
    if files.is_empty() {
        return None;
    }
    files.sort_unstable_by(|a, b| a.0.cmp(&b.0));

    let mut folder_hasher = blake3::Hasher::new();
    for (rel, path) in files {
        let mut file = std::fs::File::open(path).ok()?;
        let mut file_hasher = blake3::Hasher::new();
        file_hasher.update_reader(&mut file).ok()?;
        let digest = file_hasher.finalize();
        folder_hasher.update(&(rel.len() as u64).to_le_bytes());
        folder_hasher.update(rel.as_bytes());
        folder_hasher.update(digest.as_bytes());
    }
    Some(folder_hasher.finalize().to_hex().to_string())
}

fn folder_name_for_scan(path: &Path, path_str: &str) -> Result<String, AppError> {
    if !path.exists() || !path.is_dir() {
        return Err(AppError::Io(format!(
            "Path does not exist or is not a directory: {path_str}"
        )));
    }
    Ok(path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default())
}

pub(super) struct FolderScan {
    total_size: u64,
    file_count: usize,
    partial: bool,
    warnings: Vec<String>,
    created_at: Option<u64>,
    modified_at: Option<u64>,
    files: Vec<String>,
    thumbnail_path: Option<String>,
}

pub(super) fn scan_folder(path: &Path) -> Result<FolderScan, AppError> {
    const MAX_SCANNED_FILES: usize = 100_000;
    let mut total_size: u64 = 0;
    let mut file_count = 0usize;
    let mut partial = false;
    let mut warnings = Vec::new();
    let mut files = Vec::new();
    let mut thumbnail_path = None;

    let (created_at, modified_at) = path
        .metadata()
        .ok()
        .map(|m| {
            let created = m
                .created()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as u64);
            let modified = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as u64);
            (created, modified)
        })
        .unwrap_or((None, None));

    for entry in walkdir::WalkDir::new(path).follow_links(false) {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                partial = true;
                if warnings.is_empty() {
                    warnings.push(format!("Some entries could not be read: {error}"));
                }
                continue;
            }
        };
        if !entry.file_type().is_file() {
            continue;
        }
        if file_count >= MAX_SCANNED_FILES {
            partial = true;
            warnings.push(format!(
                "Folder detail scan stopped after {MAX_SCANNED_FILES} files"
            ));
            break;
        }
        file_count += 1;
        let entry_path = entry.path();
        let name = entry_path
            .strip_prefix(path)
            .unwrap_or(entry_path)
            .to_string_lossy()
            .to_string();

        let name_lower = name.to_lowercase();
        if thumbnail_path.is_none()
            && (name_lower == "preview.png"
                || name_lower == "preview.jpg"
                || name_lower == "thumbnail.png"
                || name_lower == "thumbnail.jpg")
            && !name.contains('/')
            && !name.contains('\\')
        {
            thumbnail_path = Some(entry_path.to_string_lossy().to_string());
        }
        if files.len() < 15 {
            files.push(name.clone());
        }

        let size = match entry.metadata() {
            Ok(metadata) => metadata.len(),
            Err(error) => {
                partial = true;
                if warnings.len() < 3 {
                    warnings.push(format!("Could not read metadata for '{name}': {error}"));
                }
                0
            }
        };
        total_size = total_size.saturating_add(size);
    }

    Ok(FolderScan {
        total_size,
        file_count,
        partial,
        warnings,
        created_at,
        modified_at,
        files,
        thumbnail_path,
    })
}
