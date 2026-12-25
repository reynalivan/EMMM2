//! OS-level global hotkey manager — types, configuration, and debounce/lock logic.
//!
//! This module owns the testable business logic for hotkey handling:
//! - `HotkeyAction` enum for dispatching
//! - `HotkeyConfig` for user-configurable key bindings
//! - `HotkeyState` for debounce/cooldown + `switch_lock` mutual exclusion
//!
//! OS integration is owned by `manager.rs` through Tauri's global-shortcut
//! plugin. Safe Mode and preset actions operate on the selected game regardless
//! of foreground application; overlay/reload chords are replayed through `reload.rs` only after the shared
//! system game detector confirms the game window is focused.

pub mod cycle_preset;
pub mod deferred_reload;
pub mod focus;
pub mod manager;
pub mod notice;
pub mod reload;
pub mod safe_mode;
mod validation;

#[cfg(test)]
mod tests;

use std::time::{Duration, Instant};

use crate::shared::errors::AppError;
use serde::{Deserialize, Serialize};

// ─── Action Types ────────────────────────────────────────────────────────────

/// All actions that can be triggered by a global hotkey.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
pub enum HotkeyAction {
    /// Apply or remove the per-game Safe Mode filter (default: F5).
    ToggleSafeMode,
    /// Switch to next Collection preset (default: Ctrl+F5).
    NextPreset,
    /// Switch to previous Collection preset (default: Shift+F5).
    PrevPreset,
    /// Toggle KeyViewer overlay visibility (default: F7).
    ToggleOverlay,
}

impl HotkeyAction {
    /// Every action exposed in Settings and registered while global hotkeys
    /// are enabled. Overlay input is replayed only after the active game has
    /// been confirmed as the foreground process.
    pub const ALL: [HotkeyAction; 4] = [
        HotkeyAction::ToggleSafeMode,
        HotkeyAction::NextPreset,
        HotkeyAction::PrevPreset,
        HotkeyAction::ToggleOverlay,
    ];

    /// The subset that Tauri registers as OS-level shortcuts.
    pub const OS_ACTIONS: [HotkeyAction; 4] = [
        HotkeyAction::ToggleSafeMode,
        HotkeyAction::NextPreset,
        HotkeyAction::PrevPreset,
        HotkeyAction::ToggleOverlay,
    ];
}

// ─── Configuration ───────────────────────────────────────────────────────────

fn default_preset_shortcut_enabled() -> bool {
    true
}

/// Direct per-collection global hotkey binding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct PresetHotkeyBinding {
    pub id: String,
    pub game_id: String,
    pub collection_id: String,
    pub shortcut: String,
    #[serde(default = "default_preset_shortcut_enabled")]
    pub enabled: bool,
}

/// Hotkey configuration — persisted in AppSettings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct HotkeyConfig {
    /// Whether hotkeys are globally enabled.
    pub enabled: bool,
    /// Key binding strings (e.g. "F5", "Shift+F5").
    #[serde(default = "default_safe_mode_key")]
    pub safe_mode: String,
    #[serde(default = "default_next_preset_key")]
    pub next_preset: String,
    #[serde(default = "default_prev_preset_key")]
    pub prev_preset: String,
    #[serde(default = "default_overlay_key")]
    pub toggle_overlay: String,
    /// Whether the preset status banner is rendered in the generated overlay.
    #[serde(default)]
    pub preset_status_overlay_enabled: bool,
    /// Whether a transient native notice may be shown over the focused game.
    #[serde(default)]
    pub game_notification_overlay_enabled: bool,
    /// Queue an F10 reload when mutations occur while game is unfocused and fire once on focus return.
    #[serde(default)]
    #[specta(optional)]
    pub auto_reload_on_game_focus: bool,
    /// Opt-in (default OFF): temporarily focus the game window when manual reload is triggered.
    #[serde(default)]
    #[specta(optional)]
    pub auto_focus_on_manual_reload: bool,
    /// Restore the previously focused window after sending a manual reload chord.
    #[serde(default = "default_restore_focus_after_reload")]
    #[specta(optional)]
    pub restore_focus_after_reload: bool,
    /// Direct Collection shortcut bindings scoped per game.
    #[serde(default)]
    #[specta(optional)]
    pub preset_shortcuts: Vec<PresetHotkeyBinding>,
}

fn default_safe_mode_key() -> String {
    "F5".to_string()
}

