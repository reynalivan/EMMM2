use super::super::target_manifest_index::{ObservedModRootsSnapshot, TargetManifestIndexState};
use super::super::types::{
    CanonicalSuggestion, ConfidenceTier, DestinationSuggestion, ImportBatch, ImportContentKind,
    ImportDecision, ImportItem, ImportMatchStatus, ImportPackageShape, MatchEvidence, ReviewGate,
    ReviewReasonCode, SetImportItemDecisionInput, StableCategory, TargetComparison,
    TargetComparisonOutcome,
};
use super::require_item;
use super::target_inspection::inspect_existing_target_with_context;
use crate::modules::ingestion::adapters::sqlite::import_batch;
use crate::shared::errors::AppError;
use sqlx::SqlitePool;
use std::path::{Path, PathBuf};
use std::str::FromStr;

pub(crate) struct BatchMatchLookupContext {
    pub mods_root: String,
    pub existing: Vec<crate::modules::catalog::api::match_engine::destination::ExistingDestination>,
    pub canonical_catalog:
        crate::modules::catalog::api::match_engine::canonical_match::CanonicalMatchCatalog,
    pub learned_hashes: std::collections::HashMap<String, Vec<String>>,
}

pub(crate) struct MatchSuggestions {
    pub canonical: Vec<CanonicalSuggestion>,
    pub destinations: Vec<DestinationSuggestion>,
    pub evidence: Vec<MatchEvidence>,
}

