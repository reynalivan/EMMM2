use super::{join_blocking_io, run_exempt_suppressed_folder_mutation, FolderMutationOutput};
use crate::modules::library::application::mods::preview_image::encode_preview_webp;
use crate::modules::library::application::mods::preview_ops::{
    clear_mod_preview_images_inner, ensure_image_size, remove_mod_preview_image_inner,
    resolve_image_path, save_encoded_mod_preview_image_inner, ModPreviewImage,
};
use crate::modules::mutation::coordinator::{MutationCoordinator, MutationExemption};
use crate::modules::reconciliation::api::disk_reconcile::path_classifier::VISIBILITY_FILE;
use crate::modules::settings::api::config::ConfigService;
use crate::modules::workspace::api::scanner::watcher::WatcherState;
use crate::platform::fs::guard::{validate_mod_target_path, validate_path};
use crate::shared::errors::AppError;
use std::path::PathBuf;
use tauri::State;

#[specta::specta]
#[tauri::command]
pub async fn list_mod_preview_images_with_visibility(
    config: State<'_, ConfigService>,
    game_id: String,
    folder_path: String,
) -> Result<Vec<ModPreviewImage>, AppError> {
    let mod_root = validate_path(&config, &game_id, &folder_path)?;
    join_blocking_io(
        tokio::task::spawn_blocking(move || {
            crate::modules::library::application::mods::preview_ops::list_mod_preview_images_with_visibility_inner(&mod_root)
        })
        .await,
    )
}

