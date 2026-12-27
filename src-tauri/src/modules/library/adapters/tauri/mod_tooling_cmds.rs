use std::path::PathBuf;

use tauri::State;

use crate::modules::library::application::auto_variant::{
    self, AutoVariantPreviewDto, AutoVariantRuleDto,
};
use crate::modules::library::application::ini::syntax::{self, IniHighlightTokenDto};
use crate::modules::library::application::ini_patchers::{
    self, QuickIniPatchKind, QuickPatchApplyResultDto, QuickPatchPreviewDto,
};
use crate::modules::library::application::mod_merger::{
    self,
    animation::{self, AnimationControllerPreviewDto, AnimationControllerResultDto},
    repair::{self, MergedAssetRepairReportDto},
    ModMergePreviewDto, ModMergeResultDto, ModMergeRollbackResultDto,
};
use crate::modules::mutation::coordinator::{MutationCoordinator, MutationExemption};
use crate::modules::settings::api::config::ConfigService;
use crate::modules::workspace::api::scanner::watcher::WatcherState;
use crate::platform::fs::guard::validate_path;
use crate::shared::errors::AppError;

fn importer_root_for(config: &ConfigService, game_id: &str) -> Option<PathBuf> {
    config.with_settings(|settings| {
        settings
            .games
            .iter()
            .find(|g| g.id == game_id)
            .filter(|g| !g.instance_path.as_os_str().is_empty())
            .map(|g| g.instance_path.clone())
    })
}

fn require_mods_root(config: &ConfigService, game_id: &str) -> Result<PathBuf, AppError> {
    config.require_mods_root(game_id)
}

