mod matching;
mod readiness;
mod target_inspection;
#[cfg(test)]
mod tests;
mod validation;

pub use matching::refresh_import_item_suggestions_with_target_index;
use matching::without_target_comparison_reasons;
pub(crate) use matching::{
    build_match_suggestions_with_context, load_batch_match_lookup_context, review_gate_for,
};

pub use readiness::{
    preview_import_library_readiness, refresh_import_batch_matches_with_target_index,
    ImportLibraryReadiness,
};

pub(crate) use target_inspection::can_keep_separate;
pub(crate) use target_inspection::inspect_existing_target_with_context;

use validation::{normalized_optional, prepare_import_batch};

use super::placement::resolve_existing_object_directory;
use super::target_manifest_index::TargetManifestIndexState;
use super::types::{
    ConfidenceTier, CreateImportBatchInput, ImportBatch, ImportContentKind, ImportDecision,
    ImportItem, RenameImportItemInput, SetImportBatchDecisionsInput,
    SetImportItemClassificationInput, SetImportItemDecisionInput,
};
use crate::modules::ingestion::adapters::sqlite::import_batch;
use crate::shared::errors::AppError;
use sqlx::SqlitePool;
use std::path::Path;

pub async fn create_import_batch(
    db: &SqlitePool,
    input: CreateImportBatchInput,
) -> Result<ImportBatch, AppError> {
    let (batch, items) = prepare_import_batch(db, input, false).await?;
    let batch_id = batch.id.clone();
    import_batch::create_batch(db, &batch, &items).await?;
    reload_created_batch(db, &batch_id).await
}

pub async fn create_mod_inbox_import_batch(
    db: &SqlitePool,
    input: CreateImportBatchInput,
) -> Result<ImportBatch, AppError> {
    let (batch, items) = prepare_import_batch(db, input, true).await?;
    let batch_id = batch.id.clone();
    if let Some(conflict) =
        import_batch::create_mod_inbox_batch_if_sources_available(db, &batch, &items).await?
    {
        return Err(AppError::Validation(format!(
            "Mod Inbox source '{}' already belongs to active batch '{}'",
            conflict.source_path, conflict.batch_id
        )));
    }
    reload_created_batch(db, &batch_id).await
}

async fn reload_created_batch(db: &SqlitePool, batch_id: &str) -> Result<ImportBatch, AppError> {
    import_batch::get_batch(db, batch_id)
        .await?
        .ok_or_else(|| AppError::Internal("Created import batch could not be reloaded".to_string()))
}

pub async fn set_import_item_classification(
    db: &SqlitePool,
    mut input: SetImportItemClassificationInput,
) -> Result<ImportItem, AppError> {
    if !input.metadata.is_object() {
        return Err(AppError::Validation(
            "classification metadata must be a JSON object".to_string(),
        ));
    }
    input.sub_category = normalized_optional(input.sub_category);
    if !import_batch::store_classification(db, &input).await? {
        return Err(AppError::Validation(format!(
            "Import item '{}' must be in awaiting_category state",
            input.item_id
        )));
    }
    require_item(db, &input.item_id).await
}

pub async fn rename_import_item_plan(
    db: &SqlitePool,
    mut input: RenameImportItemInput,
) -> Result<ImportItem, AppError> {
    input.planned_name = crate::modules::library::api::mods::core_ops::standardize_prefix(
        input.planned_name.trim(),
        false,
    );
    crate::modules::library::api::mods::core_ops::validate_folder_name_component(
        &input.planned_name,
    )?;
    if !import_batch::rename_planned_item(db, &input.item_id, &input.planned_name).await? {
        return Err(AppError::Validation(format!(
            "Import item '{}' can no longer be renamed",
            input.item_id
        )));
    }
    require_item(db, &input.item_id).await
}

#[cfg(test)]
pub async fn set_import_item_decision(
    db: &SqlitePool,
    input: SetImportItemDecisionInput,
) -> Result<ImportItem, AppError> {
    let target_manifest_index = TargetManifestIndexState::new();
    set_import_item_decision_with_target_index(db, &target_manifest_index, input).await
}

