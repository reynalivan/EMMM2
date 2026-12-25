mod cleanup;
mod grouping;
#[cfg(test)]
mod tests;

use cleanup::cleanup_item_staging;
pub use cleanup::{
    cleanup_batch_staging, cleanup_deferred_staging, prepare_startup_staging_cleanup,
};
use grouping::group_mod_roots;

use super::types::{ImportBatch, ImportBatchStatus, ImportItemStatus};
use crate::modules::ingestion::adapters::sqlite::import_batch::{self, StagedRootRecord};
use crate::modules::library::api::mods::archive::StagingExtractOptions;
use crate::shared::errors::AppError;
use sqlx::SqlitePool;
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

const FOLDER_COPY_BUFFER_BYTES: usize = 64 * 1024;

#[cfg(test)]
pub async fn stage_import_batch_sources(
    db: &SqlitePool,
    batch_id: &str,
    staging_root: &Path,
) -> Result<ImportBatch, AppError> {
    stage_import_batch_sources_with_options(
        db,
        batch_id,
        staging_root,
        &StagingExtractOptions::default(),
    )
    .await
}

pub async fn stage_import_batch_sources_with_options(
    db: &SqlitePool,
    batch_id: &str,
    staging_root: &Path,
    options: &StagingExtractOptions,
) -> Result<ImportBatch, AppError> {
    let batch = import_batch::get_batch(db, batch_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Import batch '{batch_id}'")))?;
    if !matches!(
        batch.status,
        ImportBatchStatus::Draft | ImportBatchStatus::Failed | ImportBatchStatus::Partial
    ) {
        return Err(AppError::Validation(format!(
            "Import batch '{batch_id}' cannot be staged from status {:?}",
            batch.status
        )));
    }
    std::fs::create_dir_all(staging_root)?;
    import_batch::set_batch_status(db, batch_id, ImportBatchStatus::Analyzing).await?;
    // Keep archive duplicates tracked only after a representative stages
    // cleanly so a broken representative never marks siblings as duplicates.
    let mut archive_representatives = BTreeMap::<(u64, String), String>::new();
    let mut archive_duplicates = Vec::<(String, String, String)>::new();
    let mut first_error: Option<AppError> = None;

    for item in batch.items.iter().filter(|item| {
        matches!(
            item.status,
            ImportItemStatus::Discovered | ImportItemStatus::Failed
        )
    }) {
        let outcome: Result<(), AppError> = async {
            check_staging_cancelled(options.cancel_token.as_deref())?;
            let cleanup_root = staging_root.to_path_buf();
            let cleanup_batch_id = batch_id.to_string();
            let cleanup_item_id = item.id.clone();
            tokio::task::spawn_blocking(move || {
                cleanup_item_staging(&cleanup_root, &cleanup_batch_id, &cleanup_item_id)
            })
            .await
            .map_err(|error| AppError::Io(format!("Staging cleanup task failed: {error}")))??;
            if item.status == ImportItemStatus::Failed
                && !import_batch::reset_failed_item_for_staging(db, &item.id).await?
            {
                return Err(AppError::Validation(format!(
                    "Import item '{}' changed while preparing a staging retry",
                    item.id
                )));
            }
            let source = PathBuf::from(&item.source_path);
            if source.is_dir() {
                let source_for_validation = source.clone();
                let cancellation = options.cancel_token.clone();
                tokio::task::spawn_blocking(move || {
                    super::payload_manifest::validate_import_payload_tree(
                        &source_for_validation,
                        cancellation.as_deref(),
                    )
                })
                .await??;
                if batch.flow == super::types::ImportFlow::ReadyToMove {
                    stage_ready_to_move_folder(
                        db,
                        batch_id,
                        &item.id,
                        &source,
                        staging_root,
                        options,
                    )
                    .await
                } else {
                    transition_folder_to_staged(db, &item.id).await
                }
            } else if source.is_file() {
                let archive_path = source.clone();
                let cancellation = options.cancel_token.clone();
                let archive_sha256 = tokio::task::spawn_blocking(move || {
                    super::payload_manifest::sha256_file(&archive_path, cancellation.as_deref())
                })
                .await??;
                let archive_size = source.metadata()?.len();
                let archive_key = (archive_size, archive_sha256.clone());
                if let Some(representative_item_id) = archive_representatives.get(&archive_key) {
                    archive_duplicates.push((
                        item.id.clone(),
                        representative_item_id.clone(),
                        archive_sha256,
                    ));
                    return Ok(());
                }
                if !import_batch::store_archive_hash(db, &item.id, &archive_sha256).await? {
                    return Err(AppError::Validation(format!(
                        "Import item '{}' changed while archive hashing was running",
                        item.id
                    )));
                }
                stage_archive_item(
                    db,
                    batch_id,
                    &item.id,
                    &source,
                    &item.planned_name,
                    staging_root,
                    options,
                )
                .await?;
                archive_representatives.insert(archive_key, item.id.clone());
                Ok(())
            } else {
                Err(AppError::Validation(format!(
                    "Import source disappeared before staging: {}",
                    source.display()
                )))
            }
        }
        .await;

        if let Err(error) = outcome {
            if matches!(error, AppError::Cancelled) {
                return Err(error);
            }
            let persisted_error = match &error {
                AppError::ArchiveUnsupported { reason } => reason.storage_code().to_string(),
                _ => error.to_string(),
            };
            import_batch::set_item_failure(db, &item.id, &persisted_error).await?;
            if first_error.is_none() {
                first_error = Some(error);
            }
        }
    }

    for (item_id, representative_item_id, archive_sha256) in archive_duplicates {
        if !import_batch::mark_archive_duplicate(
            db,
            &item_id,
            &representative_item_id,
            &archive_sha256,
        )
        .await?
        {
            return Err(AppError::Validation(format!(
                "Import item '{item_id}' changed while duplicate archive analysis was running"
            )));
        }
    }

    let current = import_batch::get_batch(db, batch_id)
        .await?
        .ok_or_else(|| {
            AppError::Internal("Staged import batch could not be reloaded".to_string())
        })?;
    let has_reviewable_items = current.items.iter().any(|item| {
        !matches!(
            item.status,
            ImportItemStatus::Discovered | ImportItemStatus::Failed | ImportItemStatus::Cancelled
        )
    });
    if let Some(error) = first_error {
        import_batch::set_batch_status(db, batch_id, ImportBatchStatus::Partial).await?;
        if !has_reviewable_items {
            return Err(error);
        }
    } else {
        import_batch::set_batch_status(db, batch_id, ImportBatchStatus::AwaitingReview).await?;
    }
    import_batch::get_batch(db, batch_id)
        .await?
        .ok_or_else(|| AppError::Internal("Staged import batch could not be reloaded".to_string()))
}

async fn transition_folder_to_staged(db: &SqlitePool, item_id: &str) -> Result<(), AppError> {
    let updated = import_batch::transition_item_status(
        db,
        item_id,
        ImportItemStatus::Discovered,
        ImportItemStatus::Staged,
    )
    .await?;
    updated.then_some(()).ok_or_else(|| {
        AppError::Validation(format!("Import item '{item_id}' changed while staging"))
    })
}

async fn stage_ready_to_move_folder(
    db: &SqlitePool,
    batch_id: &str,
    item_id: &str,
    source: &Path,
    staging_root: &Path,
    options: &StagingExtractOptions,
) -> Result<(), AppError> {
    let source_for_worker = source.to_path_buf();
    let item_staging = staging_root
        .join(batch_id)
        .join(item_id)
        .join(uuid::Uuid::new_v4().to_string())
        .join("roots");
    let worker_options = options.clone();
    let records = tokio::task::spawn_blocking(move || {
        let cancellation = worker_options.cancel_token.as_deref();
        let mut roots =
            crate::modules::library::api::mods::archive::classify::find_mod_roots_with_limits(
                &source_for_worker,
                crate::modules::library::api::mods::archive::classify::MOD_ROOT_MAX_DEPTH,
                crate::modules::library::api::mods::archive::classify::MOD_ROOT_MAX_ENTRIES,
                cancellation,
            )?
            .roots;
        roots.sort();
        if roots.is_empty() || (roots.len() == 1 && roots[0] == source_for_worker) {
            return Ok(Vec::new());
        }

        let groups = group_mod_roots(&source_for_worker, &roots, cancellation)?;
        let single_root_unwrapped = groups.len() == 1 && !groups[0].is_bundle;
        std::fs::create_dir_all(&item_staging)?;
        groups
            .into_iter()
            .enumerate()
            .map(|(index, group)| {
                check_staging_cancelled(cancellation)?;
                let root_name = if group.is_bundle {
                    source_for_worker
                        .file_name()
                        .map(|value| value.to_string_lossy().into_owned())
                } else {
                    group
                        .root
                        .file_name()
                        .map(|value| value.to_string_lossy().into_owned())
                }
                .filter(|value| !value.trim().is_empty())
                .unwrap_or_else(|| format!("mod-{}", index + 1));
                let target = item_staging.join(format!("{}-{}", index + 1, root_name));
                std::fs::create_dir_all(&target)?;
                copy_folder_payload(&group.root, &target, &worker_options)?;
                if single_root_unwrapped {
                    preserve_single_wrapper_companion_preview(&source_for_worker, &target);
                }
                Ok(StagedRootRecord {
                    id: uuid::Uuid::new_v4().to_string(),
                    staging_path: target.to_string_lossy().into_owned(),
                    planned_name: crate::modules::library::api::mods::core_ops::standardize_prefix(
                        &root_name, false,
                    ),
                })
            })
            .collect::<Result<Vec<_>, AppError>>()
    })
    .await??;

    check_staging_cancelled(options.cancel_token.as_deref())?;
    if records.is_empty() {
        return transition_folder_to_staged(db, item_id).await;
    }
    if !import_batch::replace_archive_item_with_roots(db, item_id, &records).await? {
        return Err(AppError::Validation(format!(
            "Import item '{item_id}' changed while folder-pack staging completed"
        )));
    }
    Ok(())
}

async fn stage_archive_item(
    db: &SqlitePool,
    batch_id: &str,
    item_id: &str,
    source: &Path,
    fallback_name: &str,
    staging_root: &Path,
    options: &StagingExtractOptions,
) -> Result<(), AppError> {
    let extract_dir = staging_root
        .join(batch_id)
        .join(item_id)
        .join(uuid::Uuid::new_v4().to_string())
        .join("extracted");
    let archive = source.to_path_buf();
    let extract_for_worker = extract_dir.clone();
    let cancellation = options.cancel_token.clone();
    let worker_options = options.clone();
    let staged = tokio::task::spawn_blocking(move || {
        crate::modules::library::api::mods::archive::extract_archive_to_staging_with_options(
            &archive,
            &extract_for_worker,
            worker_options,
        )
    })
    .await??;
    let unreadable_ini_files = staged.unreadable_ini_files;
    let mut roots = staged.mod_roots;
    roots.sort();
    let extract_for_roots = extract_dir.clone();
    let cancellation_for_roots = cancellation.clone();
    let grouped_roots = tokio::task::spawn_blocking(move || {
        group_mod_roots(
            &extract_for_roots,
            &roots,
            cancellation_for_roots.as_deref(),
        )
    })
    .await
    .map_err(|error| AppError::Io(format!("Root grouping task failed: {error}")))??;
    if grouped_roots.len() == 1 && !grouped_roots[0].is_bundle {
        let package_root = extract_dir.clone();
        let single_root = grouped_roots[0].root.clone();
        let _ = tokio::task::spawn_blocking(move || {
            preserve_single_wrapper_companion_preview(&package_root, &single_root);
        })
        .await;
    }
    let records = grouped_roots
        .into_iter()
        .map(|group| {
            let planned_name = if group.is_bundle || group.root == extract_dir {
                fallback_name.to_string()
            } else {
                group
                    .root
                    .file_name()
                    .map(|value| value.to_string_lossy().into_owned())
                    .unwrap_or_else(|| fallback_name.to_string())
            };
            let planned_name = crate::modules::library::api::mods::core_ops::standardize_prefix(
                &planned_name,
                false,
            );
            StagedRootRecord {
                id: uuid::Uuid::new_v4().to_string(),
                staging_path: group.root.to_string_lossy().into_owned(),
                planned_name,
            }
        })
        .collect::<Vec<_>>();
    check_staging_cancelled(options.cancel_token.as_deref())?;
    if !import_batch::replace_archive_item_with_roots(db, item_id, &records).await? {
        return Err(AppError::Validation(format!(
            "Import item '{item_id}' changed while archive staging completed"
        )));
    }
    if unreadable_ini_files > 0 {
        let diagnostic = super::types::ImportDiagnostic {
            code: "ini_decode_incomplete".to_string(),
            stage: super::types::ImportDiagnosticStage::RootDiscovery,
            member_path: None,
            recovery: format!(
                "{unreadable_ini_files} INI file(s) could not be decoded completely; confirm this package manually"
            ),
        };
        for root_item_id in
            std::iter::once(item_id).chain(records.iter().skip(1).map(|root| root.id.as_str()))
        {
            if !import_batch::append_item_diagnostic(db, root_item_id, &diagnostic).await? {
                return Err(AppError::Validation(format!(
                    "Import item '{root_item_id}' changed while recording incomplete INI inspection"
                )));
            }
        }
    }
    Ok(())
}

fn copy_folder_payload(
    source: &Path,
    destination: &Path,
    options: &StagingExtractOptions,
) -> Result<(), AppError> {
    let cancellation = options.cancel_token.as_deref();
    let total_files = options
        .on_progress
        .as_ref()
        .map(|_| super::payload_manifest::payload_manifest_metadata(source, cancellation))
        .transpose()?
        .map_or(0, |metadata| metadata.file_count as usize);
    let mut file_index = 0;
    let mut last_progress = std::time::Instant::now();
    for entry in walkdir::WalkDir::new(source)
        .follow_links(false)
        .sort_by_file_name()
    {
        check_staging_cancelled(cancellation)?;
        let entry = entry.map_err(|error| AppError::Io(error.to_string()))?;
        let relative = entry.path().strip_prefix(source).map_err(|error| {
            AppError::Security(format!("Folder-pack entry escaped its source: {error}"))
        })?;
        let target = destination.join(relative);
        let link_meta = fs::symlink_metadata(entry.path())?;
        if crate::platform::fs::file_utils::is_reparse_or_symlink(&link_meta) {
            return Err(AppError::Security(format!(
                "Folder-pack copy cannot follow symbolic links or reparse points: {}",
                entry.path().display()
            )));
        }
        if entry.file_type().is_dir() {
            fs::create_dir_all(target)?;
        } else if entry.file_type().is_file() {
            let mut input = fs::File::open(entry.path())?;
            let metadata = input.metadata()?;
            let mut output = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&target)?;
            copy_payload_bytes(&mut input, &mut output, cancellation)?;
            output.set_times(fs::FileTimes::new().set_modified(metadata.modified()?))?;
            let mut permissions = metadata.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            permissions.set_readonly(false);
            output.set_permissions(permissions)?;
            file_index += 1;
            if let Some(on_progress) = &options.on_progress {
                crate::modules::library::api::mods::archive::emit_throttled_progress(
                    on_progress,
                    &mut last_progress,
                    relative.to_string_lossy().into_owned(),
                    file_index,
                    total_files,
                );
            }
        } else {
            return Err(AppError::Validation(format!(
                "Folder-pack copy encountered an unsupported filesystem entry: {}",
                entry.path().display()
            )));
        }
    }
    check_staging_cancelled(cancellation)
}

