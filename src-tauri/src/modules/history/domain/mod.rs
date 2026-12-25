use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum HistoryCategory {
    Move,
    Toggle,
    Collection,
    Classification,
    Import,
    Delete,
    Rename,
    Tooling,
    Backup,
}

impl HistoryCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Move => "move",
            Self::Toggle => "toggle",
            Self::Collection => "collection",
            Self::Classification => "classification",
            Self::Import => "import",
            Self::Delete => "delete",
            Self::Rename => "rename",
            Self::Tooling => "tooling",
            Self::Backup => "backup",
        }
    }

    pub fn from_db(value: &str) -> Self {
        match value {
            "move" => Self::Move,
            "toggle" => Self::Toggle,
            "collection" => Self::Collection,
            "classification" => Self::Classification,
            "import" => Self::Import,
            "delete" => Self::Delete,
            "rename" => Self::Rename,
            "tooling" => Self::Tooling,
            _ => Self::Backup,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum HistoryStatus {
    Undoable,
    Undone,
    Superseded,
    Unavailable,
    InfoOnly,
    Failed,
}

impl HistoryStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Undoable => "undoable",
            Self::Undone => "undone",
            Self::Superseded => "superseded",
            Self::Unavailable => "unavailable",
            Self::InfoOnly => "info_only",
            Self::Failed => "failed",
        }
    }

    pub fn from_db(value: &str) -> Self {
        match value {
            "undoable" => Self::Undoable,
            "undone" => Self::Undone,
            "superseded" => Self::Superseded,
            "unavailable" => Self::Unavailable,
            "info_only" => Self::InfoOnly,
            _ => Self::Failed,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum StepStatus {
    Applied,
    Undone,
    Blocked,
    RecycleBinMissing,
}

impl StepStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Applied => "applied",
            Self::Undone => "undone",
            Self::Blocked => "blocked",
            Self::RecycleBinMissing => "recycle_bin_missing",
        }
    }

    pub fn from_db(value: &str) -> Self {
        match value {
            "applied" => Self::Applied,
            "undone" => Self::Undone,
            "blocked" => Self::Blocked,
            _ => Self::RecycleBinMissing,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct ActionHistoryFilter {
    pub game_id: String,
    pub category: Option<HistoryCategory>,
    pub search: Option<String>,
    pub only_undoable: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[specta(optional)]
    pub only_redoable: Option<bool>,
    #[specta(type = f64)]
    pub limit: u32,
    #[specta(type = f64)]
    pub offset: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct ActionHistoryEntry {
    pub id: String,
    pub game_id: String,
    pub category: HistoryCategory,
    pub action_kind: String,
    pub summary_text: String,
    pub summary_params_json: String,
    pub status: HistoryStatus,
    pub can_undo: bool,
    pub item_count: u32,
    pub checkpoint_id: Option<String>,
    pub undo_parent_id: Option<String>,
    pub delegated_rollback_ref: Option<String>,
    pub contains_unsafe: bool,
    pub created_at: String,
    pub undone_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct ActionHistoryStep {
    pub id: String,
    pub history_id: String,
    pub sequence: u32,
    pub step_kind: String,
    pub target_scope: String,
    pub old_path: Option<String>,
    pub new_path: Option<String>,
    pub quarantine_path: Option<String>,
    pub expected_identity: Option<String>,
    pub before_json: Option<String>,
    pub after_json: Option<String>,
    pub status: StepStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct ActionHistoryPage {
    pub items: Vec<ActionHistoryEntry>,
    #[specta(type = f64)]
    pub total: u64,
    pub has_more: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct ActionHistoryDetail {
    pub entry: ActionHistoryEntry,
    pub steps: Vec<ActionHistoryStep>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewHistoryStep {
    pub sequence: u32,
    pub step_kind: String,
    pub target_scope: String,
    pub old_path: Option<String>,
    pub new_path: Option<String>,
    pub quarantine_path: Option<String>,
    pub expected_identity: Option<String>,
    pub before_json: Option<String>,
    pub after_json: Option<String>,
}

impl NewHistoryStep {
    pub fn simple(
        sequence: u32,
        step_kind: impl Into<String>,
        target_scope: impl Into<String>,
        old_path: Option<String>,
        new_path: Option<String>,
    ) -> Self {
        Self {
            sequence,
            step_kind: step_kind.into(),
            target_scope: target_scope.into(),
            old_path,
            new_path,
            quarantine_path: None,
            expected_identity: None,
            before_json: None,
            after_json: None,
        }
    }

    pub fn tool(
        target_scope: impl Into<String>,
        old_path: Option<String>,
        new_path: Option<String>,
    ) -> Self {
        Self::simple(0, "tool", target_scope, old_path, new_path)
    }

    pub fn with_before_json(mut self, before_json: Option<String>) -> Self {
        self.before_json = before_json;
        self
    }

    pub fn with_after_json(mut self, after_json: Option<String>) -> Self {
        self.after_json = after_json;
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewHistoryRecord {
    pub game_id: String,
    pub category: HistoryCategory,
    pub action_kind: String,
    pub summary_text: String,
    pub summary_params_json: String,
    pub status: HistoryStatus,
    pub can_undo: bool,
    pub checkpoint_id: Option<String>,
    pub undo_parent_id: Option<String>,
    pub delegated_rollback_ref: Option<String>,
    pub source_epoch: Option<String>,
    pub metadata_json: String,
    pub steps: Vec<NewHistoryStep>,
}

impl NewHistoryRecord {
    pub fn info_only(
        game_id: impl Into<String>,
        category: HistoryCategory,
        action_kind: impl Into<String>,
        summary_text: impl Into<String>,
    ) -> Self {
        Self {
            game_id: game_id.into(),
            category,
            action_kind: action_kind.into(),
            summary_text: summary_text.into(),
            summary_params_json: "{}".to_string(),
            status: HistoryStatus::InfoOnly,
            can_undo: false,
            checkpoint_id: None,
            undo_parent_id: None,
            delegated_rollback_ref: None,
            source_epoch: None,
            metadata_json: "{}".to_string(),
            steps: Vec::new(),
        }
    }

    pub fn undoable(
        game_id: impl Into<String>,
        category: HistoryCategory,
        action_kind: impl Into<String>,
        summary_text: impl Into<String>,
    ) -> Self {
        Self {
            status: HistoryStatus::Undoable,
            can_undo: true,
            ..Self::info_only(game_id, category, action_kind, summary_text)
        }
    }

    pub fn with_params(mut self, summary_params_json: impl Into<String>) -> Self {
        self.summary_params_json = summary_params_json.into();
        self
    }

    pub fn with_metadata(mut self, metadata_json: impl Into<String>) -> Self {
        self.metadata_json = metadata_json.into();
        self
    }

    pub fn with_delegated_rollback(mut self, rollback_ref: impl Into<String>) -> Self {
        self.delegated_rollback_ref = Some(rollback_ref.into());
        self
    }

    pub fn with_checkpoint(mut self, checkpoint_id: Option<String>) -> Self {
        self.checkpoint_id = checkpoint_id;
        self
    }

    pub fn with_undo_parent(mut self, undo_parent_id: Option<String>) -> Self {
        self.undo_parent_id = undo_parent_id;
        self
    }

    pub fn with_source_epoch(mut self, source_epoch: Option<String>) -> Self {
        self.source_epoch = source_epoch;
        self
    }

    pub fn with_step(mut self, step: NewHistoryStep) -> Self {
        self.steps.push(step);
        self
    }

    pub fn with_steps(mut self, steps: Vec<NewHistoryStep>) -> Self {
        self.steps = steps;
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct UndoStepPreview {
    pub step_id: String,
    pub sequence: u32,
    pub step_kind: String,
    pub label: String,
    pub can_undo: bool,
    pub blocker: Option<String>,
    pub warning: Option<String>,
    pub requires_recycle_bin: bool,
    pub recycle_bin_found: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct UndoPreviewReport {
    pub history_id: String,
    pub action_kind: String,
    pub summary_text: String,
    pub can_undo: bool,
    pub blockers: Vec<String>,
    pub warnings: Vec<String>,
    pub delegated_command: Option<String>,
    pub has_recycle_bin_missing: bool,
    pub safe_mode_blocked_count: u32,
    pub planned_steps: Vec<UndoStepPreview>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, specta::Type)]
pub struct UndoExecutionOptions {
    #[serde(default)]
    pub allow_partial: bool,
    #[serde(default)]
    pub skip_missing_recycle_bin: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct UndoActionResult {
    pub history_id: String,
    pub inverse_history_id: Option<String>,
    pub reverted_count: u32,
    pub skipped_count: u32,
    pub warnings: Vec<String>,
    pub sync_warning: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct ActionCheckpointSummary {
    pub id: String,
    pub game_id: Option<String>,
    pub trigger_kind: String,
    pub label: String,
    pub is_pinned: bool,
    #[specta(type = f64)]
    pub size_bytes: u64,
    pub mod_count: u32,
    pub object_count: u32,
    pub collection_count: u32,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckpointModEntry {
    pub mod_id: String,
    pub folder_path: String,
    pub folder_path_key: String,
    pub object_id: Option<String>,
    pub object_type: Option<String>,
    pub is_enabled: bool,
    pub is_safe: bool,
    pub safety_source: String,
    pub is_favorite: bool,
    pub is_pinned: bool,
    pub target_skin: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckpointObjectEntry {
    pub id: String,
    pub name: String,
    pub folder_path: String,
    pub object_type: Option<String>,
    pub sub_category: Option<String>,
    pub status: i64,
    pub tags: Option<String>,
    pub metadata: Option<String>,
    pub custom_skins: Option<String>,
    pub matched_entry_key: Option<String>,
    pub matched_alias_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckpointCollectionEntry {
    pub id: String,
    pub name: String,
    pub is_safe: bool,
    pub is_locked: bool,
    pub sync_ini_preferences: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swaplock_mode: Option<String>,
    pub signature: Option<String>,
    pub display_mod_count: i64,
    pub snapshot_json: Option<String>,
    pub mods: Vec<CheckpointCollectionMod>,
    pub objects: Vec<CheckpointCollectionObject>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckpointCollectionMod {
    pub mod_path: String,
    pub mod_path_key: Option<String>,
    pub object_ref_key: String,
    pub preview_path: Option<String>,
    pub node_type: Option<String>,
    pub warnings_json: String,
    pub is_safe: bool,
    pub safety_source: Option<String>,
    pub ini_preferences_json: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckpointCollectionObject {
    pub object_ref_key: String,
    pub object_display_name: Option<String>,
    pub is_enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckpointPayload {
    pub format_version: u32,
    pub game_id: String,
    pub safe_mode_enabled: bool,
    pub active_collection_id: Option<String>,
    pub mods: Vec<CheckpointModEntry>,
    pub objects: Vec<CheckpointObjectEntry>,
    pub collections: Vec<CheckpointCollectionEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct CheckpointRestorePreview {
    pub checkpoint_id: String,
    pub label: String,
    pub mods_to_enable: u32,
    pub mods_to_disable: u32,
    pub missing_mods: Vec<String>,
    pub cold_storage_skipped: Vec<String>,
    pub locked_collections_skipped: Vec<String>,
    pub objects_to_revert: u32,
    pub collections_to_restore: u32,
    pub safe_mode_excluded: u32,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, specta::Type)]
pub struct CheckpointRestoreOptions {
    #[serde(default = "default_true")]
    pub restore_mod_states: bool,
    #[serde(default = "default_true")]
    pub restore_object_metadata: bool,
    #[serde(default)]
    pub restore_collections: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct CheckpointRestoreResult {
    pub checkpoint_id: String,
    pub history_id: String,
    pub toggled_count: u32,
    pub reverted_objects: u32,
    pub restored_collections: u32,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct CollectionRevisionSummary {
    pub id: String,
    pub collection_id: String,
    pub game_id: String,
    pub revision_kind: String,
    pub name: String,
    pub is_safe: bool,
    pub is_locked: bool,
    pub sync_ini_preferences: bool,
    pub display_mod_count: i32,
    pub history_id: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CollectionRevisionSnapshot {
    pub mods: Vec<CheckpointCollectionMod>,
    pub objects: Vec<CheckpointCollectionObject>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct IniDiffLine {
    pub kind: String, // 'same' | 'removed' | 'added'
    pub line_no_live: Option<u32>,
    pub line_no_backup: Option<u32>,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct IniBackupDiff {
    pub file_name: String,
    pub backup_name: String,
    pub generation: u32,
    pub live_hash: String,
    pub backup_hash: String,
    pub truncated: bool,
    pub lines: Vec<IniDiffLine>,
}
