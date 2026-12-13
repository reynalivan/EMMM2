use crate::modules::library::application::ini::document::IniDocument;
use crate::modules::library::application::mods::preview_ops::{
    clear_mod_preview_images_inner, ensure_image_size, list_mod_ini_files_inner,
    read_mod_ini_documents_inner, read_mod_ini_inner, remove_mod_preview_image_inner,
    resolve_image_path, save_mod_preview_image_inner, write_mod_ini_locked_inner,
};
use crate::modules::mutation::coordinator::MutationCoordinator;
use crate::modules::settings::application::config::ConfigService;
use crate::modules::workspace::application::scanner::watcher::WatcherState;
use crate::platform::fs::guard::{validate_path, ModFolderIdentityProof};
use crate::shared::errors::AppError;
use tauri::State;

pub use crate::modules::library::application::mods::preview_ops::IniDocumentEntry;
pub use crate::modules::library::application::mods::preview_ops::ModPreviewImage;
pub use crate::modules::library::application::mods::preview_ops::{IniFileEntry, IniLineUpdate};

#[specta::specta]
#[tauri::command]
pub async fn list_mod_ini_files(
    config: State<'_, ConfigService>,
    game_id: String,
    folder_path: String,
) -> Result<Vec<IniFileEntry>, AppError> {
    let mod_root = validate_path(&config, &game_id, &folder_path)?;
    tokio::task::spawn_blocking(move || list_mod_ini_files_inner(&mod_root))
        .await
        .map_err(|error| AppError::Io(error.to_string()))?
}

#[specta::specta]
#[tauri::command]
pub async fn read_mod_ini(
    config: State<'_, ConfigService>,
    game_id: String,
    folder_path: String,
    file_name: String,
) -> Result<IniDocument, AppError> {
    let mod_root = validate_path(&config, &game_id, &folder_path)?;
    tokio::task::spawn_blocking(move || read_mod_ini_inner(&mod_root, &file_name))
        .await
        .map_err(|error| AppError::Io(error.to_string()))?
}

#[specta::specta]
#[tauri::command]
pub async fn read_mod_ini_documents(
    config: State<'_, ConfigService>,
    game_id: String,
    folder_path: String,
) -> Result<Vec<IniDocumentEntry>, AppError> {
    let mod_root = validate_path(&config, &game_id, &folder_path)?;
    tokio::task::spawn_blocking(move || read_mod_ini_documents_inner(&mod_root)).await?
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)] // Tauri command boundary keeps the existing IPC payload stable.
pub async fn write_mod_ini(
    app: tauri::AppHandle,
    config: State<'_, ConfigService>,
    pool: State<'_, sqlx::SqlitePool>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    folder_path: String,
    file_name: String,
    expected_source_hash: String,
    line_updates: Vec<IniLineUpdate>,
) -> Result<
    crate::modules::reconciliation::application::disk_reconcile::types::CommittedMutationResult,
    AppError,
> {
    let mod_root = validate_path(&config, &game_id, &folder_path)?;
    let preflight_paths = [mod_root.to_string_lossy().to_string()];
    crate::modules::reconciliation::application::disk_reconcile::emit::ensure_mutation_preflight_for_paths(
        &app,
        pool.inner(),
        &game_id,
        Some(&preflight_paths),
    )
    .await?;
    let changed_path = mod_root.join(&file_name).to_string_lossy().to_string();
    let op_guard = op_lock
        .acquire_exempt(crate::modules::mutation::coordinator::MutationExemption::PreviewFile)
        .await?;
    crate::modules::reconciliation::application::disk_reconcile::emit::ensure_initial_recovery_allows_mutation(&app, &game_id)?;
    let guard = watcher.suppressor.suppress_paths([mod_root.as_ref()]);
    write_mod_ini_locked_inner(
        op_guard.op_guard(),
        &mod_root,
        &file_name,
        &expected_source_hash,
        line_updates,
    )
    .await?;
    drop(op_guard);
    drop(guard);
    let settlement = crate::modules::reconciliation::application::disk_reconcile::emit::settle_committed_reconcile(
        crate::modules::reconciliation::application::disk_reconcile::emit::run_internal_disk_reconcile(
            &app,
            pool.inner(),
            &game_id,
            vec![changed_path],
        )
        .await,
    );
    Ok(
        crate::modules::reconciliation::application::disk_reconcile::types::CommittedMutationResult {
            sync_warning: settlement.sync_warning,
        },
    )
}

