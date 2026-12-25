//! Epic 9 duplicate scanner contracts.
//!
//! Namespace boundary:
//! - Commands must use `dup_scan_*` (Epic 9 only).
//! - Types must use `DupScan*` (Epic 9 only).
//! - `check_duplicate_*` remains reserved for Epic 5 collision checks.
//!
//! Schema boundary:
//! - Results are **group-based** (`DupScanGroup` + `DupScanMember`).
//! - A group can contain 2..N members; not limited to pair-only reports.

use serde::{Deserialize, Serialize};

/// Streaming event contract for Epic 9 duplicate scan progress.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", tag = "event", content = "data")]
pub enum DupScanEvent {
    /// Emitted once when a scan session starts.
    #[serde(rename_all = "camelCase")]
    Started {
        scan_id: String,
        game_id: String,
        #[specta(type = f64)]
        total_folders: usize,
    },
    /// Emitted after each processed folder.
    #[serde(rename_all = "camelCase")]
    Progress {
        scan_id: String,
        #[specta(type = f64)]
        processed_folders: usize,
        #[specta(type = f64)]
        total_folders: usize,
        current_folder: String,
        percent: u8,
    },
    /// Emitted when a duplicate group candidate is produced.
    #[serde(rename_all = "camelCase")]
    Match {
        scan_id: String,
        group: DupScanGroup,
    },
    /// Emitted when a scan session finishes normally.
    #[serde(rename_all = "camelCase")]
    Finished {
        scan_id: String,
        #[specta(type = f64)]
        total_groups: usize,
        #[specta(type = f64)]
        total_members: usize,
    },
    /// Emitted when a scan session is cancelled.
    #[serde(rename_all = "camelCase")]
    Cancelled {
        scan_id: String,
        #[specta(type = f64)]
        processed_folders: usize,
        #[specta(type = f64)]
        total_folders: usize,
    },
    /// Emitted when a scan cannot complete because of an error.
    #[serde(rename_all = "camelCase")]
    Failed {
        scan_id: String,
        #[specta(type = f64)]
        processed_folders: usize,
        #[specta(type = f64)]
        total_folders: usize,
        message: String,
    },
}

/// Scan report root.
///
/// Group-based by design: one report contains many groups,
/// and each group contains many members.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DupScanReport {
    pub scan_id: String,
    pub game_id: String,
    pub root_path: String,
    #[specta(type = f64)]
    pub total_groups: usize,
    #[specta(type = f64)]
    pub total_members: usize,
    pub groups: Vec<DupScanGroup>,
}

/// A cluster of potential duplicates with 2..N members.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DupScanGroup {
    pub group_id: String,
    pub confidence_score: u8,
    pub match_reason: String,
    pub is_unsafe: bool,
    pub signals: Vec<DupScanSignal>,
    pub members: Vec<DupScanMember>,
}

/// One mod folder inside a duplicate group.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DupScanMember {
    pub mod_id: Option<String>,
    #[specta(type = f64)]
    pub version: Option<u64>,
    pub folder_path: String,
    pub display_name: String,
    #[specta(type = f64)]
    pub total_size_bytes: u64,
    #[specta(type = f64)]
    pub file_count: u64,
    pub is_safe: bool,
    pub confidence_score: u8,
    pub signals: Vec<DupScanSignal>,
}

/// Normalized evidence signal used in both group and member scopes.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DupScanSignal {
    pub key: String,
    pub detail: String,
    pub score: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DupMemberContext {
    pub folder_key: String,
    pub mod_id: Option<String>,
    pub collection_names: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum DupFileDiffStatus {
    Identical,
    Modified,
    Unique,
    MovedOrRenamed,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DupInspectedMember {
    pub folder_path: String,
    pub display_name: String,
    pub is_enabled: bool,
    pub collection_names: Vec<String>,
    #[specta(type = f64)]
    pub total_size_bytes: u64,
    #[specta(type = f64)]
    pub file_count: u64,
    #[specta(type = Option<f64>)]
    pub modified_at: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DupInspectedFileDiff {
    pub rel_path: String,
    pub status: DupFileDiffStatus,
    /// Ordered to match `DupGroupInspection.members`. `None` when absent in that member.
    #[specta(type = Vec<Option<f64>>)]
    pub member_sizes: Vec<Option<u64>>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DupGroupInspection {
    pub group_id: String,
    pub confidence_score: u8,
    pub can_hardlink: bool,
    pub hardlink_block_reason: Option<String>,
    #[specta(type = f64)]
    pub shared_exact_bytes: u64,
    pub members: Vec<DupInspectedMember>,
    pub files: Vec<DupInspectedFileDiff>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DupInternalAssetGroup {
    pub group_id: String,
    pub mod_id: Option<String>,
    pub mod_display_name: String,
    pub mod_folder_path: String,
    pub is_safe: bool,
    #[specta(type = f64)]
    pub file_size_bytes: u64,
    #[specta(type = f64)]
    pub wasted_bytes: u64,
    pub keeper_path: String,
    pub duplicate_paths: Vec<String>,
    pub can_hardlink: bool,
    pub hardlink_block_reason: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::DupScanEvent;

    #[test]
    fn failed_event_serializes_as_a_distinct_terminal_state() {
        let event = DupScanEvent::Failed {
            scan_id: "scan-1".to_string(),
            processed_folders: 3,
            total_folders: 10,
            message: "read failed".to_string(),
        };

        let json = serde_json::to_value(event).unwrap();
        assert_eq!(json["event"], "failed");
        assert_eq!(json["data"]["message"], "read failed");
    }
}
