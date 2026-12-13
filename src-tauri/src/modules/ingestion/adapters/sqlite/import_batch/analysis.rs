use super::*;

fn should_store_destination(suggestion: &DestinationSuggestion) -> bool {
    suggestion.kind == DestinationKind::SpecificTarget
        || suggestion.confidence_percentage > 0
        || suggestion.object_id.is_none()
}

pub async fn get_stored_inspection(
    db: &SqlitePool,
    item_id: &str,
) -> Result<
    Option<crate::modules::catalog::application::match_engine::types::SourceInspection>,
    sqlx::Error,
> {
    let raw: Option<String> =
        sqlx::query_scalar("SELECT source_inspection FROM import_jobs WHERE id = ?")
            .bind(item_id)
            .fetch_optional(db)
            .await?
            .flatten();
    raw.map(|value| parse_json(&value, "source_inspection"))
        .transpose()
}

pub async fn store_classification(
    db: &SqlitePool,
    input: &crate::modules::ingestion::application::import_batch::types::SetImportItemClassificationInput,
) -> Result<bool, sqlx::Error> {
    let metadata = serde_json::to_string(&input.metadata).map_err(|error| {
        decode_error(format!("could not encode classification metadata: {error}"))
    })?;
    let result = sqlx::query(
        "UPDATE import_jobs
         SET match_category = ?, match_sub_category = ?, classification_metadata = ?,
             canonical_suggestions_json = '[]', destination_suggestions_json = '[]',
             match_entry_key = NULL, match_alias_name = NULL, match_object_id = NULL,
             destination_object_id = NULL, destination_path = NULL, decision = 'pending',
             status = 'awaiting_destination', updated_at = CURRENT_TIMESTAMP
         WHERE id = ? AND status = 'awaiting_category'",
    )
    .bind(input.category.as_str())
    .bind(&input.sub_category)
    .bind(metadata)
    .bind(&input.item_id)
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub(crate) async fn apply_analysis_result(
    db: &SqlitePool,
    item_id: &str,
    analysis: &AnalysisResult,
) -> Result<bool, sqlx::Error> {
    let inspection_json = serde_json::to_string(&analysis.inspection)
        .map_err(|error| decode_error(format!("could not encode source inspection: {error}")))?;
    let fingerprint_json = serde_json::to_string(&analysis.inspection.fingerprint)
        .map_err(|error| decode_error(format!("could not encode source fingerprint: {error}")))?;
    let categories_json = serde_json::to_string(&analysis.category_suggestions)
        .map_err(|error| decode_error(format!("could not encode category suggestions: {error}")))?;
    let metadata_json =
        serde_json::to_string(&analysis.classification_metadata).map_err(|error| {
            decode_error(format!("could not encode classification metadata: {error}"))
        })?;
    let manifest_json = serde_json::to_string(&analysis.payload_manifest)
        .map_err(|error| decode_error(format!("could not encode payload manifest: {error}")))?;
    let canonical_json =
        serde_json::to_string(&analysis.canonical_suggestions).map_err(|error| {
            decode_error(format!("could not encode canonical suggestions: {error}"))
        })?;
    // Every object is scored once during analysis, but a missing entry is
    // semantically a zero-score result in the UI. Persisting those entries
    // duplicates the full object library for every import item.
    let stored_destinations = analysis
        .destination_suggestions
        .iter()
        .filter(|suggestion| should_store_destination(suggestion))
        .collect::<Vec<_>>();
    let destination_json = serde_json::to_string(&stored_destinations).map_err(|error| {
        decode_error(format!("could not encode destination suggestions: {error}"))
    })?;
    let evidence_json = serde_json::to_string(&analysis.evidence)
        .map_err(|error| decode_error(format!("could not encode match evidence: {error}")))?;
    let diagnostics_json = serde_json::to_string(&analysis.diagnostics)
        .map_err(|error| decode_error(format!("could not encode import diagnostics: {error}")))?;
    let review_gate_json = serde_json::to_string(&analysis.review_gate)
        .map_err(|error| decode_error(format!("could not encode review gate: {error}")))?;
    let target_comparison_json = analysis
        .target_comparison
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(|error| decode_error(format!("could not encode target comparison: {error}")))?;
    let identity_match_status = if !analysis.review_gate.is_empty() {
        ImportMatchStatus::NeedsReview
    } else {
        analysis
            .canonical_suggestions
            .first()
            .map(|suggestion| suggestion.match_status)
            .unwrap_or(ImportMatchStatus::NoMatch)
    };
    let default_destination = analysis
        .destination_suggestions
        .first()
        .filter(|suggestion| {
            analysis
                .review_gate
                .allows_high_confidence_destination_default()
                && suggestion.confidence_tier == ConfidenceTier::High
        })
        .and_then(|_| stored_destinations.first().copied());
    let auto_defaulted = default_destination.is_some();
    let (confidence, tier) = analysis
        .canonical_suggestions
        .first()
        .map(|suggestion| {
            (
                f64::from(suggestion.confidence_percentage),
                suggestion.confidence_tier,
            )
        })
        .unwrap_or((0.0, ConfidenceTier::NoMatch));
    let (
        mut decision,
        mut status,
        mut destination_object_id,
        mut destination_path,
        mut canonical_entry_key,
    ) = if let Some(destination) = default_destination {
        let kind = serde_json::to_value(destination.kind)
            .map_err(|error| decode_error(format!("could not encode destination kind: {error}")))?;
        let decision = match kind.as_str() {
            Some("specific_target") => "keep_specific_target",
            Some("existing_object") => "reallocate",
            Some("create_canonical") => "create_canonical",
            _ => "confirm",
        };
        (
            decision,
            "ready",
            destination.object_id.as_deref(),
            Some(destination.target_path.as_str()),
            destination.canonical_entry_key.as_deref(),
        )
    } else if analysis
        .destination_suggestions
        .first()
        .is_some_and(|suggestion| suggestion.confidence_tier == ConfidenceTier::Low)
    {
        ("skip", "skipped", None, None, None)
    } else {
        ("pending", "awaiting_destination", None, None, None)
    };
    if let Some(comparison) = &analysis.target_comparison {
        match comparison.outcome {
            TargetComparisonOutcome::AlreadyInstalled => {
                decision = "skip";
                status = "skipped";
                destination_object_id = None;
                destination_path = None;
                canonical_entry_key = None;
            }
            TargetComparisonOutcome::TargetHasAdditionalFiles
            | TargetComparisonOutcome::SameNameDifferentContent
            | TargetComparisonOutcome::Incomplete => {
                decision = "pending";
                status = "awaiting_destination";
                destination_object_id = None;
                destination_path = None;
                canonical_entry_key = None;
            }
        }
    }
    let mut tx = db.begin().await?;
    let result = sqlx::query(
        "UPDATE import_jobs
             SET source_inspection = ?, source_fingerprint = ?, category_suggestions_json = ?,
                 match_category = ?, match_sub_category = ?, classification_metadata = ?, source_metadata_json = ?,
             payload_manifest_json = ?, canonical_suggestions_json = ?,
             destination_suggestions_json = ?, evidence_json = ?, diagnostics_json = ?,
             review_gate_json = ?, target_comparison_json = ?, content_kind = ?, package_shape = ?,
             match_confidence = ?, confidence_tier = ?, decision = ?,
             identity_match_status = ?, analysis_revision = analysis_revision + 1,
             analysis_ack_revision = CASE WHEN ? THEN analysis_revision + 1 ELSE NULL END,
             match_entry_key = ?, match_alias_name = NULL, match_object_id = ?,
             destination_object_id = ?, destination_path = ?, placed_path = NULL,
             result = NULL, error_msg = NULL, status = ?,
             updated_at = CURRENT_TIMESTAMP
         WHERE id = ? AND status IN ('staged', 'awaiting_category', 'awaiting_destination', 'ready', 'skipped')",
    )
    .bind(inspection_json)
    .bind(fingerprint_json)
    .bind(categories_json)
    .bind(analysis.selected_category.as_str())
    .bind(&analysis.selected_sub_category)
    .bind(metadata_json)
    .bind(serde_json::to_string(&analysis.source_metadata).map_err(|error| {
        decode_error(format!("could not encode source metadata: {error}"))
    })?)
    .bind(manifest_json)
    .bind(canonical_json)
    .bind(destination_json)
    .bind(evidence_json)
    .bind(diagnostics_json)
    .bind(review_gate_json)
    .bind(target_comparison_json)
    .bind(analysis.content_kind.as_str())
    .bind(analysis.package_shape.as_str())
    .bind(confidence)
    .bind(tier.as_str())
    .bind(decision)
    .bind(identity_match_status.as_str())
    .bind(auto_defaulted)
    .bind(canonical_entry_key)
    .bind(destination_object_id)
    .bind(destination_object_id)
    .bind(destination_path)
    .bind(status)
    .bind(item_id)
    .execute(&mut *tx)
    .await?;
    if result.rows_affected() != 1 {
        tx.rollback().await?;
        return Ok(false);
    }
    tx.commit().await?;
    Ok(true)
}

pub async fn store_match_suggestions(
    db: &SqlitePool,
    item_id: &str,
    canonical: &[CanonicalSuggestion],
    destinations: &[DestinationSuggestion],
    evidence: &[MatchEvidence],
    review_gate: &ReviewGate,
) -> Result<bool, sqlx::Error> {
    let canonical_json = serde_json::to_string(canonical).map_err(|error| {
        decode_error(format!("could not encode canonical suggestions: {error}"))
    })?;
    let stored_destinations = destinations
        .iter()
        .filter(|suggestion| should_store_destination(suggestion))
        .collect::<Vec<_>>();
    let destination_json = serde_json::to_string(&stored_destinations).map_err(|error| {
        decode_error(format!("could not encode destination suggestions: {error}"))
    })?;
    let evidence_json = serde_json::to_string(evidence)
        .map_err(|error| decode_error(format!("could not encode match evidence: {error}")))?;
    let review_gate_json = serde_json::to_string(review_gate)
        .map_err(|error| decode_error(format!("could not encode review gate: {error}")))?;
    let identity_match_status = if review_gate.is_empty() {
        canonical
            .first()
            .map(|suggestion| suggestion.match_status)
            .unwrap_or(ImportMatchStatus::NoMatch)
    } else {
        ImportMatchStatus::NeedsReview
    };
    let default_destination = destinations
        .first()
        .filter(|suggestion| {
            review_gate.allows_high_confidence_destination_default()
                && suggestion.confidence_tier == ConfidenceTier::High
        })
        .and_then(|_| stored_destinations.first().copied());
    let (confidence, tier) = canonical
        .first()
        .map(|suggestion| {
            (
                f64::from(suggestion.confidence_percentage),
                suggestion.confidence_tier,
            )
        })
        .unwrap_or((0.0, ConfidenceTier::NoMatch));
    let (decision, status, destination_object_id, destination_path, canonical_entry_key) =
        match default_destination {
            Some(destination) => {
                let decision = match destination.kind {
                    crate::modules::ingestion::application::import_batch::types::DestinationKind::SpecificTarget => "keep_specific_target",
                    crate::modules::ingestion::application::import_batch::types::DestinationKind::ExistingObject => "reallocate",
                    crate::modules::ingestion::application::import_batch::types::DestinationKind::CreateCanonical => "create_canonical",
                };
                (
                    decision,
                    "ready",
                    destination.object_id.as_deref(),
                    Some(destination.target_path.as_str()),
                    destination.canonical_entry_key.as_deref(),
                )
            }
            None if destinations
                .first()
                .is_some_and(|suggestion| suggestion.confidence_tier == ConfidenceTier::Low) =>
            {
                ("skip", "skipped", None, None, None)
            }
            None => ("pending", "awaiting_destination", None, None, None),
        };
    let result = sqlx::query(
        "UPDATE import_jobs
         SET canonical_suggestions_json = ?, destination_suggestions_json = ?, evidence_json = ?,
             review_gate_json = ?, match_confidence = ?, confidence_tier = ?, decision = ?,
             identity_match_status = ?, analysis_revision = analysis_revision + 1,
             analysis_ack_revision = CASE WHEN ? THEN analysis_revision + 1 ELSE NULL END,
             match_entry_key = ?, match_alias_name = NULL,
             match_object_id = ?, destination_object_id = ?, destination_path = ?, placed_path = NULL,
             result = NULL, error_msg = NULL, status = ?, updated_at = CURRENT_TIMESTAMP
         WHERE id = ? AND status IN ('awaiting_destination', 'ready', 'skipped')",
    )
    .bind(canonical_json)
    .bind(destination_json)
    .bind(evidence_json)
    .bind(review_gate_json)
    .bind(confidence)
    .bind(tier.as_str())
    .bind(decision)
    .bind(identity_match_status.as_str())
    .bind(default_destination.is_some())
    .bind(canonical_entry_key)
    .bind(destination_object_id)
    .bind(destination_object_id)
    .bind(destination_path)
    .bind(status)
    .bind(item_id)
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

