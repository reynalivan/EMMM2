use super::super::target_manifest_index::TargetManifestIndexState;
use super::super::types::{ConfidenceTier, ImportBatch, ImportBatchStatus};
use super::matching::{
    load_batch_match_lookup_context, refresh_import_item_suggestions_with_context,
};
use crate::modules::ingestion::adapters::sqlite::import_batch;
use crate::shared::errors::AppError;
use sqlx::SqlitePool;
use std::collections::BTreeSet;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ImportLibraryReadiness {
    pub batch_id: String,
    pub items: Vec<
        crate::modules::catalog::api::objects::classification_batch::ObjectClassificationPreviewItem,
    >,
    pub high_count: u32,
    pub medium_count: u32,
    pub review_started: bool,
}

pub async fn preview_import_library_readiness(
    db: &SqlitePool,
    batch_id: &str,
    master_db: &crate::modules::matching::api::deep_matcher::MasterDb,
    ini_filters: &crate::modules::matching::api::deep_matcher::analysis::content::PreparedTokenFilters,
    match_extensions: &[String],
) -> Result<ImportLibraryReadiness, AppError> {
    let batch = import_batch::get_batch(db, batch_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Import batch '{batch_id}'")))?;
    let review_started = import_batch::has_batch_review_started(db, batch_id).await?;
    if review_started {
        return Ok(ImportLibraryReadiness {
            batch_id: batch_id.to_string(),
            items: Vec::new(),
            high_count: 0,
            medium_count: 0,
            review_started: true,
        });
    }
    if matches!(
        batch.status,
        ImportBatchStatus::Draft | ImportBatchStatus::Analyzing
    ) {
        return Err(AppError::Validation(
            "Import source analysis must finish before checking Object Library readiness"
                .to_string(),
        ));
    }

    let relevant_ids = batch
        .items
        .iter()
        .flat_map(|item| item.destination_suggestions.iter())
        .filter(|suggestion| {
            matches!(
                suggestion.confidence_tier,
                ConfidenceTier::High | ConfidenceTier::Medium
            )
        })
        .filter_map(|suggestion| suggestion.object_id.clone())
        .collect::<BTreeSet<_>>();
    if relevant_ids.is_empty() {
        return Ok(ImportLibraryReadiness {
            batch_id: batch_id.to_string(),
            items: Vec::new(),
            high_count: 0,
            medium_count: 0,
            review_started: false,
        });
    }

    let page = crate::modules::catalog::api::sqlite::object::get_filtered_objects(
        db,
        &crate::modules::catalog::api::domain::objects::ObjectFilter {
            game_id: batch.game_id.clone(),
            search_query: None,
            object_type: None,
            meta_filters: None,
            sort_by: None,
            status_filter: None,
            has_updates_only: None,
        },
    )
    .await?;
    let object_ids = page
        .objects
        .into_iter()
        .filter(|object| relevant_ids.contains(&object.id))
        .filter(|object| object.matched_entry_key.is_none())
        .filter(|object| object.matched_source.as_deref() != Some("classification_wizard_custom"))
        .map(|object| object.id)
        .collect::<Vec<_>>();
    if object_ids.is_empty() {
        return Ok(ImportLibraryReadiness {
            batch_id: batch_id.to_string(),
            items: Vec::new(),
            high_count: 0,
            medium_count: 0,
            review_started: false,
        });
    }

    let mut items =
        crate::modules::catalog::api::objects::classification_batch::preview_object_classification_batch(
            db,
            &crate::modules::catalog::api::objects::classification_batch::PreviewObjectClassificationBatchInput {
                game_id: batch.game_id,
                object_ids,
            },
            master_db,
            ini_filters,
            match_extensions,
        )
        .await?;
    items.retain(|item| {
        item.canonical_suggestions
            .first()
            .is_some_and(|suggestion| {
                suggestion.confidence_tier == ConfidenceTier::High
                    || suggestion.confidence_tier == ConfidenceTier::Medium
            })
    });
    items.sort_by(|left, right| {
        right
            .canonical_suggestions
            .first()
            .map(|suggestion| suggestion.confidence_percentage)
            .unwrap_or(0)
            .cmp(
                &left
                    .canonical_suggestions
                    .first()
                    .map(|suggestion| suggestion.confidence_percentage)
                    .unwrap_or(0),
            )
            .then_with(|| left.object_name.cmp(&right.object_name))
    });
    let high_count = items
        .iter()
        .filter(|item| {
            item.canonical_suggestions
                .first()
                .is_some_and(|suggestion| suggestion.confidence_tier == ConfidenceTier::High)
        })
        .count() as u32;
    let medium_count = items.len() as u32 - high_count;
    Ok(ImportLibraryReadiness {
        batch_id: batch_id.to_string(),
        items,
        high_count,
        medium_count,
        review_started: false,
    })
}

pub async fn refresh_import_batch_matches_with_target_index(
    db: &SqlitePool,
    target_manifest_index: &TargetManifestIndexState,
    batch_id: &str,
    master_db: &crate::modules::matching::api::deep_matcher::MasterDb,
    ini_filters: &crate::modules::matching::api::deep_matcher::analysis::content::PreparedTokenFilters,
) -> Result<ImportBatch, AppError> {
    if import_batch::has_batch_review_started(db, batch_id).await? {
        return Err(AppError::Validation(
            "Import matches can only be refreshed before review starts".to_string(),
        ));
    }
    let batch = import_batch::get_batch(db, batch_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Import batch '{batch_id}'")))?;
    let context = load_batch_match_lookup_context(db, &batch.game_id, master_db).await?;
    let mut observed_targets = None;
    let item_ids = batch
        .items
        .iter()
        .filter(|item| item.status.can_refresh_object_suggestions())
        .map(|item| item.id.clone())
        .collect::<Vec<_>>();
    for item_id in item_ids {
        refresh_import_item_suggestions_with_context(
            db,
            target_manifest_index,
            &item_id,
            master_db,
            ini_filters,
            &batch,
            &context,
            &mut observed_targets,
        )
        .await?;
    }
    import_batch::get_batch(db, batch_id).await?.ok_or_else(|| {
        AppError::Internal("Refreshed import batch could not be reloaded".to_string())
    })
}
