use crate::modules::browser::api::BrowserDownloadDto;
use crate::modules::discover::application::{
    client, download, mod_links, update_checker, update_installer,
};
use crate::modules::discover::domain::{
    DiscoverAuthorMatchDto, DiscoverCategoryDto, DiscoverCommentDto, DiscoverDownloadRequest,
    DiscoverFeedRequest, DiscoverFeedResponse, DiscoverModBackupDto, DiscoverModDetailDto,
    DiscoverModRestoreResultDto, DiscoverModUpdateResultDto, ModGbLinkDto, ModUpdateCheckDto,
    ModUpdateCheckSummaryDto, UpdateCarryoverOptions,
};
use crate::modules::matching::api::deep_matcher::analysis::gamebanana::GameBananaGame;
use crate::modules::mutation::coordinator::MutationCoordinator;
use crate::modules::settings::api::config::ConfigService;
use crate::modules::workspace::api::scanner::watcher::WatcherState;
use crate::shared::errors::AppError;
use sqlx::SqlitePool;
use std::path::PathBuf;
use tauri::{AppHandle, Emitter, Manager, State};

fn discover_cache_dir(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_cache_dir()
        .ok()
        .map(|dir| dir.join("discover-cache"))
}

async fn resolve_gb_game_id(db: &SqlitePool, game_id: &str) -> Result<u64, AppError> {
    let game_type = crate::modules::games::api::sqlite::game::get_game_type(db, game_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Game '{game_id}'")))?;
    Ok(GameBananaGame::from_game_type(game_type).game_id())
}

#[tauri::command]
#[specta::specta]
pub async fn discover_get_categories(
    app: AppHandle,
    pool: State<'_, SqlitePool>,
    game_id: String,
) -> Result<Vec<DiscoverCategoryDto>, AppError> {
    let gb_game_id = resolve_gb_game_id(pool.inner(), &game_id).await?;
    let cache_dir = discover_cache_dir(&app);
    client::get_categories_with_disk(gb_game_id, cache_dir.as_deref()).await
}

#[tauri::command]
#[specta::specta]
pub async fn discover_get_subcategories(
    app: AppHandle,
    parent_category_id: f64,
) -> Result<Vec<DiscoverCategoryDto>, AppError> {
    if !parent_category_id.is_finite() || parent_category_id <= 0.0 {
        return Err(AppError::Validation("Invalid category ID".to_string()));
    }
    let cache_dir = discover_cache_dir(&app);
    client::get_subcategories_with_disk(parent_category_id as u64, cache_dir.as_deref()).await
}

#[tauri::command]
#[specta::specta]
pub async fn discover_get_search_suggestions(
    pool: State<'_, SqlitePool>,
    game_id: String,
    query: String,
) -> Result<Vec<String>, AppError> {
    let gb_game_id = resolve_gb_game_id(pool.inner(), &game_id).await?;
    client::get_search_suggestions(gb_game_id, &query).await
}

#[tauri::command]
#[specta::specta]
pub async fn discover_get_file_contents(
    app: AppHandle,
    file_id: f64,
) -> Result<Vec<String>, AppError> {
    if !file_id.is_finite() || file_id <= 0.0 {
        return Err(AppError::Validation("Invalid file ID".to_string()));
    }
    let cache_dir = discover_cache_dir(&app);
    client::get_file_contents_with_disk(file_id as u64, cache_dir.as_deref()).await
}

#[tauri::command]
#[specta::specta]
pub async fn discover_get_feed(
    app: AppHandle,
    pool: State<'_, SqlitePool>,
    request: DiscoverFeedRequest,
) -> Result<DiscoverFeedResponse, AppError> {
    let gb_game_id = resolve_gb_game_id(pool.inner(), &request.game_id).await?;
    let cache_dir = discover_cache_dir(&app);
    client::get_feed_with_disk(
        gb_game_id,
        request.page.unwrap_or(1),
        request.per_page.unwrap_or(18),
        request.sort.as_deref(),
        request.category_id,
        request.search.as_deref(),
        request.author_id,
        request.featured_only.unwrap_or(false),
        cache_dir.as_deref(),
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn discover_resolve_author_id(
    username: String,
) -> Result<Option<DiscoverAuthorMatchDto>, AppError> {
    client::resolve_author_by_username(&username).await
}

#[tauri::command]
#[specta::specta]
pub async fn discover_get_mod_detail(
    app: AppHandle,
    mod_id: f64,
) -> Result<DiscoverModDetailDto, AppError> {
    if !mod_id.is_finite() || mod_id <= 0.0 {
        return Err(AppError::Validation("Invalid mod ID".to_string()));
    }
    let cache_dir = discover_cache_dir(&app);
    client::get_mod_detail_with_disk(mod_id as u64, cache_dir.as_deref()).await
}

#[tauri::command]
#[specta::specta]
pub async fn discover_download_mod_file(
    app: AppHandle,
    pool: State<'_, SqlitePool>,
    request: DiscoverDownloadRequest,
) -> Result<BrowserDownloadDto, AppError> {
    download::enqueue_discover_download(&app, pool.inner(), request).await
}

#[tauri::command]
#[specta::specta]
pub async fn discover_list_known_gb_ids(
    pool: State<'_, SqlitePool>,
    game_id: String,
) -> Result<Vec<f64>, AppError> {
    let ids = crate::modules::browser::api::list_known_gamebanana_mod_ids(pool.inner(), &game_id)
        .await
        .map_err(|err| AppError::Io(err.to_string()))?;
    Ok(ids.into_iter().map(|id| id as f64).collect())
}

#[tauri::command]
#[specta::specta]
pub async fn discover_check_mod_updates(
    app: AppHandle,
    pool: State<'_, SqlitePool>,
    game_id: String,
    mod_ids: Option<Vec<String>>,
    force: Option<bool>,
) -> Result<ModUpdateCheckSummaryDto, AppError> {
    update_checker::check_mod_updates(
        &app,
        pool.inner(),
        &game_id,
        mod_ids.as_deref(),
        force.unwrap_or(false),
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn discover_list_mod_updates(
    pool: State<'_, SqlitePool>,
    game_id: String,
) -> Result<Vec<ModUpdateCheckDto>, AppError> {
    update_checker::list_mod_updates(pool.inner(), &game_id).await
}

#[tauri::command]
#[specta::specta]
pub async fn discover_dismiss_mod_update(
    app: AppHandle,
    pool: State<'_, SqlitePool>,
    mod_id: String,
) -> Result<bool, AppError> {
    update_checker::dismiss_mod_update(&app, pool.inner(), &mod_id).await
}

#[tauri::command]
#[specta::specta]
pub async fn discover_download_mod_update_file(
    app: AppHandle,
    pool: State<'_, SqlitePool>,
    mod_id: String,
    file_id: f64,
) -> Result<BrowserDownloadDto, AppError> {
    if !file_id.is_finite() || file_id <= 0.0 {
        return Err(AppError::Validation("Invalid file ID".to_string()));
    }
    update_checker::download_mod_update_file(&app, pool.inner(), &mod_id, file_id as u64).await
}

#[tauri::command]
#[specta::specta]
#[allow(clippy::too_many_arguments)]
pub async fn discover_update_mod(
    app: AppHandle,
    pool: State<'_, SqlitePool>,
    config: State<'_, ConfigService>,
    watcher: State<'_, WatcherState>,
    coordinator: State<'_, MutationCoordinator>,
    queue: State<'_, crate::modules::discover::application::update_wait_queue::UpdateWaitQueue>,
    game_id: String,
    mod_id: String,
    file_id: Option<f64>,
    carryover: Option<UpdateCarryoverOptions>,
) -> Result<DiscoverModUpdateResultDto, AppError> {
    let parsed_file_id = match file_id {
        Some(id) if id.is_finite() && id > 0.0 => Some(id as u64),
        Some(_) => return Err(AppError::Validation("Invalid file ID".to_string())),
        None => None,
    };
    let game_exe = config.with_settings(|settings| {
        settings
            .games
            .iter()
            .find(|g| g.id == game_id)
            .and_then(|g| {
                crate::modules::games::api::executable_profiles::resolve_process_executable(
                    g.game_type,
                    g.game_exe.as_deref(),
                )
            })
    });
    let game_running =
        crate::modules::system::api::game_detector::is_game_running(game_exe.as_deref());
    if game_running {
        if let Ok(Some(target)) =
            crate::modules::discover::adapters::sqlite::mod_update_checks::get_mod_update_target(
                pool.inner(),
                &mod_id,
            )
            .await
        {
            let folder_name = std::path::Path::new(&target.folder_path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let mod_is_active =
                !crate::modules::workspace::api::domain::normalizer::is_disabled_folder(
                    &folder_name,
                );
            if crate::modules::discover::application::update_wait_queue::should_hold_update(
                mod_is_active,
                game_running,
            ) {
                queue.enqueue(
                    game_id.clone(),
                    mod_id.clone(),
                    target.mod_name.clone(),
                    parsed_file_id.unwrap_or(0),
                    String::new(),
                    None,
                );
                let _ = app.emit("mod-updates:changed", &game_id);
                return Err(AppError::Validation(
                    "Update queued until the running game exits so active mod files are not corrupted.".to_string(),
                ));
            }
        }
    }
    let result = update_installer::update_single_mod(
        &app,
        pool.inner(),
        config.inner(),
        watcher.inner(),
        coordinator.inner(),
        &game_id,
        &mod_id,
        parsed_file_id,
        carryover,
    )
    .await?;
    let backup_id = result
        .backup_path
        .as_deref()
        .and_then(|p| std::path::Path::new(p).file_name())
        .map(|n| n.to_string_lossy().into_owned());
    let can_undo = backup_id.is_some();
    let mut rec = if can_undo {
        crate::modules::history::api::NewHistoryRecord::undoable(
            game_id,
            crate::modules::history::api::HistoryCategory::Tooling,
            "mod-update",
            format!("Updated mod '{}'", result.mod_name),
        )
        .with_delegated_rollback("discover_restore_mod_backup")
    } else {
        crate::modules::history::api::NewHistoryRecord::info_only(
            game_id,
            crate::modules::history::api::HistoryCategory::Tooling,
            "mod-update",
            format!("Updated mod '{}'", result.mod_name),
        )
    };
    let mut step =
        crate::modules::history::api::NewHistoryStep::tool("mod", result.backup_path.clone(), None);
    step.before_json = backup_id
        .as_ref()
        .map(|id| serde_json::json!({ "backup_id": id, "mod_id": result.mod_id }).to_string());
    step.after_json = Some(
        serde_json::json!({
            "updated_file_id": result.updated_file_id,
            "updated_version": result.updated_version,
        })
        .to_string(),
    );
    rec = rec
        .with_params(
            serde_json::json!({
                "mod_id": result.mod_id,
                "updated_file_name": result.updated_file_name,
                "updated_version": result.updated_version,
            })
            .to_string(),
        )
        .with_step(step);
    let _ = crate::modules::history::api::record_best_effort(pool.inner(), rec).await;
    Ok(result)
}

#[tauri::command]
#[specta::specta]
pub async fn discover_list_mod_backups(
    config: State<'_, ConfigService>,
    game_id: String,
) -> Result<Vec<DiscoverModBackupDto>, AppError> {
    update_installer::list_mod_backups(config.inner(), &game_id)
}

#[tauri::command]
#[specta::specta]
pub async fn discover_delete_mod_backup(
    app: AppHandle,
    config: State<'_, ConfigService>,
    coordinator: State<'_, MutationCoordinator>,
    game_id: String,
    backup_id: String,
) -> Result<bool, AppError> {
    let deleted = update_installer::delete_mod_backup(
        &app,
        config.inner(),
        coordinator.inner(),
        &game_id,
        &backup_id,
    )
    .await?;
    if deleted {
        if let Some(pool) = tauri::Manager::try_state::<SqlitePool>(&app) {
            let _ = crate::modules::history::api::record_best_effort(
                pool.inner(),
                crate::modules::history::api::NewHistoryRecord::info_only(
                    game_id,
                    crate::modules::history::api::HistoryCategory::Tooling,
                    "backup-delete",
                    format!("Deleted mod update backup '{backup_id}'"),
                )
                .with_params(serde_json::json!({ "backup_id": backup_id }).to_string()),
            )
            .await;
        }
    }
    Ok(deleted)
}

#[tauri::command]
#[specta::specta]
pub async fn discover_delete_all_mod_backups(
    app: AppHandle,
    config: State<'_, ConfigService>,
    coordinator: State<'_, MutationCoordinator>,
    game_id: String,
) -> Result<u32, AppError> {
    let deleted = update_installer::delete_all_mod_backups(
        &app,
        config.inner(),
        coordinator.inner(),
        &game_id,
    )
    .await?;
    if deleted > 0 {
        if let Some(pool) = tauri::Manager::try_state::<SqlitePool>(&app) {
            let _ = crate::modules::history::api::record_best_effort(
                pool.inner(),
                crate::modules::history::api::NewHistoryRecord::info_only(
                    game_id,
                    crate::modules::history::api::HistoryCategory::Tooling,
                    "backup-delete-all",
                    format!("Deleted {deleted} mod update backup(s)"),
                )
                .with_params(serde_json::json!({ "count": deleted }).to_string()),
            )
            .await;
        }
    }
    Ok(deleted)
}

#[tauri::command]
#[specta::specta]
pub async fn discover_restore_mod_backup(
    app: AppHandle,
    pool: State<'_, SqlitePool>,
    config: State<'_, ConfigService>,
    watcher: State<'_, WatcherState>,
    coordinator: State<'_, MutationCoordinator>,
    game_id: String,
    backup_id: String,
) -> Result<DiscoverModRestoreResultDto, AppError> {
    update_installer::restore_mod_backup(
        &app,
        pool.inner(),
        config.inner(),
        watcher.inner(),
        coordinator.inner(),
        &game_id,
        &backup_id,
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn discover_get_post_replies(
    post_id: f64,
    page: Option<u32>,
) -> Result<Vec<DiscoverCommentDto>, AppError> {
    if !post_id.is_finite() || post_id <= 0.0 {
        return Err(AppError::Validation("Invalid post ID".to_string()));
    }
    client::get_post_replies(post_id as u64, page.unwrap_or(1)).await
}

#[tauri::command]
#[specta::specta]
pub async fn discover_get_mod_link(
    pool: State<'_, SqlitePool>,
    config: State<'_, ConfigService>,
    game_id: String,
    mod_id: Option<String>,
    folder_path: Option<String>,
) -> Result<Option<ModGbLinkDto>, AppError> {
    mod_links::get_mod_link(
        pool.inner(),
        config.inner(),
        &game_id,
        mod_id.as_deref(),
        folder_path.as_deref(),
    )
    .await
}

#[tauri::command]
#[specta::specta]
#[allow(clippy::too_many_arguments)]
pub async fn discover_link_local_mod(
    app: AppHandle,
    pool: State<'_, SqlitePool>,
    config: State<'_, ConfigService>,
    watcher: State<'_, WatcherState>,
    coordinator: State<'_, MutationCoordinator>,
    game_id: String,
    mod_id: Option<String>,
    folder_path: Option<String>,
    url_or_id: String,
    file_id: Option<f64>,
) -> Result<ModGbLinkDto, AppError> {
    let result = mod_links::link_local_mod(
        &app,
        pool.inner(),
        config.inner(),
        watcher.inner(),
        coordinator.inner(),
        &game_id,
        mod_id.as_deref(),
        folder_path.as_deref(),
        &url_or_id,
        file_id,
    )
    .await?;
    let _ = crate::modules::history::api::record_best_effort(
        pool.inner(),
        crate::modules::history::api::NewHistoryRecord::info_only(
            game_id,
            crate::modules::history::api::HistoryCategory::Classification,
            "mod-gb-link",
            "Linked local mod to GameBanana item",
        )
        .with_params(serde_json::json!({ "mod_id": mod_id, "url_or_id": url_or_id }).to_string()),
    )
    .await;
    Ok(result)
}

#[tauri::command]
#[specta::specta]
#[allow(clippy::too_many_arguments)]
pub async fn discover_unlink_local_mod(
    app: AppHandle,
    pool: State<'_, SqlitePool>,
    config: State<'_, ConfigService>,
    watcher: State<'_, WatcherState>,
    coordinator: State<'_, MutationCoordinator>,
    game_id: String,
    mod_id: Option<String>,
    folder_path: Option<String>,
) -> Result<bool, AppError> {
    let unlinked = mod_links::unlink_local_mod(
        &app,
        pool.inner(),
        config.inner(),
        watcher.inner(),
        coordinator.inner(),
        &game_id,
        mod_id.as_deref(),
        folder_path.as_deref(),
    )
    .await?;
    if unlinked {
        let _ = crate::modules::history::api::record_best_effort(
            pool.inner(),
            crate::modules::history::api::NewHistoryRecord::info_only(
                game_id,
                crate::modules::history::api::HistoryCategory::Classification,
                "mod-gb-unlink",
                "Unlinked local mod from GameBanana",
            )
            .with_params(serde_json::json!({ "mod_id": mod_id }).to_string()),
        )
        .await;
    }
    Ok(unlinked)
}

#[tauri::command]
#[specta::specta]
pub async fn discover_match_update_candidates(
    source_size: Option<f64>,
    source_lines: Vec<String>,
    candidates: Vec<crate::modules::discover::domain::DiscoverFileEntryDto>,
    candidate_listings: std::collections::HashMap<String, Vec<String>>,
) -> Result<Vec<crate::modules::discover::domain::ArchiveCandidateMatchDto>, AppError> {
    let parsed_source_size =
        source_size.and_then(|s| (s.is_finite() && s >= 0.0).then_some(s as u64));
    let mut mapped_listings = std::collections::HashMap::with_capacity(candidate_listings.len());
    for (k, v) in candidate_listings {
        if let Ok(id) = k.parse::<u64>() {
            mapped_listings.insert(id, v);
        }
    }
    Ok(crate::modules::discover::domain::rank_update_candidates(
        parsed_source_size,
        &source_lines,
        &candidates,
        &mapped_listings,
    ))
}

#[tauri::command]
#[specta::specta]
pub fn discover_list_pending_game_updates(
    queue: State<'_, crate::modules::discover::application::update_wait_queue::UpdateWaitQueue>,
    game_id: Option<String>,
) -> Vec<crate::modules::discover::application::update_wait_queue::PendingGameUpdateDto> {
    queue.list(game_id.as_deref())
}

#[tauri::command]
#[specta::specta]
pub fn discover_cancel_pending_game_update(
    queue: State<'_, crate::modules::discover::application::update_wait_queue::UpdateWaitQueue>,
    queue_id: String,
) -> bool {
    queue.remove(&queue_id).is_some()
}

#[tauri::command]
#[specta::specta]
pub async fn discover_flush_ready_game_updates(
    app: AppHandle,
    pool: State<'_, SqlitePool>,
    config: State<'_, ConfigService>,
    watcher: State<'_, WatcherState>,
    coordinator: State<'_, MutationCoordinator>,
    queue: State<'_, crate::modules::discover::application::update_wait_queue::UpdateWaitQueue>,
) -> Result<Vec<String>, AppError> {
    let resolved_games: Vec<(String, Option<std::path::PathBuf>)> =
        config.with_settings(|settings| {
            settings
                .games
                .iter()
                .map(|g| {
                    (
                        g.id.clone(),
                        crate::modules::games::api::executable_profiles::resolve_process_executable(
                            g.game_type,
                            g.game_exe.as_deref(),
                        ),
                    )
                })
                .collect()
        });
    let running_ids = crate::modules::system::api::game_detector::running_game_ids(
        resolved_games
            .iter()
            .map(|(id, exe)| (id.as_str(), exe.as_deref())),
    );
    let ready = queue.take_ready(&running_ids);
    let mut updated_mod_ids = Vec::with_capacity(ready.len());
    for item in ready {
        let preferred_file = (item.file_id > 0).then_some(item.file_id);
        match update_installer::update_single_mod(
            &app,
            pool.inner(),
            config.inner(),
            watcher.inner(),
            coordinator.inner(),
            &item.game_id,
            &item.mod_id,
            preferred_file,
            None,
        )
        .await
        {
            Ok(_) => updated_mod_ids.push(item.mod_id),
            Err(err) => {
                log::warn!(
                    "Deferred update failed for '{}' ({}): {err}",
                    item.mod_name,
                    item.mod_id
                );
            }
        }
    }
    Ok(updated_mod_ids)
}

/// Snapshot the mod's current local edits as accepted so update checks stop flagging it
/// until the user edits files again later.
#[tauri::command]
#[specta::specta]
pub async fn discover_accept_local_changes(
    pool: State<'_, SqlitePool>,
    config: State<'_, ConfigService>,
    game_id: String,
    mod_id: String,
    folder_path: String,
) -> Result<bool, AppError> {
    let mod_root = crate::platform::fs::guard::validate_path(&config, &game_id, &folder_path)?;
    let root = mod_root.as_ref().to_path_buf();
    let fp = tokio::task::spawn_blocking(move || {
        crate::modules::discover::domain::update_policy::compute_mod_fingerprint(&root)
    })
    .await
    .map_err(|e| AppError::Io(e.to_string()))?;
    let Some(fp) = fp else {
        return Ok(false);
    };
    let accepted = crate::modules::discover::adapters::sqlite::mod_update_checks::accept_mod_update_fingerprint(
        pool.inner(),
        &mod_id,
        &game_id,
        fp.content_mtime_secs as i64,
        &fp.ini_blake3,
    )
    .await?;
    if accepted {
        let _ = crate::modules::history::api::record_best_effort(
            pool.inner(),
            crate::modules::history::api::NewHistoryRecord::info_only(
                game_id,
                crate::modules::history::api::HistoryCategory::Tooling,
                "mod-accept-local-changes",
                "Accepted local mod edits as update baseline",
            )
            .with_params(serde_json::json!({ "mod_id": mod_id }).to_string())
            .with_step(crate::modules::history::api::NewHistoryStep::tool(
                "mod",
                None,
                Some(folder_path),
            )),
        )
        .await;
    }
    Ok(accepted)
}

/// Arm or disarm one-shot auto-ignore for the next arriving update on this mod.
#[tauri::command]
#[specta::specta]
pub async fn discover_set_prearmed_ignore(
    pool: State<'_, SqlitePool>,
    mod_id: String,
    prearmed: bool,
) -> Result<bool, AppError> {
    crate::modules::discover::adapters::sqlite::mod_update_checks::set_prearmed_next_update(
        pool.inner(),
        &mod_id,
        prearmed,
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn discover_backfill_linked_mods(
    app: AppHandle,
    pool: State<'_, SqlitePool>,
    request: crate::modules::discover::application::backfill::DiscoverBackfillRequest,
) -> Result<crate::modules::discover::application::backfill::DiscoverBackfillSummaryDto, AppError> {
    crate::modules::discover::application::backfill::run_backfill(&app, pool.inner(), request).await
}

#[tauri::command]
#[specta::specta]
pub fn discover_cancel_backfill(
    state: State<'_, crate::modules::discover::application::backfill::DiscoverBackfillState>,
) -> Result<(), AppError> {
    crate::modules::discover::application::backfill::cancel_backfill(state.inner());
    Ok(())
}