pub async fn refresh_import_item_suggestions_with_target_index(
    db: &SqlitePool,
    target_manifest_index: &TargetManifestIndexState,
    item_id: &str,
    master_db: &crate::modules::matching::api::deep_matcher::MasterDb,
    ini_filters: &crate::modules::matching::api::deep_matcher::analysis::content::PreparedTokenFilters,
) -> Result<ImportItem, AppError> {
    let item = require_item(db, item_id).await?;
    let batch = import_batch::get_batch(db, &item.batch_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Import batch '{}'", item.batch_id)))?;
    let context = load_batch_match_lookup_context(db, &batch.game_id, master_db).await?;
    let mut observed_targets = None;
    refresh_import_item_suggestions_with_context(
        db,
        target_manifest_index,
        item_id,
        master_db,
        ini_filters,
        &batch,
        &context,
        &mut observed_targets,
    )
    .await
}

pub(crate) async fn load_batch_match_lookup_context(
    db: &SqlitePool,
    game_id: &str,
    master_db: &crate::modules::matching::api::deep_matcher::MasterDb,
) -> Result<BatchMatchLookupContext, AppError> {
    let mods_root = crate::modules::games::api::sqlite::game::get_mod_path(db, game_id)
        .await?
        .ok_or_else(|| AppError::Validation("Game has no configured mods path".to_string()))?;
    let descriptors =
        crate::modules::catalog::api::sqlite::object::get_runtime_descriptors(db, game_id).await?;
    let existing = descriptors
        .into_iter()
        .map(|object| {
            let category =
                StableCategory::from_str(&object.object_type).unwrap_or(StableCategory::Other);
            let folder_name = Path::new(&object.folder_path)
                .file_name()
                .map(|value| value.to_string_lossy().into_owned())
                .unwrap_or_else(|| object.name.clone());
            let aliases = object.matched_alias_name.into_iter().collect();
            crate::modules::catalog::api::match_engine::destination::ExistingDestination {
                object_id: object.id,
                name: object.name,
                folder_name,
                folder_path: object.folder_path,
                canonical_entry_key: object.matched_entry_key,
                aliases,
                category,
            }
        })
        .collect::<Vec<_>>();
    let learned_hashes =
        crate::modules::matching::api::sqlite::learned_hashes::load_learned_hash_map(db, game_id)
            .await
            .unwrap_or_else(|error| {
                log::warn!("Failed to load learned hashes for game '{game_id}': {error}");
                std::collections::HashMap::new()
            });
    Ok(BatchMatchLookupContext {
        mods_root,
        existing,
        canonical_catalog:
            crate::modules::catalog::api::match_engine::canonical_match::CanonicalMatchCatalog::from_master_db(
                master_db,
            ),
        learned_hashes,
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn refresh_import_item_suggestions_with_context(
    db: &SqlitePool,
    target_manifest_index: &TargetManifestIndexState,
    item_id: &str,
    master_db: &crate::modules::matching::api::deep_matcher::MasterDb,
    ini_filters: &crate::modules::matching::api::deep_matcher::analysis::content::PreparedTokenFilters,
    batch: &ImportBatch,
    context: &BatchMatchLookupContext,
    observed_targets: &mut Option<ObservedModRootsSnapshot>,
) -> Result<ImportItem, AppError> {
    let item = require_item(db, item_id).await?;
    if !item.status.can_refresh_object_suggestions() {
        return Err(AppError::Validation(format!(
            "Import item '{item_id}' must have a category decision before object matching"
        )));
    }
    let category = item.match_category.ok_or_else(|| {
        AppError::Validation(format!(
            "Import item '{item_id}' has no confirmed stable category"
        ))
    })?;
    let inspection = import_batch::get_stored_inspection(db, item_id)
        .await?
        .ok_or_else(|| {
            AppError::Validation(format!("Import item '{item_id}' has no source inspection"))
        })?;
    let source_path = PathBuf::from(&inspection.source_path);
    let content = tokio::task::spawn_blocking(move || {
        crate::modules::workspace::api::scanner::core::walker::scan_folder_content(&source_path, 3)
    })
    .await
    .map_err(|error| AppError::Io(format!("Folder content scan failed: {error}")))?;
    let mut signal_cache =
        crate::modules::matching::api::deep_matcher::state::signal_cache::SignalCache::new();
    if !context.learned_hashes.is_empty() {
        signal_cache.set_learned_hashes(context.learned_hashes.clone());
    }
    let suggestions = build_match_suggestions_with_context(
        &item,
        batch,
        &inspection,
        category,
        &item.classification_metadata,
        item.content_kind,
        master_db,
        ini_filters,
        &content,
        &mut signal_cache,
        context,
    )?;
    if !import_batch::store_match_suggestions(
        db,
        item_id,
        &suggestions.canonical,
        &suggestions.destinations,
        &suggestions.evidence,
        &review_gate_for(&item, Some(&suggestions.canonical), None),
    )
    .await?
    {
        return Err(AppError::Validation(format!(
            "Import item '{item_id}' changed while suggestions were refreshed"
        )));
    }
    let refreshed = require_item(db, item_id).await?;
    if let Some(suggestion) = refreshed.destination_suggestions.first() {
        let input = SetImportItemDecisionInput {
            item_id: refreshed.id.clone(),
            decision: ImportDecision::Confirm,
            destination_object_id: suggestion.object_id.clone(),
            destination_path: Some(suggestion.target_path.clone()),
            canonical_entry_key: suggestion.canonical_entry_key.clone(),
            matched_alias: None,
        };
        if let Some(comparison) = inspect_existing_target_with_context(
            db,
            target_manifest_index,
            &refreshed,
            &input,
            None,
            Some(batch),
            Some(context.mods_root.as_str()),
            observed_targets,
        )
        .await?
        {
            let review_gate = review_gate_for(&refreshed, None, Some(&comparison));
            if !import_batch::apply_target_comparison(db, &refreshed.id, &comparison, &review_gate)
                .await?
            {
                return Err(AppError::Validation(format!(
                    "Import item '{item_id}' changed while target comparison was running"
                )));
            }
        }
    }
    require_item(db, item_id).await
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_match_suggestions_with_context(
    item: &ImportItem,
    batch: &ImportBatch,
    inspection: &crate::modules::catalog::api::match_engine::types::SourceInspection,
    category: StableCategory,
    classification_metadata: &serde_json::Value,
    content_kind: ImportContentKind,
    master_db: &crate::modules::matching::api::deep_matcher::MasterDb,
    ini_filters: &crate::modules::matching::api::deep_matcher::analysis::content::PreparedTokenFilters,
    content: &crate::modules::workspace::api::scanner::core::walker::FolderContent,
    signal_cache: &mut crate::modules::matching::api::deep_matcher::state::signal_cache::SignalCache,
    context: &BatchMatchLookupContext,
) -> Result<MatchSuggestions, AppError> {
    let gb_metadata = super::super::gamebanana::extract_gamebanana_result(&item.source_metadata);
    let mut canonical = context.canonical_catalog.match_for_category_with_metadata(
        Path::new(&inspection.source_path),
        &item.planned_name,
        category,
        ini_filters,
        content,
        gb_metadata.as_ref(),
        signal_cache,
    );
    rerank_with_metadata(&mut canonical, classification_metadata, master_db);
    let specific_target = batch.target_object_id.as_ref().and_then(|id| {
        context
            .existing
            .iter()
            .find(|target| &target.object_id == id)
    });
    let canonical_identity = canonical.first().and_then(|suggestion| {
        master_db
            .find_canonical_by_key(&suggestion.entry_key)
            .map(
                |entry| crate::modules::catalog::api::match_engine::types::CanonicalIdentity {
                    entry_key: suggestion.entry_key.clone(),
                    name: entry.name.clone(),
                    entry_kind: entry.entry_kind,
                },
            )
    });
    let destinations = if matches!(
        content_kind,
        ImportContentKind::Utility | ImportContentKind::Patch | ImportContentKind::ForeignGame
    ) {
        Vec::new()
    } else {
        crate::modules::catalog::api::match_engine::destination::resolve_all_destination_candidates(
            crate::modules::catalog::api::match_engine::destination::DestinationContext {
                source_name: &item.planned_name,
                category,
                specific_target,
                existing: &context.existing,
                canonical: canonical_identity.as_ref(),
                mods_root: &context.mods_root,
                enforce_category: category != StableCategory::Other,
            },
        )
    };
    let evidence = canonical
        .first()
        .map(|suggestion| suggestion.evidence.clone())
        .unwrap_or_else(|| inspection.evidence.clone());
    Ok(MatchSuggestions {
        canonical,
        destinations,
        evidence,
    })
}

pub(crate) fn review_gate_for(
    item: &ImportItem,
    canonical: Option<&[CanonicalSuggestion]>,
    target_comparison: Option<&TargetComparison>,
) -> ReviewGate {
    let mut gate = canonical.map_or_else(
        || without_target_comparison_reasons(&item.review_gate),
        |_| ReviewGate::default(),
    );
    if let Some(canonical) = canonical {
        match canonical.first().map(|suggestion| suggestion.match_status) {
            Some(ImportMatchStatus::AutoMatched) => {}
            Some(ImportMatchStatus::NeedsReview) => {
                gate.add(ReviewReasonCode::IdentityNeedsConfirmation, None);
            }
            Some(ImportMatchStatus::NoMatch) | None => {
                gate.add(ReviewReasonCode::IdentityNoMatch, None);
            }
        }
        if item.package_shape == ImportPackageShape::Bundle {
            gate.add(ReviewReasonCode::PackageBundle, None);
        }
        for diagnostic in &item.diagnostics {
            gate.add(
                ReviewReasonCode::IncompleteInspection,
                Some(diagnostic.code.clone()),
            );
        }
        match item.content_kind {
            ImportContentKind::Utility => {
                gate.add(ReviewReasonCode::UtilityRequiresDestination, None);
            }
            ImportContentKind::Patch => {
                gate.add(ReviewReasonCode::PatchRequiresReview, None);
            }
            ImportContentKind::ForeignGame => {
                gate.add(ReviewReasonCode::ForeignGamePackage, None);
            }
            ImportContentKind::Skin | ImportContentKind::Unknown => {}
        }
    }
    if let Some(comparison) = target_comparison {
        match comparison.outcome {
            TargetComparisonOutcome::AlreadyInstalled => {}
            TargetComparisonOutcome::TargetHasAdditionalFiles => {
                gate.add(ReviewReasonCode::TargetHasAdditionalFiles, None);
            }
            TargetComparisonOutcome::SameNameDifferentContent => {
                gate.add(ReviewReasonCode::TargetNameConflict, None);
            }
            TargetComparisonOutcome::Incomplete => {
                gate.add(ReviewReasonCode::TargetComparisonIncomplete, None);
            }
        }
    }
    gate
}

pub(super) fn without_target_comparison_reasons(review_gate: &ReviewGate) -> ReviewGate {
    let mut next = review_gate.clone();
    next.reasons.retain(|reason| {
        !matches!(
            reason.code,
            ReviewReasonCode::TargetHasAdditionalFiles
                | ReviewReasonCode::TargetNameConflict
                | ReviewReasonCode::TargetComparisonIncomplete
        )
    });
    next
}

fn rerank_with_metadata(
    suggestions: &mut [CanonicalSuggestion],
    user_metadata: &serde_json::Value,
    master_db: &crate::modules::matching::api::deep_matcher::MasterDb,
) {
    let Some(user_fields) = user_metadata.as_object() else {
        return;
    };
    if user_fields.is_empty() {
        return;
    }
    for suggestion in suggestions.iter_mut() {
        let Some(entry) = master_db.find_canonical_by_key(&suggestion.entry_key) else {
            continue;
        };
        let Some(db_fields) = entry
            .metadata
            .as_ref()
            .and_then(serde_json::Value::as_object)
        else {
            continue;
        };
        let delta = user_fields.iter().fold(0_i16, |delta, (key, user_value)| {
            let Some(db_value) = db_fields.get(key) else {
                return delta;
            };
            if json_values_match(db_value, user_value) {
                delta + 5
            } else {
                delta - 5
            }
        });
        suggestion.confidence_percentage =
            (i16::from(suggestion.confidence_percentage) + delta).clamp(0, 100) as u8;
        suggestion.confidence_tier =
            ConfidenceTier::from_percentage(suggestion.confidence_percentage);
    }
    suggestions.sort_by(|left, right| {
        right
            .confidence_percentage
            .cmp(&left.confidence_percentage)
            .then_with(|| left.name.cmp(&right.name))
    });
    if let Some(top) = suggestions.first().map(|s| s.confidence_percentage) {
        let second = suggestions
            .get(1)
            .map_or(0, |candidate| candidate.confidence_percentage);
        let gap = top.saturating_sub(second);
        if let Some(first) = suggestions.first_mut() {
            if first.match_status != ImportMatchStatus::NoMatch {
                if top >= 85 && gap >= 15 {
                    first.match_status = ImportMatchStatus::AutoMatched;
                } else if first.match_status == ImportMatchStatus::AutoMatched
                    && (top < 70 || gap < 10)
                {
                    first.match_status = ImportMatchStatus::NeedsReview;
                }
            }
        }
    }
}

fn json_values_match(left: &serde_json::Value, right: &serde_json::Value) -> bool {
    match (left, right) {
        (serde_json::Value::String(a), serde_json::Value::String(b)) => {
            a.trim().eq_ignore_ascii_case(b.trim())
        }
        _ => left == right,
    }
}

#[cfg(test)]
mod metadata_rerank_tests {
    use super::rerank_with_metadata;
    use crate::modules::ingestion::application::import_batch::types::{
        CanonicalSuggestion, ConfidenceTier, ImportMatchStatus,
    };
    use crate::modules::matching::api::deep_matcher::{DbEntry, MasterDb};

    #[test]
    fn rerank_matches_metadata_case_insensitively_and_updates_status() {
        let db = MasterDb::new(vec![
            DbEntry {
                name: "Ayaka".to_string(),
                aliases: vec![],
                object_type: "Character".to_string(),
                entry_kind: Default::default(),
                custom_skins: vec![],
                thumbnail_path: None,
                metadata: Some(serde_json::json!({ "element": "Cryo" })),
                hash_db: Default::default(),
                runtime_targets: vec![],
            },
            DbEntry {
                name: "Hu Tao".to_string(),
                aliases: vec![],
                object_type: "Character".to_string(),
                entry_kind: Default::default(),
                custom_skins: vec![],
                thumbnail_path: None,
                metadata: Some(serde_json::json!({ "element": "Pyro" })),
                hash_db: Default::default(),
                runtime_targets: vec![],
            },
        ]);
        let mut suggestions = vec![
            CanonicalSuggestion {
                entry_key: "ayaka".to_string(),
                name: "Ayaka".to_string(),
                matched_alias: None,
                confidence_percentage: 82,
                confidence_tier: ConfidenceTier::High,
                match_status: ImportMatchStatus::NeedsReview,
                evidence: vec![],
            },
            CanonicalSuggestion {
                entry_key: "hu tao".to_string(),
                name: "Hu Tao".to_string(),
                matched_alias: None,
                confidence_percentage: 74,
                confidence_tier: ConfidenceTier::Medium,
                match_status: ImportMatchStatus::NeedsReview,
                evidence: vec![],
            },
        ];

        rerank_with_metadata(
            &mut suggestions,
            &serde_json::json!({ "element": "cryo" }),
            &db,
        );
        assert_eq!(suggestions[0].name, "Ayaka");
        assert_eq!(suggestions[0].confidence_percentage, 87);
        assert_eq!(suggestions[0].match_status, ImportMatchStatus::AutoMatched);
    }
}
