use super::*;
use chrono::TimeZone;
use tempfile::TempDir;

async fn store() -> TelemetryStore {
    let context = crate::test_utils::init_test_db().await;
    TelemetryStore::new(context.pool, true)
}

fn at(year: i32, month: u32, day: u32, hour: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(year, month, day, hour, 0, 0)
        .single()
        .expect("valid fixture time")
}

#[test]
fn fingerprint_hashes_stack_frame_without_retaining_it() {
    let frame = "C:\\Users\\alice\\Games\\mods\\broken.rs:42";
    let first = ErrorFingerprint::from_stack_frame(
        "1.2.3",
        TelemetryOperation::Reconcile,
        TelemetryErrorCode::Io,
        Some(frame),
    );
    let second = ErrorFingerprint::from_stack_frame(
        "1.2.3",
        TelemetryOperation::Reconcile,
        TelemetryErrorCode::Io,
        Some(frame),
    );

    assert_eq!(first.digest, second.digest);
    assert_eq!(first.digest.len(), 64);
    assert!(!first.digest.contains("alice"));
    assert_eq!(normalize_release("path/should-not-be-a-release"), "unknown");
}

#[test]
fn maps_nested_app_errors_to_actionable_codes() {
    use crate::shared::errors::{
        AppError, BrowserError, CollectionError, MetadataError, ScannerError,
    };

    let cases = [
        (
            AppError::Collection(CollectionError::Db("db".to_string())),
            TelemetryErrorCode::Database,
        ),
        (
            AppError::Metadata(MetadataError::Security("path".to_string())),
            TelemetryErrorCode::Permission,
        ),
        (
            AppError::Browser(BrowserError::Io("disk".to_string())),
            TelemetryErrorCode::Io,
        ),
        (
            AppError::Scanner(ScannerError::Network("offline".to_string())),
            TelemetryErrorCode::Network,
        ),
    ];

    for (error, expected) in cases {
        assert_eq!(TelemetryErrorCode::from_app_error(&error), expected);
    }
}

#[test]
fn onboarding_phase_operation_labels_round_trip_without_payload_fields() {
    for operation in [
        TelemetryOperation::OnboardingPreparation,
        TelemetryOperation::OnboardingClassification,
        TelemetryOperation::OnboardingApply,
        TelemetryOperation::OnboardingRecheck,
    ] {
        let label = operation.as_str();
        assert_eq!(TelemetryOperation::from_label(label), operation);
        assert_eq!(telemetry_operation_from_str(label), operation);
    }
}

#[tokio::test]
async fn persists_only_the_fingerprint_not_the_stack_frame() {
    let context = crate::test_utils::init_test_db().await;
    let pool = context.pool;
    let store = TelemetryStore::new(pool.clone(), true);
    let raw_frame = "C:\\Users\\alice\\Games\\mods\\private-folder\\broken.rs:42";
    let fingerprint = ErrorFingerprint::from_stack_frame(
        "1.0.0",
        TelemetryOperation::Error,
        TelemetryErrorCode::Panic,
        Some(raw_frame),
    );

    store
        .record_fingerprint(fingerprint, at(2026, 9, 13, 10))
        .await
        .expect("record fingerprint");
    let stored: String = sqlx::query_scalar("SELECT fingerprint FROM error_fingerprints")
        .fetch_one(&pool)
        .await
        .expect("read persisted fingerprint");

    assert_eq!(stored.len(), 64);
    assert!(!stored.contains("alice"));
    assert!(!stored.contains("private-folder"));
}

#[tokio::test]
async fn persists_all_onboarding_operations_under_migrated_schema() {
    let context = crate::test_utils::init_test_db().await;
    let pool = context.pool;
    let store = TelemetryStore::new(pool.clone(), true);

    for operation in [
        TelemetryOperation::OnboardingPreparation,
        TelemetryOperation::OnboardingClassification,
        TelemetryOperation::OnboardingApply,
        TelemetryOperation::OnboardingRecheck,
    ] {
        store
            .record_rollup(
                "1.0.0",
                TelemetryEvent::new(
                    operation,
                    TelemetryOutcome::Success,
                    TelemetryErrorCode::None,
                ),
                at(2026, 9, 13, 10),
            )
            .await
            .expect("record onboarding telemetry event");
        let fingerprint = ErrorFingerprint::from_stack_frame(
            "1.0.0",
            operation,
            TelemetryErrorCode::Validation,
            Some("onboarding.rs:10"),
        );
        store
            .record_fingerprint(fingerprint, at(2026, 9, 13, 10))
            .await
            .expect("record onboarding fingerprint");
    }

    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM telemetry_rollups WHERE operation LIKE 'onboarding_%'",
    )
    .fetch_one(&pool)
    .await
    .expect("count onboarding rollups");
    assert_eq!(count, 4);
}

