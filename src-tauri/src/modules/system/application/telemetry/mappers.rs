use sqlx::{Row, SqlitePool};

use super::types::{
    CrashSource, ErrorFingerprint, FingerprintRecord, PendingCrashReport, TelemetryError,
    TelemetryErrorCode, TelemetryOperation, TelemetryRollup,
};

pub(super) fn rollup_from_row(
    row: sqlx::sqlite::SqliteRow,
) -> Result<TelemetryRollup, TelemetryError> {
    Ok(TelemetryRollup {
        day_utc: row.try_get("day_utc")?,
        release: row.try_get("release")?,
        operation: row.try_get("operation")?,
        outcome: row.try_get("outcome")?,
        error_code: row.try_get("error_code")?,
        count: row.try_get("count")?,
        duration_ms_total: row.try_get("duration_ms_total")?,
        duration_sample_count: row.try_get("duration_sample_count")?,
    })
}

pub(super) async fn load_fingerprint(
    pool: &SqlitePool,
    release: &str,
    digest: &str,
) -> Result<Option<FingerprintRecord>, TelemetryError> {
    let row = sqlx::query(
        "SELECT release, fingerprint, operation, error_code, first_seen_at_utc,
                last_seen_at_utc, occurrence_count, reported_at_utc
         FROM error_fingerprints WHERE release = ? AND fingerprint = ?",
    )
    .bind(release)
    .bind(digest)
    .fetch_optional(pool)
    .await?;

    row.map(fingerprint_from_row).transpose()
}

pub(super) fn fingerprint_from_row(
    row: sqlx::sqlite::SqliteRow,
) -> Result<FingerprintRecord, TelemetryError> {
    let release: String = row.try_get("release")?;
    let operation = telemetry_operation_from_str(&row.try_get::<String, _>("operation")?);
    let error_code = telemetry_error_code_from_str(&row.try_get::<String, _>("error_code")?);

    Ok(FingerprintRecord {
        fingerprint: ErrorFingerprint {
            release,
            operation,
            error_code,
            digest: row.try_get("fingerprint")?,
        },
        first_seen_at_utc: row.try_get("first_seen_at_utc")?,
        last_seen_at_utc: row.try_get("last_seen_at_utc")?,
        occurrence_count: row.try_get("occurrence_count")?,
        reported_at_utc: row.try_get("reported_at_utc")?,
    })
}

pub(super) fn pending_crash_from_row(
    row: sqlx::sqlite::SqliteRow,
) -> Result<PendingCrashReport, TelemetryError> {
    let source = match row.try_get::<String, _>("source")?.as_str() {
        "rust_panic" => CrashSource::RustPanic,
        "webview" => CrashSource::Webview,
        _ => CrashSource::PreviousSession,
    };
    Ok(PendingCrashReport {
        fingerprint: ErrorFingerprint {
            release: row.try_get("release")?,
            operation: telemetry_operation_from_str(&row.try_get::<String, _>("operation")?),
            error_code: telemetry_error_code_from_str(&row.try_get::<String, _>("error_code")?),
            digest: row.try_get("fingerprint")?,
        },
        source,
        created_at_utc: row.try_get("created_at_utc")?,
    })
}

pub(super) fn telemetry_operation_from_str(value: &str) -> TelemetryOperation {
    TelemetryOperation::from_label(value)
}

fn telemetry_error_code_from_str(value: &str) -> TelemetryErrorCode {
    match value {
        "none" => TelemetryErrorCode::None,
        _ => TelemetryErrorCode::from_label(value),
    }
}
