use uuid::Uuid;

use crate::modules::catalog::domain::objects::{CreateObjectInput, UpdateObjectInput};
use crate::shared::errors::AppError;

mod thumbnail_fetch;
#[cfg(test)]
use thumbnail_fetch::validate_remote_thumbnail_addresses;
use thumbnail_fetch::{
    invalid_remote_thumbnail_url, materialize_thumbnail_source, validate_remote_thumbnail_url,
};

fn normalize_object_category(category: &str) -> Result<&str, AppError> {
    let category = category.trim();
    if matches!(category, "Character" | "Weapon" | "UI" | "Other") {
        Ok(category)
    } else {
        Err(AppError::Validation(
            "Category must be Character, Weapon, UI, or Other".to_string(),
        ))
    }
}

pub struct PreparedObjectCreate {
    folder: crate::platform::fs::owned_folder_create::PreparedFolderCreate,
    root_proof: crate::platform::fs::file_utils::FilesystemIdentityProof,
    root: std::path::PathBuf,
}

impl PreparedObjectCreate {
    pub fn prepare(&self) -> Result<(), AppError> {
        self.root_proof.validate(&self.root)?;
        self.ensure_target_is_available()?;
        self.folder.prepare()
    }

    pub fn suppression_paths(&self) -> [std::path::PathBuf; 2] {
        [self.folder.stage.clone(), self.folder.target.clone()]
    }

    pub fn target_path(&self) -> &std::path::Path {
        &self.folder.target
    }

    pub fn stage_path(&self) -> &std::path::Path {
        &self.folder.stage
    }

    pub fn ensure_target_is_available(&self) -> Result<(), AppError> {
        if self.target_path().exists() {
            return Err(AppError::Validation(format!(
                "Object folder already exists: {}",
                self.target_path().display()
            )));
        }
        Ok(())
    }

    pub fn journal_step(&self) -> Result<crate::modules::mutation::journal::PlannedStep, AppError> {
        self.folder.journal_step()
    }

    pub fn source_epoch(&self) -> &str {
        self.root_proof.identity()
    }

    pub(crate) fn pin_target(
        &self,
    ) -> Result<Vec<crate::platform::fs::rename::PinnedDirectory>, AppError> {
        self.root_proof.validate(&self.root)?;
        self.folder.pin_target()
    }

    pub fn promote(&self) -> Result<(), AppError> {
        self.root_proof.validate(&self.root)?;
        self.folder.promote()
    }

    pub fn rollback(&self) -> Result<(), AppError> {
        self.root_proof.validate(&self.root)?;
        self.folder.rollback()
    }
}

pub async fn prepare_object_create(
    pool: &sqlx::SqlitePool,
    input: &CreateObjectInput,
) -> Result<PreparedObjectCreate, AppError> {
    normalize_object_category(&input.object_type)?;
    let folder_path = input.folder_path.as_deref().unwrap_or(&input.name);
    validate_relative_object_folder(folder_path)?;
    let mods_path =
        crate::modules::games::api::sqlite::game::get_configured_mods_path(pool, &input.game_id)
            .await?
            .ok_or_else(|| AppError::NotFound("Game mods path not configured".to_string()))?;
    let root = std::path::PathBuf::from(mods_path);
    let root_proof = crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&root)?;
    let physical_root = root.canonicalize()?;
    root_proof.validate(&physical_root)?;
    let target = physical_root.join(folder_path);
    if target.exists() {
        return Err(AppError::Validation(format!(
            "Object folder already exists: {}",
            target.display()
        )));
    }
    let stage = target.with_file_name(format!(
        "{}{}",
        crate::modules::mutation::api::FOLDER_CREATE_STAGE_PREFIX,
        Uuid::new_v4().simple()
    ));
    let mut folder =
        crate::platform::fs::owned_folder_create::PreparedFolderCreate::new(stage, target)?;
    folder.namespace_proof = Some(
        crate::platform::fs::file_utils::FilesystemNamespaceProof::capture(
            &physical_root,
            &[folder.stage.clone(), folder.target.clone()],
        )?,
    );
    Ok(PreparedObjectCreate {
        folder,
        root_proof,
        root,
    })
}