#[specta::specta]
#[tauri::command]
pub async fn preview_mod_merge(
    config: State<'_, ConfigService>,
    game_id: String,
    source_folders: Vec<String>,
    output_name: String,
    cycle_key: String,
) -> Result<ModMergePreviewDto, AppError> {
    let mods_root = require_mods_root(&config, &game_id)?;
    tokio::task::spawn_blocking(move || {
        mod_merger::preview_mod_merge(&mods_root, &source_folders, &output_name, &cycle_key)
    })
    .await?
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn execute_mod_merge(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    source_folders: Vec<String>,
    output_name: String,
    cycle_key: String,
    disable_sources: bool,
) -> Result<ModMergeResultDto, AppError> {
    let mods_root = require_mods_root(&config, &game_id)?;
    let _guard = op_lock
        .acquire_exempt(MutationExemption::LibraryMetadata)
        .await?;
    let mut suppress_targets: Vec<PathBuf> = source_folders
        .iter()
        .map(|rel| mods_root.join(rel))
        .collect();
    suppress_targets.push(mods_root.join(&output_name));
    let _watcher_guard = watcher.suppressor.suppress_paths(&suppress_targets);
    let res = tokio::task::spawn_blocking(move || {
        mod_merger::execute_mod_merge(
            &mods_root,
            &source_folders,
            &output_name,
            &cycle_key,
            disable_sources,
        )
    })
    .await??;
    if let Some(pool) = tauri::Manager::try_state::<sqlx::SqlitePool>(&app) {
        let _ = crate::modules::history::api::record_best_effort(
            pool.inner(),
            crate::modules::history::api::NewHistoryRecord::undoable(
                game_id.clone(),
                crate::modules::history::api::HistoryCategory::Tooling,
                "mod-merge",
                format!("Merged mods into {}", res.output_folder),
            )
            .with_params(serde_json::json!({ "folder": res.output_folder }).to_string())
            .with_delegated_rollback("rollback_mod_merge")
            .with_step(crate::modules::history::api::NewHistoryStep::tool(
                "tool",
                None,
                Some(res.output_folder.clone()),
            )),
        )
        .await;
    }
    Ok(res)
}

#[specta::specta]
#[tauri::command]
pub async fn rollback_mod_merge(
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    merged_folder: String,
) -> Result<ModMergeRollbackResultDto, AppError> {
    let mods_root = require_mods_root(&config, &game_id)?;
    let _guard = op_lock
        .acquire_exempt(MutationExemption::LibraryMetadata)
        .await?;
    let _watcher_guard = watcher.suppressor.suppress_paths([&mods_root]);
    tokio::task::spawn_blocking(move || mod_merger::rollback_mod_merge(&mods_root, &merged_folder))
        .await?
}

#[specta::specta]
#[tauri::command]
pub async fn preview_auto_variant(
    config: State<'_, ConfigService>,
    game_id: String,
    rules: Vec<AutoVariantRuleDto>,
) -> Result<AutoVariantPreviewDto, AppError> {
    let mods_root = config.mods_root_for(&game_id);
    let importer_root = importer_root_for(&config, &game_id);
    tokio::task::spawn_blocking(move || {
        auto_variant::preview_auto_variant(mods_root.as_deref(), importer_root.as_deref(), &rules)
    })
    .await?
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn apply_auto_variant(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    folder_path: String,
    rules: Vec<AutoVariantRuleDto>,
    allow_missing_libraries: bool,
) -> Result<AutoVariantPreviewDto, AppError> {
    let mod_root = validate_path(&config, &game_id, &folder_path)?.into_path_buf();
    let _guard = op_lock
        .acquire_exempt(MutationExemption::LibraryMetadata)
        .await?;
    let _watcher_guard = watcher.suppressor.suppress_paths([&mod_root]);
    let mods_root = config.mods_root_for(&game_id);
    let importer_root = importer_root_for(&config, &game_id);
    let res = tokio::task::spawn_blocking(move || {
        auto_variant::apply_auto_variant(
            &mod_root,
            mods_root.as_deref(),
            importer_root.as_deref(),
            &rules,
            allow_missing_libraries,
        )
    })
    .await??;
    if let Some(pool) = tauri::Manager::try_state::<sqlx::SqlitePool>(&app) {
        let _ = crate::modules::history::api::record_best_effort(
            pool.inner(),
            crate::modules::history::api::NewHistoryRecord::undoable(
                game_id,
                crate::modules::history::api::HistoryCategory::Tooling,
                "auto-variant",
                "Applied Auto-Variant rules",
            )
            .with_delegated_rollback("remove_auto_variant")
            .with_step(crate::modules::history::api::NewHistoryStep::tool(
                "tool",
                None,
                Some(folder_path),
            )),
        )
        .await;
    }
    Ok(res)
}

#[specta::specta]
#[tauri::command]
pub async fn remove_auto_variant(
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    folder_path: String,
) -> Result<bool, AppError> {
    let mod_root = validate_path(&config, &game_id, &folder_path)?.into_path_buf();
    let _guard = op_lock
        .acquire_exempt(MutationExemption::LibraryMetadata)
        .await?;
    let _watcher_guard = watcher.suppressor.suppress_paths([&mod_root]);
    tokio::task::spawn_blocking(move || auto_variant::remove_auto_variant(&mod_root)).await?
}

#[specta::specta]
#[tauri::command]
pub async fn preview_quick_ini_patch(
    config: State<'_, ConfigService>,
    game_id: String,
    folder_path: String,
    kind: QuickIniPatchKind,
    outline_value: Option<String>,
) -> Result<QuickPatchPreviewDto, AppError> {
    let mod_root = validate_path(&config, &game_id, &folder_path)?.into_path_buf();
    tokio::task::spawn_blocking(move || {
        ini_patchers::preview_quick_ini_patch(&mod_root, kind, outline_value.as_deref())
    })
    .await?
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn apply_quick_ini_patch(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    folder_path: String,
    kind: QuickIniPatchKind,
    outline_value: Option<String>,
) -> Result<QuickPatchApplyResultDto, AppError> {
    let mod_root = validate_path(&config, &game_id, &folder_path)?.into_path_buf();
    let _guard = op_lock
        .acquire_exempt(MutationExemption::LibraryMetadata)
        .await?;
    let _watcher_guard = watcher.suppressor.suppress_paths([&mod_root]);
    let res = tokio::task::spawn_blocking(move || {
        ini_patchers::apply_quick_ini_patch(&mod_root, kind, outline_value.as_deref())
    })
    .await??;
    if let Some(pool) = tauri::Manager::try_state::<sqlx::SqlitePool>(&app) {
        let _ = crate::modules::history::api::record_best_effort(
            pool.inner(),
            crate::modules::history::api::NewHistoryRecord::undoable(
                game_id,
                crate::modules::history::api::HistoryCategory::Tooling,
                "quick-ini-patch",
                format!("Applied quick INI patch ({kind:?})"),
            )
            .with_delegated_rollback("restore_quick_ini_patch")
            .with_step(crate::modules::history::api::NewHistoryStep::tool(
                "ini",
                None,
                Some(folder_path),
            )),
        )
        .await;
    }
    Ok(res)
}

#[specta::specta]
#[tauri::command]
pub async fn restore_quick_ini_patch(
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    folder_path: String,
) -> Result<Vec<String>, AppError> {
    let mod_root = validate_path(&config, &game_id, &folder_path)?.into_path_buf();
    let _guard = op_lock
        .acquire_exempt(MutationExemption::LibraryMetadata)
        .await?;
    let _watcher_guard = watcher.suppressor.suppress_paths([&mod_root]);
    tokio::task::spawn_blocking(move || ini_patchers::restore_quick_ini_patch(&mod_root)).await?
}

#[specta::specta]
#[tauri::command]
pub async fn preview_animation_controller(
    config: State<'_, ConfigService>,
    game_id: String,
    folder_path: String,
    start_frame: u32,
    end_frame: u32,
    fps: f32,
) -> Result<AnimationControllerPreviewDto, AppError> {
    let mod_root = validate_path(&config, &game_id, &folder_path)?.into_path_buf();
    tokio::task::spawn_blocking(move || {
        animation::preview_animation_controller(&mod_root, start_frame, end_frame, fps)
    })
    .await?
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn apply_animation_controller(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    folder_path: String,
    start_frame: u32,
    end_frame: u32,
    fps: f32,
    disable_merged_ini: bool,
) -> Result<AnimationControllerResultDto, AppError> {
    let mod_root = validate_path(&config, &game_id, &folder_path)?.into_path_buf();
    let _guard = op_lock
        .acquire_exempt(MutationExemption::LibraryMetadata)
        .await?;
    let _watcher_guard = watcher.suppressor.suppress_paths([&mod_root]);
    let result = tokio::task::spawn_blocking(move || {
        animation::apply_animation_controller(
            &mod_root,
            start_frame,
            end_frame,
            fps,
            disable_merged_ini,
        )
    })
    .await??;
    if let Some(pool) = tauri::Manager::try_state::<sqlx::SqlitePool>(&app) {
        let _ = crate::modules::history::api::record_best_effort(
            pool.inner(),
            crate::modules::history::api::NewHistoryRecord::info_only(
                game_id,
                crate::modules::history::api::HistoryCategory::Tooling,
                "animation-controller",
                format!("Applied animation controller to '{folder_path}'"),
            )
            .with_params(
                serde_json::json!({
                    "start_frame": start_frame,
                    "end_frame": end_frame,
                    "fps": fps,
                    "disable_merged_ini": disable_merged_ini,
                })
                .to_string(),
            )
            .with_step(crate::modules::history::api::NewHistoryStep::tool(
                "mod",
                None,
                Some(folder_path),
            )),
        )
        .await;
    }
    Ok(result)
}

#[specta::specta]
#[tauri::command]
pub async fn preview_merged_asset_repair(
    config: State<'_, ConfigService>,
    game_id: String,
    merged_folder: String,
) -> Result<MergedAssetRepairReportDto, AppError> {
    let mods_root = require_mods_root(&config, &game_id)?;
    tokio::task::spawn_blocking(move || {
        repair::preview_merged_asset_repair(&mods_root, &merged_folder)
    })
    .await?
}

#[specta::specta]
#[tauri::command]
pub async fn execute_merged_asset_repair(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    merged_folder: String,
) -> Result<MergedAssetRepairReportDto, AppError> {
    let mods_root = require_mods_root(&config, &game_id)?;
    let _guard = op_lock
        .acquire_exempt(MutationExemption::LibraryMetadata)
        .await?;
    let target_root = mods_root.join(&merged_folder);
    let _watcher_guard = watcher.suppressor.suppress_paths([&target_root]);
    let folder_for_job = merged_folder.clone();
    let result = tokio::task::spawn_blocking(move || {
        repair::execute_merged_asset_repair(&mods_root, &folder_for_job)
    })
    .await??;
    if let Some(pool) = tauri::Manager::try_state::<sqlx::SqlitePool>(&app) {
        let _ = crate::modules::history::api::record_best_effort(
            pool.inner(),
            crate::modules::history::api::NewHistoryRecord::info_only(
                game_id,
                crate::modules::history::api::HistoryCategory::Tooling,
                "merged-asset-repair",
                format!("Repaired merged assets in '{merged_folder}'"),
            )
            .with_params(serde_json::json!({ "merged_folder": merged_folder }).to_string())
            .with_step(crate::modules::history::api::NewHistoryStep::tool(
                "mod",
                None,
                Some(merged_folder),
            )),
        )
        .await;
    }
    Ok(result)
}

#[specta::specta]
#[tauri::command]
pub async fn get_ini_syntax_highlights(
    config: State<'_, ConfigService>,
    game_id: String,
    folder_path: String,
    file_name: String,
) -> Result<(String, Vec<IniHighlightTokenDto>), AppError> {
    let mod_root = validate_path(&config, &game_id, &folder_path)?.into_path_buf();
    tokio::task::spawn_blocking(move || {
        let rel = std::path::Path::new(&file_name);
        if file_name.trim().is_empty()
            || rel.is_absolute()
            || rel
                .components()
                .any(|c| !matches!(c, std::path::Component::Normal(_)))
        {
            return Err(AppError::Security(format!(
                "Invalid INI file path: {file_name}"
            )));
        }
        let canon_root = mod_root.canonicalize()?;
        let target = crate::platform::fs::file_utils::ensure_non_symlink_within(
            &canon_root,
            &canon_root.join(rel),
        )?;
        let meta = std::fs::metadata(&target)?;
        if meta.len() > crate::modules::library::application::ini::document::MAX_PARSEABLE_INI_BYTES
        {
            return Err(AppError::Validation(
                "INI exceeds safe preview size limit".to_string(),
            ));
        }
        let bytes = std::fs::read(&target)?;
        let decoded =
            crate::modules::library::application::ini::document::decode_ini_source(&bytes);
        let tokens = syntax::highlight_ini_source(&decoded.text);
        Ok((decoded.text, tokens))
    })
    .await?
}