async fn record_preview_history(
    pool: &sqlx::SqlitePool,
    game_id: String,
    action_kind: &str,
    summary: String,
    folder_path: String,
) {
    let _ = crate::modules::history::api::record_best_effort(
        pool,
        crate::modules::history::api::NewHistoryRecord::info_only(
            game_id,
            crate::modules::history::api::HistoryCategory::Classification,
            action_kind,
            summary,
        )
        .with_step(crate::modules::history::api::NewHistoryStep::simple(
            0,
            "metadata",
            "mod",
            None,
            Some(folder_path),
        )),
    )
    .await;
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn set_mod_preview_image_hidden(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    pool: State<'_, sqlx::SqlitePool>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    folder_path: String,
    image_path: String,
    hidden: bool,
) -> Result<(), AppError> {
    let mod_root = validate_mod_target_path(&config, &game_id, &folder_path)?;
    let image = resolve_image_path(&mod_root, &image_path)?;
    let image_proof = crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&image)?;
    let canonical_image = image.to_string_lossy().into_owned();
    run_exempt_suppressed_folder_mutation(
        &app,
        &config,
        pool.inner(),
        &op_lock,
        &watcher,
        &game_id,
        &mod_root,
        MutationExemption::Thumbnail,
        || image_proof.validate(&image),
        move |root| {
            crate::modules::library::application::mods::preview_ops::set_mod_preview_image_hidden_inner(
                root,
                &canonical_image,
                hidden,
            )?;
            Ok(FolderMutationOutput {
                value: (),
                echo_paths: vec![root.join(VISIBILITY_FILE)],
            })
        },
    )
    .await?;
    record_preview_history(
        pool.inner(),
        game_id,
        "preview-visibility",
        format!("{} mod preview image", if hidden { "Hid" } else { "Unhid" }),
        folder_path,
    )
    .await;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn encode_and_save_preview_image(
    app: &tauri::AppHandle,
    config: &ConfigService,
    pool: &sqlx::SqlitePool,
    op_lock: &MutationCoordinator,
    watcher: &WatcherState,
    game_id: &str,
    folder_path: &str,
    object_name: String,
    image_data: Vec<u8>,
) -> Result<String, AppError> {
    ensure_image_size(&image_data)?;
    let mod_root = validate_mod_target_path(config, game_id, folder_path)?;
    let encoded_webp = join_blocking_io(
        tokio::task::spawn_blocking(move || encode_preview_webp(&image_data)).await,
    )?;
    let saved = run_exempt_suppressed_folder_mutation(
        app,
        config,
        pool,
        op_lock,
        watcher,
        game_id,
        &mod_root,
        MutationExemption::Thumbnail,
        || Ok(()),
        move |root| {
            let saved = save_encoded_mod_preview_image_inner(root, &object_name, &encoded_webp)?;
            let echo_paths = vec![PathBuf::from(&saved), root.join(VISIBILITY_FILE)];
            Ok(FolderMutationOutput {
                value: saved,
                echo_paths,
            })
        },
    )
    .await?;
    record_preview_history(
        pool,
        game_id.to_string(),
        "preview-save",
        "Saved mod preview image".to_string(),
        folder_path.to_string(),
    )
    .await;
    Ok(saved)
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)] // Tauri command boundary keeps the existing IPC payload stable.
pub async fn save_mod_preview_image(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    pool: State<'_, sqlx::SqlitePool>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    folder_path: String,
    object_name: String,
    image_data: Vec<u8>,
) -> Result<String, AppError> {
    encode_and_save_preview_image(
        &app,
        &config,
        pool.inner(),
        &op_lock,
        &watcher,
        &game_id,
        &folder_path,
        object_name,
        image_data,
    )
    .await
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)] // Tauri command boundary keeps the existing IPC payload stable.
pub async fn remove_mod_preview_image(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    pool: State<'_, sqlx::SqlitePool>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    folder_path: String,
    image_path: String,
) -> Result<(), AppError> {
    let mod_root = validate_mod_target_path(&config, &game_id, &folder_path)?;
    let image = resolve_image_path(&mod_root, &image_path)?;
    let image_proof = crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&image)?;
    let canonical_image = image.to_string_lossy().into_owned();
    run_exempt_suppressed_folder_mutation(
        &app,
        &config,
        pool.inner(),
        &op_lock,
        &watcher,
        &game_id,
        &mod_root,
        MutationExemption::Thumbnail,
        || image_proof.validate(&image),
        move |root| {
            remove_mod_preview_image_inner(root, &canonical_image)?;
            Ok(FolderMutationOutput {
                value: (),
                echo_paths: vec![PathBuf::from(&canonical_image), root.join(VISIBILITY_FILE)],
            })
        },
    )
    .await?;
    record_preview_history(
        pool.inner(),
        game_id,
        "preview-remove",
        "Removed mod preview image".to_string(),
        folder_path,
    )
    .await;
    Ok(())
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)] // Tauri command boundary keeps the existing IPC payload stable.
pub async fn clear_mod_preview_images(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    pool: State<'_, sqlx::SqlitePool>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    folder_path: String,
) -> Result<Vec<String>, AppError> {
    let mod_root = validate_mod_target_path(&config, &game_id, &folder_path)?;
    let removed = run_exempt_suppressed_folder_mutation(
        &app,
        &config,
        pool.inner(),
        &op_lock,
        &watcher,
        &game_id,
        &mod_root,
        MutationExemption::Thumbnail,
        || Ok(()),
        move |root| {
            let removed = clear_mod_preview_images_inner(root)?;
            let echo_paths = removed
                .iter()
                .map(PathBuf::from)
                .chain(std::iter::once(root.join(VISIBILITY_FILE)))
                .collect();
            Ok(FolderMutationOutput {
                value: removed,
                echo_paths,
            })
        },
    )
    .await?;
    if !removed.is_empty() {
        record_preview_history(
            pool.inner(),
            game_id,
            "preview-clear",
            format!("Cleared {} mod preview image(s)", removed.len()),
            folder_path,
        )
        .await;
    }
    Ok(removed)
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn import_mod_preview_from_url(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    pool: State<'_, sqlx::SqlitePool>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    folder_path: String,
    object_name: String,
    image_url: String,
) -> Result<String, AppError> {
    let image_data =
        crate::modules::library::application::mods::preview_image::download_bounded_preview_image_from_url(&image_url)
            .await?;
    encode_and_save_preview_image(
        &app,
        &config,
        pool.inner(),
        &op_lock,
        &watcher,
        &game_id,
        &folder_path,
        object_name,
        image_data,
    )
    .await
}

#[specta::specta]
#[tauri::command]
pub async fn get_preview_variant_path(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    game_id: String,
    folder_path: String,
    image_path: String,
    kind: crate::modules::library::application::mods::preview_variants::PreviewVariantKind,
) -> Result<String, AppError> {
    use tauri::Manager;
    let mod_root = validate_path(&config, &game_id, &folder_path)?;
    let source = PathBuf::from(&image_path);
    let canonical_root = mod_root.as_ref().canonicalize()?;
    let canonical_thumb_cache = app
        .path()
        .app_data_dir()
        .ok()
        .map(|data_dir| crate::platform::images::thumbnail_cache::thumbnail_cache_dir(&data_dir))
        .and_then(|dir| dir.canonicalize().ok());
    let canonical_source = source
        .canonicalize()
        .map_err(|_| AppError::NotFound("Preview image not found".to_string()))?;
    let in_mod_root = canonical_source.starts_with(&canonical_root);
    let in_thumb_cache = canonical_thumb_cache
        .as_ref()
        .is_some_and(|dir| canonical_source.starts_with(dir));
    if (!in_mod_root && !in_thumb_cache) || !canonical_source.is_file() {
        return Err(AppError::Security(
            "Preview image must reside inside the mod folder or thumbnail cache".to_string(),
        ));
    }
    let cache_root = app.path().app_cache_dir()?;
    let path = join_blocking_io(
        tokio::task::spawn_blocking(move || {
            crate::modules::library::application::mods::preview_variants::get_or_create_preview_variant(
                &canonical_source,
                &cache_root,
                kind,
            )
        })
        .await,
    )?;
    Ok(path.to_string_lossy().into_owned())
}