#[tokio::test]
async fn aggregates_low_cardinality_rollups_by_utc_day() {
    let store = store().await;
    let event = TelemetryEvent::new(
        TelemetryOperation::Reconcile,
        TelemetryOutcome::Success,
        TelemetryErrorCode::None,
    )
    .with_duration(Duration::from_millis(125));
    store
        .record_rollup("1.0.0", event, at(2026, 9, 13, 23))
        .await
        .expect("record first rollup");
    store
        .record_rollup("1.0.0", event, at(2026, 9, 13, 23))
        .await
        .expect("record second rollup");

    let rollups = store.list_rollups().await.expect("read rollups");
    assert_eq!(rollups.len(), 1);
    assert_eq!(rollups[0].day_utc, "2026-09-13");
    assert_eq!(rollups[0].count, 2);
    assert_eq!(rollups[0].duration_ms_total, 250);
    assert_eq!(rollups[0].duration_sample_count, 2);

    let pending = store
        .list_pending_rollups()
        .await
        .expect("read pending rollups");
    assert_eq!(pending, rollups);
    store
        .mark_rollups_exported(&pending)
        .await
        .expect("acknowledge exported delta");
    assert!(store
        .list_pending_rollups()
        .await
        .expect("read acknowledged rollups")
        .is_empty());

    store
        .record_rollup("1.0.0", event, at(2026, 9, 13, 23))
        .await
        .expect("record a post-export event");
    let pending = store.list_pending_rollups().await.expect("read new delta");
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].count, 1);
    assert_eq!(pending[0].duration_ms_total, 125);
}

#[tokio::test]
async fn deduplicates_fingerprints_and_enforces_release_cap() {
    let store = store().await;
    let now = at(2026, 9, 13, 10);
    let repeated = ErrorFingerprint::from_stack_frame(
        "1.0.0",
        TelemetryOperation::Error,
        TelemetryErrorCode::Panic,
        Some("first"),
    );
    assert!(matches!(
        store
            .record_fingerprint(repeated.clone(), now)
            .await
            .unwrap(),
        FingerprintDisposition::New(_)
    ));
    let repeated_result = store.record_fingerprint(repeated, now).await.unwrap();
    assert!(matches!(
        repeated_result,
        FingerprintDisposition::Existing(FingerprintRecord {
            occurrence_count: 2,
            ..
        })
    ));

    for value in 0..99 {
        let fingerprint = ErrorFingerprint::from_stack_frame(
            "1.0.0",
            TelemetryOperation::Error,
            TelemetryErrorCode::Unknown,
            Some(&format!("frame-{value}")),
        );
        assert!(matches!(
            store.record_fingerprint(fingerprint, now).await.unwrap(),
            FingerprintDisposition::New(_)
        ));
    }

    let overflow = ErrorFingerprint::from_stack_frame(
        "1.0.0",
        TelemetryOperation::Error,
        TelemetryErrorCode::Unknown,
        Some("overflow"),
    );
    assert!(matches!(
        store.record_fingerprint(overflow, now).await.unwrap(),
        FingerprintDisposition::SuppressedAtCapacity
    ));
}

#[tokio::test]
async fn retains_one_pending_crash_and_purges_expired_data() {
    let store = store().await;
    let old = at(2026, 9, 1, 0);
    let now = at(2026, 9, 13, 0);
    let first = ErrorFingerprint::from_stack_frame(
        "1.0.0",
        TelemetryOperation::Error,
        TelemetryErrorCode::Panic,
        Some("first"),
    );
    store
        .record_rollup(
            "1.0.0",
            TelemetryEvent::new(
                TelemetryOperation::Error,
                TelemetryOutcome::Failed,
                TelemetryErrorCode::Panic,
            ),
            old,
        )
        .await
        .unwrap();
    store.record_fingerprint(first.clone(), old).await.unwrap();
    store
        .save_pending_crash(PendingCrashReport {
            fingerprint: first,
            source: CrashSource::RustPanic,
            created_at_utc: utc_timestamp(old),
        })
        .await
        .unwrap();

    let replacement = ErrorFingerprint::from_stack_frame(
        "1.0.0",
        TelemetryOperation::Error,
        TelemetryErrorCode::Unknown,
        Some("replacement"),
    );
    store
        .save_pending_crash(PendingCrashReport {
            fingerprint: replacement.clone(),
            source: CrashSource::Webview,
            created_at_utc: utc_timestamp(now),
        })
        .await
        .unwrap();
    assert_eq!(
        store
            .pending_crash()
            .await
            .unwrap()
            .unwrap()
            .fingerprint
            .digest,
        replacement.digest
    );

    let cleanup = store.cleanup_expired(now).await.unwrap();
    assert_eq!(cleanup.rollups, 1);
    assert_eq!(cleanup.fingerprints, 1);
    assert_eq!(cleanup.pending_crash_reports, 0);
}

#[tokio::test]
async fn schedules_daily_export_from_last_attempt() {
    let store = store().await;
    let now = at(2026, 9, 13, 10);
    assert!(store.should_attempt_scheduled_export(now).await.unwrap());
    store
        .record_export_attempt(now, ExportStatus::Failed)
        .await
        .unwrap();
    assert!(!store
        .should_attempt_scheduled_export(now + ChronoDuration::hours(23))
        .await
        .unwrap());
    assert!(store
        .should_attempt_scheduled_export(now + ChronoDuration::hours(24))
        .await
        .unwrap());
}

#[test]
fn crash_marker_detects_unclosed_session_and_clears_normal_exit() {
    let directory = TempDir::new().expect("create temp directory");
    let marker = CrashMarker::new(directory.path().join("session-marker.json"));
    marker
        .begin_session("1.0.0", at(2026, 9, 13, 10))
        .expect("begin session");
    assert_eq!(
        marker.take_previous_session().unwrap(),
        Some(PreviousSession {
            release: "1.0.0".to_string(),
            panic_fingerprint: None,
        })
    );

    marker
        .begin_session("1.0.0", at(2026, 9, 13, 11))
        .expect("begin session");
    marker.clear().expect("normal exit clears marker");
    assert_eq!(marker.take_previous_session().unwrap(), None);
}