fn default_next_preset_key() -> String {
    "Ctrl+F5".to_string()
}

fn default_prev_preset_key() -> String {
    "Shift+F5".to_string()
}

fn default_overlay_key() -> String {
    "F7".to_string()
}

fn default_restore_focus_after_reload() -> bool {
    true
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            safe_mode: default_safe_mode_key(),
            next_preset: default_next_preset_key(),
            prev_preset: default_prev_preset_key(),
            toggle_overlay: default_overlay_key(),
            preset_status_overlay_enabled: false,
            game_notification_overlay_enabled: false,
            auto_reload_on_game_focus: false,
            auto_focus_on_manual_reload: false,
            restore_focus_after_reload: default_restore_focus_after_reload(),
            preset_shortcuts: Vec::new(),
        }
    }
}

const HOTKEY_MUTATION_COOLDOWN: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum KeyViewerOverlayPosition {
    #[default]
    BottomLeft,
    TopLeft,
    TopRight,
    BottomRight,
}

/// Display aspect ratio used to keep normalized overlay boxes proportional across widescreen monitors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
pub enum KeyViewerAspectRatio {
    #[default]
    #[serde(rename = "standard_16x9")]
    Standard16x9,
    #[serde(rename = "ultrawide_21x9")]
    Ultrawide21x9,
    #[serde(rename = "compact_16x10")]
    Compact16x10,
}

fn default_overlay_scale_pct() -> u8 {
    92
}

fn default_overlay_width_pct() -> u8 {
    20
}

fn default_page_next_key() -> String {
    "VK_NEXT".to_string()
}

fn default_page_prev_key() -> String {
    "VK_PRIOR".to_string()
}

fn default_overlay_bg_opacity_pct() -> u8 {
    92
}

fn default_compact_text() -> bool {
    true
}

/// Visual contrast preset used when generating KeyViewer `TextParams`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum KeyViewerOverlayTheme {
    #[default]
    DarkGlass,
    LightGlass,
    AmberContrast,
}

/// Renderer mode for the 3DMigoto in-game KeyViewer (`F7`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum KeyViewerRenderMode {
    #[default]
    TextOnly,
    CardImage,
}

/// KeyViewer-specific configuration — persisted in AppSettings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct KeyViewerConfig {
    /// Whether KeyViewer generation is enabled.
    pub enabled: bool,
    /// Viewport corner where the KeyViewer character panel renders.
    #[serde(default)]
    #[specta(optional)]
    pub overlay_position: KeyViewerOverlayPosition,
    /// Text scale percentage (75..=140, default 92).
    #[serde(default = "default_overlay_scale_pct")]
    #[specta(optional)]
    pub overlay_scale_pct: u8,
    /// Compact keycap-first single-line formatting per binding (`[K / J]  Coat`).
    #[serde(default = "default_compact_text")]
    #[specta(optional)]
    pub compact_text: bool,
    /// Show cycle option labels / `[N states]` summaries after bindings (off by default to keep overlay focused).
    #[serde(default)]
    #[specta(optional)]
    pub show_cycle_summary: bool,
    /// Display aspect ratio for horizontal NDC width compensation.
    #[serde(default)]
    #[specta(optional)]
    pub overlay_aspect_ratio: KeyViewerAspectRatio,
    /// Panel width as viewport percentage (15..=40, default 20 at 16:9).
    #[serde(default = "default_overlay_width_pct")]
    #[specta(optional)]
    pub overlay_width_pct: u8,
    /// Horizontal viewport nudge (-40..=40, 1% steps = 0.01 NDC).
    #[serde(default)]
    #[specta(optional)]
    pub overlay_offset_x_pct: i8,
    /// Vertical viewport nudge (-40..=40, 1% steps = 0.01 NDC).
    #[serde(default)]
    #[specta(optional)]
    pub overlay_offset_y_pct: i8,
    /// 3DMigoto binding used to advance to the next KeyViewer page in-game.
    #[serde(default = "default_page_next_key")]
    #[specta(optional)]
    pub page_next_key: String,
    /// 3DMigoto binding used to return to the previous KeyViewer page in-game.
    #[serde(default = "default_page_prev_key")]
    #[specta(optional)]
    pub page_prev_key: String,
    /// Panel background opacity percentage (35..=98, default 92).
    #[serde(default = "default_overlay_bg_opacity_pct")]
    #[specta(optional)]
    pub overlay_bg_opacity_pct: u8,
    /// Color contrast theme for in-game KeyViewer text and background.
    #[serde(default)]
    #[specta(optional)]
    pub overlay_theme: KeyViewerOverlayTheme,
    /// Render mode for in-game KeyViewer (`text_only` PrintText vs `card_image` textured quad).
    #[serde(default)]
    #[specta(optional)]
    pub render_mode: KeyViewerRenderMode,
    /// Wrap KeyViewer `[Present]` rendering with an active-character frame guard (`$emmm_kv_frame_panel >= 0`).
    #[serde(default)]
    #[specta(optional)]
    pub active_guard_enabled: bool,
    /// Emit `post $emmm_kv_active = 0` in `[Present]` to prevent cross-character overlay bleed.
    #[serde(default)]
    #[specta(optional)]
    pub reset_active_on_present: bool,
    /// Emit persistent in-game drag variables (`$emmm_gui_mx`/`$emmm_gui_my`) and cursor fallback helper.
    #[serde(default)]
    #[specta(optional)]
    pub ingame_drag_enabled: bool,
}

