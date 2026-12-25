//! Durable, privacy-preserving telemetry primitives.
//!
//! This module owns local aggregation and its consent fence. Network transport
//! and Tauri commands deliberately live outside this module.

mod consent;
mod crash_marker;
mod mappers;
mod types;
pub use consent::ConsentChange;
pub use crash_marker::{CrashMarker, PreviousSession};
#[cfg(test)]
use mappers::telemetry_operation_from_str;
use mappers::{fingerprint_from_row, load_fingerprint, pending_crash_from_row, rollup_from_row};
use types::{duration_to_i64_millis, normalize_release, utc_day, utc_timestamp};
pub use types::{
    CleanupStats, CrashSource, ErrorFingerprint, ExportStatus, FingerprintDisposition,
    FingerprintRecord, PendingCrashReport, TelemetryError, TelemetryErrorCode, TelemetryEvent,
    TelemetryExportState, TelemetryOperation, TelemetryOutcome, TelemetryRollup,
};

use chrono::{DateTime, Duration as ChronoDuration, Utc};
use sqlx::{Row, SqlitePool};
use std::sync::Arc;
#[cfg(test)]
use std::time::Duration;

const RETENTION_DAYS: i64 = 7;
const EXPORT_STREAM: &str = "rollups";

/// Bounded, best-effort telemetry sink used by latency-sensitive event loops.
/// Diagnostics must never delay a reconcile result or grow an unbounded task
/// queue when the local database is busy.
#[derive(Clone)]
pub struct TelemetrySink {
    sender: tokio::sync::mpsc::Sender<TelemetryBatch>,
    store: TelemetryStore,
}

struct TelemetryBatch {
    epoch: Arc<()>,
    events: Vec<TelemetryEvent>,
}

impl TelemetrySink {
    pub fn start(store: TelemetryStore) -> Self {
        let (sender, mut receiver) = tokio::sync::mpsc::channel::<TelemetryBatch>(64);
        let worker_store = store.clone();
        tauri::async_runtime::spawn(async move {
            while let Some(mut batch) = receiver.recv().await {
                while let Ok(next) = receiver.try_recv() {
                    if Arc::ptr_eq(&batch.epoch, &next.epoch) {
                        batch.events.extend(next.events);
                    } else if worker_store.consent.allows(&next.epoch, true) {
                        batch = next;
                    }
                    if batch.events.len() >= 128 {
                        break;
                    }
                }
                let _ = worker_store.persist_batch(batch).await;
            }
        });
        Self { sender, store }
    }

    pub fn capture(&self) -> Self {
        Self {
            sender: self.sender.clone(),
            store: self.store.capture(),
        }
    }

    pub fn try_enqueue(&self, events: impl IntoIterator<Item = TelemetryEvent>) {
        let batch = events.into_iter().collect::<Vec<_>>();
        let epoch = self.store.captured_epoch();
        if batch.is_empty() || !self.store.consent.allows(&epoch, true) {
            return;
        }
        let _ = self.sender.try_send(TelemetryBatch {
            epoch,
            events: batch,
        });
    }
}

#[derive(Clone)]
pub struct TelemetryStore {
    pool: SqlitePool,
    consent: Arc<consent::ConsentGate>,
    epoch: Option<Arc<()>>,
}

impl TelemetryStore {
    pub fn new(pool: SqlitePool, enabled: bool) -> Self {
        Self {
            pool,
            consent: Arc::new(consent::ConsentGate::new(enabled)),
            epoch: None,
        }
    }

    async fn persist_batch(&self, batch: TelemetryBatch) -> Result<(), TelemetryError> {
        let mut producer = self.clone();
        producer.epoch = Some(batch.epoch);
        producer
            .record_rollup_batch(&batch.events, Utc::now())
            .await
    }

