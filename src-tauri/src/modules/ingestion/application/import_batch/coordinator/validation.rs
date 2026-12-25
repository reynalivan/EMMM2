use super::super::placement::resolve_existing_object_directory;
use super::super::types::{CreateImportBatchInput, ImportFlow, ImportSourceKind, TargetMode};
use crate::modules::ingestion::adapters::sqlite::import_batch::{
    CreateImportBatchRecord, NewImportItemRecord,
};
use crate::shared::errors::AppError;
use sqlx::SqlitePool;
use std::path::{Path, PathBuf};

pub(super) async fn prepare_import_batch(
    db: &SqlitePool,
    input: CreateImportBatchInput,
    allow_more_than_500_sources: bool,
) -> Result<(CreateImportBatchRecord, Vec<NewImportItemRecord>), AppError> {
    validate_create_input(db, &input, allow_more_than_500_sources).await?;
    let workspace_roots = configured_workspace_roots(db, &input.game_id).await?;
    let batch_id = uuid::Uuid::new_v4().to_string();
    let sources = input.sources;
    let flow = input.flow;
    let items =
        tokio::task::spawn_blocking(move || -> Result<Vec<NewImportItemRecord>, AppError> {
            let mut items = Vec::with_capacity(sources.len());
            for source in &sources {
                let canonical = Path::new(&source.path).canonicalize().map_err(|error| {
                    AppError::Validation(format!(
                        "Import source '{}' is unavailable: {error}",
                        source.path
                    ))
                })?;
                reject_workspace_source(&canonical, &workspace_roots)?;
                let source_kind = match source.source_kind {
                    Some(source_kind) => {
                        validate_source_kind(&canonical, source_kind)?;
                        source_kind
                    }
                    None => {
                        let Some(source_kind) = inferred_source_kind_if_supported(&canonical, flow)
                        else {
                            continue;
                        };
                        source_kind
                    }
                };
                let planned_name = planned_name_for_source(&canonical, source_kind)?;
                items.push(NewImportItemRecord {
                    id: uuid::Uuid::new_v4().to_string(),
                    source_kind,
                    source_path: canonical.to_string_lossy().into_owned(),
                    staging_path: None,
                    planned_name,
                });
            }
            Ok(items)
        })
        .await
        .map_err(|error| AppError::Io(format!("Import preparation task failed: {error}")))??;
    if items.is_empty() {
        return Err(AppError::Validation(
            "No supported import sources were provided".to_string(),
        ));
    }
    Ok((
        CreateImportBatchRecord {
            id: batch_id,
            game_id: input.game_id,
            flow,
            target_mode: input.target_mode,
            target_object_id: input.target_object_id,
            target_subpath: normalized_optional(input.target_subpath),
            source_archive_path: None,
        },
        items,
    ))
}

async fn configured_workspace_roots(
    db: &SqlitePool,
    target_game_id: &str,
) -> Result<Vec<PathBuf>, AppError> {
    let games = crate::modules::games::api::sqlite::game::get_all_games(db).await?;
    let mut candidates = Vec::new();
    for game in games {
        let is_target_game = game.id == target_game_id;
        for configured in [game.mods_path, Some(game.path)].into_iter().flatten() {
            if !configured.trim().is_empty() {
                candidates.push((is_target_game, configured));
            }
        }
    }
    tokio::task::spawn_blocking(move || {
        let mut roots = Vec::with_capacity(candidates.len());
        for (is_target_game, configured) in candidates {
            match Path::new(&configured).canonicalize() {
                Ok(path) => roots.push(path),
                Err(error) if is_target_game => {
                    return Err(AppError::Validation(format!(
                        "Configured game workspace path is unavailable: {error}"
                    )));
                }
                Err(_) => continue,
            }
        }
        Ok(roots)
    })
    .await
    .map_err(|error| AppError::Io(format!("Workspace validation task failed: {error}")))?
}

fn reject_workspace_source(source: &Path, workspace_roots: &[PathBuf]) -> Result<(), AppError> {
    if workspace_roots
        .iter()
        .any(|root| source.starts_with(root) || root.starts_with(source))
    {
        return Err(AppError::Security(format!(
            "Import source '{}' overlaps a configured game workspace; use relocation instead",
            source.display()
        )));
    }
    Ok(())
}

