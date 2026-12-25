use crate::modules::discover::adapters::sqlite::mod_update_checks::{
    delete_mismatched_mod_update_checks, find_mod_folder_for_gb_link, get_effective_mod_gb_link,
    mark_mod_gb_unlinked, normalize_mod_match_key, upsert_mod_gb_link, upsert_mod_update_check,
    EffectiveModLinkLookup, UpsertModUpdateRow,
};
use crate::modules::discover::application::client;
use crate::modules::discover::domain::{
    parse_gamebanana_mod_url, DiscoverModDetailDto, ModGbLinkDto, ModUpdateConfidence,
    ModUpdateDiffDto, ModUpdateStatus,
};
use crate::modules::library::api::mods::info_json::{update_info_json, ModInfoUpdate};
use crate::modules::mutation::coordinator::{MutationCoordinator, MutationExemption};
use crate::modules::settings::api::config::ConfigService;
use crate::modules::workspace::api::scanner::watcher::WatcherState;
use crate::platform::fs::guard::validate_path;
use crate::shared::errors::AppError;
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::path::Path;
use tauri::{AppHandle, Emitter};

async fn resolve_target_and_key(
    pool: &SqlitePool,
    mods_root: Option<&Path>,
    game_id: &str,
    mod_id: Option<&str>,
    folder_path: Option<&str>,
) -> Result<(Option<String>, String, String), AppError> {
    let (resolved_mod_id, resolved_folder_path) =
        find_mod_folder_for_gb_link(pool, game_id, mod_id, folder_path, mods_root).await?;
    let mod_path_key = normalize_mod_match_key(&resolved_folder_path, mods_root);
    Ok((resolved_mod_id, resolved_folder_path, mod_path_key))
}

#[allow(clippy::too_many_arguments)]
async fn write_mod_info_gb_fields(
    config: &ConfigService,
    watcher: &WatcherState,
    coordinator: &MutationCoordinator,
    mods_root: Option<&Path>,
    game_id: &str,
    resolved_folder_path: &str,
    require_existing_info: bool,
    update: ModInfoUpdate,
) -> Result<(), AppError> {
    let validated_dir = match validate_path(config, game_id, resolved_folder_path) {
        Ok(dir) => dir,
        Err(_) if require_existing_info => return Ok(()),
        Err(err) => return Err(err),
    };
    let info_path = validated_dir.join("info.json");
    if require_existing_info && !info_path.exists() {
        return Ok(());
    }

    let _lock = coordinator
        .acquire_exempt(MutationExemption::LibraryMetadata)
        .await?;
    let session = mods_root.and_then(|root| watcher.current_session_for_root(root));
    let _guard = watcher.suppressor.suppress_paths([validated_dir.as_ref()]);
    let write_res = update_info_json(validated_dir.as_ref(), &update);
    if !require_existing_info {
        write_res?;
    }
    if let Some(session) = session.as_ref() {
        watcher
            .suppressor
            .commit_scoped_echoes(session, [&info_path]);
    }
    Ok(())
}