impl Default for KeyViewerConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            overlay_position: KeyViewerOverlayPosition::BottomLeft,
            overlay_scale_pct: default_overlay_scale_pct(),
            compact_text: default_compact_text(),
            show_cycle_summary: false,
            overlay_aspect_ratio: KeyViewerAspectRatio::Standard16x9,
            overlay_width_pct: default_overlay_width_pct(),
            overlay_offset_x_pct: 0,
            overlay_offset_y_pct: 0,
            page_next_key: default_page_next_key(),
            page_prev_key: default_page_prev_key(),
            overlay_bg_opacity_pct: default_overlay_bg_opacity_pct(),
            overlay_theme: KeyViewerOverlayTheme::DarkGlass,
            render_mode: KeyViewerRenderMode::TextOnly,
            active_guard_enabled: false,
            reset_active_on_present: false,
            ingame_drag_enabled: false,
        }
    }
}

// ─── Debounce + Switch Lock ──────────────────────────────────────────────────

/// Manages debounce cooldown and mutual exclusion (switch_lock) for hotkey actions.
///
/// **Invariant:** While `switch_lock` is held, ALL incoming hotkey events are dropped.
/// The cooldown prevents rapid re-triggering even after lock release.
pub struct HotkeyState {
    /// Whether an action is currently executing (mutex gate).
    switch_lock: bool,
    /// Timestamp of the last accepted hotkey trigger.
    last_trigger: Option<Instant>,
    /// Cooldown duration.
    cooldown: Duration,
}

impl HotkeyState {
    /// Create the state with the fixed mutation cooldown.
    pub fn new() -> Self {
        Self {
            switch_lock: false,
            last_trigger: None,
            cooldown: HOTKEY_MUTATION_COOLDOWN,
        }
    }

    #[cfg(test)]
    fn new_for_test(cooldown: Duration) -> Self {
        Self {
            switch_lock: false,
            last_trigger: None,
            cooldown,
        }
    }

    /// Try to acquire the switch lock for an action.
    ///
    /// Returns `true` if the action should proceed:
    /// - `switch_lock` is not held
    /// - Cooldown period has elapsed since last trigger
    ///
    /// Returns `false` (drop the input) if either guard fails.
    pub fn try_acquire(&mut self) -> bool {
        if self.switch_lock {
            return false;
        }

        if let Some(last) = self.last_trigger {
            if last.elapsed() < self.cooldown {
                return false;
            }
        }

        self.switch_lock = true;
        self.last_trigger = Some(Instant::now());
        true
    }

    /// Release the switch lock after action completes (success or failure).
    pub fn release(&mut self) {
        self.switch_lock = false;
    }

    /// Check if the switch lock is currently held.
    pub fn is_locked(&self) -> bool {
        self.switch_lock
    }

    /// Check if cooldown has elapsed since last trigger.
    pub fn is_cooldown_active(&self) -> bool {
        self.last_trigger
            .map(|t| t.elapsed() < self.cooldown)
            .unwrap_or(false)
    }
}

impl Default for HotkeyState {
    fn default() -> Self {
        Self::new()
    }
}

