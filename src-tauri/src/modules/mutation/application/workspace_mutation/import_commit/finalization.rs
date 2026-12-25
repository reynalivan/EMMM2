use super::proofs::PlannedMove;
use crate::modules::ingestion::api::import_batch::types::{
    ImportBatch, ImportBatchReport, ImportBatchStatus, ImportDecision, ImportFlow, ImportItem,
    ImportItemStatus,
};
use crate::shared::errors::AppError;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use tauri::Manager;

pub(super) async fn apply_item_classification(
    pool: &sqlx::SqlitePool,
    game_id: &str,
    item: &ImportItem,
    object_id: String,
) -> Result<
    crate::modules::catalog::api::objects::classification::ClassificationWriteResult,
    AppError,
> {
    if item.decision != ImportDecision::CreateCanonical {
        if item.destination_object_id.as_deref() != Some(object_id.as_str()) {
            return Err(AppError::Validation(format!(
                "Import item '{}' no longer points at destination object '{}'",
                item.id, object_id
            )));
        }
        let (owner_game_id, _) =
            crate::modules::catalog::api::sqlite::object::get_game_id_and_folder_path(
                pool, &object_id,
            )
            .await?
            .ok_or_else(|| AppError::NotFound(format!("Destination object '{object_id}'")))?;
        if owner_game_id != game_id {
            return Err(AppError::Security(
                "Destination object belongs to a different game".to_string(),
            ));
        }
        return Ok(
            crate::modules::catalog::api::objects::classification::ClassificationWriteResult {
                object_id,
                child_mods_updated: 0,
                aliases_changed: false,
            },
        );
    }
    crate::modules::catalog::api::objects::classification::apply_object_classification(
        pool,
        crate::modules::catalog::api::objects::classification::ObjectClassificationInput {
            game_id: game_id.to_string(),
            object_id,
            category: item
                .match_category
                .ok_or_else(|| {
                    AppError::Validation(format!(
                        "Import item '{}' lost its category decision",
                        item.id
                    ))
                })?
                .as_str()
                .to_string(),
            subcategory: item.sub_category.clone(),
            metadata: item.classification_metadata.clone(),
            canonical_match: item.selected_entry_key.as_ref().map(|entry_key| {
                crate::modules::catalog::api::objects::classification::CanonicalClassificationMatch {
                    entry_key: entry_key.clone(),
                    alias_name: item.selected_alias_name.clone(),
                    confidence: Some(f64::from(item.confidence_percentage) / 100.0),
                    reason: Some(
                        serde_json::to_string(&item.evidence).unwrap_or_else(|_| "[]".to_string()),
                    ),
                    source: "match_wizard".to_string(),
                }
            }),
            confirmed_source_alias: item.selected_entry_key.as_ref().map(|_| {
                crate::modules::catalog::api::match_engine::inspection::source_display_name(
                    &item.planned_name,
                )
            }),
        },
    )
    .await
}

pub(super) async fn cleanup_import_staging_async(
    app: &tauri::AppHandle,
    batch_id: &str,
) -> Result<(), AppError> {
    let root = app.path().app_data_dir()?.join("import-staging");
    let batch_id = batch_id.to_string();
    tokio::task::spawn_blocking(move || {
        crate::modules::ingestion::api::import_batch::staging::cleanup_batch_staging(
            &root, &batch_id,
        )
    })
    .await
    .map_err(|error| AppError::Io(format!("Staging cleanup task failed: {error}")))??;
    Ok(())
}

pub(super) async fn resolve_reconciled_object_id(
    pool: &sqlx::SqlitePool,
    game_id: &str,
    mods_root: &str,
    plan: &PlannedMove,
) -> Result<String, AppError> {
    if let Some(object_id) = &plan.item.destination_object_id {
        return Ok(object_id.clone());
    }
    let key = crate::shared::path_key::folder_path_key(
        &plan.object_dir.to_string_lossy(),
        Some(mods_root),
    );
    let mut connection = pool.acquire().await?;
    crate::modules::catalog::api::sqlite::object::get_object_id_by_folder_key(
        &mut connection,
        game_id,
        &key,
    )
    .await?
    .ok_or_else(|| {
        AppError::Internal(format!(
            "Disk reconcile did not create an object for '{}'",
            plan.object_dir.display()
        ))
    })
}

