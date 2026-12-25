use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::Utc;
use futures_util::StreamExt;
use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter, Manager};
use tokio::io::AsyncWriteExt;
use uuid::Uuid;
use walkdir::WalkDir;

use crate::modules::discover::adapters::sqlite::mod_update_checks::{
    get_mod_update_target, mark_mod_update_failed, upsert_mod_update_check, ModUpdateInstallTarget,
    UpsertModUpdateRow,
};
use crate::modules::discover::application::thumbnail::send_gamebanana_get_pinned_with_validator;
use crate::modules::discover::application::{client, update_carryover};
use crate::modules::discover::domain::{
    validate_gamebanana_download_url, DiscoverFileEntryDto, DiscoverModDetailDto,
    DiscoverModUpdateResultDto, ModUpdateConfidence, ModUpdateDiffDto, ModUpdateStatus,
    UpdateCarryoverOptions, UpdateCarryoverSummaryDto,
};
use crate::modules::library::api::mods::archive::{
    extract_archive_to_staging_with_options, ArchiveFormat, StagingExtractOptions,
};
use crate::modules::mutation::coordinator::{MutationCoordinator, MutationExemption};
use crate::modules::reconciliation::api::disk_reconcile::emit;
use crate::modules::reconciliation::api::disk_reconcile::orchestrator::{
    DiskMutationLease, DiskReconcileState,
};
use crate::modules::settings::api::config::ConfigService;
use crate::modules::workspace::api::scanner::watcher::{SuppressionGuard, WatcherState};
use crate::platform::fs::file_utils::is_reserved_windows_name;
use crate::platform::fs::file_utils::{rename_cross_drive_fallback, FilesystemIdentityProof};
use crate::platform::fs::guard::validate_path;
use crate::shared::errors::AppError;

const BACKUP_DIR_NAME: &str = ".backup";
pub(super) const BACKUP_METADATA_FILE: &str = "backup.json";
pub(super) const UPDATES_CHANGED_EVENT: &str = "mod-updates:changed";
const MAX_UPDATE_ARCHIVE_BYTES: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct BackupSidecar {
    backup_id: String,
    mod_id: String,
    mod_name: String,
    original_folder_name: String,
    previous_version: Option<String>,
    gb_item_id: Option<u64>,
    size_bytes: u64,
    created_at: String,
}

struct TempCleanupGuard {
    paths: Vec<PathBuf>,
}

impl TempCleanupGuard {
    fn new() -> Self {
        Self { paths: Vec::new() }
    }

    fn track(&mut self, path: PathBuf) {
        self.paths.push(path);
    }
}

impl Drop for TempCleanupGuard {
    fn drop(&mut self) {
        for path in &self.paths {
            if path.is_dir() {
                let _ = fs::remove_dir_all(path);
            } else if path.is_file() {
                let _ = fs::remove_file(path);
            }
        }
    }
}

fn is_supported_archive_name(file_name: &str) -> bool {
    matches!(
        ArchiveFormat::detect(Path::new(file_name)),
        Some(ArchiveFormat::Zip | ArchiveFormat::SevenZ | ArchiveFormat::Rar)
    )
}

fn sanitize_leaf_archive_filename(raw: &str) -> Result<String, AppError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains(['/', '\\', ':', '\0'])
    {
        return Err(AppError::Security(format!(
            "Unsafe update archive filename rejected: {raw}"
        )));
    }
    let mut components = Path::new(trimmed).components();
    let is_single_normal = matches!(
        (components.next(), components.next()),
        (Some(std::path::Component::Normal(_)), None)
    );
    if !is_single_normal || !is_supported_archive_name(trimmed) {
        return Err(AppError::Security(format!(
            "Invalid or unsupported update archive filename: {raw}"
        )));
    }
    Ok(trimmed.to_string())
}

fn sanitize_backup_segment(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('_');
    if trimmed.is_empty() {
        "mod".to_string()
    } else {
        trimmed.chars().take(48).collect()
    }
}