/// Map an action enum to its key string from the config. The only place the
/// action → config-field mapping is written; everything else derives from it.
pub fn get_key_string(config: &HotkeyConfig, action: HotkeyAction) -> &str {
    match action {
        HotkeyAction::ToggleSafeMode => &config.safe_mode,
        HotkeyAction::NextPreset => &config.next_preset,
        HotkeyAction::PrevPreset => &config.prev_preset,
        HotkeyAction::ToggleOverlay => &config.toggle_overlay,
    }
}

/// Validate and normalize a binding before it is registered or emitted into a
/// generated 3DMigoto `key =` line. Settings are untrusted input: a newline or
/// INI delimiter here could add arbitrary directives to the overlay file.
pub fn validate_3dmigoto_binding(key_str: &str) -> Result<String, AppError> {
    if key_str.chars().any(|character| {
        character.is_control() || matches!(character, ';' | '#' | '=' | '\\' | '/')
    }) {
        return Err(AppError::Validation(
            "Hotkey contains a disallowed control character or INI delimiter".to_string(),
        ));
    }

    let normalized = key_str.trim().replace(' ', "").to_ascii_lowercase();
    let tokens: Vec<&str> = normalized.split('+').collect();
    if normalized.is_empty() || tokens.iter().any(|token| token.is_empty()) {
        return Err(AppError::Validation("Hotkey cannot be empty".to_string()));
    }
    if tokens.len() > 4 {
        return Err(AppError::Validation(
            "Hotkey has too many modifiers".to_string(),
        ));
    }

    let (main, modifiers) = tokens
        .split_last()
        .expect("validated non-empty shortcut has a main key");
    let mut seen_modifiers = std::collections::HashSet::new();
    for modifier in modifiers {
        if !matches!(
            *modifier,
            "ctrl"
                | "control"
                | "shift"
                | "alt"
                | "meta"
                | "win"
                | "super"
                | "no_ctrl"
                | "no_shift"
                | "no_alt"
        ) {
            return Err(AppError::Validation(format!(
                "Unsupported hotkey modifier '{modifier}'"
            )));
        }
        if !seen_modifiers.insert(*modifier) {
            return Err(AppError::Validation(format!(
                "Hotkey repeats modifier '{modifier}'"
            )));
        }
    }

    let valid_main = matches!(*main, "[" | "]")
        || main
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '_');
    if !valid_main
        || matches!(
            *main,
            "ctrl"
                | "control"
                | "shift"
                | "alt"
                | "meta"
                | "win"
                | "super"
                | "no_ctrl"
                | "no_shift"
                | "no_alt"
        )
    {
        return Err(AppError::Validation(format!(
            "Unsupported hotkey main key '{main}'"
        )));
    }

    Ok(normalized)
}

/// Splits a 3DMigoto binding into tokens across whitespace and `+` delimiters,
/// preserving standalone `+` key tokens such as `CTRL++`.
pub fn tokenize_3dmigoto_binding(value: &str) -> Vec<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let mut tokens = Vec::new();
    let mut current = String::new();
    for ch in trimmed.chars() {
        if ch.is_whitespace() {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
            continue;
        }
        if ch == '+' {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            } else {
                tokens.push("+".to_string());
            }
            continue;
        }
        current.push(ch);
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

/// Normalizes a 3DMigoto binding into sorted modifier tokens + canonical main key
/// so conflict checks match regardless of `VK_` prefix, case, or modifier ordering.
pub fn canonicalize_3dmigoto_binding(value: &str) -> String {
    let tokens = tokenize_3dmigoto_binding(value);
    let Some((raw_main, modifier_tokens)) = tokens.split_last() else {
        return String::new();
    };
    let upper_main = raw_main.to_ascii_uppercase();
    let main_key = upper_main.strip_prefix("VK_").unwrap_or(&upper_main);
    if main_key.is_empty() {
        return String::new();
    }

    let mut normalized_mods = std::collections::BTreeSet::new();
    for modifier in modifier_tokens {
        match modifier.to_ascii_lowercase().as_str() {
            "no_modifiers" => {
                normalized_mods.insert("no_ctrl".to_string());
                normalized_mods.insert("no_alt".to_string());
                normalized_mods.insert("no_shift".to_string());
            }
            "control" => {
                normalized_mods.insert("ctrl".to_string());
            }
            "menu" => {
                normalized_mods.insert("alt".to_string());
            }
            other => {
                normalized_mods.insert(other.to_string());
            }
        }
    }

    let mut parts: Vec<String> = normalized_mods.into_iter().collect();
    parts.push(main_key.to_string());
    parts.join(" ")
}

