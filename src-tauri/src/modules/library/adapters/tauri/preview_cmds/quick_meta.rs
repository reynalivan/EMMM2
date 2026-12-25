use super::{run_exempt_suppressed_folder_mutation, FolderMutationOutput};
use crate::modules::mutation::coordinator::{MutationCoordinator, MutationExemption};
use crate::modules::settings::api::config::ConfigService;
use crate::modules::workspace::api::scanner::watcher::WatcherState;
use crate::platform::fs::guard::{validate_mod_target_path, validate_path};
use crate::shared::errors::AppError;
use tauri::State;

#[specta::specta]
#[tauri::command]
pub async fn capture_mod_user_ini_stash_cmd(
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
    folder_path: String,
    purge_from_user_ini: bool,
) -> Result<
    Option<crate::modules::library::application::ini::persist_stash::ModPersistStashReportDto>,
    AppError,
> {
    let mods_path = config
        .mods_root_for(&game_id)
        .ok_or_else(|| AppError::NotFound("Game mods path not found".to_string()))?;
    let instance_path = config
        .with_settings(|s| {
            s.games
                .iter()
                .find(|g| g.id == game_id)
                .map(|g| g.instance_path.clone())
        })
        .ok_or_else(|| AppError::NotFound(format!("Game '{game_id}' not found")))?;
    let mod_root = validate_path(&config, &game_id, &folder_path)?;
    let work = move || {
        crate::modules::library::application::ini::persist_stash::capture_mod_user_ini_stash(
            &instance_path,
            &mods_path,
            mod_root.as_ref(),
            purge_from_user_ini,
        )
    };
    if purge_from_user_ini {
        super::preferences::run_serialized_user_ini_op(&op_lock, work).await
    } else {
        super::join_blocking_io(tokio::task::spawn_blocking(work).await)
    }
}