pub(super) async fn resolve_reconciled_mod_id(
    pool: &sqlx::SqlitePool,
    game_id: &str,
    destination: &Path,
) -> Result<String, AppError> {
    crate::modules::library::api::sqlite::mods::get_mod_id_and_object_id_by_path(
        pool,
        &destination.to_string_lossy(),
        game_id,
    )
    .await?
    .map(|(mod_id, _)| mod_id)
    .ok_or_else(|| {
        AppError::Internal(format!(
            "Disk reconcile did not create a mod for '{}'",
            destination.display()
        ))
    })
}

pub(super) async fn settle_runtime_effects(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    game_id: &str,
) {
    crate::modules::system::api::app::runtime_effects::settle_effective_mods_for_app(
        app, pool, game_id, "Import",
    )
    .await;
}

/// Finalizes DB metadata and object/mod bindings for a reconciled import item.
/// Returns `(aliases_changed, metadata_pending)`.
pub(super) async fn finalize_reconciled_item_metadata(
    pool: &sqlx::SqlitePool,
    game_id: &str,
    item: &ImportItem,
    destination_path: &str,
    resolved_object_id: Result<String, AppError>,
    relink_collection_references: bool,
) -> Result<(bool, bool), AppError> {
    crate::modules::ingestion::api::sqlite::import_batch::set_commit_item_state(
        pool,
        &item.id,
        ImportItemStatus::FinalizingMetadata,
        Some(destination_path),
        Some("reconciled"),
        None,
    )
    .await?;
    let projection = async {
        let object_id = resolved_object_id?;
        let mod_id = resolve_reconciled_mod_id(pool, game_id, Path::new(destination_path)).await?;
        crate::modules::ingestion::api::sqlite::import_batch::bind_reconciled_destination(
            pool, &item.id, &object_id, &mod_id,
        )
        .await?;
        Ok::<(String, String), AppError>((object_id, mod_id))
    }
    .await;
    let (object_id, new_mod_id) = match projection {
        Ok(pair) => pair,
        Err(error) => {
            crate::modules::ingestion::api::sqlite::import_batch::set_commit_item_state(
                pool,
                &item.id,
                ImportItemStatus::MetadataPending,
                Some(destination_path),
                Some("metadata_pending"),
                Some(&error.to_string()),
            )
            .await?;
            return Ok((false, true));
        }
    };
    if relink_collection_references {
        if let Some(old_mod_id) = item
            .source_metadata
            .get("gamebanana")
            .and_then(|gb| gb.get("replacesModId"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != new_mod_id)
        {
            let rel_mod_path: Option<String> =
                sqlx::query_scalar("SELECT folder_path FROM mods WHERE game_id = ? AND id = ?")
                    .bind(game_id)
                    .bind(&new_mod_id)
                    .fetch_optional(pool)
                    .await
                    .ok()
                    .flatten();
            let target_mod_path = rel_mod_path.as_deref().unwrap_or(destination_path);
            if let Err(error) = crate::modules::collections::api::collection::relink_mod_references(
                pool,
                game_id,
                old_mod_id,
                &new_mod_id,
                target_mod_path,
                Some(&object_id),
            )
            .await
            {
                let message = format!(
                    "Failed to relink collection references from '{old_mod_id}' to '{new_mod_id}': {error}"
                );
                log::warn!("{message}");
                crate::modules::ingestion::api::sqlite::import_batch::set_commit_item_state(
                    pool,
                    &item.id,
                    ImportItemStatus::MetadataPending,
                    Some(destination_path),
                    Some("metadata_pending"),
                    Some(&message),
                )
                .await?;
                return Ok((false, true));
            }
        }
    }
    match apply_item_classification(pool, game_id, item, object_id.clone()).await {
        Ok(result) => {
            crate::modules::ingestion::api::sqlite::import_batch::set_commit_item_state(
                pool,
                &item.id,
                ImportItemStatus::Done,
                Some(destination_path),
                Some("done"),
                None,
            )
            .await?;
            if item.decision == ImportDecision::Confirm || item.destination_object_id.is_some() {
                let dest_dir = Path::new(destination_path);
                if dest_dir.is_dir() {
                    if let Err(err) =
                        crate::modules::matching::api::sqlite::learned_hashes::record_learned_hashes_for_mod_dir(
                            pool,
                            game_id,
                            &object_id,
                            dest_dir,
                        )
                        .await
                    {
                        log::warn!(
                            "Best-effort learned hash capture failed during import commit for '{}': {err}",
                            dest_dir.display()
                        );
                    }
                }
            }
            if let Err(err) =
                crate::modules::discover::api::mod_links::record_dropped_archive_md5_if_linked(
                    pool,
                    &new_mod_id,
                    &item.source_path,
                )
                .await
            {
                log::warn!(
                    "Best-effort dropped archive MD5 capture failed for '{}' ({new_mod_id}): {err}",
                    item.source_path
                );
            }
            Ok((result.aliases_changed, false))
        }
        Err(error) => {
            crate::modules::ingestion::api::sqlite::import_batch::set_commit_item_state(
                pool,
                &item.id,
                ImportItemStatus::MetadataPending,
                Some(destination_path),
                Some("metadata_pending"),
                Some(&error.to_string()),
            )
            .await?;
            Ok((false, true))
        }
    }
}

pub(crate) async fn finalize_ready_to_move_archives(
    pool: &sqlx::SqlitePool,
    app: Option<&tauri::AppHandle>,
    batch_id: &str,
) -> Result<(), AppError> {
    let batch = crate::modules::ingestion::api::sqlite::import_batch::get_batch(pool, batch_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Import batch '{batch_id}'")))?;
    let mut imported_sources = Vec::new();
    let mut groups = BTreeMap::<String, Vec<ImportItem>>::new();
    for item in batch.items {
        groups
            .entry(item.source_path.clone())
            .or_default()
            .push(item);
    }
    for (source_path, items) in groups {
        let all_terminal = items.iter().all(|item| {
            matches!(
                item.status,
                ImportItemStatus::Done | ImportItemStatus::Skipped | ImportItemStatus::Cancelled
            ) || (item.status == ImportItemStatus::Partial
                && item.result.as_deref() == Some("archive_pending"))
        });
        let has_imported_item = items.iter().any(|item| {
            item.status == ImportItemStatus::Done
                || (item.status == ImportItemStatus::Partial
                    && item.result.as_deref() == Some("archive_pending"))
        });
        if !all_terminal || !has_imported_item {
            continue;
        }
        let state = crate::modules::ingestion::api::sqlite::import_batch::get_mod_inbox_source_processing_state(
            pool,
            batch_id,
            &source_path,
        )
        .await?;
        if state
            .as_ref()
            .is_some_and(|state| state.source_processed_at.is_some())
        {
            continue;
        }
        let source = PathBuf::from(&source_path);
        let retains_source = items.iter().any(|item| item.staging_path.is_some());
        if !retains_source {
            crate::modules::ingestion::api::sqlite::import_batch::complete_mod_inbox_source_processing(
                pool,
                batch_id,
                &source_path,
                None,
            )
            .await?;
            imported_sources.push(source_path);
            continue;
        }
        let existing_processed_target = state
            .and_then(|state| state.processed_source_path)
            .map(PathBuf::from);
        let source_for_prepare = source.clone();
        enum ProcessedMovePrep {
            AlreadyMoved(PathBuf),
            NeedsMove(PathBuf),
        }
        let prep = tokio::task::spawn_blocking(move || -> Result<ProcessedMovePrep, AppError> {
            let parent = source_for_prepare.parent().ok_or_else(|| {
                AppError::Validation("Mod Inbox source has no parent directory".to_string())
            })?;
            let canonical_inbox = parent.canonicalize()?;
            let processed = parent.join("Processed");
            std::fs::create_dir_all(&processed)?;
            let canonical_processed = processed.canonicalize()?;
            let file_name = source_for_prepare
                .file_name()
                .and_then(|value| value.to_str())
                .ok_or_else(|| {
                    AppError::Validation("Mod Inbox source name is invalid".to_string())
                })?;
            let mut target = existing_processed_target
                .unwrap_or_else(|| collision_safe_file(&processed, file_name));
            validate_processed_target(&canonical_inbox, &canonical_processed, &target)?;

            match (source_for_prepare.exists(), target.exists()) {
                (false, true) => Ok(ProcessedMovePrep::AlreadyMoved(target)),
                (true, false) => Ok(ProcessedMovePrep::NeedsMove(target)),
                (true, true) => {
                    target = collision_safe_file(&processed, file_name);
                    validate_processed_target(&canonical_inbox, &canonical_processed, &target)?;
                    Ok(ProcessedMovePrep::NeedsMove(target))
                }
                (false, false) => Err(AppError::Validation(format!(
                    "Mod Inbox source and its planned Processed target are both unavailable: {}",
                    source_for_prepare.display()
                ))),
            }
        })
        .await
        .map_err(|error| AppError::Io(format!("Processed archive prep failed: {error}")))??;

        let target = match prep {
            ProcessedMovePrep::AlreadyMoved(target) => target,
            ProcessedMovePrep::NeedsMove(target) => {
                crate::modules::ingestion::api::sqlite::import_batch::plan_mod_inbox_source_processing(
                    pool,
                    batch_id,
                    &source_path,
                    &target.to_string_lossy(),
                )
                .await?;
                let source_for_move = source.clone();
                let target_for_move = target.clone();
                tokio::task::spawn_blocking(move || {
                    crate::platform::fs::file_utils::rename_cross_drive_fallback(
                        &source_for_move,
                        &target_for_move,
                    )
                })
                .await
                .map_err(|error| {
                    AppError::Io(format!("Processed archive move failed: {error}"))
                })??;
                target
            }
        };
        crate::modules::ingestion::api::sqlite::import_batch::complete_mod_inbox_source_processing(
            pool,
            batch_id,
            &source_path,
            Some(&target.to_string_lossy()),
        )
        .await?;
        imported_sources.push(source_path);
    }
    if !imported_sources.is_empty() {
        if let Err(error) = crate::modules::browser::api::browser::download_service::mark_downloads_imported_by_source_paths(
            pool,
            app,
            &imported_sources,
        )
        .await
        {
            log::warn!(
                "Failed to mark imported browser downloads for batch '{batch_id}': {error}"
            );
        }
    }
    Ok(())
}

pub(crate) fn validate_processed_target(
    inbox_root: &Path,
    processed_root: &Path,
    target: &Path,
) -> Result<(), AppError> {
    if processed_root.parent() != Some(inbox_root) {
        return Err(AppError::Security(format!(
            "Processed folder escaped the Mod Inbox: {}",
            processed_root.display()
        )));
    }
    let parent = target.parent().ok_or_else(|| {
        AppError::Validation("Processed target has no parent directory".to_string())
    })?;
    let canonical_parent = parent.canonicalize()?;
    if canonical_parent == processed_root {
        Ok(())
    } else {
        Err(AppError::Security(format!(
            "Planned Processed target escapes the Mod Inbox: {}",
            target.display()
        )))
    }
}

pub(super) async fn sync_imported_browser_downloads_for_batch(
    pool: &sqlx::SqlitePool,
    app: Option<&tauri::AppHandle>,
    batch: &ImportBatch,
) {
    let mut sources = BTreeSet::new();
    if let Some(archive_path) = batch.source_archive_path.as_deref() {
        let trimmed = archive_path.trim();
        if !trimmed.is_empty() {
            sources.insert(trimmed.to_string());
        }
    }
    if let Ok(Some(reloaded)) =
        crate::modules::ingestion::api::sqlite::import_batch::get_batch(pool, &batch.id).await
    {
        for item in reloaded.items {
            if item.status == ImportItemStatus::Done {
                let trimmed = item.source_path.trim();
                if !trimmed.is_empty() {
                    sources.insert(trimmed.to_string());
                }
            }
        }
    }
    if sources.is_empty() {
        return;
    }
    let imported_sources: Vec<String> = sources.into_iter().collect();
    if let Err(error) =
        crate::modules::browser::api::browser::download_service::mark_downloads_imported_by_source_paths(
            pool,
            app,
            &imported_sources,
        )
        .await
    {
        log::warn!(
            "Failed to mark imported browser downloads for batch '{}': {error}",
            batch.id
        );
    }
}

pub(super) async fn finalize_batch_after_metadata(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    batch: &ImportBatch,
) -> Result<bool, AppError> {
    if batch.flow == ImportFlow::ReadyToMove {
        if let Err(error) = finalize_ready_to_move_archives(pool, Some(app), &batch.id).await {
            crate::modules::ingestion::api::sqlite::import_batch::mark_ready_to_move_archive_pending(
                pool,
                &batch.id,
                &error.to_string(),
            )
            .await?;
            return Ok(true);
        }
        crate::modules::ingestion::api::sqlite::import_batch::complete_ready_to_move_archive_pending(pool, &batch.id)
            .await?;
    }
    let final_status =
        crate::modules::ingestion::api::sqlite::import_batch::finish_batch_from_items(
            pool, &batch.id,
        )
        .await?;
    if final_status == ImportBatchStatus::Done {
        if batch.flow != ImportFlow::ReadyToMove {
            sync_imported_browser_downloads_for_batch(pool, Some(app), batch).await;
        }
        if let Err(error) = cleanup_import_staging_async(app, &batch.id).await {
            log::warn!(
                "Import batch '{}' committed cleanly, but staging cleanup failed (deferred to startup): {error}",
                batch.id
            );
        }
    }
    Ok(false)
}

pub(super) async fn finish_committed_metadata_phase(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    batch: &ImportBatch,
    aliases_changed: bool,
) -> Result<bool, AppError> {
    if aliases_changed {
        crate::modules::workspace::api::scanner::master_db::MasterDbCache::invalidate(app).await;
    }
    settle_runtime_effects(app, pool, &batch.game_id).await;
    finalize_batch_after_metadata(app, pool, batch).await
}

fn collision_safe_file(parent: &Path, file_name: &str) -> PathBuf {
    let direct = parent.join(file_name);
    if !direct.exists() {
        return direct;
    }
    let path = Path::new(file_name);
    let stem = path
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("archive");
    let extension = path.extension().and_then(|value| value.to_str());
    for index in 2..=999 {
        let name = match extension {
            Some(extension) => format!("{stem} ({index}).{extension}"),
            None => format!("{stem} ({index})"),
        };
        let candidate = parent.join(name);
        if !candidate.exists() {
            return candidate;
        }
    }
    let fallback_name = match extension {
        Some(extension) => format!("{stem} ({}).{extension}", uuid::Uuid::new_v4()),
        None => format!("{stem} ({})", uuid::Uuid::new_v4()),
    };
    parent.join(fallback_name)
}

pub(super) fn report_for(
    batch_id: &str,
    plans: &[PlannedMove],
    created_directories: &[PathBuf],
) -> ImportBatchReport {
    ImportBatchReport {
        batch_id: batch_id.to_string(),
        moved: plans.len() as u32,
        reallocated: plans
            .iter()
            .filter(|plan| plan.item.decision == ImportDecision::Reallocate)
            .count() as u32,
        created_canonical_folders: plans
            .iter()
            .filter(|plan| plan.creates_object && created_directories.contains(&plan.object_dir))
            .map(|plan| &plan.object_dir)
            .collect::<BTreeSet<_>>()
            .len() as u32,
        skipped: 0,
        collisions: 0,
        metadata_pending: 0,
        failed: 0,
    }
}