pub(super) fn validate_backup_id(backup_id: &str) -> Result<&str, AppError> {
    let trimmed = backup_id.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('_')
        || trimmed.contains("..")
        || trimmed.contains(['/', '\\', ':', '\0'])
        || trimmed.ends_with('.')
        || trimmed.ends_with(' ')
        || trimmed.chars().any(char::is_control)
        || is_reserved_windows_name(trimmed)
    {
        return Err(AppError::Validation(
            "Invalid backup identifier".to_string(),
        ));
    }
    let mut components = Path::new(trimmed).components();
    let is_single_normal = matches!(
        (components.next(), components.next()),
        (Some(std::path::Component::Normal(_)), None)
    );
    if !is_single_normal {
        return Err(AppError::Validation(
            "Invalid backup identifier".to_string(),
        ));
    }
    Ok(trimmed)
}

pub(super) fn resolve_backup_root(
    config: &ConfigService,
    game_id: &str,
) -> Result<PathBuf, AppError> {
    let mods_root = config.mods_root_for(game_id).ok_or_else(|| {
        AppError::NotFound(format!("Mods root is not configured for game '{game_id}'"))
    })?;
    Ok(mods_root.join(BACKUP_DIR_NAME))
}

fn select_update_file(
    target: &ModUpdateInstallTarget,
    detail: &DiscoverModDetailDto,
    preferred_file_id: Option<u64>,
) -> Result<DiscoverFileEntryDto, AppError> {
    if let Some(fid) = preferred_file_id {
        return detail
            .files
            .iter()
            .find(|f| f.id == fid)
            .cloned()
            .ok_or_else(|| {
                AppError::NotFound(format!(
                    "Update file #{fid} was not found on GameBanana mod #{}",
                    target.gb_item_id
                ))
            });
    }

    let mut candidate_ids: Vec<u64> = target
        .diff
        .changed
        .iter()
        .chain(target.diff.added.iter())
        .map(|entry| entry.file_id)
        .collect();
    if let Some(local_fid) = target.local_file_id {
        if !candidate_ids.contains(&local_fid) {
            candidate_ids.push(local_fid);
        }
    }

    let mut supported_candidates: Vec<&DiscoverFileEntryDto> = candidate_ids
        .iter()
        .filter_map(|id| detail.files.iter().find(|f| f.id == *id))
        .filter(|f| is_supported_archive_name(&f.file_name))
        .collect();

    if supported_candidates.is_empty() {
        supported_candidates = detail
            .files
            .iter()
            .filter(|f| !f.is_archived && is_supported_archive_name(&f.file_name))
            .collect();
    }

    if let Some(best) = supported_candidates.into_iter().next() {
        return Ok(best.clone());
    }

    Err(AppError::Validation(format!(
        "No supported (.zip/.7z/.rar) update archive found for '{}'",
        target.mod_name
    )))
}

fn compute_dir_size(path: &Path) -> u64 {
    WalkDir::new(path)
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_file())
        .filter_map(|entry| entry.metadata().ok().map(|meta| meta.len()))
        .sum()
}

pub(super) fn move_dir_with_fallback(src: &Path, dst: &Path) -> Result<(), AppError> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    rename_cross_drive_fallback(src, dst).map_err(|err| AppError::Io(err.to_string()))
}

fn verify_file_md5(path: &Path, expected_hex: &str) -> Result<(), AppError> {
    let expected = expected_hex.trim().to_ascii_lowercase();
    if expected.is_empty() {
        return Ok(());
    }
    if expected.len() != 32 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(AppError::Validation(
            "Invalid expected MD5 checksum format from upstream".to_string(),
        ));
    }
    let mut file = fs::File::open(path)?;
    let mut hasher = Md5::new();
    let mut buf = [0_u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let actual: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    if actual != expected {
        return Err(AppError::Validation(format!(
            "Downloaded archive MD5 mismatch (expected {expected}, got {actual})"
        )));
    }
    Ok(())
}

