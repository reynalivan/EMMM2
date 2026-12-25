//! Key parsing, registration planning, and conflict validation for global hotkeys.

use std::collections::{HashMap, HashSet};

use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};

use crate::modules::automation::application::gamepad::OverlayConfig;
use crate::modules::settings::api::config::AppSettings;
use crate::shared::errors::AppError;

use super::{get_key_string, HotkeyAction, HotkeyConfig};

/// Parse and normalize a user-facing key string (e.g. "F5", "Shift+F6").
pub fn parse_hotkey(key_str: &str) -> Result<String, AppError> {
    Ok(parse_os_shortcut(key_str)?.to_string())
}

pub(super) fn parse_os_shortcut(key_str: &str) -> Result<Shortcut, AppError> {
    let normalized = super::validate_3dmigoto_binding(key_str)?;
    if normalized.is_empty() {
        return Err(AppError::Internal("Hotkey cannot be empty".to_string()));
    }

    // `normalize_shortcut` already stripped every space, so a token is empty
    // only when the string is all separators ("+", "++", …).
    if normalized.split('+').all(str::is_empty) {
        return Err(AppError::Internal(format!("Invalid hotkey '{key_str}'")));
    }

    if normalized
        .split('+')
        .any(|token| matches!(token, "no_ctrl" | "no_shift" | "no_alt"))
    {
        return Err(AppError::Validation(
            "OS hotkeys cannot use NO_CTRL, NO_SHIFT, or NO_ALT modifiers".to_string(),
        ));
    }

    normalized
        .parse::<Shortcut>()
        .map_err(|error| AppError::Validation(format!("Invalid OS hotkey '{key_str}': {error}")))
}

/// The one spelling of "how a shortcut string is canonicalized". Registration
/// and keystroke replay (`reload.rs`) must agree, or we register a shortcut we
/// cannot send.
pub fn normalize_shortcut(key_str: &str) -> String {
    key_str.trim().replace(' ', "").to_ascii_lowercase()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HotkeyTarget {
    System(HotkeyAction),
    IngameOverlay,
    Preset {
        game_id: String,
        collection_id: String,
    },
}

pub(crate) trait ShortcutRegistrationSink {
    fn unregister_all(&mut self) -> Result<(), AppError>;
    fn register(&mut self, shortcut: Shortcut) -> Result<(), AppError>;
    fn unregister(&mut self, shortcut: Shortcut) -> Result<(), AppError>;
}

pub(crate) struct TauriShortcutRegistrationSink<'a> {
    app: &'a tauri::AppHandle,
}

impl<'a> TauriShortcutRegistrationSink<'a> {
    pub(crate) fn new(app: &'a tauri::AppHandle) -> Self {
        Self { app }
    }
}

impl ShortcutRegistrationSink for TauriShortcutRegistrationSink<'_> {
    fn unregister_all(&mut self) -> Result<(), AppError> {
        self.app
            .global_shortcut()
            .unregister_all()
            .map_err(Into::into)
    }

    fn register(&mut self, shortcut: Shortcut) -> Result<(), AppError> {
        self.app
            .global_shortcut()
            .register(shortcut)
            .map_err(Into::into)
    }

    fn unregister(&mut self, shortcut: Shortcut) -> Result<(), AppError> {
        self.app
            .global_shortcut()
            .unregister(shortcut)
            .map_err(Into::into)
    }
}