pub async fn set_import_item_decision_with_target_index(
    db: &SqlitePool,
    target_manifest_index: &TargetManifestIndexState,
    input: SetImportItemDecisionInput,
) -> Result<ImportItem, AppError> {
    let item = require_item(db, &input.item_id).await?;
    let batch = import_batch::get_batch(db, &item.batch_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Import batch '{}'", item.batch_id)))?;
    let mut mods_root = None;
    let mut observed_targets = None;
    apply_validated_item_decision_with_context(
        db,
        target_manifest_index,
        &batch,
        &item,
        &mut mods_root,
        &mut observed_targets,
        input,
    )
    .await?;
    require_item(db, &item.id).await
}

pub async fn set_import_batch_decisions_with_target_index(
    db: &SqlitePool,
    target_manifest_index: &TargetManifestIndexState,
    input: SetImportBatchDecisionsInput,
) -> Result<ImportBatch, AppError> {
    if input.decisions.is_empty() {
        return import_batch::get_batch(db, &input.batch_id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("Import batch '{}'", input.batch_id)));
    }
    let mut seen_ids = std::collections::BTreeSet::new();
    for decision in &input.decisions {
        if !seen_ids.insert(decision.item_id.as_str()) {
            return Err(AppError::Validation(
                "Duplicate import item IDs in batch decisions".to_string(),
            ));
        }
    }
    let batch = import_batch::get_batch(db, &input.batch_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Import batch '{}'", input.batch_id)))?;
    let items_by_id = batch
        .items
        .iter()
        .map(|item| (item.id.as_str(), item))
        .collect::<std::collections::HashMap<_, _>>();
    let mut mods_root = None;
    let mut observed_targets = None;
    for decision in input.decisions {
        let item = items_by_id.get(decision.item_id.as_str()).ok_or_else(|| {
            AppError::NotFound(format!(
                "Import item '{}' in batch '{}'",
                decision.item_id, input.batch_id
            ))
        })?;
        apply_validated_item_decision_with_context(
            db,
            target_manifest_index,
            &batch,
            item,
            &mut mods_root,
            &mut observed_targets,
            decision,
        )
        .await?;
    }
    import_batch::get_batch(db, &input.batch_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Import batch '{}'", input.batch_id)))
}

async fn apply_validated_item_decision_with_context(
    db: &SqlitePool,
    target_manifest_index: &TargetManifestIndexState,
    batch: &ImportBatch,
    item: &ImportItem,
    cached_mods_root: &mut Option<String>,
    observed_targets: &mut Option<super::target_manifest_index::ObservedModRootsSnapshot>,
    mut input: SetImportItemDecisionInput,
) -> Result<(), AppError> {
    if input.decision == ImportDecision::Pending {
        return Err(AppError::Validation(
            "A pending import decision cannot be committed".to_string(),
        ));
    }
    if input.decision != ImportDecision::Skip
        && matches!(
            item.content_kind,
            ImportContentKind::Patch | ImportContentKind::ForeignGame
        )
    {
        return Err(AppError::Validation(
            "Patch and foreign-game packages require review and cannot be committed by Mod Inbox"
                .to_string(),
        ));
    }
    if item.content_kind == ImportContentKind::Utility
        && !matches!(
            input.decision,
            ImportDecision::Skip
                | ImportDecision::Reallocate
                | ImportDecision::KeepSpecificTarget
                | ImportDecision::KeepSeparate
        )
    {
        return Err(AppError::Validation(
            "Utility packages require an explicit existing destination".to_string(),
        ));
    }
    if input.decision == ImportDecision::Skip {
        input.destination_object_id = None;
        input.destination_path = None;
        input.canonical_entry_key = None;
        input.matched_alias = None;
    } else if matches!(
        input.decision,
        ImportDecision::Reallocate
            | ImportDecision::KeepSpecificTarget
            | ImportDecision::KeepSeparate
    ) {
        let object_id = input.destination_object_id.as_deref().ok_or_else(|| {
            AppError::Validation("Manual target decisions require an existing object".to_string())
        })?;
        if input.decision == ImportDecision::KeepSpecificTarget
            && batch.target_object_id.as_deref() != Some(object_id)
        {
            return Err(AppError::Validation(
                "Keep-specific-target can only select the batch's original target".to_string(),
            ));
        }
        input.canonical_entry_key = None;
        input.matched_alias = None;
    } else {
        let selected = if let Some(object_id) = input.destination_object_id.as_deref() {
            if input.decision == ImportDecision::CreateCanonical {
                return Err(AppError::Validation(
                    "Create-canonical cannot select an existing object".to_string(),
                ));
            }
            item.destination_suggestions
                .iter()
                .find(|suggestion| suggestion.object_id.as_deref() == Some(object_id))
        } else {
            if input.decision != ImportDecision::CreateCanonical {
                return Err(AppError::Validation(
                    "Existing destinations require an object id".to_string(),
                ));
            }
            item.destination_suggestions.iter().find(|suggestion| {
                suggestion.kind == super::types::DestinationKind::CreateCanonical
                    && suggestion.object_id.is_none()
                    && input
                        .canonical_entry_key
                        .as_ref()
                        .is_some_and(|key| suggestion.canonical_entry_key.as_ref() == Some(key))
            })
        };
        let Some(selected) = selected else {
            return Err(AppError::Validation(
                "Selected destination is not part of the latest backend suggestions".to_string(),
            ));
        };
        if input
            .canonical_entry_key
            .as_ref()
            .is_some_and(|key| selected.canonical_entry_key.as_ref() != Some(key))
        {
            return Err(AppError::Validation(
                "Selected object and canonical entry disagree".to_string(),
            ));
        }
        input.destination_object_id = selected.object_id.clone();
        input.destination_path = Some(selected.target_path.clone());
        input.canonical_entry_key = selected.canonical_entry_key.clone();
    }
    if input.decision != ImportDecision::Skip {
        let mods_root = match cached_mods_root {
            Some(root) => root.as_str(),
            None => {
                let loaded =
                    crate::modules::games::api::sqlite::game::get_mod_path(db, &batch.game_id)
                        .await?
                        .ok_or_else(|| {
                            AppError::Validation("Game has no configured mods path".to_string())
                        })?;
                cached_mods_root.insert(loaded).as_str()
            }
        };
        if let Some(object_id) = input.destination_object_id.as_deref() {
            input.destination_path = Some(
                resolve_existing_object_directory(
                    db,
                    &batch.game_id,
                    object_id,
                    Path::new(mods_root),
                )
                .await?
                .to_string_lossy()
                .into_owned(),
            );
        }
        if let Some(comparison) = inspect_existing_target_with_context(
            db,
            target_manifest_index,
            item,
            &input,
            None,
            Some(batch),
            Some(mods_root),
            observed_targets,
        )
        .await?
        {
            let review_gate = review_gate_for(item, None, Some(&comparison));
            if !import_batch::apply_target_comparison(db, &item.id, &comparison, &review_gate)
                .await?
            {
                return Err(AppError::Validation(format!(
                    "Import item '{}' changed while target comparison was running",
                    item.id
                )));
            }
            if input.decision == ImportDecision::KeepSeparate
                && can_keep_separate(comparison.outcome)
            {
                let Some(planned_name) = comparison.suggested_separate_name.as_deref() else {
                    return Ok(());
                };
                let clean_gate = without_target_comparison_reasons(&item.review_gate);
                if !import_batch::store_keep_separate_decision(
                    db,
                    &input,
                    planned_name,
                    item.confidence_percentage,
                    item.confidence_tier,
                    &clean_gate,
                )
                .await?
                {
                    return Err(AppError::Validation(format!(
                        "Import item '{}' is not awaiting a destination decision",
                        input.item_id
                    )));
                }
            }
            return Ok(());
        }
    }
    if input.decision == ImportDecision::KeepSeparate {
        return Err(AppError::Validation(
            "Keep separately requires a same-name content conflict".to_string(),
        ));
    }
    let (confidence, tier) = if input.decision == ImportDecision::Skip {
        (0, ConfidenceTier::NoMatch)
    } else {
        (item.confidence_percentage, item.confidence_tier)
    };
    let review_gate = without_target_comparison_reasons(&item.review_gate);
    if !import_batch::store_decision(db, &input, confidence, tier, &review_gate).await? {
        return Err(AppError::Validation(format!(
            "Import item '{}' is not awaiting a destination decision",
            input.item_id
        )));
    }
    Ok(())
}

pub(super) async fn require_item(db: &SqlitePool, item_id: &str) -> Result<ImportItem, AppError> {
    import_batch::get_item(db, item_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Import item '{item_id}'")))
}