/// Normalizes a 3DMigoto binding for key-slot grouping by stripping `no_modifiers`
/// and `no_ctrl`/`no_alt`/`no_shift` so `no_modifiers 5` and `5` map to the same slot.
pub fn canonicalize_key_slot_match(value: &str) -> String {
    let tokens = tokenize_3dmigoto_binding(value);
    let Some((raw_main, modifier_tokens)) = tokens.split_last() else {
        return String::new();
    };
    let upper_main = raw_main.to_ascii_uppercase();
    let main_key = upper_main.strip_prefix("VK_").unwrap_or(&upper_main);
    if main_key.is_empty() {
        return String::new();
    }
    let mut active_mods = std::collections::BTreeSet::new();
    for modifier in modifier_tokens {
        match modifier.to_ascii_lowercase().as_str() {
            "no_modifiers" | "no_ctrl" | "no_alt" | "no_shift" => {}
            "control" => {
                active_mods.insert("ctrl".to_string());
            }
            "menu" => {
                active_mods.insert("alt".to_string());
            }
            other => {
                active_mods.insert(other.to_string());
            }
        }
    }
    let mut parts: Vec<String> = active_mods.into_iter().collect();
    parts.push(main_key.to_string());
    parts.join(" ")
}

/// Clamps KeyViewer layout ranges and validates page-flip bindings (INI-only, no OS hijack).
pub(crate) fn validate_keyviewer_configuration(
    keyviewer: &mut KeyViewerConfig,
    hotkeys: &HotkeyConfig,
) -> Result<(), AppError> {
    keyviewer.overlay_scale_pct = keyviewer.overlay_scale_pct.clamp(75, 140);
    keyviewer.overlay_width_pct = keyviewer.overlay_width_pct.clamp(15, 40);
    keyviewer.overlay_offset_x_pct = keyviewer.overlay_offset_x_pct.clamp(-40, 40);
    keyviewer.overlay_offset_y_pct = keyviewer.overlay_offset_y_pct.clamp(-40, 40);
    keyviewer.overlay_bg_opacity_pct = keyviewer.overlay_bg_opacity_pct.clamp(35, 98);

    keyviewer.page_next_key = keyviewer.page_next_key.trim().to_string();
    keyviewer.page_prev_key = keyviewer.page_prev_key.trim().to_string();
    if keyviewer.page_next_key.is_empty() {
        keyviewer.page_next_key = default_page_next_key();
    }
    if keyviewer.page_prev_key.is_empty() {
        keyviewer.page_prev_key = default_page_prev_key();
    }

    validate_3dmigoto_binding(&keyviewer.page_next_key)?;
    validate_3dmigoto_binding(&keyviewer.page_prev_key)?;

    let next_canon = canonicalize_3dmigoto_binding(&keyviewer.page_next_key);
    let prev_canon = canonicalize_3dmigoto_binding(&keyviewer.page_prev_key);
    if next_canon == prev_canon {
        return Err(AppError::Validation(
            "KeyViewer next and previous page bindings must be distinct".to_string(),
        ));
    }

    let overlay_canon = canonicalize_3dmigoto_binding(&hotkeys.toggle_overlay);
    if !overlay_canon.is_empty() && (next_canon == overlay_canon || prev_canon == overlay_canon) {
        return Err(AppError::Validation(
            "KeyViewer page bindings cannot match the overlay toggle key".to_string(),
        ));
    }

    Ok(())
}

/// List all configurable hotkey actions with their current bindings.
#[cfg(test)]
pub fn list_bindings(config: &HotkeyConfig) -> Vec<(HotkeyAction, String)> {
    HotkeyAction::ALL
        .into_iter()
        .map(|action| (action, get_key_string(config, action).to_string()))
        .collect()
}

/// Detect conflicts between hotkey bindings (same key used for multiple actions).
#[cfg(test)]
pub fn detect_conflicts(config: &HotkeyConfig) -> Vec<(HotkeyAction, HotkeyAction, String)> {
    let bindings = list_bindings(config);
    let mut conflicts = Vec::new();

    for i in 0..bindings.len() {
        for j in (i + 1)..bindings.len() {
            if bindings[i].1.eq_ignore_ascii_case(&bindings[j].1) {
                conflicts.push((bindings[i].0, bindings[j].0, bindings[i].1.clone()));
            }
        }
    }

    conflicts
}