#[specta::specta]
#[tauri::command]
pub async fn list_mod_preview_images_with_visibility(
    config: State<'_, ConfigService>,
    game_id: String,
    folder_path: String,
) -> Result<Vec<ModPreviewImage>, AppError> {
    let mod_root = validate_path(&config, &game_id, &folder_path)?;
    tokio::task::spawn_blocking(move || {
        crate::modules::library::application::mods::preview_ops::list_mod_preview_images_with_visibility_inner(&mod_root)
    })
    .await
    .map_err(|error| AppError::Io(error.to_string()))?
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
    let mod_root = validate_path(&config, &game_id, &folder_path)?;
    let image = resolve_image_path(&mod_root, &image_path)?;
    let folder_proof = ModFolderIdentityProof::capture(&config, &mod_root)?;
    let image_proof = crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&image)?;
    let preflight_paths = [mod_root.to_string_lossy().to_string()];
    crate::modules::reconciliation::application::disk_reconcile::emit::ensure_mutation_preflight_for_paths(&app, pool.inner(), &game_id, Some(&preflight_paths)).await?;
    let lock = op_lock
        .acquire_exempt(crate::modules::mutation::coordinator::MutationExemption::Thumbnail)
        .await?;
    crate::modules::reconciliation::application::disk_reconcile::emit::ensure_initial_recovery_allows_mutation(&app, &game_id)?;
    folder_proof.validate(&config)?;
    image_proof.validate(&image)?;
    let canonical_image = image.to_string_lossy().into_owned();
    let guard = watcher.suppressor.suppress_paths([mod_root.as_ref()]);
    tokio::task::spawn_blocking(move || {
        crate::modules::library::application::mods::preview_ops::set_mod_preview_image_hidden_inner(
            &mod_root,
            &canonical_image,
            hidden,
        )
    })
    .await
    .map_err(|error| AppError::Io(error.to_string()))??;
    drop(guard);
    drop(lock);
    Ok(())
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
    ensure_image_size(&image_data)?;

    let mod_root = validate_path(&config, &game_id, &folder_path)?;
    let folder_proof = ModFolderIdentityProof::capture(&config, &mod_root)?;
    let preflight_paths = [mod_root.to_string_lossy().to_string()];
    crate::modules::reconciliation::application::disk_reconcile::emit::ensure_mutation_preflight_for_paths(
        &app,
        pool.inner(),
        &game_id,
        Some(&preflight_paths),
    )
    .await?;
    let lock = op_lock
        .acquire_exempt(crate::modules::mutation::coordinator::MutationExemption::Thumbnail)
        .await?;
    crate::modules::reconciliation::application::disk_reconcile::emit::ensure_initial_recovery_allows_mutation(&app, &game_id)?;
    folder_proof.validate(&config)?;
    let guard = watcher.suppressor.suppress_paths([mod_root.as_ref()]);
    let saved = tokio::task::spawn_blocking(move || {
        save_mod_preview_image_inner(&mod_root, &object_name, &image_data)
    })
    .await
    .map_err(|error| AppError::Io(error.to_string()))??;
    drop(lock);
    drop(guard);
    Ok(saved)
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
    let mod_root = validate_path(&config, &game_id, &folder_path)?;
    let folder_proof = ModFolderIdentityProof::capture(&config, &mod_root)?;
    let image = resolve_image_path(&mod_root, &image_path)?;
    let image_proof = crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&image)?;
    let preflight_paths = [mod_root.to_string_lossy().to_string()];
    crate::modules::reconciliation::application::disk_reconcile::emit::ensure_mutation_preflight_for_paths(
        &app,
        pool.inner(),
        &game_id,
        Some(&preflight_paths),
    )
    .await?;
    let lock = op_lock
        .acquire_exempt(crate::modules::mutation::coordinator::MutationExemption::Thumbnail)
        .await?;
    crate::modules::reconciliation::application::disk_reconcile::emit::ensure_initial_recovery_allows_mutation(&app, &game_id)?;
    folder_proof.validate(&config)?;
    image_proof.validate(&image)?;
    let canonical_image = image.to_string_lossy().into_owned();
    let guard = watcher.suppressor.suppress_paths([mod_root.as_ref()]);
    let mod_root_for_cache = mod_root.clone();
    tokio::task::spawn_blocking(move || -> Result<(), AppError> {
        remove_mod_preview_image_inner(&mod_root, &canonical_image)?;
        crate::platform::images::thumbnail_cache::ThumbnailCache::invalidate_folder(
            &mod_root_for_cache.to_string_lossy(),
        );
        Ok(())
    })
    .await
    .map_err(|error| AppError::Io(error.to_string()))??;
    drop(lock);
    drop(guard);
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
    let mod_root = validate_path(&config, &game_id, &folder_path)?;
    let folder_proof = ModFolderIdentityProof::capture(&config, &mod_root)?;
    let preflight_paths = [mod_root.to_string_lossy().to_string()];
    crate::modules::reconciliation::application::disk_reconcile::emit::ensure_mutation_preflight_for_paths(
        &app,
        pool.inner(),
        &game_id,
        Some(&preflight_paths),
    )
    .await?;
    let lock = op_lock
        .acquire_exempt(crate::modules::mutation::coordinator::MutationExemption::Thumbnail)
        .await?;
    crate::modules::reconciliation::application::disk_reconcile::emit::ensure_initial_recovery_allows_mutation(&app, &game_id)?;
    folder_proof.validate(&config)?;
    let guard = watcher.suppressor.suppress_paths([mod_root.as_ref()]);
    let removed = tokio::task::spawn_blocking(move || -> Result<Vec<String>, AppError> {
        let removed = clear_mod_preview_images_inner(&mod_root)?;
        crate::platform::images::thumbnail_cache::ThumbnailCache::invalidate_folder(
            &mod_root.to_string_lossy(),
        );
        Ok(removed)
    })
    .await
    .map_err(|error| AppError::Io(error.to_string()))??;
    drop(lock);
    drop(guard);
    Ok(removed)
}
