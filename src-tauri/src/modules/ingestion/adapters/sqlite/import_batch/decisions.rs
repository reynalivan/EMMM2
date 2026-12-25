use super::*;

pub async fn rename_planned_item(
    db: &SqlitePool,
    item_id: &str,
    planned_name: &str,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE import_jobs
         SET planned_name = ?, canonical_suggestions_json = '[]', destination_suggestions_json = '[]',
             match_confidence = 0, confidence_tier = 'no_match', identity_match_status = 'needs_review',
             decision = 'pending', analysis_revision = analysis_revision + 1,
             analysis_ack_revision = NULL, target_comparison_json = NULL,
             review_gate_json = '{\"reasons\":[]}',
             match_entry_key = NULL, match_alias_name = NULL, destination_object_id = NULL,
             match_object_id = NULL, destination_path = NULL, placed_path = NULL,
             status = CASE WHEN match_category IS NULL THEN 'awaiting_category' ELSE 'awaiting_destination' END,
             updated_at = CURRENT_TIMESTAMP
         WHERE id = ? AND status IN ('discovered', 'staged', 'awaiting_category',
                                      'awaiting_destination', 'ready', 'skipped', 'failed')",
    )
    .bind(planned_name)
    .bind(item_id)
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn store_decision(
    db: &SqlitePool,
    input: &crate::modules::ingestion::application::import_batch::types::SetImportItemDecisionInput,
    confidence: u8,
    tier: ConfidenceTier,
    review_gate: &ReviewGate,
) -> Result<bool, sqlx::Error> {
    let next_status = if input.decision == ImportDecision::Skip {
        ImportItemStatus::Skipped
    } else {
        ImportItemStatus::Ready
    };
    let is_skip = input.decision == ImportDecision::Skip;
    let review_gate_json = serde_json::to_string(review_gate)
        .map_err(|error| decode_error(format!("could not encode review gate: {error}")))?;
    let result = sqlx::query(
        "UPDATE import_jobs
         SET decision = ?, destination_object_id = ?, match_object_id = ?, destination_path = ?,
             match_entry_key = ?, match_alias_name = ?, match_confidence = ?, confidence_tier = ?,
             target_comparison_json = NULL, review_gate_json = ?,
             error_msg = CASE WHEN ? THEN NULL ELSE error_msg END,
             result = CASE
                 WHEN ? THEN NULL
                 WHEN result = 'target_conflict' THEN NULL
                 ELSE result
             END,
             analysis_ack_revision = analysis_revision,
             status = ?, updated_at = CURRENT_TIMESTAMP
         WHERE id = ?
           AND (
             status IN ('awaiting_destination', 'ready', 'skipped')
             OR (? AND status IN ('discovered', 'staged', 'awaiting_category', 'failed'))
           )",
    )
    .bind(input.decision.as_str())
    .bind(&input.destination_object_id)
    .bind(&input.destination_object_id)
    .bind(&input.destination_path)
    .bind(&input.canonical_entry_key)
    .bind(&input.matched_alias)
    .bind(f64::from(confidence))
    .bind(tier.as_str())
    .bind(review_gate_json)
    .bind(is_skip)
    .bind(is_skip)
    .bind(next_status.as_str())
    .bind(&input.item_id)
    .bind(is_skip)
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn store_archive_hash(
    db: &SqlitePool,
    item_id: &str,
    archive_sha256: &str,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE import_jobs SET archive_sha256 = ?, updated_at = CURRENT_TIMESTAMP
         WHERE id = ? AND status IN ('discovered', 'staged', 'awaiting_destination', 'ready', 'skipped')",
    )
    .bind(archive_sha256)
    .bind(item_id)
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn mark_archive_duplicate(
    db: &SqlitePool,
    item_id: &str,
    representative_item_id: &str,
    archive_sha256: &str,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE import_jobs
         SET archive_sha256 = ?, duplicate_of_item_id = ?, decision = 'skip', status = 'skipped',
             result = 'duplicate_archive', error_msg = NULL, updated_at = CURRENT_TIMESTAMP
         WHERE id = ? AND status = 'discovered'",
    )
    .bind(archive_sha256)
    .bind(representative_item_id)
    .bind(item_id)
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

#[cfg(test)]
pub async fn store_payload_manifest(
    db: &SqlitePool,
    item_id: &str,
    manifest: &crate::modules::ingestion::application::import_batch::payload_manifest::PayloadManifest,
) -> Result<bool, sqlx::Error> {
    let raw = serde_json::to_string(manifest)
        .map_err(|error| decode_error(format!("could not encode payload manifest: {error}")))?;
    let result = sqlx::query(
        "UPDATE import_jobs
         SET payload_manifest_json = ?, target_comparison_json = NULL,
             analysis_revision = analysis_revision + 1, analysis_ack_revision = NULL,
             updated_at = CURRENT_TIMESTAMP
         WHERE id = ? AND status IN ('staged', 'awaiting_destination', 'ready', 'skipped')",
    )
    .bind(raw)
    .bind(item_id)
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn append_item_diagnostic(
    db: &SqlitePool,
    item_id: &str,
    diagnostic: &ImportDiagnostic,
) -> Result<bool, sqlx::Error> {
    let Some(existing) = sqlx::query(
        "SELECT diagnostics_json, review_gate_json FROM import_jobs
         WHERE id = ? AND status IN ('staged', 'awaiting_category', 'awaiting_destination', 'ready')",
    )
    .bind(item_id)
    .fetch_optional(db)
    .await?
    else {
        return Ok(false);
    };
    let existing_diagnostics: String = existing.try_get("diagnostics_json")?;
    let existing_review_gate: String = existing.try_get("review_gate_json")?;
    let mut diagnostics: Vec<ImportDiagnostic> =
        parse_json(&existing_diagnostics, "diagnostics_json")?;
    if diagnostics.iter().any(|current| {
        current.code == diagnostic.code
            && current.stage == diagnostic.stage
            && current.member_path == diagnostic.member_path
    }) {
        return Ok(true);
    }
    diagnostics.push(diagnostic.clone());
    let raw = serde_json::to_string(&diagnostics)
        .map_err(|error| decode_error(format!("could not encode import diagnostic: {error}")))?;
    let mut review_gate: ReviewGate = parse_json(&existing_review_gate, "review_gate_json")?;
    review_gate.add(
        ReviewReasonCode::IncompleteInspection,
        Some(diagnostic.code.clone()),
    );
    let review_gate_json = serde_json::to_string(&review_gate)
        .map_err(|error| decode_error(format!("could not encode review gate: {error}")))?;
    let result = sqlx::query(
        "UPDATE import_jobs
         SET diagnostics_json = ?, review_gate_json = ?, identity_match_status = 'needs_review',
             analysis_revision = analysis_revision + 1, analysis_ack_revision = NULL,
             updated_at = CURRENT_TIMESTAMP
         WHERE id = ? AND status IN ('staged', 'awaiting_category', 'awaiting_destination', 'ready')",
    )
    .bind(raw)
    .bind(review_gate_json)
    .bind(item_id)
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn mark_payload_duplicate(
    db: &SqlitePool,
    item_id: &str,
    representative_item_id: &str,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE import_jobs
         SET duplicate_of_item_id = ?, decision = 'skip', status = 'skipped',
             result = 'duplicate_payload', error_msg = NULL, updated_at = CURRENT_TIMESTAMP
         WHERE id = ? AND status IN ('awaiting_destination', 'ready')",
    )
    .bind(representative_item_id)
    .bind(item_id)
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn apply_target_comparison(
    db: &SqlitePool,
    item_id: &str,
    comparison: &TargetComparison,
    review_gate: &ReviewGate,
) -> Result<bool, sqlx::Error> {
    let comparison_json = serde_json::to_string(comparison)
        .map_err(|error| decode_error(format!("could not encode target comparison: {error}")))?;
    let review_gate_json = serde_json::to_string(review_gate)
        .map_err(|error| decode_error(format!("could not encode review gate: {error}")))?;
    let (decision, status, result) = match comparison.outcome {
        TargetComparisonOutcome::AlreadyInstalled => ("skip", "skipped", "already_installed"),
        TargetComparisonOutcome::TargetHasAdditionalFiles
        | TargetComparisonOutcome::SameNameDifferentContent
        | TargetComparisonOutcome::Incomplete => {
            ("pending", "awaiting_destination", "target_conflict")
        }
    };
    let identity_match_status = if review_gate.is_empty() {
        None
    } else {
        Some("needs_review")
    };
    let result = sqlx::query(
        "UPDATE import_jobs
         SET target_comparison_json = ?, review_gate_json = ?, decision = ?, status = ?, result = ?,
             identity_match_status = COALESCE(?, identity_match_status),
             destination_object_id = CASE WHEN ? THEN NULL ELSE destination_object_id END,
             destination_path = CASE WHEN ? THEN NULL ELSE destination_path END,
             placed_path = NULL,
             analysis_revision = analysis_revision + 1, analysis_ack_revision = NULL,
             updated_at = CURRENT_TIMESTAMP
         WHERE id = ? AND status IN ('awaiting_destination', 'ready', 'skipped')",
    )
    .bind(comparison_json)
    .bind(review_gate_json)
    .bind(decision)
    .bind(status)
    .bind(result)
    .bind(identity_match_status)
    .bind(comparison.outcome != TargetComparisonOutcome::Incomplete)
    .bind(comparison.outcome != TargetComparisonOutcome::Incomplete)
    .bind(item_id)
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn get_payload_manifest(
    db: &SqlitePool,
    item_id: &str,
) -> Result<
    Option<crate::modules::ingestion::application::import_batch::payload_manifest::PayloadManifest>,
    sqlx::Error,
> {
    let raw = sqlx::query_scalar::<_, Option<String>>(
        "SELECT payload_manifest_json FROM import_jobs WHERE id = ?",
    )
    .bind(item_id)
    .fetch_optional(db)
    .await?
    .flatten();
    raw.map(|raw| {
        parse_json::<
            crate::modules::ingestion::application::import_batch::payload_manifest::PayloadManifest,
        >(&raw, "payload_manifest_json")
    })
    .transpose()
}

pub async fn store_keep_separate_decision(
    db: &SqlitePool,
    input: &crate::modules::ingestion::application::import_batch::types::SetImportItemDecisionInput,
    planned_name: &str,
    confidence: u8,
    tier: ConfidenceTier,
    review_gate: &ReviewGate,
) -> Result<bool, sqlx::Error> {
    let review_gate_json = serde_json::to_string(review_gate)
        .map_err(|error| decode_error(format!("could not encode review gate: {error}")))?;
    let result = sqlx::query(
        "UPDATE import_jobs
         SET planned_name = ?, decision = 'keep_separate', destination_object_id = ?,
             match_object_id = ?, destination_path = ?, match_entry_key = ?,
             match_alias_name = ?, match_confidence = ?, confidence_tier = ?,
             review_gate_json = ?,
             result = CASE WHEN result = 'target_conflict' THEN NULL ELSE result END,
             status = 'ready',
             analysis_ack_revision = analysis_revision, updated_at = CURRENT_TIMESTAMP
         WHERE id = ? AND status IN ('awaiting_destination', 'ready', 'skipped')",
    )
    .bind(planned_name)
    .bind(&input.destination_object_id)
    .bind(&input.destination_object_id)
    .bind(&input.destination_path)
    .bind(&input.canonical_entry_key)
    .bind(&input.matched_alias)
    .bind(f64::from(confidence))
    .bind(tier.as_str())
    .bind(review_gate_json)
    .bind(&input.item_id)
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}
