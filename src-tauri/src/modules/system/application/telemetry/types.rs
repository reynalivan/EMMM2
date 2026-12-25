use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::time::Duration;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum TelemetryError {
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("failed to serialize crash marker")]
    CrashMarkerSerialization,
}

macro_rules! str_enum {
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $($variant:ident => $label:expr),+ $(,)?
        }
        with_from_label($default:ident)
    ) => {
        str_enum! {
            $(#[$meta])*
            $vis enum $name {
                $($variant => $label),+
            }
        }
        impl $name {
            pub fn from_label(value: &str) -> Self {
                match value {
                    $($label => Self::$variant,)+
                    _ => Self::$default,
                }
            }
        }
    };
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $($variant:ident => $label:expr),+ $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        $vis enum $name {
            $($variant),+
        }
        impl $name {
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $label),+
                }
            }
        }
    };
}

str_enum! {
    #[derive(Serialize, Deserialize)]
    pub enum TelemetryOperation {
        Onboarding => "onboarding",
        OnboardingPreparation => "onboarding_preparation",
        OnboardingClassification => "onboarding_classification",
        OnboardingApply => "onboarding_apply",
        OnboardingRecheck => "onboarding_recheck",
        Classification => "classification",
        ClassificationReview => "classification_review",
        AutoMatch => "auto_match",
        Watcher => "watcher",
        Reconcile => "reconcile",
        Toggle => "toggle",
        BulkAction => "bulk_action",
        Import => "import",
        Extract => "extract",
        CollectionApply => "collection_apply",
        Restore => "restore",
        Launch => "launch",
        Error => "error",
    }
    with_from_label(Error)
}

