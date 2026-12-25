use super::*;

pub(super) fn parse_json<T: serde::de::DeserializeOwned>(
    raw: &str,
    field: &str,
) -> Result<T, sqlx::Error> {
    serde_json::from_str(raw)
        .map_err(|error| decode_error(format!("invalid import_jobs.{field}: {error}")))
}

pub(super) fn map_batch_row(
    row: sqlx::sqlite::SqliteRow,
    items: Vec<ImportItem>,
) -> Result<ImportBatch, sqlx::Error> {
    Ok(ImportBatch {
        id: row.try_get("id")?,
        game_id: row.try_get("game_id")?,
        flow: ImportFlow::from_str(row.try_get::<&str, _>("flow")?).map_err(decode_error)?,
        target_mode: TargetMode::from_str(row.try_get::<&str, _>("target_mode")?)
            .map_err(decode_error)?,
        target_object_id: row.try_get("target_object_id")?,
        target_subpath: row.try_get("target_subpath")?,
        status: ImportBatchStatus::from_str(row.try_get::<&str, _>("status")?)
            .map_err(decode_error)?,
        source_archive_path: row.try_get("source_archive_path")?,
        items,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

pub(super) fn failure_diagnostic(message: &str) -> ImportDiagnostic {
    use crate::modules::ingestion::application::import_batch::types::ImportDiagnosticStage;

    let normalized = message.to_ascii_lowercase();
    let (code, stage, recovery) = if normalized.contains("mod_root_too_deep") {
        (
            "root_too_deep",
            ImportDiagnosticStage::RootDiscovery,
            "Unwrap one or more wrapper folders, then retry analysis",
        )
    } else if normalized.contains("entry limit") {
        (
            "root_scan_limit",
            ImportDiagnosticStage::RootDiscovery,
            "Reduce the archive tree or inspect the source manually",
        )
    } else if normalized.contains("multipart") {
        (
            "archive_multipart",
            ImportDiagnosticStage::Staging,
            "Place every archive part beside the first part, then retry",
        )
    } else if normalized.contains("nested_archive_depth_limit")
        || normalized.contains("nested_archive_destination_collision")
    {
        (
            "nested_archive_unresolved",
            ImportDiagnosticStage::Staging,
            "Open the nested archive manually or remove the conflicting wrapper folder",
        )
    } else if normalized.contains("password") {
        (
            "archive_password",
            ImportDiagnosticStage::Staging,
            "Provide the archive password and retry",
        )
    } else if normalized.contains("unsupported") || normalized.contains("compression") {
        (
            "archive_compression_unsupported",
            ImportDiagnosticStage::Staging,
            "Extract with a compatible archiver, then import the folder",
        )
    } else if normalized.contains("no valid .ini") {
        (
            "archive_no_mod_root",
            ImportDiagnosticStage::RootDiscovery,
            "Choose the folder containing the runnable mod INI",
        )
    } else if normalized.contains("disappeared") {
        (
            "source_changed",
            ImportDiagnosticStage::Staging,
            "Restore the source or refresh the inbox",
        )
    } else {
        (
            "staging_failed",
            ImportDiagnosticStage::Staging,
            "Inspect the source and retry analysis",
        )
    };
    ImportDiagnostic {
        code: code.to_string(),
        stage,
        member_path: None,
        recovery: recovery.to_string(),
    }
}

pub(super) fn map_item_row(row: sqlx::sqlite::SqliteRow) -> Result<ImportItem, sqlx::Error> {
    let source_path = row
        .try_get::<Option<String>, _>("source_path")?
        .or(row.try_get::<Option<String>, _>("archive_path")?)
        .unwrap_or_default();
    let planned_name = row
        .try_get::<Option<String>, _>("planned_name")?
        .or_else(|| {
            Path::new(&source_path)
                .file_name()
                .map(|value| value.to_string_lossy().into_owned())
        })
        .unwrap_or_default();
    let confidence = row
        .try_get::<Option<f64>, _>("match_confidence")?
        .unwrap_or(0.0);
    let confidence_percentage = if confidence <= 1.0 {
        (confidence * 100.0).round().clamp(0.0, 100.0) as u8
    } else {
        confidence.round().clamp(0.0, 100.0) as u8
    };
    let category = row
        .try_get::<Option<String>, _>("match_category")?
        .map(|value| StableCategory::from_str(&value).map_err(decode_error))
        .transpose()?;
    let fingerprint = row
        .try_get::<Option<String>, _>("source_fingerprint")?
        .map(|raw| parse_json::<SourceFingerprint>(&raw, "source_fingerprint"))
        .transpose()?;
    let archive_sha256 = row.try_get::<Option<String>, _>("archive_sha256")?;
    let payload_manifest = row
        .try_get::<Option<String>, _>("payload_manifest_json")?
        .map(|raw| {
            parse_json::<crate::modules::ingestion::application::import_batch::payload_manifest::PayloadManifest>(
                &raw,
                "payload_manifest_json",
            )
            .map(|manifest| PayloadManifestSummary {
                version: manifest.version,
                file_count: manifest.file_count,
                total_size_bytes: manifest.total_size_bytes,
                content_sha256: manifest.content_sha256,
            })
        })
        .transpose()?;
    let duplicate_of_item_id = row.try_get::<Option<String>, _>("duplicate_of_item_id")?;
    let target_comparison = row
        .try_get::<Option<String>, _>("target_comparison_json")?
        .map(|raw| parse_json::<TargetComparison>(&raw, "target_comparison_json"))
        .transpose()?;
    let analysis_revision = u64::try_from(row.try_get::<i64, _>("analysis_revision")?)
        .map_err(|_| decode_error("invalid negative analysis_revision".to_string()))?;
    let analysis_ack_revision = row
        .try_get::<Option<i64>, _>("analysis_ack_revision")?
        .map(|value| {
            u64::try_from(value)
                .map_err(|_| decode_error("invalid negative analysis_ack_revision".to_string()))
        })
        .transpose()?;
    let review_gate = parse_json::<ReviewGate>(
        row.try_get::<&str, _>("review_gate_json")?,
        "review_gate_json",
    )?;
    let identity_match_status =
        ImportMatchStatus::from_str(row.try_get::<&str, _>("identity_match_status")?)
            .map_err(decode_error)?;
    let diagnostics = parse_json::<Vec<ImportDiagnostic>>(
        row.try_get::<&str, _>("diagnostics_json")?,
        "diagnostics_json",
    )?;
    let content_kind = ImportContentKind::from_str(row.try_get::<&str, _>("content_kind")?)
        .map_err(decode_error)?;
    let package_shape = ImportPackageShape::from_str(row.try_get::<&str, _>("package_shape")?)
        .map_err(decode_error)?;
    let stored_tier = ConfidenceTier::from_str(row.try_get::<&str, _>("confidence_tier")?)
        .unwrap_or_else(|_| ConfidenceTier::from_percentage(confidence_percentage));

    Ok(ImportItem {
        id: row.try_get("id")?,
        batch_id: row.try_get("batch_id")?,
        source_kind: ImportSourceKind::from_str(row.try_get::<&str, _>("source_kind")?)
            .map_err(decode_error)?,
        source_path,
        staging_path: row.try_get("staging_path")?,
        planned_name,
        status: ImportItemStatus::from_str(row.try_get::<&str, _>("status")?)
            .map_err(decode_error)?,
        match_category: category,
        sub_category: row.try_get("match_sub_category")?,
        classification_metadata: parse_json(
            row.try_get::<&str, _>("classification_metadata")?,
            "classification_metadata",
        )?,
        source_metadata: parse_json(
            row.try_get::<&str, _>("source_metadata_json")?,
            "source_metadata_json",
        )?,
        category_suggestions: parse_json::<Vec<CategorySuggestion>>(
            row.try_get::<&str, _>("category_suggestions_json")?,
            "category_suggestions_json",
        )?,
        canonical_suggestions: parse_json::<Vec<CanonicalSuggestion>>(
            row.try_get::<&str, _>("canonical_suggestions_json")?,
            "canonical_suggestions_json",
        )?,
        destination_suggestions: parse_json::<Vec<DestinationSuggestion>>(
            row.try_get::<&str, _>("destination_suggestions_json")?,
            "destination_suggestions_json",
        )?,
        selected_entry_key: row.try_get("match_entry_key")?,
        selected_alias_name: row.try_get("match_alias_name")?,
        destination_object_id: row
            .try_get::<Option<String>, _>("destination_object_id")?
            .or(row.try_get::<Option<String>, _>("match_object_id")?),
        destination_path: row
            .try_get::<Option<String>, _>("destination_path")?
            .or(row.try_get::<Option<String>, _>("placed_path")?),
        confidence_percentage,
        confidence_tier: stored_tier,
        identity_match_status,
        evidence: parse_json::<Vec<MatchEvidence>>(
            row.try_get::<&str, _>("evidence_json")?,
            "evidence_json",
        )?,
        decision: ImportDecision::from_str(row.try_get::<&str, _>("decision")?)
            .map_err(decode_error)?,
        fingerprint,
        archive_sha256,
        payload_manifest,
        duplicate_of_item_id,
        target_comparison,
        analysis_revision,
        analysis_ack_revision,
        review_gate,
        diagnostics,
        content_kind,
        package_shape,
        result: row.try_get("result")?,
        error: row.try_get("error_msg")?,
    })
}
