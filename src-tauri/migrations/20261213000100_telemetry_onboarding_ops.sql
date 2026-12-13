-- Add the four onboarding phase operations to telemetry CHECK constraints so
-- onboarding telemetry batches persist instead of failing constraint checks.

PRAGMA foreign_keys = OFF;

CREATE TABLE telemetry_rollups_new (
    day_utc TEXT NOT NULL,
    release TEXT NOT NULL CHECK(length(release) <= 64),
    operation TEXT NOT NULL CHECK(operation IN (
        'onboarding', 'onboarding_preparation', 'onboarding_classification',
        'onboarding_apply', 'onboarding_recheck',
        'classification', 'classification_review', 'auto_match',
        'watcher', 'reconcile', 'toggle', 'bulk_action', 'import', 'extract',
        'collection_apply', 'restore', 'launch', 'error'
    )),
    outcome TEXT NOT NULL CHECK(outcome IN (
        'started', 'success', 'partial', 'failed', 'auto_accepted',
        'needs_review', 'matched', 'unmatched', 'accepted', 'rejected',
        'cancelled', 'triggered', 'overflow'
    )),
    error_code TEXT NOT NULL CHECK(error_code IN (
        'none', 'unknown', 'validation', 'io', 'database', 'network',
        'conflict', 'timeout', 'cancelled', 'panic', 'invariant', 'permission',
        'not_found', 'unsupported', 'external'
    )),
    count INTEGER NOT NULL CHECK(count > 0),
    duration_ms_total INTEGER NOT NULL DEFAULT 0 CHECK(duration_ms_total >= 0),
    duration_sample_count INTEGER NOT NULL DEFAULT 0 CHECK(duration_sample_count >= 0),
    exported_count INTEGER NOT NULL DEFAULT 0 CHECK(exported_count >= 0),
    exported_duration_ms_total INTEGER NOT NULL DEFAULT 0 CHECK(exported_duration_ms_total >= 0),
    exported_duration_sample_count INTEGER NOT NULL DEFAULT 0 CHECK(exported_duration_sample_count >= 0),
    CHECK(exported_count <= count),
    CHECK(exported_duration_ms_total <= duration_ms_total),
    CHECK(exported_duration_sample_count <= duration_sample_count),
    PRIMARY KEY (day_utc, release, operation, outcome, error_code)
) STRICT;

INSERT INTO telemetry_rollups_new
SELECT
    day_utc, release, operation, outcome, error_code,
    count, duration_ms_total, duration_sample_count,
    exported_count, exported_duration_ms_total, exported_duration_sample_count
FROM telemetry_rollups;
DROP TABLE telemetry_rollups;
ALTER TABLE telemetry_rollups_new RENAME TO telemetry_rollups;

CREATE TABLE error_fingerprints_new (
    release TEXT NOT NULL CHECK(length(release) <= 64),
    fingerprint TEXT NOT NULL CHECK(length(fingerprint) = 64),
    operation TEXT NOT NULL CHECK(operation IN (
        'onboarding', 'onboarding_preparation', 'onboarding_classification',
        'onboarding_apply', 'onboarding_recheck',
        'classification', 'classification_review', 'auto_match',
        'watcher', 'reconcile', 'toggle', 'bulk_action', 'import', 'extract',
        'collection_apply', 'restore', 'launch', 'error'
    )),
    error_code TEXT NOT NULL CHECK(error_code IN (
        'none', 'unknown', 'validation', 'io', 'database', 'network',
        'conflict', 'timeout', 'cancelled', 'panic', 'invariant', 'permission',
        'not_found', 'unsupported', 'external'
    )),
    first_seen_at_utc TEXT NOT NULL,
    last_seen_at_utc TEXT NOT NULL,
    occurrence_count INTEGER NOT NULL DEFAULT 1 CHECK(occurrence_count > 0),
    reported_at_utc TEXT,
    PRIMARY KEY (release, fingerprint)
) STRICT;

INSERT INTO error_fingerprints_new
SELECT
    release, fingerprint, operation, error_code,
    first_seen_at_utc, last_seen_at_utc, occurrence_count, reported_at_utc
FROM error_fingerprints;
DROP TABLE error_fingerprints;
ALTER TABLE error_fingerprints_new RENAME TO error_fingerprints;

CREATE TRIGGER telemetry_limit_fingerprints_per_release
BEFORE INSERT ON error_fingerprints
FOR EACH ROW
WHEN (
    SELECT COUNT(*)
    FROM error_fingerprints
    WHERE release = NEW.release
) >= 100
BEGIN
    SELECT RAISE(IGNORE);
END;

CREATE INDEX idx_error_fingerprints_pending_export
    ON error_fingerprints(reported_at_utc, first_seen_at_utc);

CREATE TABLE pending_crash_report_new (
    singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
    release TEXT NOT NULL CHECK(length(release) <= 64),
    operation TEXT NOT NULL CHECK(operation IN (
        'onboarding', 'onboarding_preparation', 'onboarding_classification',
        'onboarding_apply', 'onboarding_recheck',
        'classification', 'classification_review', 'auto_match',
        'watcher', 'reconcile', 'toggle', 'bulk_action', 'import', 'extract',
        'collection_apply', 'restore', 'launch', 'error'
    )),
    error_code TEXT NOT NULL CHECK(error_code IN (
        'none', 'unknown', 'validation', 'io', 'database', 'network',
        'conflict', 'timeout', 'cancelled', 'panic', 'invariant', 'permission',
        'not_found', 'unsupported', 'external'
    )),
    fingerprint TEXT NOT NULL CHECK(length(fingerprint) = 64),
    source TEXT NOT NULL CHECK(source IN ('rust_panic', 'previous_session', 'webview')),
    created_at_utc TEXT NOT NULL
) STRICT;

INSERT INTO pending_crash_report_new
SELECT singleton, release, operation, error_code, fingerprint, source, created_at_utc
FROM pending_crash_report;
DROP TABLE pending_crash_report;
ALTER TABLE pending_crash_report_new RENAME TO pending_crash_report;

PRAGMA foreign_keys = ON;