str_enum! {
    #[derive(Serialize, Deserialize)]
    pub enum TelemetryOutcome {
        Started => "started",
        Success => "success",
        Partial => "partial",
        Failed => "failed",
        AutoAccepted => "auto_accepted",
        NeedsReview => "needs_review",
        Matched => "matched",
        Unmatched => "unmatched",
        Accepted => "accepted",
        Rejected => "rejected",
        Cancelled => "cancelled",
        Triggered => "triggered",
        Overflow => "overflow",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TelemetryErrorCode {
    None,
    Unknown,
    Validation,
    Io,
    Database,
    Network,
    Conflict,
    Timeout,
    Cancelled,
    Panic,
    Invariant,
    Permission,
    NotFound,
    Unsupported,
    External,
}

impl TelemetryErrorCode {
    pub fn from_label(value: &str) -> Self {
        match value {
            "validation" => Self::Validation,
            "io" => Self::Io,
            "database" => Self::Database,
            "network" => Self::Network,
            "conflict" => Self::Conflict,
            "timeout" => Self::Timeout,
            "cancelled" => Self::Cancelled,
            "panic" => Self::Panic,
            "invariant" => Self::Invariant,
            "permission" => Self::Permission,
            "not_found" => Self::NotFound,
            "unsupported" => Self::Unsupported,
            "external" => Self::External,
            _ => Self::Unknown,
        }
    }

    pub fn from_app_error(error: &crate::shared::errors::AppError) -> Self {
        match error {
            crate::shared::errors::AppError::RuntimeState(_) => Self::Invariant,
            crate::shared::errors::AppError::Collection(error) => match error {
                crate::shared::errors::CollectionError::NotFound { .. }
                | crate::shared::errors::CollectionError::MissingMods { .. } => Self::NotFound,
                crate::shared::errors::CollectionError::DuplicateName { .. } => Self::Conflict,
                crate::shared::errors::CollectionError::Validation(_) => Self::Validation,
                crate::shared::errors::CollectionError::Db(_) => Self::Database,
                crate::shared::errors::CollectionError::RuntimeState(_) => Self::Invariant,
                crate::shared::errors::CollectionError::Io(_) => Self::Io,
                crate::shared::errors::CollectionError::FileLock { .. }
                | crate::shared::errors::CollectionError::FileInUse { .. }
                | crate::shared::errors::CollectionError::PathBusy { .. } => Self::External,
            },
            crate::shared::errors::AppError::Metadata(error) => match error {
                crate::shared::errors::MetadataError::FileLock { .. }
                | crate::shared::errors::MetadataError::PathBusy { .. } => Self::External,
                crate::shared::errors::MetadataError::Security(_) => Self::Permission,
                crate::shared::errors::MetadataError::NotFound(_) => Self::NotFound,
                crate::shared::errors::MetadataError::Io(_) => Self::Io,
                crate::shared::errors::MetadataError::Db(_) => Self::Database,
                crate::shared::errors::MetadataError::Validation(_) => Self::Validation,
            },
            crate::shared::errors::AppError::Browser(error) => match error {
                crate::shared::errors::BrowserError::InvalidUrl(_)
                | crate::shared::errors::BrowserError::InvalidSetting(_)
                | crate::shared::errors::BrowserError::JobIncomplete { .. } => Self::Validation,
                crate::shared::errors::BrowserError::Download(_) => Self::Network,
                crate::shared::errors::BrowserError::QueueFull
                | crate::shared::errors::BrowserError::DownloadAlreadyActive => Self::Conflict,
                crate::shared::errors::BrowserError::DownloadConfirmationUnavailable => {
                    Self::NotFound
                }
                crate::shared::errors::BrowserError::Io(_) => Self::Io,
                crate::shared::errors::BrowserError::Db(_) => Self::Database,
                crate::shared::errors::BrowserError::WindowUnavailable
                | crate::shared::errors::BrowserError::WebviewNotFound { .. }
                | crate::shared::errors::BrowserError::Import(_)
                | crate::shared::errors::BrowserError::QueueClosed => Self::External,
            },
            crate::shared::errors::AppError::Scanner(error) => match error {
                crate::shared::errors::ScannerError::Security(_)
                | crate::shared::errors::ScannerError::PathEscape { .. } => Self::Permission,
                crate::shared::errors::ScannerError::PathNotFound { .. }
                | crate::shared::errors::ScannerError::NotADirectory { .. } => Self::NotFound,
                crate::shared::errors::ScannerError::Parse { .. }
                | crate::shared::errors::ScannerError::Validation(_) => Self::Validation,
                crate::shared::errors::ScannerError::Network(_) => Self::Network,
                crate::shared::errors::ScannerError::Io(_) => Self::Io,
                crate::shared::errors::ScannerError::Db(_) => Self::Database,
            },
            crate::shared::errors::AppError::Security(_) => Self::Permission,
            crate::shared::errors::AppError::NotFound(_)
            | crate::shared::errors::AppError::RuntimePathNotFound { .. } => Self::NotFound,
            crate::shared::errors::AppError::Internal(_) => Self::Invariant,
            crate::shared::errors::AppError::Db(_) => Self::Database,
            crate::shared::errors::AppError::Validation(_)
            | crate::shared::errors::AppError::ArchivePasswordRequired
            | crate::shared::errors::AppError::ArchivePasswordIncorrect => Self::Validation,
            crate::shared::errors::AppError::ArchiveUnsupported { .. } => Self::Unsupported,
            crate::shared::errors::AppError::Io(_) => Self::Io,
            crate::shared::errors::AppError::DuplicateConflict(_) => Self::Conflict,
            crate::shared::errors::AppError::FileLock { .. }
            | crate::shared::errors::AppError::FileInUse { .. }
            | crate::shared::errors::AppError::PathBusy { .. } => Self::External,
            crate::shared::errors::AppError::ObjectHasMods(_)
            | crate::shared::errors::AppError::ExplorerSnapshotExpired => Self::Conflict,
            crate::shared::errors::AppError::Cancelled => Self::Cancelled,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Unknown => "unknown",
            Self::Validation => "validation",
            Self::Io => "io",
            Self::Database => "database",
            Self::Network => "network",
            Self::Conflict => "conflict",
            Self::Timeout => "timeout",
            Self::Cancelled => "cancelled",
            Self::Panic => "panic",
            Self::Invariant => "invariant",
            Self::Permission => "permission",
            Self::NotFound => "not_found",
            Self::Unsupported => "unsupported",
            Self::External => "external",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TelemetryEvent {
    pub operation: TelemetryOperation,
    pub outcome: TelemetryOutcome,
    pub error_code: TelemetryErrorCode,
    pub duration: Option<Duration>,
}

impl TelemetryEvent {
    pub const fn new(
        operation: TelemetryOperation,
        outcome: TelemetryOutcome,
        error_code: TelemetryErrorCode,
    ) -> Self {
        Self {
            operation,
            outcome,
            error_code,
            duration: None,
        }
    }

    pub const fn with_duration(mut self, duration: Duration) -> Self {
        self.duration = Some(duration);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TelemetryRollup {
    pub day_utc: String,
    pub release: String,
    pub operation: String,
    pub outcome: String,
    pub error_code: String,
    pub count: i64,
    pub duration_ms_total: i64,
    pub duration_sample_count: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorFingerprint {
    pub release: String,
    pub operation: TelemetryOperation,
    pub error_code: TelemetryErrorCode,
    pub digest: String,
}

impl ErrorFingerprint {
    pub fn from_stack_frame(
        release: &str,
        operation: TelemetryOperation,
        error_code: TelemetryErrorCode,
        top_stack_frame: Option<&str>,
    ) -> Self {
        let release = normalize_release(release);
        let mut hasher = Sha256::new();
        hasher.update(release.as_bytes());
        hasher.update([0]);
        hasher.update(operation.as_str().as_bytes());
        hasher.update([0]);
        hasher.update(error_code.as_str().as_bytes());
        hasher.update([0]);
        if let Some(frame) = top_stack_frame {
            hasher.update(frame.as_bytes());
        }

        Self {
            release,
            operation,
            error_code,
            digest: format!("{:x}", hasher.finalize()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FingerprintRecord {
    pub fingerprint: ErrorFingerprint,
    pub first_seen_at_utc: String,
    pub last_seen_at_utc: String,
    pub occurrence_count: i64,
    pub reported_at_utc: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FingerprintDisposition {
    New(FingerprintRecord),
    Existing(FingerprintRecord),
    SuppressedAtCapacity,
    SuppressedWithoutConsent,
}

str_enum! {
    pub enum CrashSource {
        RustPanic => "rust_panic",
        PreviousSession => "previous_session",
        Webview => "webview",
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingCrashReport {
    pub fingerprint: ErrorFingerprint,
    pub source: CrashSource,
    pub created_at_utc: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TelemetryExportState {
    pub last_attempt_at_utc: Option<String>,
    pub last_success_at_utc: Option<String>,
    pub last_status: ExportStatus,
}

str_enum! {
    pub enum ExportStatus {
        Never => "never",
        Success => "success",
        Failed => "failed",
    }
    with_from_label(Never)
}

impl ExportStatus {
    pub(super) fn parse(value: &str) -> Self {
        Self::from_label(value)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CleanupStats {
    pub rollups: u64,
    pub fingerprints: u64,
    pub pending_crash_reports: u64,
}

pub(super) fn normalize_release(value: &str) -> String {
    let value = value.trim();
    if value.is_empty()
        || value.len() > 64
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-' | b'+'))
    {
        return "unknown".to_string();
    }
    value.to_string()
}

pub(super) fn duration_to_i64_millis(duration: Duration) -> i64 {
    i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
}

pub(super) fn utc_day(value: DateTime<Utc>) -> String {
    value.format("%Y-%m-%d").to_string()
}

pub(super) fn utc_timestamp(value: DateTime<Utc>) -> String {
    value.to_rfc3339_opts(SecondsFormat::Secs, true)
}
