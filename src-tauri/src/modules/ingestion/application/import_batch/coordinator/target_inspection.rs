use super::super::payload_manifest::{
    compare_payload_manifests, ManifestComparisonKind, PayloadManifest,
};
use super::super::placement::append_target_subpath;
use super::super::target_manifest_index::{ObservedModRootsSnapshot, TargetManifestIndexState};
use super::super::types::{
    ImportBatch, ImportItem, SetImportItemDecisionInput, TargetComparison, TargetComparisonOutcome,
};
use crate::modules::ingestion::adapters::sqlite::import_batch;
use crate::shared::errors::AppError;
use sqlx::SqlitePool;
use std::path::{Path, PathBuf};

#[allow(clippy::too_many_arguments)]
pub(crate) async fn inspect_existing_target_with_context(
    db: &SqlitePool,
    target_manifest_index: &TargetManifestIndexState,
    item: &ImportItem,
    input: &SetImportItemDecisionInput,
    supplied_source_manifest: Option<&PayloadManifest>,
    preloaded_batch: Option<&ImportBatch>,
    preloaded_mods_root: Option<&str>,
    observed_targets: &mut Option<ObservedModRootsSnapshot>,
) -> Result<Option<TargetComparison>, AppError> {
    let Some(destination_path) = input.destination_path.as_deref() else {
        return Ok(None);
    };
    let loaded_batch;
    let batch = match preloaded_batch {
        Some(batch) => batch,
        None => {
            loaded_batch = import_batch::get_batch(db, &item.batch_id)
                .await?
                .ok_or_else(|| AppError::NotFound(format!("Import batch '{}'", item.batch_id)))?;
            &loaded_batch
        }
    };
    let parent =
        append_target_subpath(Path::new(destination_path), batch.target_subpath.as_deref())?;
    let physical_name =
        crate::modules::library::api::mods::core_ops::standardize_prefix(&item.planned_name, true);
    let parent_for_lookup = parent.clone();
    let name_for_lookup = physical_name.clone();
    let candidate_result = tokio::task::spawn_blocking(move || {
        find_target_with_same_identity(&parent_for_lookup, &name_for_lookup)
    })
    .await
    .map_err(|error| AppError::Io(format!("Target inspection worker failed: {error}")))?;
    let candidate = match candidate_result {
        Ok(candidate) => candidate,
        Err(error) => {
            return Ok(Some(incomplete_target_comparison(
                &parent,
                &physical_name,
                parent.join(&physical_name),
                format!("Could not inspect existing target: {error}"),
            )));
        }
    };
    let source_manifest = match supplied_source_manifest {
        Some(manifest) => manifest.clone(),
        None => {
            let Some(manifest) = import_batch::get_payload_manifest(db, &item.id).await? else {
                return Ok(Some(incomplete_target_comparison(
                    &parent,
                    &physical_name,
                    candidate.unwrap_or_else(|| parent.join(&physical_name)),
                    "Source payload manifest is unavailable; analyze this item again".to_string(),
                )));
            };
            manifest
        }
    };
    let mods_root = match preloaded_mods_root {
        Some(root) => root.to_string(),
        None => crate::modules::games::api::sqlite::game::get_mod_path(db, &batch.game_id)
            .await?
            .ok_or_else(|| AppError::Validation("Game has no configured mods path".to_string()))?,
    };
    if observed_targets.is_none() {
        let cache_batch_id = item.batch_id.clone();
        let cache_game_id = batch.game_id.clone();
        let mods_root_for_scan = mods_root.clone();
        let target_index_for_scan = target_manifest_index.clone();
        match tokio::task::spawn_blocking(move || {
            target_index_for_scan.observe_root(
                &cache_batch_id,
                &cache_game_id,
                Path::new(&mods_root_for_scan),
            )
        })
        .await?
        {
            Ok(snapshot) => {
                *observed_targets = Some(snapshot);
            }
            Err(error) if candidate.is_some() => {
                return Ok(Some(incomplete_target_comparison(
                    &parent,
                    &physical_name,
                    candidate.unwrap_or_else(|| parent.join(&physical_name)),
                    format!("Could not verify installed payloads: {error}"),
                )));
            }
            Err(error) => {
                log::warn!(
                    "Skipping installed-payload duplicate verification for '{}' because no same-name target exists: {error}",
                    item.id
                );
            }
        }
    }
    if let Some(snapshot) = observed_targets.clone() {
        let source_manifest_for_scan = source_manifest.clone();
        let target_index_for_scan = target_manifest_index.clone();
        let installed_match = tokio::task::spawn_blocking(move || {
            target_index_for_scan
                .find_existing_payload_match_in_snapshot(&snapshot, &source_manifest_for_scan)
        })
        .await?;
        match installed_match {
            Ok(Some(path)) => {
                return Ok(Some(TargetComparison {
                    outcome: TargetComparisonOutcome::AlreadyInstalled,
                    target_path: path.to_string_lossy().into_owned(),
                    same_files: source_manifest.file_count,
                    changed_files: 0,
                    missing_files: 0,
                    additional_files: 0,
                    suggested_separate_name: None,
                    reason: "An installed mod has the identical payload, even though its folder name may differ".to_string(),
                }));
            }
            Ok(None) => {}
            Err(error) if candidate.is_some() => {
                return Ok(Some(incomplete_target_comparison(
                    &parent,
                    &physical_name,
                    candidate.unwrap_or_else(|| parent.join(&physical_name)),
                    format!("Could not verify installed payloads: {error}"),
                )));
            }
            Err(error) => {
                log::warn!(
                    "Skipping installed-payload duplicate verification for '{}' because no same-name target exists: {error}",
                    item.id
                );
            }
        }
    }
    let Some(candidate) = candidate else {
        return Ok(None);
    };
    let target_manifest = if let Some(snapshot) = observed_targets.clone() {
        let target_path = candidate.clone();
        let target_index_for_target = target_manifest_index.clone();
        tokio::task::spawn_blocking(move || {
            target_index_for_target.manifest_for_path_in_snapshot(&snapshot, &target_path)
        })
        .await?
    } else {
        let cache_batch_id = item.batch_id.clone();
        let cache_game_id = batch.game_id.clone();
        let mods_root_for_target = mods_root;
        let target_path = candidate.clone();
        let target_index_for_target = target_manifest_index.clone();
        tokio::task::spawn_blocking(move || {
            target_index_for_target.manifest_for_path(
                &cache_batch_id,
                &cache_game_id,
                Path::new(&mods_root_for_target),
                &target_path,
            )
        })
        .await?
    };
    let target_manifest = match target_manifest {
        Ok(manifest) => manifest,
        Err(error) => {
            return Ok(Some(incomplete_target_comparison(
                &parent,
                &physical_name,
                candidate,
                format!("Could not read existing target: {error}"),
            )));
        }
    };
    let result = compare_payload_manifests(&source_manifest, &target_manifest);
    let (outcome, reason) = match result.kind {
        ManifestComparisonKind::Exact => (
            TargetComparisonOutcome::AlreadyInstalled,
            "Every payload file already exists with the same content".to_string(),
        ),
        ManifestComparisonKind::TargetHasAdditionalFiles => (
            TargetComparisonOutcome::TargetHasAdditionalFiles,
            "The existing target contains every source file and additional files".to_string(),
        ),
        ManifestComparisonKind::Different => (
            TargetComparisonOutcome::SameNameDifferentContent,
            "A same-name active or DISABLED target has different payload content".to_string(),
        ),
    };
    let suggested_separate_name = match outcome {
        TargetComparisonOutcome::AlreadyInstalled => None,
        _ => next_available_name(&parent, &physical_name).ok(),
    };
    Ok(Some(TargetComparison {
        outcome,
        target_path: candidate.to_string_lossy().into_owned(),
        same_files: result.same_files,
        changed_files: result.changed_files,
        missing_files: result.missing_files,
        additional_files: result.additional_files,
        suggested_separate_name,
        reason,
    }))
}