async fn download_archive_to_temp(
    url: &str,
    part_path: &Path,
    expected_md5: Option<&str>,
) -> Result<(), AppError> {
    if let Some(parent) = part_path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }

    let response = send_gamebanana_get_pinned_with_validator(
        url,
        5,
        Duration::from_secs(120),
        concat!("EMMM/", env!("CARGO_PKG_VERSION"), " (Mod Updater)"),
        validate_gamebanana_download_url,
    )
    .await
    .map_err(|err| AppError::Io(format!("Update download failed: {err}")))?;

    if !response.status().is_success() {
        return Err(AppError::Io(format!(
            "GameBanana download returned HTTP {}",
            response.status()
        )));
    }
    if response
        .content_length()
        .is_some_and(|len| len > MAX_UPDATE_ARCHIVE_BYTES)
    {
        return Err(AppError::Validation(
            "Update archive exceeds maximum allowed size (2 GiB)".to_string(),
        ));
    }
    if response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.to_ascii_lowercase().contains("text/html"))
    {
        return Err(AppError::Io(
            "GameBanana returned an HTML page instead of the mod archive".to_string(),
        ));
    }

    let mut file = tokio::fs::File::create(part_path).await?;
    let mut stream = response.bytes_stream();
    let mut downloaded_bytes: u64 = 0;
    while let Some(chunk) = stream.next().await {
        let bytes = chunk.map_err(|err| AppError::Io(format!("Download stream error: {err}")))?;
        downloaded_bytes = downloaded_bytes.saturating_add(bytes.len() as u64);
        if downloaded_bytes > MAX_UPDATE_ARCHIVE_BYTES {
            drop(file);
            let _ = tokio::fs::remove_file(part_path).await;
            return Err(AppError::Validation(
                "Update archive exceeds maximum allowed size (2 GiB)".to_string(),
            ));
        }
        file.write_all(&bytes).await?;
    }
    file.flush().await?;
    drop(file);

    match expected_md5.map(str::trim).filter(|s| !s.is_empty()) {
        Some(md5) => verify_file_md5(part_path, md5)?,
        None => log::warn!(
            "Upstream GameBanana metadata omitted MD5 checksum for update archive '{}'",
            part_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("archive")
        ),
    }

    if ArchiveFormat::detect(part_path).is_none() {
        return Err(AppError::Validation(
            "Downloaded file is not a valid ZIP, 7Z, or RAR archive".to_string(),
        ));
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub async fn update_single_mod(
    app: &AppHandle,
    db: &SqlitePool,
    config: &ConfigService,
    watcher: &WatcherState,
    coordinator: &MutationCoordinator,
    game_id: &str,
    mod_id: &str,
    preferred_file_id: Option<u64>,
    carryover: Option<UpdateCarryoverOptions>,
) -> Result<DiscoverModUpdateResultDto, AppError> {
    let target = get_mod_update_target(db, mod_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Update target for mod '{mod_id}'")))?;
    if target.game_id != game_id {
        return Err(AppError::Validation(
            "Mod does not belong to the active game".to_string(),
        ));
    }

    let result = update_single_mod_inner(
        app,
        db,
        config,
        watcher,
        coordinator,
        &target,
        preferred_file_id,
        carryover.unwrap_or_default(),
    )
    .await;

    if let Err(ref err) = result {
        let _ = mark_mod_update_failed(db, mod_id, &err.to_string()).await;
        let _ = app.emit(UPDATES_CHANGED_EVENT, game_id);
    }

    result
}

#[allow(clippy::too_many_arguments)]
fn swap_mod_with_backup(
    mod_folder: &Path,
    replacement_source: &Path,
    backup_entry_dir: &Path,
    backup_id: &str,
    mod_id: String,
    mod_name: String,
    local_version: Option<String>,
    gb_item_id: u64,
    original_folder_name: String,
    updated_version: Option<&str>,
    carryover_options: &UpdateCarryoverOptions,
) -> Result<Option<UpdateCarryoverSummaryDto>, AppError> {
    let backup_payload_dir = backup_entry_dir.join("payload");
    let size_bytes = compute_dir_size(mod_folder);
    move_dir_with_fallback(mod_folder, &backup_payload_dir)?;

    if let Err(err) = move_dir_with_fallback(replacement_source, mod_folder) {
        if mod_folder.exists() {
            let _ = fs::remove_dir_all(mod_folder);
        }
        return match move_dir_with_fallback(&backup_payload_dir, mod_folder) {
            Ok(()) => {
                let _ = fs::remove_dir_all(backup_entry_dir);
                Err(AppError::Io(format!(
                    "Failed to install updated mod files (restored original folder): {err}"
                )))
            }
            Err(restore_err) => Err(AppError::Io(format!(
                "Failed to install updated mod files ({err}) and restore failed ({restore_err}); original files remain backed up at {}",
                backup_entry_dir.display()
            ))),
        };
    }

    let carryover_summary = match update_carryover::apply_update_carryover(
        &backup_payload_dir,
        mod_folder,
        updated_version,
        carryover_options,
    ) {
        Ok(summary) => Some(summary),
        Err(err) => {
            log::warn!(
                "Update carry-over hit non-fatal error for '{}': {err}",
                mod_folder.display()
            );
            None
        }
    };

    let created_at = Utc::now().to_rfc3339();
    let sidecar = BackupSidecar {
        backup_id: backup_id.to_string(),
        mod_id,
        mod_name,
        original_folder_name,
        previous_version: local_version,
        gb_item_id: Some(gb_item_id),
        size_bytes,
        created_at,
    };
    match serde_json::to_vec_pretty(&sidecar) {
        Ok(json) => {
            let meta_path = backup_entry_dir.join(BACKUP_METADATA_FILE);
            if let Err(err) = fs::write(&meta_path, json) {
                log::warn!(
                    "Failed to write backup metadata '{}': {err}",
                    meta_path.display()
                );
            }
        }
        Err(err) => {
            log::warn!(
                "Failed to serialize backup metadata for '{}': {err}",
                backup_entry_dir.display()
            );
        }
    }

    Ok(carryover_summary)
}

#[allow(clippy::too_many_arguments)]
async fn update_single_mod_inner(
    app: &AppHandle,
    db: &SqlitePool,
    config: &ConfigService,
    watcher: &WatcherState,
    coordinator: &MutationCoordinator,
    target: &ModUpdateInstallTarget,
    preferred_file_id: Option<u64>,
    carryover_options: UpdateCarryoverOptions,
) -> Result<DiscoverModUpdateResultDto, AppError> {
    let backup_root = resolve_backup_root(config, &target.game_id)?;
    let mod_folder = validate_path(config, &target.game_id, &target.folder_path)?;
    if !mod_folder.exists() || !mod_folder.is_dir() {
        return Err(AppError::NotFound(format!(
            "Mod folder not found on disk: {}",
            mod_folder.display()
        )));
    }
    let source_proof = FilesystemIdentityProof::capture(&mod_folder)?;

    let detail = client::get_mod_detail(target.gb_item_id).await?;
    let chosen_file = select_update_file(target, &detail, preferred_file_id)?;
    let safe_archive_name = sanitize_leaf_archive_filename(&chosen_file.file_name)?;

    let op_id = Uuid::new_v4().simple().to_string();
    let mut temp_guard = TempCleanupGuard::new();
    let temp_dir = backup_root.join("_tmp").join(&op_id);
    let staging_dir = backup_root.join("_staging").join(&op_id);
    temp_guard.track(temp_dir.clone());
    temp_guard.track(staging_dir.clone());

    let archive_path = temp_dir.join(&safe_archive_name);
    if archive_path.parent() != Some(temp_dir.as_path()) {
        return Err(AppError::Security(
            "Resolved update archive path escaped temporary directory".to_string(),
        ));
    }
    download_archive_to_temp(
        &chosen_file.download_url,
        &archive_path,
        chosen_file.md5.as_deref(),
    )
    .await?;

    let archive_for_extract = archive_path.clone();
    let staging_for_extract = staging_dir.clone();
    let staged = tokio::task::spawn_blocking(move || {
        extract_archive_to_staging_with_options(
            &archive_for_extract,
            &staging_for_extract,
            StagingExtractOptions::default(),
        )
    })
    .await
    .map_err(|err| AppError::Internal(format!("Extraction task failed: {err}")))??;

    let replacement_source = if staged.mod_roots.len() == 1 && staged.mod_roots[0] != staging_dir {
        staged.mod_roots[0].clone()
    } else {
        staging_dir.clone()
    };

    let original_folder_name = mod_folder
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| AppError::Validation("Invalid mod folder name".to_string()))?
        .to_string();

    let stamp = Utc::now().format("%Y%m%dT%H%M%S");
    let short_uid = &op_id[..8];
    let backup_id = format!(
        "{stamp}_{}_{}",
        sanitize_backup_segment(&target.mod_name),
        short_uid
    );
    let backup_entry_dir = backup_root.join(&backup_id);
    let updated_version = chosen_file
        .version
        .clone()
        .or_else(|| detail.version.clone());

    let disk_reconcile = app.try_state::<DiskReconcileState>();
    let game_guard = match disk_reconcile.as_ref() {
        Some(state) => Some(state.game_lock(&target.game_id).lock_owned().await),
        None => None,
    };
    let op_lock = coordinator
        .acquire_exempt(MutationExemption::LibraryMetadata)
        .await?;
    source_proof.validate(&mod_folder)?;
    let _suppression = SuppressionGuard::new(&watcher.suppressor);

    let game_ini_paths = if carryover_options.preserve_ini_keybinds {
        let settings = config.get_settings();
        settings
            .games
            .iter()
            .find(|g| g.id == target.game_id)
            .filter(|g| {
                !g.instance_path.as_os_str().is_empty() && !g.mod_path.as_os_str().is_empty()
            })
            .map(|g| (g.instance_path.clone(), g.mod_path.clone()))
    } else {
        None
    };
    let had_live_mirror = if carryover_options.preserve_ini_keybinds {
        crate::modules::library::api::ini::persist_stash::live_helper_path(&mod_folder).is_file()
    } else {
        false
    };
    if let Some((ref instance_path, ref mods_path)) = game_ini_paths {
        if let Err(err) =
            crate::modules::library::api::ini::persist_stash::capture_mod_user_ini_stash(
                instance_path,
                mods_path,
                &mod_folder,
                false,
            )
        {
            log::warn!(
                "Pre-update stash capture skipped for '{}': {err}",
                mod_folder.display()
            );
        }
    }

    let carryover_summary = tokio::task::spawn_blocking({
        let mod_folder = mod_folder.clone();
        let backup_entry_dir = backup_entry_dir.clone();
        let backup_id = backup_id.clone();
        let mod_id = target.mod_id.clone();
        let mod_name = target.mod_name.clone();
        let local_version = target.local_version.clone();
        let gb_item_id = target.gb_item_id;
        let updated_version = updated_version.clone();
        let preserve_ini_state = carryover_options.preserve_ini_keybinds;
        let game_ini_paths = game_ini_paths.clone();
        move || {
            let summary = swap_mod_with_backup(
                &mod_folder,
                &replacement_source,
                &backup_entry_dir,
                &backup_id,
                mod_id,
                mod_name,
                local_version,
                gb_item_id,
                original_folder_name,
                updated_version.as_deref(),
                &carryover_options,
            )?;
            if preserve_ini_state {
                if let Some((ref instance_path, ref mods_path)) = game_ini_paths {
                    if let Err(err) = crate::modules::library::api::ini::persist_stash::restore_mod_user_ini_stash(
                        instance_path,
                        mods_path,
                        &mod_folder,
                    ) {
                        log::warn!(
                            "Post-update stash restore failed for '{}': {err}",
                            mod_folder.display()
                        );
                    }
                    if had_live_mirror {
                        let importer_root = mods_path
                            .parent()
                            .filter(|p| !p.as_os_str().is_empty())
                            .unwrap_or(instance_path.as_path());
                        if let Ok(mirrors) = crate::modules::library::api::ini::persist_stash::discover_non_persist_global_mirrors(
                            importer_root,
                            &mod_folder,
                        ) {
                            let _ = crate::modules::library::api::ini::persist_stash::ensure_live_state_helper(
                                &mod_folder,
                                &mirrors,
                            );
                        }
                    }
                }
            }
            Ok::<Option<UpdateCarryoverSummaryDto>, AppError>(summary)
        }
    })
    .await
    .map_err(|err| AppError::Internal(format!("Update swap task failed: {err}")))??;

    let now_iso = Utc::now().to_rfc3339();
    let empty_diff = ModUpdateDiffDto::default();

    upsert_mod_update_check(
        db,
        &UpsertModUpdateRow {
            mod_id: &target.mod_id,
            game_id: &target.game_id,
            gb_item_id: target.gb_item_id,
            local_file_id: Some(chosen_file.id),
            local_file_md5: chosen_file.md5.as_deref(),
            local_date_added: Some(chosen_file.date_added),
            local_version: updated_version.as_deref(),
            remote_date_modified: Some(detail.date_modified),
            remote_version: detail.version.as_deref(),
            diff: &empty_diff,
            status: ModUpdateStatus::UpToDate,
            confidence: ModUpdateConfidence::FileHash,
            last_checked_at: &now_iso,
            last_error: None,
        },
    )
    .await?;
    let fresh_fp = crate::modules::discover::domain::compute_mod_fingerprint(&mod_folder);
    let _ =
        crate::modules::discover::adapters::sqlite::mod_update_checks::persist_update_policy_state(
            db,
            &target.mod_id,
            &crate::modules::discover::adapters::sqlite::mod_update_checks::PolicyStatePatch {
                baseline_content_mtime: fresh_fp.as_ref().map(|fp| fp.content_mtime_secs),
                baseline_ini_hash: fresh_fp.as_ref().map(|fp| fp.ini_blake3.as_str()),
                clear_accepted: true,
                ignored_signature: None,
                prearmed_next_update: false,
                modified_locally: false,
                available_newer_files_json: "[]",
                clear_dropped_md5: true,
            },
        )
        .await;

    let mod_folder_str = mod_folder.to_string_lossy().to_string();
    if let Some(guard) = game_guard {
        let mutation_lease = DiskMutationLease::from_exempt_guard(guard, op_lock);
        if let Err(err) = emit::run_internal_disk_reconcile_with_path_hints_under_lease(
            app,
            db,
            &target.game_id,
            vec![mod_folder_str],
            Vec::new(),
            &mutation_lease,
        )
        .await
        {
            log::warn!(
                "Post-update disk reconcile failed for {}: {err}",
                target.game_id
            );
        }
        drop(mutation_lease);
        drop(_suppression);
    } else {
        drop(_suppression);
        drop(op_lock);
        if let Err(err) =
            emit::run_internal_disk_reconcile(app, db, &target.game_id, vec![mod_folder_str]).await
        {
            log::warn!(
                "Post-update disk reconcile failed for {}: {err}",
                target.game_id
            );
        }
    }
    let _ = app.emit(UPDATES_CHANGED_EVENT, &target.game_id);

    Ok(DiscoverModUpdateResultDto {
        mod_id: target.mod_id.clone(),
        mod_name: target.mod_name.clone(),
        backup_path: Some(backup_entry_dir.to_string_lossy().to_string()),
        updated_version,
        updated_file_id: chosen_file.id,
        updated_file_name: safe_archive_name,
        carryover: carryover_summary,
    })
}

mod backups;
pub use backups::{
    delete_all_mod_backups, delete_mod_backup, list_mod_backups, restore_mod_backup,
};
#[cfg(test)]
use backups::{
    delete_all_mod_backups_in_dir, list_mod_backups_in_dir, restore_mod_backup_payload_in_dir,
};

#[cfg(test)]
mod tests;