    pub async fn record_rollup(
        &self,
        release: &str,
        event: TelemetryEvent,
        occurred_at: DateTime<Utc>,
    ) -> Result<(), TelemetryError> {
        let Some(_writer) = self.write_guard(true).await else {
            return Ok(());
        };
        let duration_ms = event
            .duration
            .map(duration_to_i64_millis)
            .unwrap_or_default();
        let duration_sample_count = if event.duration.is_some() { 1 } else { 0 };

        sqlx::query(
            "INSERT INTO telemetry_rollups (
                day_utc, release, operation, outcome, error_code,
                count, duration_ms_total, duration_sample_count
             ) VALUES (?, ?, ?, ?, ?, 1, ?, ?)
             ON CONFLICT(day_utc, release, operation, outcome, error_code) DO UPDATE SET
                count = telemetry_rollups.count + 1,
                duration_ms_total = telemetry_rollups.duration_ms_total + excluded.duration_ms_total,
                duration_sample_count = telemetry_rollups.duration_sample_count + excluded.duration_sample_count",
        )
        .bind(utc_day(occurred_at))
        .bind(normalize_release(release))
        .bind(event.operation.as_str())
        .bind(event.outcome.as_str())
        .bind(event.error_code.as_str())
        .bind(duration_ms)
        .bind(duration_sample_count)
        .execute(&self.pool)
        .await?;