/// Build a list of `(Shortcut, HotkeyTarget)` from OS bindings plus enabled per-game preset shortcuts.
pub(super) fn build_registration(
    config: &HotkeyConfig,
    active_game_id: Option<&str>,
    overlay: Option<&OverlayConfig>,
) -> Result<Vec<(Shortcut, HotkeyTarget)>, AppError> {
    let mut entries: Vec<(Shortcut, HotkeyTarget)> = HotkeyAction::OS_ACTIONS
        .into_iter()
        .map(|action| {
            Ok((
                parse_os_shortcut(get_key_string(config, action))?,
                HotkeyTarget::System(action),
            ))
        })
        .collect::<Result<_, AppError>>()?;

    let mut used_ids: HashSet<u32> = entries.iter().map(|(s, _)| s.id()).collect();

    if let Some(overlay_cfg) = overlay.filter(|o| o.enabled) {
        let shortcut = parse_os_shortcut(&overlay_cfg.shortcut)?;
        if !used_ids.insert(shortcut.id()) {
            return Err(AppError::Validation(format!(
                "In-game overlay shortcut '{}' conflicts with an existing hotkey",
                overlay_cfg.shortcut
            )));
        }
        entries.push((shortcut, HotkeyTarget::IngameOverlay));
    }

    if let Some(gid) = active_game_id.map(str::trim).filter(|s| !s.is_empty()) {
        for binding in &config.preset_shortcuts {
            if !binding.enabled || binding.game_id != gid {
                continue;
            }
            let shortcut = parse_os_shortcut(&binding.shortcut)?;
            if !used_ids.insert(shortcut.id()) {
                return Err(AppError::Validation(format!(
                    "Preset shortcut '{}' conflicts with an existing hotkey",
                    binding.shortcut
                )));
            }
            entries.push((
                shortcut,
                HotkeyTarget::Preset {
                    game_id: binding.game_id.clone(),
                    collection_id: binding.collection_id.clone(),
                },
            ));
        }
    }

    Ok(entries)
}

pub(crate) fn validate_overlay_replay_settings(
    original: &AppSettings,
    current: &AppSettings,
) -> Result<(), AppError> {
    let same_game = original
        .active_game()
        .zip(current.active_game())
        .is_some_and(|(before, after)| {
            before.id == after.id
                && before.game_type == after.game_type
                && before.game_exe == after.game_exe
        });
    if !current.hotkeys.enabled
        || !same_game
        || parse_os_shortcut(&original.hotkeys.toggle_overlay)?
            != parse_os_shortcut(&current.hotkeys.toggle_overlay)?
    {
        return Err(AppError::Validation(
            "Overlay canceled because its game or hotkey configuration changed".into(),
        ));
    }
    Ok(())
}

/// Validate every system and per-game preset binding exposed in Settings.
pub(crate) fn validate_binding_configuration(config: &HotkeyConfig) -> Result<(), AppError> {
    let mut configured = HashSet::new();
    for action in HotkeyAction::ALL {
        let key_str = get_key_string(config, action);
        let shortcut = parse_os_shortcut(key_str)?;
        if !configured.insert(shortcut.id()) {
            return Err(AppError::Validation(
                "Hotkey bindings must not use the same shortcut".to_string(),
            ));
        }
        if action == HotkeyAction::ToggleOverlay {
            super::reload::parse_chord(key_str).map_err(|err| {
                AppError::Validation(format!("Unsupported overlay replay key '{key_str}': {err}"))
            })?;
        }
    }

    let mut per_game_shortcuts: HashMap<&str, HashSet<u32>> = HashMap::new();
    let mut per_game_collections: HashMap<&str, HashSet<&str>> = HashMap::new();
    for binding in &config.preset_shortcuts {
        if binding.id.trim().is_empty()
            || binding.game_id.trim().is_empty()
            || binding.collection_id.trim().is_empty()
        {
            return Err(AppError::Validation(
                "Preset hotkey binding is missing game or collection identifier".to_string(),
            ));
        }
        let shortcut = parse_os_shortcut(&binding.shortcut)?;
        if !binding.enabled {
            continue;
        }
        if configured.contains(&shortcut.id()) {
            return Err(AppError::Validation(format!(
                "Preset shortcut '{}' conflicts with a system hotkey",
                binding.shortcut
            )));
        }
        let game_set = per_game_shortcuts
            .entry(binding.game_id.as_str())
            .or_default();
        if !game_set.insert(shortcut.id()) {
            return Err(AppError::Validation(format!(
                "Shortcut '{}' is assigned to multiple presets in the same game",
                binding.shortcut
            )));
        }
        let collection_set = per_game_collections
            .entry(binding.game_id.as_str())
            .or_default();
        if !collection_set.insert(binding.collection_id.as_str()) {
            return Err(AppError::Validation(
                "A preset already has an active shortcut assigned".to_string(),
            ));
        }
    }

    Ok(())
}