pub async fn get_mod_link(
    pool: &SqlitePool,
    config: &ConfigService,
    game_id: &str,
    mod_id: Option<&str>,
    folder_path: Option<&str>,
) -> Result<Option<ModGbLinkDto>, AppError> {
    let mods_root = config.mods_root_for(game_id);
    let (_resolved_mod_id, resolved_folder_path, mod_path_key) =
        resolve_target_and_key(pool, mods_root.as_deref(), game_id, mod_id, folder_path).await?;
    let validated_dir = validate_path(config, game_id, &resolved_folder_path).ok();
    match get_effective_mod_gb_link(
        pool,
        game_id,
        &mod_path_key,
        validated_dir.as_ref().map(|v| v.as_ref()),
        mods_root.as_deref(),
    )
    .await?
    {
        EffectiveModLinkLookup::Linked(dto) => Ok(Some(dto)),
        EffectiveModLinkLookup::Unlinked | EffectiveModLinkLookup::None => Ok(None),
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn link_local_mod(
    app: &AppHandle,
    pool: &SqlitePool,
    config: &ConfigService,
    watcher: &WatcherState,
    coordinator: &MutationCoordinator,
    game_id: &str,
    mod_id: Option<&str>,
    folder_path: Option<&str>,
    url_or_id: &str,
    file_id: Option<f64>,
) -> Result<ModGbLinkDto, AppError> {
    let gb_item_id = parse_gamebanana_mod_url(url_or_id)?;
    let parsed_file_id = match file_id {
        Some(id) if id.is_finite() && id > 0.0 => Some(id as u64),
        Some(_) => return Err(AppError::Validation("Invalid file ID".to_string())),
        None => None,
    };
    let canonical_url = format!("https://gamebanana.com/mods/{gb_item_id}");
    let mods_root = config.mods_root_for(game_id);
    let (resolved_mod_id, resolved_folder_path, mod_path_key) =
        resolve_target_and_key(pool, mods_root.as_deref(), game_id, mod_id, folder_path).await?;

    let mut metadata = HashMap::new();
    metadata.insert("gamebanana_item_id".to_string(), gb_item_id.to_string());
    metadata.insert("gamebanana_url".to_string(), canonical_url.clone());
    let mut metadata_remove = Vec::new();
    if let Some(fid) = parsed_file_id {
        metadata.insert("gamebanana_file_id".to_string(), fid.to_string());
    } else {
        metadata_remove.push("gamebanana_file_id".to_string());
    }

    write_mod_info_gb_fields(
        config,
        watcher,
        coordinator,
        mods_root.as_deref(),
        game_id,
        &resolved_folder_path,
        false,
        ModInfoUpdate {
            metadata: Some(metadata),
            metadata_remove: (!metadata_remove.is_empty()).then_some(metadata_remove),
            ..Default::default()
        },
    )
    .await?;

    let linked = upsert_mod_gb_link(
        pool,
        game_id,
        &mod_path_key,
        gb_item_id,
        parsed_file_id,
        Some(&canonical_url),
        "manual",
    )
    .await?;

    if let Some(ref mid) = resolved_mod_id {
        let _ = delete_mismatched_mod_update_checks(pool, mid, gb_item_id as i64).await;
        if let Some(fid) = parsed_file_id {
            let detail = match client::get_cached_detail(gb_item_id) {
                Some(cached) => Some(cached),
                None => tokio::time::timeout(
                    std::time::Duration::from_secs(2),
                    client::get_mod_detail(gb_item_id),
                )
                .await
                .ok()
                .and_then(Result::ok),
            };
            if let Some(ref detail) = detail {
                let _ =
                    seed_manual_link_baseline(pool, game_id, mid, gb_item_id, fid, detail).await;
            }
        }
    }
    let _ = app.emit("mod-updates:changed", game_id);
    Ok(linked)
}

async fn seed_manual_link_baseline(
    pool: &SqlitePool,
    game_id: &str,
    mod_id: &str,
    gb_item_id: u64,
    file_id: u64,
    detail: &DiscoverModDetailDto,
) -> Result<(), AppError> {
    let matched_file = detail.files.iter().find(|file| file.id == file_id);
    let local_file_md5 = matched_file.and_then(|file| file.md5.as_deref());
    let local_date_added = matched_file.map(|file| file.date_added);
    let local_version = matched_file
        .and_then(|file| file.version.as_deref())
        .or(detail.version.as_deref());
    let confidence = if local_file_md5.is_some() {
        ModUpdateConfidence::FileHash
    } else if local_date_added.is_some() {
        ModUpdateConfidence::FileTimestamp
    } else {
        ModUpdateConfidence::TimestampOnly
    };
    let empty_diff = ModUpdateDiffDto::default();
    let now = chrono::Utc::now().to_rfc3339();
    upsert_mod_update_check(
        pool,
        &UpsertModUpdateRow {
            mod_id,
            game_id,
            gb_item_id,
            local_file_id: Some(file_id),
            local_file_md5,
            local_date_added,
            local_version,
            remote_date_modified: Some(detail.date_modified),
            remote_version: detail.version.as_deref(),
            diff: &empty_diff,
            status: ModUpdateStatus::UpToDate,
            confidence,
            last_checked_at: &now,
            last_error: None,
        },
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn unlink_local_mod(
    app: &AppHandle,
    pool: &SqlitePool,
    config: &ConfigService,
    watcher: &WatcherState,
    coordinator: &MutationCoordinator,
    game_id: &str,
    mod_id: Option<&str>,
    folder_path: Option<&str>,
) -> Result<bool, AppError> {
    let mods_root = config.mods_root_for(game_id);
    let (resolved_mod_id, resolved_folder_path, mod_path_key) =
        resolve_target_and_key(pool, mods_root.as_deref(), game_id, mod_id, folder_path).await?;

    write_mod_info_gb_fields(
        config,
        watcher,
        coordinator,
        mods_root.as_deref(),
        game_id,
        &resolved_folder_path,
        true,
        ModInfoUpdate {
            metadata_remove: Some(vec![
                "gamebanana_item_id".to_string(),
                "gamebanana_url".to_string(),
                "gamebanana_file_id".to_string(),
            ]),
            ..Default::default()
        },
    )
    .await?;

    mark_mod_gb_unlinked(pool, game_id, &mod_path_key, resolved_mod_id.as_deref()).await?;
    let _ = app.emit("mod-updates:changed", game_id);
    Ok(true)
}

/// Computes and records the source archive MD5 when a committed mod already has
/// a tracked `mod_update_checks` row, avoiding hashing for unlinked mods.
pub async fn record_dropped_archive_md5_if_linked(
    pool: &SqlitePool,
    mod_id: &str,
    source_path: &str,
) -> Result<bool, AppError> {
    let trimmed = source_path.trim();
    if trimmed.is_empty() {
        return Ok(false);
    }
    let archive_path = std::path::PathBuf::from(trimmed);
    if !archive_path.is_file() {
        return Ok(false);
    }
    let has_row =
        crate::modules::discover::adapters::sqlite::mod_update_checks::has_mod_update_check(
            pool, mod_id,
        )
        .await?;
    if !has_row {
        return Ok(false);
    }
    let digest =
        tokio::task::spawn_blocking(move || crate::shared::md5::md5_file_hex(&archive_path))
            .await
            .map_err(|error| AppError::Io(format!("MD5 hashing task failed: {error}")))?
            .map_err(|error| AppError::Io(format!("Failed to hash dropped archive: {error}")))?;
    crate::modules::discover::adapters::sqlite::mod_update_checks::set_dropped_archive_md5(
        pool, mod_id, &digest,
    )
    .await
}
