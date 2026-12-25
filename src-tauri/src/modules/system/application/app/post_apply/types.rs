use super::*;

/// The reason an overlay snapshot was requested. Keeping this typed makes it
/// possible to force only authority-boundary refreshes while normal watcher
/// bursts remain idempotent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlaySyncCause {
    Startup,
    FirstIndex,
    GameActivated,
    ModsRootChanged,
    ImporterRootChanged,
    EffectiveModsChanged,
    EffectiveIniChanged,
    CollectionApplied,
    SafeModeChanged,
    SettingsChanged,
    CatalogChanged,
    Recovery,
}

impl OverlaySyncCause {
    pub(super) fn forces_publish(self) -> bool {
        matches!(
            self,
            Self::FirstIndex | Self::ModsRootChanged | Self::ImporterRootChanged | Self::Recovery
        )
    }

    pub(super) fn requires_game_reload(self) -> bool {
        matches!(
            self,
            Self::EffectiveModsChanged
                | Self::EffectiveIniChanged
                | Self::CollectionApplied
                | Self::SafeModeChanged
                | Self::ModsRootChanged
                | Self::ImporterRootChanged
                | Self::Recovery
        )
    }
}

/// Resulting runtime state for one changed mod. The stable database ID lets a
/// disable remove the old contribution even when the folder was renamed as
/// part of the same mutation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeModOutcome {
    Enabled,
    Disabled,
}

/// One committed mod mutation supplied to an incremental runtime sync.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeModChange {
    pub mod_id: String,
    pub folder_path: ModFolderPath,
    pub outcome: RuntimeModOutcome,
}

/// Input scope for a KeyViewer runtime generation. Existing callers use
/// `Full`; mutation callers can supply their committed per-mod outcomes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimeSyncRequest {
    Full,
    Scoped { changes: Vec<RuntimeModChange> },
    ScopedRoots { roots: Vec<ModFolderPath> },
}

impl RuntimeSyncRequest {
    pub(super) fn merge_pending(self, newer: Self) -> Self {
        match (self, newer) {
            (Self::Full, _) | (_, Self::Full) => Self::Full,
            (Self::Scoped { changes: older }, Self::Scoped { changes: newer }) => {
                let mut merged = BTreeMap::new();
                for change in older.into_iter().chain(newer) {
                    merged.insert(change.mod_id.clone(), change);
                }
                Self::Scoped {
                    changes: merged.into_values().collect(),
                }
            }
            (Self::ScopedRoots { roots: older }, Self::ScopedRoots { roots: newer }) => {
                let mut merged = BTreeMap::new();
                for root in older.into_iter().chain(newer) {
                    let key = root.as_stored().replace('\\', "/").to_ascii_lowercase();
                    merged.insert(key, root);
                }
                if merged.len() > MAX_SCOPED_ROOTS {
                    Self::Full
                } else {
                    Self::ScopedRoots {
                        roots: merged.into_values().collect(),
                    }
                }
            }
            // A direct-ID mutation and a subtree mutation can describe the
            // same rename from opposite sides. Without old/new root identity,
            // merging them incrementally is ambiguous; rebuild from DB+disk.
            (Self::Scoped { .. }, Self::ScopedRoots { .. })
            | (Self::ScopedRoots { .. }, Self::Scoped { .. }) => Self::Full,
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct RuntimeSyncRevisionState {
    pub(super) revision: u64,
    pub(super) pending: Option<RuntimeSyncRequest>,
    pub(super) reload_required: bool,
}

/// Publication is deliberately separate from input replay. A published
/// snapshot is not proof that 3DMigoto has already loaded it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimeSyncPublication {
    Published,
    Unchanged,
    Skipped,
    Superseded,
    FailedBeforePublish,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimeReloadOutcome {
    NotRequired,
    ReloadSent {
        binding: String,
    },
    NeedsManualReload {
        binding: Option<String>,
        reason: String,
    },
}

#[derive(Debug, Clone, serde::Serialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeSyncPublicationStatus {
    Published,
    Unchanged,
    Skipped,
    Failed,
}

#[derive(Debug, Clone, serde::Serialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeReloadStatus {
    NotRequired,
    Sent,
    Manual,
}

#[derive(Debug, Clone, serde::Serialize, specta::Type, PartialEq, Eq)]
pub struct KeyViewerRuntimeDiagnostics {
    pub last_sync_unix_ms: Option<i64>,
    pub publication: Option<RuntimeSyncPublicationStatus>,
    pub reload: Option<RuntimeReloadStatus>,
    pub reload_binding: Option<String>,
    pub cleanup_automatic_disabled: bool,
    #[serde(default)]
    pub diagnostics: Vec<String>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, specta::Type, PartialEq, Eq)]