#[derive(Debug, Clone)]
pub struct PreparedObjectThumbnail {
    pub file_name: String,
    pub bytes: Vec<u8>,
}

/// Materialize user-provided image data before the mutation lease is acquired.
/// The command path passes the resulting bytes into the commit phase so a
/// remote or slow source cannot hold watcher suppression or the game lock.
pub async fn prepare_object_thumbnail(
    input: &CreateObjectInput,
    asset_root: Option<&std::path::Path>,
) -> Result<Option<PreparedObjectThumbnail>, AppError> {
    if let Some(source) = input.thumbnail.as_ref() {
        return Ok(Some(PreparedObjectThumbnail {
            file_name: "preview_custom.png".to_string(),
            bytes: materialize_thumbnail_source(source).await?,
        }));
    }

    let Some(root) = asset_root else {
        return Ok(None);
    };
    let Some(source) = input.thumbnail_url.as_deref() else {
        return Ok(None);
    };
    let raw_source = std::path::PathBuf::from(source);
    if !raw_source.is_absolute()
        || crate::modules::library::api::mods::preview_ops::is_network_or_device_path(&raw_source)
    {
        return Ok(None);
    }
    let Ok(canonical_root) = root.canonicalize() else {
        return Ok(None);
    };
    let Ok(canonical_source) = raw_source.canonicalize() else {
        return Ok(None);
    };
    if !canonical_source.starts_with(&canonical_root)
        || !canonical_source.is_file()
        || !crate::modules::library::api::mods::preview_ops::has_supported_image_extension(
            &canonical_source,
        )
    {
        return Ok(None);
    }
    let bytes = tokio::task::spawn_blocking(move || -> Result<Vec<u8>, AppError> {
        let raw_bytes = crate::modules::library::api::mods::preview_ops::read_bounded_image_bytes(
            &canonical_source,
        )?;
        crate::modules::library::api::mods::preview_ops::normalize_thumbnail_png(&raw_bytes)
    })
    .await
    .map_err(|error| AppError::Io(error.to_string()))??;
    Ok(Some(PreparedObjectThumbnail {
        file_name: "preview.png".to_string(),
        bytes,
    }))
}

pub struct PreparedObjectDelete {
    trash_move: crate::modules::library::api::mods::trash::PreparedTrashMove,
}

impl PreparedObjectDelete {
    pub fn suppression_paths(&self) -> [std::path::PathBuf; 2] {
        [
            self.source_path().to_path_buf(),
            self.quarantine_path().to_path_buf(),
        ]
    }

    pub fn source_path(&self) -> &std::path::Path {
        self.trash_move.source()
    }

    pub fn quarantine_path(&self) -> &std::path::Path {
        self.trash_move.quarantine()
    }

    pub fn journal_step(&self) -> crate::modules::mutation::journal::PlannedStep {
        crate::modules::mutation::journal::PlannedStep::quarantine(
            0,
            self.source_path().to_path_buf(),
            self.quarantine_path().to_path_buf(),
        )
        .with_expected_identity(Some(self.trash_move.expected_identity().to_string()))
    }

    pub fn execute(
        &self,
        watcher: &crate::modules::workspace::api::scanner::watcher::WatcherState,
    ) -> Result<(), AppError> {
        self.trash_move.execute(watcher)
    }

    pub async fn execute_with_retry(
        &self,
        watcher: &crate::modules::workspace::api::scanner::watcher::WatcherState,
    ) -> Result<(), AppError> {
        self.trash_move.execute_with_retry(watcher).await
    }

    pub fn rollback(
        &self,
        watcher: &crate::modules::workspace::api::scanner::watcher::WatcherState,
    ) -> Result<(), AppError> {
        self.trash_move.rollback(watcher)
    }

