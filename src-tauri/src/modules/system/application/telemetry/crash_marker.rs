use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

use super::{normalize_release, utc_timestamp, ErrorFingerprint, TelemetryError};

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SessionMarkerPayload {
    release: String,
    started_at_utc: String,
    panic_fingerprint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviousSession {
    pub release: String,
    pub panic_fingerprint: Option<String>,
}

/// A small file marker used by startup/shutdown and the panic hook. It contains
/// no raw panic message or paths and does not perform any network I/O.
#[derive(Debug, Clone)]
pub struct CrashMarker {
    path: PathBuf,
}

impl CrashMarker {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn begin_session(
        &self,
        release: &str,
        started_at: DateTime<Utc>,
    ) -> Result<(), TelemetryError> {
        self.write(SessionMarkerPayload {
            release: normalize_release(release),
            started_at_utc: utc_timestamp(started_at),
            panic_fingerprint: None,
        })
    }

    pub fn record_panic(&self, fingerprint: &ErrorFingerprint) -> Result<(), TelemetryError> {
        self.write(SessionMarkerPayload {
            release: fingerprint.release.clone(),
            started_at_utc: utc_timestamp(Utc::now()),
            panic_fingerprint: Some(fingerprint.digest.clone()),
        })
    }

    pub fn take_previous_session(&self) -> Result<Option<PreviousSession>, TelemetryError> {
        if !self.path.exists() {
            return Ok(None);
        }

        let bytes = fs::read(&self.path)?;
        let previous = match serde_json::from_slice::<SessionMarkerPayload>(&bytes) {
            Ok(payload) => PreviousSession {
                release: normalize_release(&payload.release),
                panic_fingerprint: payload.panic_fingerprint.filter(|value| is_digest(value)),
            },
            Err(_) => PreviousSession {
                release: "unknown".to_string(),
                panic_fingerprint: None,
            },
        };
        self.clear()?;
        Ok(Some(previous))
    }

    pub fn clear(&self) -> Result<(), TelemetryError> {
        match fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    fn write(&self, payload: SessionMarkerPayload) -> Result<(), TelemetryError> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let serialized =
            serde_json::to_vec(&payload).map_err(|_| TelemetryError::CrashMarkerSerialization)?;
        fs::write(&self.path, serialized)?;
        Ok(())
    }
}

fn is_digest(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}