pub struct KeyViewerBindingConflictDto {
    pub canonical_key: String,
    pub display_binding: String,
    pub entries: Vec<String>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, specta::Type, PartialEq, Eq)]
pub struct KeyViewerPreviewPanelDto {
    pub object_name: String,
    pub object_type: String,
    pub confidence: String,
    pub sentinel_tier: String,
    pub sentinel_count: u32,
    pub source_mods: Vec<String>,
    pub rendered_text: String,
    pub pages: Vec<String>,
    pub page_count: u32,
    #[serde(default)]
    pub conflicts: Vec<KeyViewerBindingConflictDto>,
    /// Optional base64 PNG data URLs per page when `render_mode == card_image`.
    #[serde(default)]
    pub card_pages: Vec<String>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, specta::Type, PartialEq, Eq)]
pub struct KeyViewerPreviewDto {
    pub text_namespace: String,
    pub renderer_available: bool,
    pub callback_slots: Vec<String>,
    pub reload_binding: Option<String>,
    pub diagnostics: Vec<String>,
    pub panels: Vec<KeyViewerPreviewPanelDto>,
    pub unmatched_enabled_mods: Vec<String>,
}

#[derive(Debug, Clone)]
pub(super) struct RuntimeSyncSnapshot {
    pub(super) last_sync_unix_ms: i64,
    pub(super) publication: RuntimeSyncPublicationStatus,
    pub(super) reload: RuntimeReloadStatus,
    pub(super) reload_binding: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeSyncResult {
    pub cause: OverlaySyncCause,
    pub publication: RuntimeSyncPublication,
    pub reload: RuntimeReloadOutcome,
    pub failure: Option<String>,
}

impl RuntimeSyncResult {
    pub fn is_superseded(&self) -> bool {
        self.publication == RuntimeSyncPublication::Superseded
    }
    /// Preserve a failed sync as an explicit outcome for diagnostics while
    /// allowing mutation/reconcile callers to keep their retry semantics.
    pub fn ensure_success(self) -> Result<Self, AppError> {
        match self.failure.as_deref() {
            Some(message) => Err(AppError::Internal(message.to_string())),
            None => Ok(self),
        }
    }

    /// A failed publication needs another event-driven attempt. A manual reload
    /// request does not: its files are already published, but the configured
    /// reload binding could not be resolved or sent.
    pub fn requires_retry(&self) -> bool {
        self.failure.is_some()
    }

    pub fn needs_manual_reload(&self) -> bool {
        matches!(self.reload, RuntimeReloadOutcome::NeedsManualReload { .. })
    }

    /// Message suitable for a committed-mutation warning. This deliberately
    /// includes a manual reload outcome: persistence succeeded, but the user
    /// still needs to reload 3DMigoto before the game can consume the snapshot.
    pub fn diagnostic_message(&self) -> Option<String> {
        if self.is_superseded() {
            return Some("Runtime synchronization was superseded by a newer request; pending work is retained".to_string());
        }
        self.failure.clone().or_else(|| match &self.reload {
            RuntimeReloadOutcome::NeedsManualReload { binding, reason } => {
                let instruction = binding.as_deref().map_or_else(
                    || "reload the active game's 3DMigoto configuration manually".to_string(),
                    |key| format!("press {key} in the active game to reload its configuration"),
                );
                Some(format!("Manual reload required: {instruction}. {reason}"))
            }
            RuntimeReloadOutcome::NotRequired | RuntimeReloadOutcome::ReloadSent { .. } => None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PostApplyPublication {
    Published,
    Unchanged,
    Skipped,
}