    pub async fn rollback_with_retry(
        &self,
        watcher: &crate::modules::workspace::api::scanner::watcher::WatcherState,
    ) -> Result<(), AppError> {
        self.trash_move.rollback_with_retry(watcher).await
    }

    pub fn finalize(&self) -> Result<(), AppError> {
        self.trash_move.finalize()
    }
}

pub async fn prepare_object_delete(
    pool: &sqlx::SqlitePool,
    id: &str,
    force: bool,
) -> Result<Option<PreparedObjectDelete>, AppError> {
    let (game_id, folder_path) =
        crate::modules::catalog::adapters::sqlite::object::get_game_id_and_folder_path(pool, id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("Object not found: {id}")))?;
    let count =
        crate::modules::catalog::adapters::sqlite::object::get_mod_count_for_object(pool, id)
            .await?;
    if count > 0 && !force {
        return Err(AppError::ObjectHasMods(count as i32));
    }
    let Some(folder_path) = folder_path else {
        return Ok(None);
    };
    validate_relative_object_folder(&folder_path)?;
    let Some(mods_path) =
        crate::modules::games::api::sqlite::game::get_configured_mods_path(pool, &game_id).await?
    else {
        return Ok(None);
    };
    let mods_root = std::path::Path::new(&mods_path);
    let source = mods_root.join(&folder_path);
    if !source.exists() {
        return Ok(None);
    }
    crate::platform::fs::file_utils::ensure_non_symlink_within(mods_root, &source)?;
    Ok(Some(PreparedObjectDelete {
        trash_move: crate::modules::library::api::mods::trash::prepare_trash_move(&source)?,
    }))
}

pub async fn create_object_cmd_inner(
    pool: &sqlx::SqlitePool,
    app_handle: Option<&tauri::AppHandle>,
    input: CreateObjectInput,
) -> Result<String, AppError> {
    let asset_root = app_handle.and_then(|app| {
        use tauri::Manager;
        app.path()
            .app_data_dir()
            .ok()
            .map(|path| path.join("asset-pack"))
    });
    let prepared_thumbnail = prepare_object_thumbnail(&input, asset_root.as_deref()).await?;
    create_object_cmd_inner_with_thumbnail(pool, input, prepared_thumbnail, None).await
}

pub struct OwnedThumbnailRestore {
    pub path: std::path::PathBuf,
    pub previous: Option<Vec<u8>>,
}

impl OwnedThumbnailRestore {
    pub fn rollback(&self) -> Result<(), AppError> {
        crate::platform::images::thumbnail_cache::ThumbnailCache::invalidate(&self.path);
        match &self.previous {
            Some(bytes) => {
                crate::platform::fs::atomic_file::atomic_write(&self.path, bytes)?;
            }
            None if self.path.exists() => {
                std::fs::remove_file(&self.path)?;
            }
            None => {}
        }
        if let Some(parent) = self.path.parent() {
            crate::platform::images::thumbnail_cache::ThumbnailCache::invalidate_folder(
                &parent.to_string_lossy(),
            );
        }
        Ok(())
    }
}

pub struct CreatedObjectOutcome {
    pub id: String,
    pub game_id: String,
    pub owned_thumbnail: Option<OwnedThumbnailRestore>,
}