pub(super) fn copy_payload_bytes<R: Read, W: Write>(
    input: &mut R,
    output: &mut W,
    cancellation: Option<&AtomicBool>,
) -> Result<(), AppError> {
    let mut buffer = [0_u8; FOLDER_COPY_BUFFER_BYTES];
    loop {
        check_staging_cancelled(cancellation)?;
        let read = match input.read(&mut buffer) {
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            result => result?,
        };
        check_staging_cancelled(cancellation)?;
        if read == 0 {
            return Ok(());
        }
        output.write_all(&buffer[..read])?;
    }
}

pub(super) fn check_staging_cancelled(cancellation: Option<&AtomicBool>) -> Result<(), AppError> {
    if cancellation.is_some_and(|token| token.load(Ordering::SeqCst)) {
        return Err(AppError::Cancelled);
    }
    Ok(())
}

pub(super) fn preserve_single_wrapper_companion_preview(package_root: &Path, single_root: &Path) {
    use crate::modules::workspace::api::scanner::core::thumbnail::{
        find_thumbnail, is_image_file, pick_best_thumbnail,
    };

    const MAX_COMPANION_IMAGE_BYTES: u64 = 20 * 1024 * 1024;
    if !package_root.is_dir() || !single_root.is_dir() || find_thumbnail(single_root).is_some() {
        return;
    }

    let Ok(canonical_pkg) = package_root.canonicalize() else {
        return;
    };
    let Ok(canonical_single) = single_root.canonicalize() else {
        return;
    };

    let mut current = canonical_single.parent();
    while let Some(dir) = current {
        if !dir.starts_with(&canonical_pkg) {
            break;
        }
        let candidates: Vec<PathBuf> = fs::read_dir(dir)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let path = entry.path();
                let link_meta = fs::symlink_metadata(&path).ok()?;
                if !link_meta.is_file()
                    || crate::platform::fs::file_utils::is_reparse_or_symlink(&link_meta)
                {
                    return None;
                }
                if !is_image_file(&path) {
                    return None;
                }
                if link_meta.len() > MAX_COMPANION_IMAGE_BYTES {
                    return None;
                }
                Some(path)
            })
            .collect();
        if let Some(best) = pick_best_thumbnail(dir, &candidates) {
            let Some(file_name) = best.file_name() else {
                break;
            };
            let target = single_root.join(file_name);
            if !target.exists() {
                if let Err(err) = fs::copy(&best, &target) {
                    log::debug!(
                        "Could not copy companion thumbnail '{}' -> '{}': {err}",
                        best.display(),
                        target.display()
                    );
                }
            }
            return;
        }
        if dir == canonical_pkg {
            break;
        }
        current = dir.parent();
    }
}