        Ok(())
    }

    pub async fn record_rollup_batch(
        &self,
        events: &[TelemetryEvent],
        occurred_at: DateTime<Utc>,
    ) -> Result<(), TelemetryError> {
        if events.is_empty() {
            return Ok(());
        }
        let Some(_writer) = self.write_guard(true).await else {
            return Ok(());
        };
        let mut transaction = self.pool.begin().await?;
        for event in events {
            let duration_ms = event
                .duration
                .map(duration_to_i64_millis)
                .unwrap_or_default();
            let duration_sample_count = if event.duration.is_some() { 1 } else { 0 };
            sqlx::query(
                "INSERT INTO telemetry_rollups (
                    day_utc, release, operation, outcome, error_code,
                    count, duration_ms_total, duration_sample_count
                 ) VALUES (?, ?, ?, ?, ?, 1, ?, ?)
                 ON CONFLICT(day_utc, release, operation, outcome, error_code) DO UPDATE SET
                    count = telemetry_rollups.count + 1,
                    duration_ms_total = telemetry_rollups.duration_ms_total + excluded.duration_ms_total,
                    duration_sample_count = telemetry_rollups.duration_sample_count + excluded.duration_sample_count",
            )
            .bind(utc_day(occurred_at))
            .bind(normalize_release(env!("CARGO_PKG_VERSION")))
            .bind(event.operation.as_str())
            .bind(event.outcome.as_str())
            .bind(event.error_code.as_str())
            .bind(duration_ms)
            .bind(duration_sample_count)
            .execute(&mut *transaction)
            .await?;
        }
        transaction.commit().await?;
        Ok(())
    }

    pub async fn list_rollups(&self) -> Result<Vec<TelemetryRollup>, TelemetryError> {
        let rows = sqlx::query(
            "SELECT day_utc, release, operation, outcome, error_code,
                    count, duration_ms_total, duration_sample_count
             FROM telemetry_rollups
             ORDER BY day_utc, release, operation, outcome, error_code",
        )
        .fetch_all(&self.pool)
        .await?;

        rows.into_iter().map(rollup_from_row).collect()
    }

    /// Returns only the unacknowledged portion of each rollup. The transport
    /// must pass these exact delta rows to [`Self::mark_rollups_exported`]
    /// after a successful response.
    pub async fn list_pending_rollups(&self) -> Result<Vec<TelemetryRollup>, TelemetryError> {
        let Some(_writer) = self.write_guard(true).await else {
            return Ok(Vec::new());
        };
        let rows = sqlx::query(
            "SELECT day_utc, release, operation, outcome, error_code,
                    count - exported_count AS count,
                    duration_ms_total - exported_duration_ms_total AS duration_ms_total,
                    duration_sample_count - exported_duration_sample_count AS duration_sample_count
             FROM telemetry_rollups
             WHERE count > exported_count
                OR duration_ms_total > exported_duration_ms_total
                OR duration_sample_count > exported_duration_sample_count
             ORDER BY day_utc, release, operation, outcome, error_code",
        )
        .fetch_all(&self.pool)
        .await?;

        rows.into_iter().map(rollup_from_row).collect()
    }

    /// Acknowledges the delta rows that a transport has received. Adding the
    /// acknowledged delta rather than copying the current totals preserves
    /// events recorded while the request was in flight.
    pub async fn mark_rollups_exported(
        &self,
        rollups: &[TelemetryRollup],
    ) -> Result<(), TelemetryError> {
        let Some(_writer) = self.write_guard(true).await else {
            return Ok(());
        };
        let mut transaction = self.pool.begin().await?;
        for rollup in rollups {
            sqlx::query(
                "UPDATE telemetry_rollups
                 SET exported_count = MIN(count, exported_count + ?),
                     exported_duration_ms_total = MIN(
                         duration_ms_total, exported_duration_ms_total + ?
                     ),
                     exported_duration_sample_count = MIN(
                         duration_sample_count, exported_duration_sample_count + ?
                     )
                 WHERE day_utc = ? AND release = ? AND operation = ?
                   AND outcome = ? AND error_code = ?",
            )
            .bind(rollup.count)
            .bind(rollup.duration_ms_total)
            .bind(rollup.duration_sample_count)
            .bind(&rollup.day_utc)
            .bind(&rollup.release)
            .bind(&rollup.operation)
            .bind(&rollup.outcome)
            .bind(&rollup.error_code)
            .execute(&mut *transaction)
            .await?;
        }
        transaction.commit().await?;
        Ok(())
    }

    pub async fn record_fingerprint(
        &self,
        fingerprint: ErrorFingerprint,
        observed_at: DateTime<Utc>,
    ) -> Result<FingerprintDisposition, TelemetryError> {
        let Some(_writer) = self.write_guard(true).await else {
            return Ok(FingerprintDisposition::SuppressedWithoutConsent);
        };
        let timestamp = utc_timestamp(observed_at);
        let existing =
            load_fingerprint(&self.pool, &fingerprint.release, &fingerprint.digest).await?;
        if let Some(existing) = existing {
            sqlx::query(
                "UPDATE error_fingerprints
                 SET occurrence_count = occurrence_count + 1, last_seen_at_utc = ?
                 WHERE release = ? AND fingerprint = ?",
            )
            .bind(&timestamp)
            .bind(&fingerprint.release)
            .bind(&fingerprint.digest)
            .execute(&self.pool)
            .await?;

            return Ok(FingerprintDisposition::Existing(FingerprintRecord {
                fingerprint,
                last_seen_at_utc: timestamp,
                occurrence_count: existing.occurrence_count + 1,
                ..existing
            }));
        }

        let insert = sqlx::query(
            "INSERT INTO error_fingerprints (
                release, fingerprint, operation, error_code,
                first_seen_at_utc, last_seen_at_utc, occurrence_count
             ) VALUES (?, ?, ?, ?, ?, ?, 1)",
        )
        .bind(&fingerprint.release)
        .bind(&fingerprint.digest)
        .bind(fingerprint.operation.as_str())
        .bind(fingerprint.error_code.as_str())
        .bind(&timestamp)
        .bind(&timestamp)
        .execute(&self.pool)
        .await?;

        if insert.rows_affected() == 0 {
            return Ok(FingerprintDisposition::SuppressedAtCapacity);
        }

        Ok(FingerprintDisposition::New(FingerprintRecord {
            fingerprint,
            first_seen_at_utc: timestamp.clone(),
            last_seen_at_utc: timestamp,
            occurrence_count: 1,
            reported_at_utc: None,
        }))
    }

    pub async fn list_unreported_fingerprints(
        &self,
    ) -> Result<Vec<FingerprintRecord>, TelemetryError> {
        let rows = sqlx::query(
            "SELECT release, fingerprint, operation, error_code, first_seen_at_utc,
                    last_seen_at_utc, occurrence_count, reported_at_utc
             FROM error_fingerprints
             WHERE reported_at_utc IS NULL
             ORDER BY first_seen_at_utc",
        )
        .fetch_all(&self.pool)
        .await?;

        rows.into_iter().map(fingerprint_from_row).collect()
    }

    pub async fn mark_fingerprint_reported(
        &self,
        fingerprint: &ErrorFingerprint,
        reported_at: DateTime<Utc>,
    ) -> Result<(), TelemetryError> {
        let Some(_writer) = self.write_guard(true).await else {
            return Ok(());
        };
        sqlx::query(
            "UPDATE error_fingerprints
             SET reported_at_utc = ?
             WHERE release = ? AND fingerprint = ?",
        )
        .bind(utc_timestamp(reported_at))
        .bind(&fingerprint.release)
        .bind(&fingerprint.digest)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn save_pending_crash(
        &self,
        report: PendingCrashReport,
    ) -> Result<(), TelemetryError> {
        // The default-off local crash prompt is voluntary; revocation still
        // fences a pending save from the previous consent epoch.
        let Some(_writer) = self.write_guard(false).await else {
            return Ok(());
        };
        sqlx::query(
            "INSERT INTO pending_crash_report (
                singleton, release, operation, error_code, fingerprint, source, created_at_utc
             ) VALUES (1, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(singleton) DO UPDATE SET
                release = excluded.release,
                operation = excluded.operation,
                error_code = excluded.error_code,
                fingerprint = excluded.fingerprint,
                source = excluded.source,
                created_at_utc = excluded.created_at_utc",
        )
        .bind(&report.fingerprint.release)
        .bind(report.fingerprint.operation.as_str())
        .bind(report.fingerprint.error_code.as_str())
        .bind(&report.fingerprint.digest)
        .bind(report.source.as_str())
        .bind(&report.created_at_utc)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn pending_crash(&self) -> Result<Option<PendingCrashReport>, TelemetryError> {
        let row = sqlx::query(
            "SELECT release, operation, error_code, fingerprint, source, created_at_utc
             FROM pending_crash_report WHERE singleton = 1",
        )
        .fetch_optional(&self.pool)
        .await?;

        row.map(pending_crash_from_row).transpose()
    }

    pub async fn clear_pending_crash(&self) -> Result<(), TelemetryError> {
        let Some(_writer) = self.write_guard(false).await else {
            return Ok(());
        };
        sqlx::query("DELETE FROM pending_crash_report WHERE singleton = 1")
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn export_state(&self) -> Result<TelemetryExportState, TelemetryError> {
        let row = sqlx::query(
            "SELECT last_attempt_at_utc, last_success_at_utc, last_status
             FROM telemetry_export_state WHERE stream = ?",
        )
        .bind(EXPORT_STREAM)
        .fetch_optional(&self.pool)
        .await?;

        Ok(match row {
            Some(row) => TelemetryExportState {
                last_attempt_at_utc: row.try_get("last_attempt_at_utc")?,
                last_success_at_utc: row.try_get("last_success_at_utc")?,
                last_status: ExportStatus::parse(row.try_get::<String, _>("last_status")?.as_str()),
            },
            None => TelemetryExportState {
                last_attempt_at_utc: None,
                last_success_at_utc: None,
                last_status: ExportStatus::Never,
            },
        })
    }

    pub async fn should_attempt_scheduled_export(
        &self,
        now: DateTime<Utc>,
    ) -> Result<bool, TelemetryError> {
        let Some(_writer) = self.write_guard(true).await else {
            return Ok(false);
        };
        let state = self.export_state().await?;
        let Some(last_attempt) = state.last_attempt_at_utc else {
            return Ok(true);
        };
        let Ok(last_attempt) = DateTime::parse_from_rfc3339(&last_attempt) else {
            return Ok(true);
        };

        Ok(now.signed_duration_since(last_attempt.with_timezone(&Utc)) >= ChronoDuration::days(1))
    }

    pub async fn record_export_attempt(
        &self,
        attempted_at: DateTime<Utc>,
        status: ExportStatus,
    ) -> Result<(), TelemetryError> {
        let Some(_writer) = self.write_guard(true).await else {
            return Ok(());
        };
        let timestamp = utc_timestamp(attempted_at);
        sqlx::query(
            "INSERT INTO telemetry_export_state (
                stream, last_attempt_at_utc, last_success_at_utc, last_status
             ) VALUES (?, ?, CASE WHEN ? = 'success' THEN ? ELSE NULL END, ?)
             ON CONFLICT(stream) DO UPDATE SET
                last_attempt_at_utc = excluded.last_attempt_at_utc,
                last_success_at_utc = CASE
                    WHEN excluded.last_status = 'success' THEN excluded.last_attempt_at_utc
                    ELSE telemetry_export_state.last_success_at_utc
                END,
                last_status = excluded.last_status",
        )
        .bind(EXPORT_STREAM)
        .bind(&timestamp)
        .bind(status.as_str())
        .bind(&timestamp)
        .bind(status.as_str())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn cleanup_expired(
        &self,
        now: DateTime<Utc>,
    ) -> Result<CleanupStats, TelemetryError> {
        let _writer = self.consent.writer.lock().await;
        let oldest_day_to_keep = utc_day(now - ChronoDuration::days(RETENTION_DAYS - 1));
        let oldest_timestamp_to_keep = utc_timestamp(now - ChronoDuration::days(RETENTION_DAYS));
        let mut transaction = self.pool.begin().await?;

        let rollups = sqlx::query("DELETE FROM telemetry_rollups WHERE day_utc < ?")
            .bind(oldest_day_to_keep)
            .execute(&mut *transaction)
            .await?
            .rows_affected();
        let fingerprints = sqlx::query("DELETE FROM error_fingerprints WHERE last_seen_at_utc < ?")
            .bind(&oldest_timestamp_to_keep)
            .execute(&mut *transaction)
            .await?
            .rows_affected();
        let pending_crash_reports =
            sqlx::query("DELETE FROM pending_crash_report WHERE created_at_utc < ?")
                .bind(&oldest_timestamp_to_keep)
                .execute(&mut *transaction)
                .await?
                .rows_affected();
        transaction.commit().await?;

        Ok(CleanupStats {
            rollups,
            fingerprints,
            pending_crash_reports,
        })
    }

    /// Removes every local telemetry artifact. Call this synchronously with a
    /// user's opt-out so no pre-consent data can be exported later.
    pub async fn purge_all(&self) -> Result<(), TelemetryError> {
        let _writer = self.consent.writer.lock().await;
        self.purge_unchecked().await
    }

    async fn purge_unchecked(&self) -> Result<(), TelemetryError> {
        let mut transaction = self.pool.begin().await?;
        sqlx::query("DELETE FROM telemetry_rollups")
            .execute(&mut *transaction)
            .await?;
        sqlx::query("DELETE FROM error_fingerprints")
            .execute(&mut *transaction)
            .await?;
        sqlx::query("DELETE FROM pending_crash_report")
            .execute(&mut *transaction)
            .await?;
        sqlx::query("DELETE FROM telemetry_export_state")
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await?;
        Ok(())
    }
}

/// Capture the original consent before scheduling work outside an IPC response.
pub fn capture_background_telemetry(app: &tauri::AppHandle) -> Option<TelemetryStore> {
    use tauri::Manager;
    app.try_state::<TelemetryStore>()
        .map(|state| state.inner().capture())
}

/// Only the bounded error code is persisted when the originating epoch is current.
pub async fn record_background_failure(
    telemetry: &Option<TelemetryStore>,
    error: &crate::shared::errors::AppError,
) {
    let Some(telemetry) = telemetry else {
        return;
    };
    let event = TelemetryEvent::new(
        TelemetryOperation::Error,
        TelemetryOutcome::Failed,
        TelemetryErrorCode::from_app_error(error),
    );
    let _ = telemetry
        .record_rollup(env!("CARGO_PKG_VERSION"), event, Utc::now())
        .await;
}

#[cfg(test)]
mod consent_tests;

#[cfg(test)]
mod tests;
