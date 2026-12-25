use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

pub const BRIDGE_DISCOVERY_FILENAME: &str = "mcp-bridge.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BridgeDiscoveryFile {
    pub endpoint: String,
    pub token: String,
    pub pid: u32,
    pub started_at_utc: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BridgeRequestPayload {
    Ping,
    Query(BridgeMutationRequest),
    Mutation(BridgeMutationRequest),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BridgeMutationRequest {
    pub tool_name: String,
    pub game_id: String,
    pub arguments: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BridgeEnvelope {
    pub token: String,
    pub payload: BridgeRequestPayload,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BridgeResponse {
    pub ok: bool,
    pub data: Option<Value>,
    pub error: Option<String>,
}

impl BridgeResponse {
    pub fn success(data: Value) -> Self {
        Self {
            ok: true,
            data: Some(data),
            error: None,
        }
    }

    pub fn failure(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            data: None,
            error: Some(message.into()),
        }
    }
}

pub fn discovery_file_path(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join(BRIDGE_DISCOVERY_FILENAME)
}

const MAX_PID_START_DRIFT_SECS: i64 = 120;

fn is_process_alive_with_start_hint(pid: u32, started_at_utc: Option<&str>) -> bool {
    if pid == 0 {
        return false;
    }
    if pid == std::process::id() {
        return true;
    }
    let mut sys = System::new();
    let target = Pid::from_u32(pid);
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[target]),
        true,
        ProcessRefreshKind::nothing(),
    );
    let Some(process) = sys.process(target) else {
        return false;
    };
    if let Some(raw_started) = started_at_utc {
        if let Ok(expected) = chrono::DateTime::parse_from_rfc3339(raw_started) {
            let proc_start_secs = process.start_time() as i64;
            let expected_secs = expected.timestamp();
            // Reject reused PIDs whose process started well after the discovery file.
            if proc_start_secs > 0 && (proc_start_secs - expected_secs) > MAX_PID_START_DRIFT_SECS {
                return false;
            }
        }
    }
    true
}

/// Reads `mcp-bridge.json` and rejects stale discovery files whose owner PID
/// is no longer running or was reused by a newer process.
pub fn read_live_discovery_file(app_data_dir: &Path) -> Option<BridgeDiscoveryFile> {
    let path = discovery_file_path(app_data_dir);
    let raw = std::fs::read_to_string(&path).ok()?;
    let parsed: BridgeDiscoveryFile = serde_json::from_str(&raw).ok()?;
    if !is_process_alive_with_start_hint(parsed.pid, Some(&parsed.started_at_utc)) {
        return None;
    }
    Some(parsed)
}

pub fn constant_time_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.bytes().zip(b.bytes()) {
        diff |= x ^ y;
    }
    diff == 0
}