#[specta::specta]
#[tauri::command]
pub async fn restore_mod_user_ini_stash_cmd(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
    folder_path: String,
) -> Result<u32, AppError> {
    let mods_path = config
        .mods_root_for(&game_id)
        .ok_or_else(|| AppError::NotFound("Game mods path not found".to_string()))?;
    let instance_path = config
        .with_settings(|s| {
            s.games
                .iter()
                .find(|g| g.id == game_id)
                .map(|g| g.instance_path.clone())
        })
        .ok_or_else(|| AppError::NotFound(format!("Game '{game_id}' not found")))?;
    let mod_root = validate_mod_target_path(&config, &game_id, &folder_path)?;
    let restored = super::preferences::run_serialized_user_ini_op(&op_lock, move || {
        crate::modules::library::application::ini::persist_stash::restore_mod_user_ini_stash(
            &instance_path,
            &mods_path,
            mod_root.as_ref(),
        )
    })
    .await?;
    if restored > 0 {
        crate::modules::automation::api::hotkeys::deferred_reload::mark_pending_reload_if_enabled(
            &app, &game_id,
        );
        if let Some(pool) = tauri::Manager::try_state::<sqlx::SqlitePool>(&app) {
            let _ = crate::modules::history::api::record_best_effort(
                pool.inner(),
                crate::modules::history::api::NewHistoryRecord::info_only(
                    game_id,
                    crate::modules::history::api::HistoryCategory::Tooling,
                    "ini-restore-stash",
                    format!("Restored {restored} stashed user INI value(s)"),
                )
                .with_params(serde_json::json!({ "restored": restored }).to_string())
                .with_step(crate::modules::history::api::NewHistoryStep::tool(
                    "ini",
                    None,
                    Some(folder_path),
                )),
            )
            .await;
        }
    }
    Ok(restored)
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn sync_mod_live_state_helper_cmd(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    pool: State<'_, sqlx::SqlitePool>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    folder_path: String,
    enabled: bool,
) -> Result<Vec<crate::modules::library::application::ini::persist_stash::LiveMirrorVar>, AppError>
{
    let instance_path = config
        .with_settings(|s| {
            s.games
                .iter()
                .find(|g| g.id == game_id)
                .map(|g| g.instance_path.clone())
        })
        .ok_or_else(|| AppError::NotFound(format!("Game '{game_id}' not found")))?;
    let importer_root = config
        .mods_root_for(&game_id)
        .and_then(|m| {
            m.parent()
                .filter(|p| !p.as_os_str().is_empty())
                .map(std::path::Path::to_path_buf)
        })
        .unwrap_or(instance_path);
    let mod_root = validate_mod_target_path(&config, &game_id, &folder_path)?;
    let (mirrors, changed) = run_exempt_suppressed_folder_mutation(
        &app,
        &config,
        pool.inner(),
        &op_lock,
        &watcher,
        &game_id,
        &mod_root,
        MutationExemption::PreviewFile,
        || Ok(()),
        move |root| {
            let helper =
                crate::modules::library::application::ini::persist_stash::live_helper_path(root);
            if !enabled {
                let changed = crate::modules::library::application::ini::persist_stash::ensure_live_state_helper(
                    root,
                    &[],
                )?;
                let echo_paths = if changed { vec![helper] } else { Vec::new() };
                return Ok(FolderMutationOutput {
                    value: (Vec::new(), changed),
                    echo_paths,
                });
            }
            let mirrors = crate::modules::library::application::ini::persist_stash::discover_non_persist_global_mirrors(
                &importer_root,
                root,
            )?;
            let changed = crate::modules::library::application::ini::persist_stash::ensure_live_state_helper(
                root,
                &mirrors,
            )?;
            let echo_paths = if changed { vec![helper] } else { Vec::new() };
            Ok(FolderMutationOutput {
                value: (mirrors, changed),
                echo_paths,
            })
        },
    )
    .await?;
    if changed {
        crate::modules::automation::api::hotkeys::deferred_reload::mark_pending_reload_if_enabled(
            &app, &game_id,
        );
    }
    Ok(mirrors)
}

#[specta::specta]
#[tauri::command]
pub async fn clear_translation_cache_cmd(app: tauri::AppHandle) -> Result<u64, AppError> {
    use tauri::Manager;
    let cache_root = app.path().app_cache_dir()?;
    let removed = tokio::task::spawn_blocking(move || {
        crate::modules::library::application::translation::clear_translation_cache(&cache_root)
    })
    .await
    .map_err(|error| AppError::Io(error.to_string()))?;
    Ok(removed as u64)
}

/// Compute total regular-file byte size inside a validated mod folder (capped, no symlink follow).
#[specta::specta]
#[tauri::command]
pub async fn get_mod_folder_size_bytes(
    config: State<'_, ConfigService>,
    game_id: String,
    folder_path: String,
) -> Result<f64, AppError> {
    let mod_root = validate_path(&config, &game_id, &folder_path)?;
    let root = mod_root.as_ref().to_path_buf();
    let total = tokio::task::spawn_blocking(move || {
        let mut bytes: u64 = 0;
        for entry in walkdir::WalkDir::new(&root)
            .follow_links(false)
            .into_iter()
            .flatten()
            .take(50_000)
        {
            if entry.file_type().is_file() {
                if let Ok(meta) = entry.metadata() {
                    bytes = bytes.saturating_add(meta.len());
                }
            }
        }
        bytes
    })
    .await
    .map_err(|error| AppError::Io(error.to_string()))?;
    Ok(total as f64)
}

/// Persist a tri-state local NSFW override (`auto` / `sfw` / `nsfw`) in `<mod>/info.json`
/// and mirror explicit `sfw`/`nsfw` choices into `is_safe`.
#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn set_mod_nsfw_override_cmd(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    pool: State<'_, sqlx::SqlitePool>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    folder_path: String,
    override_state: crate::modules::library::application::mods::info_json::NsfwOverride,
) -> Result<bool, AppError> {
    let mod_root = validate_mod_target_path(&config, &game_id, &folder_path)?;
    let info_path_for_history = mod_root.join("info.json");
    let info_before_text = std::fs::read_to_string(&info_path_for_history).ok();
    let is_safe = run_exempt_suppressed_folder_mutation(
        &app,
        &config,
        pool.inner(),
        &op_lock,
        &watcher,
        &game_id,
        &mod_root,
        MutationExemption::PreviewFile,
        || Ok(()),
        move |root| {
            let update = crate::modules::library::application::mods::info_json::ModInfoUpdate {
                nsfw_override: Some(override_state),
                ..Default::default()
            };
            let info = crate::modules::library::application::mods::info_json::update_info_json(
                root, &update,
            )?;
            Ok(FolderMutationOutput {
                value: info.is_safe,
                echo_paths: vec![root.join("info.json")],
            })
        },
    )
    .await?;
    let info_after_text = std::fs::read_to_string(&info_path_for_history).ok();
    let folder_key = crate::shared::path_key::folder_path_key(&folder_path, None);
    crate::modules::library::adapters::sqlite::mods::set_mod_is_safe_by_folder_key(
        pool.inner(),
        &game_id,
        &folder_key,
        is_safe,
    )
    .await
    .map_err(|error| {
        AppError::Db(format!(
            "Failed to persist mod safety flag after updating info.json: {error}"
        ))
    })?;
    let before_json = serde_json::json!({ "raw_text": info_before_text }).to_string();
    let after_json = serde_json::json!({ "raw_text": info_after_text }).to_string();
    let _ = crate::modules::history::api::record_best_effort(
        pool.inner(),
        crate::modules::history::api::NewHistoryRecord::undoable(
            game_id,
            crate::modules::history::api::HistoryCategory::Classification,
            "mod-nsfw-override",
            format!("Set mod NSFW override to {override_state:?}"),
        )
        .with_params(
            serde_json::json!({
                "override_state": format!("{override_state:?}"),
                "is_safe": is_safe,
            })
            .to_string(),
        )
        .with_step(
            crate::modules::history::api::NewHistoryStep::simple(
                0,
                "info_json",
                "mod",
                None,
                Some(folder_path),
            )
            .with_before_json(Some(before_json))
            .with_after_json(Some(after_json)),
        ),
    )
    .await;
    Ok(is_safe)
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct ModQuickMetaDto {
    pub personal_note: Option<String>,
    pub nsfw_override: Option<crate::modules::library::application::mods::info_json::NsfwOverride>,
    pub is_safe: bool,
}

/// Read persisted personal note and tri-state NSFW override from `<mod>/info.json`.
#[specta::specta]
#[tauri::command]
pub async fn get_mod_quick_meta_cmd(
    config: State<'_, ConfigService>,
    game_id: String,
    folder_path: String,
) -> Result<ModQuickMetaDto, AppError> {
    let mod_root = validate_path(&config, &game_id, &folder_path)?;
    let root = mod_root.as_ref().to_path_buf();
    super::join_blocking_io(
        tokio::task::spawn_blocking(move || {
            let info =
                crate::modules::library::application::mods::info_json::read_info_json(&root)?;
            Ok(match info {
                Some(i) => ModQuickMetaDto {
                    personal_note: i.personal_note,
                    nsfw_override: i.nsfw_override,
                    is_safe: i.is_safe,
                },
                None => ModQuickMetaDto {
                    personal_note: None,
                    nsfw_override: None,
                    is_safe: true,
                },
            })
        })
        .await,
    )
}