async fn validate_create_input(
    db: &SqlitePool,
    input: &CreateImportBatchInput,
    allow_more_than_500_sources: bool,
) -> Result<(), AppError> {
    if input.sources.is_empty() {
        return Err(AppError::Validation(
            "At least one import source is required".to_string(),
        ));
    }
    if !allow_more_than_500_sources && input.sources.len() > 500 {
        return Err(AppError::Validation(
            "One import batch can contain at most 500 sources".to_string(),
        ));
    }
    if crate::modules::games::api::sqlite::game::get_mod_path(db, &input.game_id)
        .await?
        .is_none()
    {
        return Err(AppError::NotFound(format!(
            "Game '{}' is not configured",
            input.game_id
        )));
    }
    if input.flow == ImportFlow::SpecificImport && input.target_mode != TargetMode::Specific {
        return Err(AppError::Validation(
            "Specific import requires target_mode specific and a target object".to_string(),
        ));
    }
    match (input.target_mode, input.target_object_id.as_deref()) {
        (TargetMode::Auto, None) => Ok(()),
        (TargetMode::Auto, Some(_)) => Err(AppError::Validation(
            "Automatic target mode cannot contain a target object".to_string(),
        )),
        (TargetMode::Specific, Some(object_id)) if !object_id.trim().is_empty() => {
            let mods_root =
                crate::modules::games::api::sqlite::game::get_mod_path(db, &input.game_id)
                    .await?
                    .ok_or_else(|| AppError::NotFound(format!("Game '{}'", input.game_id)))?;
            resolve_existing_object_directory(db, &input.game_id, object_id, Path::new(&mods_root))
                .await?;
            Ok(())
        }
        (TargetMode::Specific, _) => Err(AppError::Validation(
            "Specific target mode requires a target object".to_string(),
        )),
    }
}

fn infer_source_kind(path: &Path, flow: ImportFlow) -> ImportSourceKind {
    if flow == ImportFlow::ReadyToMove {
        return ImportSourceKind::ReadyToMove;
    }
    if flow == ImportFlow::Browser {
        return ImportSourceKind::BrowserDownload;
    }
    if path.is_file() {
        ImportSourceKind::ArchiveRoot
    } else {
        ImportSourceKind::Folder
    }
}

pub(super) fn inferred_source_kind_if_supported(
    path: &Path,
    flow: ImportFlow,
) -> Option<ImportSourceKind> {
    let source_kind = infer_source_kind(path, flow);
    validate_source_kind(path, source_kind)
        .ok()
        .map(|()| source_kind)
}

fn validate_source_kind(path: &Path, kind: ImportSourceKind) -> Result<(), AppError> {
    match kind {
        ImportSourceKind::Folder if path.is_dir() => Ok(()),
        ImportSourceKind::ReadyToMove if path.is_dir() => Ok(()),
        ImportSourceKind::ReadyToMove if path.is_file() => {
            if crate::modules::library::api::mods::archive::ArchiveFormat::detect_or_split(path)
                .is_some()
            {
                Ok(())
            } else {
                Err(AppError::Validation(format!(
                    "Unsupported ReadyToMove archive: {}",
                    path.display()
                )))
            }
        }
        ImportSourceKind::ArchiveRoot | ImportSourceKind::BrowserDownload if path.is_file() => {
            if crate::modules::library::api::mods::archive::ArchiveFormat::detect_or_split(path)
                .is_some()
            {
                Ok(())
            } else {
                Err(AppError::Validation(format!(
                    "Unsupported archive source: {}",
                    path.display()
                )))
            }
        }
        _ => Err(AppError::Validation(format!(
            "Import source kind does not match path: {}",
            path.display()
        ))),
    }
}

fn planned_name_for_source(path: &Path, kind: ImportSourceKind) -> Result<String, AppError> {
    let name = if path.is_file()
        && matches!(
            kind,
            ImportSourceKind::ArchiveRoot
                | ImportSourceKind::BrowserDownload
                | ImportSourceKind::ReadyToMove
        ) {
        path.file_stem()
    } else {
        path.file_name()
    }
    .map(|value| value.to_string_lossy().into_owned())
    .unwrap_or_default();
    crate::modules::library::api::mods::core_ops::validate_folder_name_component(&name)?;
    Ok(crate::modules::library::api::mods::core_ops::standardize_prefix(&name, false))
}

pub(super) fn normalized_optional(value: Option<String>) -> Option<String> {
    value.and_then(|value| {
        let value = value.trim().to_string();
        (!value.is_empty()).then_some(value)
    })
}