pub async fn rollback_created_object_record(
    pool: &sqlx::SqlitePool,
    outcome: &CreatedObjectOutcome,
) -> Result<(), AppError> {
    if let Some(thumbnail) = &outcome.owned_thumbnail {
        thumbnail.rollback()?;
    }
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM objects WHERE id = ?")
        .bind(&outcome.id)
        .execute(&mut *tx)
        .await?;
    crate::modules::workspace::api::sqlite::runtime_projection::refresh_projection_for_object_ids_tx(
        &mut tx,
        &outcome.game_id,
        [outcome.id.clone()],
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

pub async fn create_object_cmd_inner_with_thumbnail(
    pool: &sqlx::SqlitePool,
    input: CreateObjectInput,
    prepared_thumbnail: Option<PreparedObjectThumbnail>,
    prepared: Option<&PreparedObjectCreate>,
) -> Result<String, AppError> {
    Ok(
        create_object_cmd_inner_with_outcome(pool, input, prepared_thumbnail, prepared)
            .await?
            .id,
    )
}

pub async fn create_object_cmd_inner_with_outcome(
    pool: &sqlx::SqlitePool,
    input: CreateObjectInput,
    prepared_thumbnail: Option<PreparedObjectThumbnail>,
    prepared: Option<&PreparedObjectCreate>,
) -> Result<CreatedObjectOutcome, AppError> {
    let object_type = normalize_object_category(&input.object_type)?;
    let id = Uuid::new_v4().to_string();
    let metadata_str = input
        .metadata
        .as_ref()
        .map(|m| m.to_string())
        .unwrap_or_else(|| "{}".to_string());

    let folder_path = input.folder_path.unwrap_or_else(|| input.name.clone());
    validate_relative_object_folder(&folder_path)?;

    let mut thumbnail_abs_path: Option<String> = None;
    let mut pending_thumbnail = None;

    let mods_path =
        crate::modules::games::api::sqlite::game::get_configured_mods_path(pool, &input.game_id)
            .await
            .map_err(|e| AppError::Db(e.to_string()))?
            .ok_or_else(|| AppError::NotFound("Game mods path not configured".to_string()))?;
    let _target_pins = prepared.map(PreparedObjectCreate::pin_target).transpose()?;
    let physical_root = match prepared {
        Some(prepared) => {
            prepared
                .root_proof
                .validate(std::path::Path::new(&mods_path))?;
            let root = prepared.root.canonicalize()?;
            prepared.root_proof.validate(&root)?;
            root
        }
        None => std::path::PathBuf::from(&mods_path),
    };
    let target_dir = match prepared {
        Some(prepared) => prepared.target_path().to_path_buf(),
        None => physical_root.join(&folder_path),
    };
    if let Some((attempted_path, existing_path, base_name)) =
        find_new_path_identity_conflict(&physical_root, std::path::Path::new(&folder_path))
    {
        return Err(
            crate::modules::library::api::mods::core_ops::rename_conflict_error(
                &attempted_path,
                &existing_path,
                &base_name,
            ),
        );
    }

    if let Some(thumbnail) = prepared_thumbnail {
        let destination = target_dir.join(thumbnail.file_name);
        thumbnail_abs_path = Some(destination.to_string_lossy().to_string());
        pending_thumbnail = Some((destination, thumbnail.bytes));
    }

    let target_dir_for_fs = target_dir.clone();
    let pending_thumbnail_for_fs = pending_thumbnail.clone();
    let (created_folder, previous_thumbnail, owned_thumbnail) =
        tokio::task::spawn_blocking(move || -> Result<_, AppError> {
            let created_folder = !target_dir_for_fs.exists();
            std::fs::create_dir_all(&target_dir_for_fs).map_err(|error| {
                AppError::Io(format!(
                    "Failed to create object folder '{}': {error}",
                    target_dir_for_fs.display()
                ))
            })?;

            if !target_dir_for_fs.is_dir() {
                return Err(AppError::Io(format!(
                    "Failed to create object folder '{}': target is not a directory",
                    target_dir_for_fs.display()
                )));
            }

            let mut previous_thumbnail = None;
            let mut owned_thumbnail = None;
            if let Some((dest, thumbnail_bytes)) = &pending_thumbnail_for_fs {
                let prev = match std::fs::read(dest) {
                    Ok(bytes) => Some(bytes),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                    Err(error) => {
                        cleanup_created_object_folder(&target_dir_for_fs, created_folder);
                        return Err(error.into());
                    }
                };
                previous_thumbnail = Some(prev.clone());
                crate::platform::images::thumbnail_cache::ThumbnailCache::invalidate(dest);
                crate::platform::fs::atomic_file::atomic_write(dest, thumbnail_bytes).map_err(
                    |error| {
                        cleanup_created_object_folder(&target_dir_for_fs, created_folder);
                        AppError::Io(format!(
                            "Failed to save object thumbnail to '{}': {error}",
                            dest.display()
                        ))
                    },
                )?;
                crate::platform::images::thumbnail_cache::ThumbnailCache::invalidate_folder(
                    &target_dir_for_fs.to_string_lossy(),
                );
                owned_thumbnail = Some(OwnedThumbnailRestore {
                    path: dest.clone(),
                    previous: prev,
                });
            }

            Ok((created_folder, previous_thumbnail, owned_thumbnail))
        })
        .await
        .map_err(|error| {
            AppError::Io(format!("Object folder creation worker failed: {error}"))
        })??;

    let mut tx = pool.begin().await?;
    let tx_result: Result<(), sqlx::Error> = async {
        crate::modules::catalog::adapters::sqlite::object::create_object_with_executor(
            &mut *tx,
            &id,
            &input.game_id,
            &input.name,
            &folder_path,
            object_type,
            input.sub_category.as_ref(),
            input.status,
            &metadata_str,
            thumbnail_abs_path.as_ref(),
            None,
            None,
        )
        .await?;
        crate::modules::workspace::api::sqlite::runtime_projection::refresh_projection_for_object_ids_tx(
            &mut tx,
            &input.game_id,
            [id.clone()],
        )
        .await?;
        tx.commit().await
    }
    .await;

    match tx_result {
        Ok(()) => Ok(CreatedObjectOutcome {
            id,
            game_id: input.game_id,
            owned_thumbnail,
        }),
        Err(e) => {
            if let Some(thumbnail) = owned_thumbnail.as_ref() {
                if let Err(rollback_error) = thumbnail.rollback() {
                    cleanup_created_object_folder(&target_dir, created_folder);
                    return Err(AppError::Io(format!(
                        "Object database insert failed ({e}); thumbnail rollback failed: {rollback_error}"
                    )));
                }
            } else if let Some((destination, _)) = pending_thumbnail.as_ref() {
                let rollback = match previous_thumbnail.as_ref() {
                    Some(Some(bytes)) => {
                        crate::platform::fs::atomic_file::atomic_write(destination, bytes)
                    }
                    Some(None) if destination.exists() => {
                        std::fs::remove_file(destination).map_err(AppError::from)
                    }
                    _ => Ok(()),
                };
                if let Err(rollback_error) = rollback {
                    cleanup_created_object_folder(&target_dir, created_folder);
                    return Err(AppError::Io(format!(
                        "Object database insert failed ({e}); thumbnail rollback failed: {rollback_error}"
                    )));
                }
            }
            cleanup_created_object_folder(&target_dir, created_folder);
            if is_object_name_conflict(&e) {
                Err(AppError::Db(format!(
                    "An object named '{}' already exists for this game.",
                    input.name.trim()
                )))
            } else {
                Err(e.into())
            }
        }
    }
}

/// SQLite names the objects(game_id, name) unique index differently across
/// versions; both spellings mean the same collision.
fn find_new_path_identity_conflict(
    root: &std::path::Path,
    relative_path: &std::path::Path,
) -> Option<(std::path::PathBuf, std::path::PathBuf, String)> {
    let mut parent = root.to_path_buf();
    for component in relative_path.components() {
        let std::path::Component::Normal(name) = component else {
            continue;
        };
        let target_name = name.to_string_lossy();
        let attempted_path = parent.join(name);
        let Some(existing_path) =
            crate::modules::library::api::mods::core_ops::find_sibling_identity_collision(
                &parent,
                &target_name,
                None,
            )
        else {
            parent = attempted_path;
            continue;
        };
        let existing_name = existing_path.file_name()?.to_string_lossy();
        if existing_name.eq_ignore_ascii_case(&target_name) {
            parent = existing_path;
            continue;
        }
        return Some((
            attempted_path,
            existing_path,
            crate::modules::workspace::api::domain::normalizer::normalize_display_name(
                &target_name,
            )
            .into_owned(),
        ));
    }
    None
}

fn is_object_name_conflict(error: &sqlx::Error) -> bool {
    let message = error.to_string().to_lowercase();
    message.contains("unique constraint failed") || message.contains("idx_objects_game_name")
}

pub(crate) fn validate_relative_object_folder(folder_path: &str) -> Result<(), AppError> {
    let trimmed = folder_path.trim();
    if trimmed.is_empty() {
        return Err(AppError::Validation(
            "Object folder path cannot be empty".to_string(),
        ));
    }

    let path = std::path::Path::new(trimmed);
    if path.is_absolute() {
        return Err(AppError::Validation(
            "Object folder path must be relative".to_string(),
        ));
    }

    // Anything but plain names — `..`, a root, a drive prefix — could escape the
    // mods tree once joined onto it.
    for component in path.components() {
        let std::path::Component::Normal(raw_segment) = component else {
            return Err(AppError::Validation(
                "Object folder path contains invalid components".to_string(),
            ));
        };
        let segment = raw_segment.to_string_lossy();
        if segment.contains(':')
            || segment.ends_with('.')
            || segment.ends_with(' ')
            || crate::platform::fs::file_utils::is_reserved_windows_name(&segment)
        {
            return Err(AppError::Validation(format!(
                "Object folder path contains invalid segment '{segment}'"
            )));
        }
    }

    Ok(())
}

fn cleanup_created_object_folder(path: &std::path::Path, created_folder: bool) {
    if !created_folder {
        return;
    }

    if let Err(error) = std::fs::remove_dir(path) {
        log::warn!(
            "Failed to remove object folder '{}' after create failure: {}",
            path.display(),
            error
        );
    }
}

/// Toggle the pinned state of an object.
pub async fn toggle_pin_object(
    pool: &sqlx::SqlitePool,
    id: &str,
    pin: bool,
) -> Result<(), AppError> {
    Ok(crate::modules::catalog::adapters::sqlite::object::set_is_pinned(pool, id, pin).await?)
}

fn validate_object_thumbnail_path(value: &str) -> Result<String, AppError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if trimmed.contains("://") {
        let parsed = validate_remote_thumbnail_url(trimmed)?;
        if parsed.scheme() != "https" {
            return Err(invalid_remote_thumbnail_url("only HTTPS URLs are allowed"));
        }
        return Ok(trimmed.to_string());
    }
    let path = std::path::Path::new(trimmed);
    if crate::modules::library::api::mods::preview_ops::is_network_or_device_path(path) {
        return Err(AppError::Validation(
            "Network and device paths are not permitted for thumbnail paths".to_string(),
        ));
    }
    if !path.is_absolute()
        || !crate::modules::library::api::mods::preview_ops::has_supported_image_extension(path)
    {
        return Err(AppError::Validation(
            "Thumbnail path must be an HTTPS URL or an absolute image file path".to_string(),
        ));
    }
    Ok(trimmed.to_string())
}

/// Update an object, returning a user-friendly error on unique-name conflicts.
pub async fn update_object(
    pool: &sqlx::SqlitePool,
    id: &str,
    updates: &UpdateObjectInput,
) -> Result<(), AppError> {
    let mut normalized_updates = updates.clone();
    if let Some(category) = updates.object_type.as_deref() {
        normalized_updates.object_type = Some(normalize_object_category(category)?.to_string());
    }
    if let Some(thumb) = updates.thumbnail_path.as_deref() {
        normalized_updates.thumbnail_path = Some(validate_object_thumbnail_path(thumb)?);
    }
    let mut tx = pool.begin().await?;
    let object_game_id =
        crate::modules::catalog::adapters::sqlite::object::get_game_id_conn(&mut tx, id).await?;
    let update_result = async {
        crate::modules::catalog::adapters::sqlite::object::update_object(
            &mut *tx,
            id,
            &normalized_updates,
        )
        .await?;
        if let Some(game_id) = object_game_id.as_deref() {
            if let Some(category) = normalized_updates.object_type.as_deref() {
                crate::modules::library::api::sqlite::mods::set_object_type_for_object(
                    &mut *tx,
                    game_id,
                    id,
                    category,
                )
                .await?;
            }
            crate::modules::workspace::api::sqlite::runtime_projection::refresh_projection_for_object_ids_tx(
                &mut tx,
                game_id,
                [id.to_string()],
            )
            .await?;
        }
        tx.commit().await
    }
    .await;

    match update_result {
        Ok(()) => Ok(()),
        Err(e) if is_object_name_conflict(&e) => Err(AppError::Db(
            "An object with that name already exists.".to_string(),
        )),
        Err(e) => Err(e.into()),
    }
}

pub async fn set_object_and_mods_category(
    pool: &sqlx::SqlitePool,
    game_id: &str,
    object_id: &str,
    category: &str,
) -> Result<usize, AppError> {
    let category = normalize_object_category(category)?;

    let mut tx = pool.begin().await?;
    let object_updated =
        crate::modules::catalog::adapters::sqlite::object::update_object_type_for_game(
            &mut *tx, game_id, object_id, category,
        )
        .await?;
    if object_updated == 0 {
        return Err(AppError::NotFound(format!(
            "Object '{object_id}' was not found for game '{game_id}'"
        )));
    }

    let child_updated = crate::modules::library::api::sqlite::mods::set_object_type_for_object(
        &mut *tx, game_id, object_id, category,
    )
    .await?;
    crate::modules::workspace::api::sqlite::runtime_projection::refresh_projection_for_object_ids_tx(
        &mut tx,
        game_id,
        [object_id.to_string()],
    )
    .await?;
    tx.commit().await?;
    Ok(child_updated as usize)
}

#[cfg(test)]
mod create_ownership_regressions {
    use super::PreparedObjectCreate;

    fn prepared(root: &std::path::Path) -> PreparedObjectCreate {
        let stage = root.join(format!(
            "{}{}",
            crate::modules::mutation::api::FOLDER_CREATE_STAGE_PREFIX,
            uuid::Uuid::new_v4().simple()
        ));
        let target = root.join("Object");
        let mut folder =
            crate::platform::fs::owned_folder_create::PreparedFolderCreate::new(stage, target)
                .unwrap();
        folder.namespace_proof = Some(
            crate::platform::fs::file_utils::FilesystemNamespaceProof::capture(
                &root.canonicalize().unwrap(),
                &[folder.stage.clone(), folder.target.clone()],
            )
            .unwrap(),
        );
        PreparedObjectCreate {
            folder,
            root_proof: crate::platform::fs::file_utils::FilesystemIdentityProof::capture(root)
                .unwrap(),
            root: root.to_path_buf(),
        }
    }

    #[test]
    fn object_create_rollback_preserves_new_content() {
        let tmp = tempfile::tempdir().unwrap();
        let prepared = prepared(tmp.path());
        prepared.prepare().unwrap();
        prepared.promote().unwrap();
        let added = prepared.target_path().join("user.txt");
        std::fs::write(&added, "new user content").unwrap();

        assert!(prepared.rollback().is_err());
        assert_eq!(std::fs::read_to_string(added).unwrap(), "new user content");
    }

    #[test]
    fn object_create_rollback_preserves_replacement() {
        let tmp = tempfile::tempdir().unwrap();
        let prepared = prepared(tmp.path());
        prepared.prepare().unwrap();
        prepared.promote().unwrap();
        std::fs::rename(prepared.target_path(), tmp.path().join("original-owned")).unwrap();
        std::fs::create_dir(prepared.target_path()).unwrap();
        let replacement = prepared.target_path().join("replacement.txt");
        std::fs::write(&replacement, "replacement").unwrap();

        assert!(prepared.rollback().is_err());
        assert_eq!(std::fs::read_to_string(replacement).unwrap(), "replacement");
    }

    #[test]
    fn object_create_rollback_removes_only_owned_empty_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let prepared = prepared(tmp.path());
        prepared.prepare().unwrap();
        prepared.promote().unwrap();
        prepared.rollback().unwrap();
        assert!(!prepared.target_path().exists());
        assert!(!prepared.stage_path().exists());
    }

    #[test]
    fn object_create_rejects_replaced_root_before_staging() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Mods");
        std::fs::create_dir(&root).unwrap();
        let prepared = prepared(&root);
        std::fs::rename(&root, tmp.path().join("OriginalMods")).unwrap();
        std::fs::create_dir(&root).unwrap();
        assert!(prepared.prepare().is_err());
        assert!(!prepared.stage_path().exists());
        assert!(!prepared.target_path().exists());
    }

    #[test]
    fn object_create_failed_staging_never_adopts_existing_stage() {
        let tmp = tempfile::tempdir().unwrap();
        let prepared = prepared(tmp.path());
        std::fs::create_dir(prepared.stage_path()).unwrap();
        let foreign = prepared.stage_path().join("foreign.txt");
        std::fs::write(&foreign, "foreign").unwrap();
        assert!(prepared.prepare().is_err());
        assert!(prepared.rollback().is_err());
        assert_eq!(std::fs::read_to_string(foreign).unwrap(), "foreign");
    }

    #[cfg(windows)]
    #[test]
    fn object_create_pins_awaited_target_and_namespace_until_release() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Mods");
        std::fs::create_dir(&root).unwrap();
        let prepared = prepared(&root);
        prepared.prepare().unwrap();
        prepared.promote().unwrap();
        let pins = prepared.pin_target().unwrap();
        assert!(std::fs::rename(prepared.target_path(), root.join("Detached")).is_err());
        assert!(std::fs::rename(&root, tmp.path().join("DetachedMods")).is_err());
        std::fs::write(
            prepared.target_path().join("owned-thumbnail.png"),
            b"thumbnail",
        )
        .unwrap();
        std::fs::remove_file(prepared.target_path().join("owned-thumbnail.png")).unwrap();
        drop(pins);
        prepared.rollback().unwrap();
        assert!(!prepared.target_path().exists());
    }
}