pub(crate) fn can_keep_separate(outcome: TargetComparisonOutcome) -> bool {
    matches!(
        outcome,
        TargetComparisonOutcome::TargetHasAdditionalFiles
            | TargetComparisonOutcome::SameNameDifferentContent
    )
}

fn incomplete_target_comparison(
    parent: &Path,
    physical_name: &str,
    target_path: PathBuf,
    reason: String,
) -> TargetComparison {
    let suggested_separate_name = if target_path.is_dir() {
        next_available_name(parent, physical_name).ok()
    } else {
        None
    };
    TargetComparison {
        outcome: TargetComparisonOutcome::Incomplete,
        target_path: target_path.to_string_lossy().into_owned(),
        same_files: 0,
        changed_files: 0,
        missing_files: 0,
        additional_files: 0,
        suggested_separate_name,
        reason,
    }
}

fn find_target_with_same_identity(parent: &Path, name: &str) -> Result<Option<PathBuf>, AppError> {
    if !parent.exists() {
        return Ok(None);
    }
    if !parent.is_dir() {
        return Err(AppError::Validation(format!(
            "Destination parent is not a folder: {}",
            parent.display()
        )));
    }
    let target_identity =
        crate::modules::workspace::api::domain::normalizer::normalize_display_name(name);
    let entries = std::fs::read_dir(parent)?;
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let entry_name = entry.file_name().to_string_lossy().into_owned();
        if crate::modules::workspace::api::domain::normalizer::normalize_display_name(&entry_name)
            .eq_ignore_ascii_case(&target_identity)
        {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

fn next_available_name(parent: &Path, base_name: &str) -> Result<String, AppError> {
    for sequence in 2..=10_000 {
        let candidate = format!("{base_name} ({sequence})");
        if find_target_with_same_identity(parent, &candidate)?.is_none() {
            return Ok(candidate);
        }
    }
    Err(AppError::Validation(
        "Could not find an available separate folder name".to_string(),
    ))
}
