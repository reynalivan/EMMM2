use std::collections::BTreeMap;

use crate::modules::library::api::ini::document::KeyBinding;

use super::matcher::MatchResult;

#[derive(Debug, Clone, Default)]
pub struct SourceKeyBinding {
    pub mod_name: String,
    pub keybinds: Vec<KeyBinding>,
    /// Optional lowercased `[Key*]` section -> compact ASCII cycle summary (e.g. `(On / Off)`).
    pub cycle_summaries: BTreeMap<String, String>,
    /// Optional lowercased `[Key*]` section -> inferred human label from controlled `$var` or comment.
    pub control_labels: BTreeMap<String, String>,
    /// `true` when any `[Key*]` condition in this mod checks `$lock` or `$swaplock`.
    pub has_lock_guard: bool,
    /// `true` when this mod contains its own `PrintText`/`TextParams` HUD renderer.
    pub has_builtin_hud: bool,
    /// Optional key binding from `[KeyHelp]` if present.
    pub help_key: Option<String>,
}

/// Observer metadata and its bindings stay together through generation.
#[derive(Debug, Clone)]
pub struct KeyViewerPanel {
    pub match_result: MatchResult,
    pub sources: Vec<SourceKeyBinding>,
}
