use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use crate::shared::errors::AppError;
use tauri::ipc::Channel;

use super::destination::{check_disk_space, effective_archive_limits, ARCHIVE_DISK_RESERVE_BYTES};
use super::extractors::{extract_to_dir_with_budget, unpack_nested_archives};
use super::is_cancelled;
use super::security::{
    reject_multi_volume_archive, validate_archive_signature, ArchiveLimits, ExtractionBudget,
};
use super::split::{detect_split_archive, join_split_parts, SplitArchiveSpec};
use super::types::{ArchiveFormat, ExtractionEvent, StagedArchive};

#[derive(Clone)]
pub struct StagingExtractOptions {
    pub password: Option<String>,
    pub cancel_token: Option<Arc<AtomicBool>>,
    pub unpack_nested: bool,
    pub on_progress: Option<Channel<ExtractionEvent>>,
}

impl Default for StagingExtractOptions {
    fn default() -> Self {
        Self {
            password: None,
            cancel_token: None,
            unpack_nested: true,
            on_progress: None,
        }
    }
}

pub fn extract_archive_to_staging_with_options(
    archive_path: &Path,
    staging_dir: &Path,
    options: StagingExtractOptions,
) -> Result<StagedArchive, AppError> {
    extract_archive_to_staging_with_limits(
        archive_path,
        staging_dir,
        options,
        ArchiveLimits::default(),
    )
}

pub fn extract_archive_to_staging_with_limits(
    archive_path: &Path,
    staging_dir: &Path,
    options: StagingExtractOptions,
    limits: ArchiveLimits,
) -> Result<StagedArchive, AppError> {
    if staging_dir.exists() {
        return Err(AppError::Validation(format!(
            "Import staging destination already exists: {}",
            staging_dir.display()
        )));
    }
    let _split_temp_dir: Option<tempfile::TempDir>;
    let effective_archive_owned: PathBuf;
    let effective_archive_path: &Path = match detect_split_archive(archive_path)? {
        Some(SplitArchiveSpec::Numeric { base_path, parts }) => {
            let total_part_bytes: u64 = parts
                .iter()
                .filter_map(|p| fs::metadata(p).ok())
                .map(|m| m.len())
                .fold(0_u64, u64::saturating_add);
            let join_parent = staging_dir
                .parent()
                .filter(|p| p.is_dir())
                .map(Path::to_path_buf)
                .unwrap_or_else(std::env::temp_dir);
            let join_reserve = total_part_bytes
                .checked_add(ARCHIVE_DISK_RESERVE_BYTES)
                .ok_or_else(|| AppError::Validation("Split archive size overflow".to_string()))?;
            check_disk_space(&join_parent, join_reserve)?;
            let temp_dir = tempfile::Builder::new()
                .prefix("emmm-split-")
                .tempdir_in(&join_parent)?;
            let base_name = base_path.file_name().ok_or_else(|| {
                AppError::Validation("Split archive has an invalid base name".to_string())
            })?;
            let joined = temp_dir.path().join(base_name);
            join_split_parts(
                &parts,
                &joined,
                &options.cancel_token,
                limits.max_total_bytes,
            )?;
            _split_temp_dir = Some(temp_dir);
            effective_archive_owned = joined;
            effective_archive_owned.as_path()
        }
        Some(SplitArchiveSpec::RarPart { .. } | SplitArchiveSpec::RarLegacy { .. }) | None => {
            reject_multi_volume_archive(archive_path)?;
            _split_temp_dir = None;
            archive_path
        }
    };
    let format = ArchiveFormat::detect(effective_archive_path).ok_or_else(|| {
        AppError::Validation(format!(
            "Unsupported archive format: {}",
            archive_path.display()
        ))
    })?;
    validate_archive_signature(effective_archive_path, format)?;

    let file_size_bytes = fs::metadata(effective_archive_path)?.len();
    let zip_cd = if format == ArchiveFormat::Zip {
        Some(super::zip_metadata::read_zip_central_directory(
            effective_archive_path,
            limits.max_entries,
        )?)
    } else {
        None
    };
    let required_space = if let Some(cd) = zip_cd.as_ref() {
        cd.total_uncompressed_size
            .checked_add(ARCHIVE_DISK_RESERVE_BYTES)
            .ok_or_else(|| AppError::Validation("Archive staging size overflow".to_string()))?
    } else {
        file_size_bytes
            .checked_add(ARCHIVE_DISK_RESERVE_BYTES)
            .ok_or_else(|| AppError::Validation("Archive staging size overflow".to_string()))?
    };
    check_disk_space(staging_dir, required_space)?;
    if is_cancelled(&options.cancel_token) {
        return Err(AppError::Cancelled);
    }

    fs::create_dir_all(staging_dir)?;
    let mut guard = TempDirGuard::new(staging_dir.to_path_buf());
    let effective_limits = effective_archive_limits(staging_dir, limits)?;
    let mut budget = ExtractionBudget::new(effective_limits, file_size_bytes);
    let mut extracted = extract_to_dir_with_budget(
        effective_archive_path,
        guard.path(),
        options.password.as_deref(),
        format,
        options.cancel_token.clone(),
        options.on_progress.as_ref(),
        &mut budget,
        zip_cd.as_ref(),
    )?;
    if is_cancelled(&options.cancel_token) {
        return Err(AppError::Cancelled);
    }
    if options.unpack_nested {
        extracted += unpack_nested_archives(
            guard.path(),
            0,
            2,
            &options.cancel_token,
            options.password.as_deref(),
            &mut budget,
        )?;
    }
    if is_cancelled(&options.cancel_token) {
        return Err(AppError::Cancelled);
    }

    let root_search = super::classify::find_mod_roots_with_limits(
        guard.path(),
        super::classify::MOD_ROOT_MAX_DEPTH,
        super::classify::MOD_ROOT_MAX_ENTRIES,
        options.cancel_token.as_deref(),
    )?;
    if root_search.unreadable_ini_files > 0 {
        log::warn!(
            "Import staging could not cleanly decode {} INI file(s)",
            root_search.unreadable_ini_files
        );
    }
    let mod_roots = root_search.roots;
    if mod_roots.is_empty() {
        if root_search.depth_limit_reached {
            return Err(AppError::Validation(format!(
                "mod_root_too_deep: no runnable mod root was found within the {}-level search limit",
                super::classify::MOD_ROOT_MAX_DEPTH
            )));
        }
        return Err(AppError::Validation(
            "Not a valid 3DMigoto mod archive (no valid .ini found)".to_string(),
        ));
    }
    guard.commit();
    Ok(StagedArchive {
        mod_roots,
        files_extracted: extracted,
        unreadable_ini_files: root_search.unreadable_ini_files,
    })
}

pub(super) struct TempDirGuard {
    path: PathBuf,
    committed: bool,
}

impl TempDirGuard {
    pub(super) fn new(path: PathBuf) -> Self {
        Self {
            path,
            committed: false,
        }
    }

    pub(super) fn commit(&mut self) {
        self.committed = true;
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        if self.committed {
            return;
        }

        if let Err(error) = fs::remove_dir_all(&self.path) {
            log::warn!(
                target: "emmm.archive.cleanup",
                "Deferred cleanup for app-owned archive staging {}: {error}",
                self.path.display()
            );
        }
    }
}