#[cfg(test)]
mod thumbnail_url_tests {
    use super::{validate_remote_thumbnail_addresses, validate_remote_thumbnail_url};
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};

    #[test]
    fn remote_thumbnail_urls_reject_unsafe_origins() {
        for url in [
            "file:///C:/thumbnail.png",
            "http://localhost/thumbnail.png",
            "http://127.0.0.1/thumbnail.png",
            "http://192.168.1.5/thumbnail.png",
            "http://[::1]/thumbnail.png",
            "http://[::ffff:127.0.0.1]/thumbnail.png",
            "http://[::ffff:169.254.169.254]/thumbnail.png",
            "http://[fe80::1]/thumbnail.png",
            "http://100.64.0.1/thumbnail.png",
            "http://255.255.255.255/thumbnail.png",
        ] {
            assert!(validate_remote_thumbnail_url(url).is_err(), "{url}");
        }
    }

    #[test]
    fn remote_thumbnail_urls_allow_public_http_and_https() {
        assert!(validate_remote_thumbnail_url("https://example.com/thumbnail.png").is_ok());
        assert!(validate_remote_thumbnail_url("http://example.com/thumbnail.png").is_ok());
    }

    #[test]
    fn remote_thumbnail_address_validation_requires_only_public_addresses() {
        let public_address = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34)), 443);
        assert_eq!(
            validate_remote_thumbnail_addresses(vec![public_address])
                .expect("public address is valid"),
            vec![public_address]
        );

        for addresses in [
            Vec::new(),
            vec![SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 443)],
            vec![
                public_address,
                SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)), 443),
            ],
        ] {
            assert!(validate_remote_thumbnail_addresses(addresses).is_err());
        }
    }
}
