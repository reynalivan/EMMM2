//! Unit tests for hotkey configuration, debounce/switch_lock, actions, and conflict detection.

use std::thread;
use std::time::Duration;

use crate::modules::automation::application::hotkeys::cycle_preset::{
    resolve_next_preset, CycleDirection,
};
use crate::modules::automation::application::hotkeys::{
    detect_conflicts, get_key_string, list_bindings, HotkeyAction, HotkeyConfig, HotkeyState,
    KeyViewerConfig,
};

// ─── Config Defaults ─────────────────────────────────────────────────────────

#[test]
fn hotkey_config_defaults() {
    let config = HotkeyConfig::default();
    assert!(config.enabled);
    assert_eq!(config.safe_mode, "F5");
    assert_eq!(config.next_preset, "Ctrl+F5");
    assert_eq!(config.prev_preset, "Shift+F5");
    assert_eq!(config.toggle_overlay, "F7");
    assert!(!config.preset_status_overlay_enabled);
    assert!(!config.game_notification_overlay_enabled);
}

#[test]
fn legacy_hotkey_config_defaults_preset_status_overlay_to_disabled() {
    let config: HotkeyConfig = serde_json::from_str(
        r#"{"enabled":true,"safe_mode":"F5","next_preset":"Ctrl+F5","prev_preset":"Shift+F5","toggle_overlay":"F7"}"#,
    )
    .expect("legacy hotkey config should deserialize");

    assert!(!config.preset_status_overlay_enabled);
    assert!(!config.game_notification_overlay_enabled);
}

#[test]
fn keyviewer_config_defaults() {
    let config = KeyViewerConfig::default();
    assert!(config.enabled);
    assert_eq!(config.overlay_width_pct, 20);
    assert_eq!(config.overlay_offset_x_pct, 0);
    assert_eq!(config.overlay_offset_y_pct, 0);
}

#[test]
fn legacy_keyviewer_config_deserializes_with_aspect_and_offset_defaults() {
    let config: KeyViewerConfig = serde_json::from_str(r#"{"enabled":true}"#)
        .expect("legacy keyviewer config should deserialize");

    assert_eq!(
        config.overlay_aspect_ratio,
        crate::modules::automation::application::hotkeys::KeyViewerAspectRatio::Standard16x9
    );
    assert_eq!(config.overlay_width_pct, 20);
    assert_eq!(config.overlay_offset_x_pct, 0);
    assert_eq!(config.overlay_offset_y_pct, 0);
}

#[test]
fn get_key_string_maps_correctly() {
    let config = HotkeyConfig::default();
    assert_eq!(get_key_string(&config, HotkeyAction::ToggleSafeMode), "F5");
    assert_eq!(get_key_string(&config, HotkeyAction::NextPreset), "Ctrl+F5");
    assert_eq!(
        get_key_string(&config, HotkeyAction::PrevPreset),
        "Shift+F5"
    );
    assert_eq!(get_key_string(&config, HotkeyAction::ToggleOverlay), "F7");
}

#[test]
fn list_bindings_returns_correct_count() {
    let config = HotkeyConfig::default();
    let bindings = list_bindings(&config);
    assert_eq!(bindings.len(), 4);
}

// ... existing conflict and debounce tests ...

// ─── Conflict Detection ──────────────────────────────────────────────────────

#[test]
fn no_conflicts_with_default_config() {
    let config = HotkeyConfig::default();
    let conflicts = detect_conflicts(&config);
    assert!(conflicts.is_empty());
}

#[test]
fn detects_conflict_when_same_key() {
    let config = HotkeyConfig {
        prev_preset: "Ctrl+F5".to_string(), // Same as next_preset
        ..Default::default()
    };
    let conflicts = detect_conflicts(&config);
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].2, "Ctrl+F5");
}

#[test]
fn conflict_detection_case_insensitive() {
    let config = HotkeyConfig {
        next_preset: "ctrl+f5".to_string(),
        prev_preset: "CTRL+F5".to_string(),
        ..Default::default()
    };
    let conflicts = detect_conflicts(&config);
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].0, HotkeyAction::NextPreset);
    assert_eq!(conflicts[0].1, HotkeyAction::PrevPreset);
}

// ─── Debounce + Switch Lock ──────────────────────────────────────────────────

#[test]
fn first_acquire_succeeds() {
    let mut state = HotkeyState::new_for_test(Duration::from_millis(500));
    assert!(state.try_acquire());
    assert!(state.is_locked());
}

#[test]
fn second_acquire_fails_while_locked() {
    let mut state = HotkeyState::new_for_test(Duration::from_millis(500));
    assert!(state.try_acquire());
    assert!(!state.try_acquire()); // Dropped
}

#[test]
fn acquire_succeeds_after_release() {
    let mut state = HotkeyState::new_for_test(Duration::ZERO);
    assert!(state.try_acquire());
    state.release();
    assert!(!state.is_locked());
    assert!(state.try_acquire());
}

#[test]
fn cooldown_prevents_rapid_retrigger() {
    let mut state = HotkeyState::new_for_test(Duration::from_millis(200));
    assert!(state.try_acquire());
    state.release();
    // Immediately after release, cooldown should still be active
    assert!(state.is_cooldown_active());
    assert!(!state.try_acquire()); // Cooldown blocks
}

#[test]
fn cooldown_expires_allows_retrigger() {
    let mut state = HotkeyState::new_for_test(Duration::from_millis(50));
    assert!(state.try_acquire());
    state.release();
    thread::sleep(Duration::from_millis(60)); // Wait past cooldown
    assert!(state.try_acquire()); // Should work now
}

// ─── Preset Cycling ──────────────────────────────────────────────────────────

#[test]
fn next_preset_wraps_around() {
    let presets = vec!["Alpha".into(), "Beta".into(), "Gamma".into()];
    let next = resolve_next_preset(&presets, Some("Gamma"), CycleDirection::Next);
    assert_eq!(next, Some("Alpha".to_string()));
}

#[test]
fn prev_preset_wraps_around() {
    let presets = vec!["Alpha".into(), "Beta".into(), "Gamma".into()];
    let prev = resolve_next_preset(&presets, Some("Alpha"), CycleDirection::Previous);
    assert_eq!(prev, Some("Gamma".to_string()));
}

#[test]
fn next_preset_alphabetical_order() {
    let presets = vec!["Zebra".into(), "Apple".into(), "Mango".into()];
    // Sorted: Apple, Mango, Zebra. Currently on "Apple" → Next → "Mango"
    let next = resolve_next_preset(&presets, Some("Apple"), CycleDirection::Next);
    assert_eq!(next, Some("Mango".to_string()));
}

#[test]
fn no_presets_returns_none() {
    let presets: Vec<String> = vec![];
    let next = resolve_next_preset(&presets, None, CycleDirection::Next);
    assert!(next.is_none());
}

#[test]
fn unknown_current_starts_at_first() {
    let presets = vec!["Beta".into(), "Alpha".into()];
    // Sorted: Alpha, Beta. Unknown current → start at 0 (Alpha)
    let next = resolve_next_preset(&presets, Some("Unknown"), CycleDirection::Next);
    assert_eq!(next, Some("Alpha".to_string()));
}

#[test]
fn unicode_preset_cycle_matches_current_name_with_ascii_case_fold_only() {
    let presets = vec![
        "프리셋_日本語".into(),
        "Preset_日本語".into(),
        "中文Preset".into(),
    ];
    let next = resolve_next_preset(&presets, Some("preset_日本語"), CycleDirection::Next);

    assert_eq!(next, Some("中文Preset".to_string()));
}

// ─── Variant Folder Cycling ──────────────────────────────────────────────────

// ─── KeyViewer Validation & Canonicalization ────────────────────────────────

#[test]
fn canonicalize_3dmigoto_binding_normalizes_modifiers_and_vk_prefix() {
    use crate::modules::automation::application::hotkeys::canonicalize_3dmigoto_binding;

    assert_eq!(
        canonicalize_3dmigoto_binding("no_modifiers VK_K"),
        "no_alt no_ctrl no_shift K"
    );
    assert_eq!(
        canonicalize_3dmigoto_binding("no_ctrl+no_shift+no_alt k"),
        "no_alt no_ctrl no_shift K"
    );
    assert_eq!(canonicalize_3dmigoto_binding("CTRL++"), "ctrl +");
    assert_eq!(canonicalize_3dmigoto_binding("menu vk_oem_3"), "alt OEM_3");
}

#[test]
fn validate_keyviewer_configuration_clamps_ranges_and_rejects_page_conflicts() {
    use crate::modules::automation::application::hotkeys::{
        validate_keyviewer_configuration, KeyViewerOverlayTheme,
    };

    let hotkeys = HotkeyConfig::default();
    let mut cfg = KeyViewerConfig {
        overlay_scale_pct: 250,
        overlay_bg_opacity_pct: 10,
        page_next_key: "]".to_string(),
        page_prev_key: "[".to_string(),
        overlay_theme: KeyViewerOverlayTheme::AmberContrast,
        ..Default::default()
    };
    validate_keyviewer_configuration(&mut cfg, &hotkeys).expect("distinct page keys valid");
    assert_eq!(cfg.overlay_scale_pct, 140);
    assert_eq!(cfg.overlay_bg_opacity_pct, 35);

    let mut duplicate = KeyViewerConfig {
        page_next_key: "f9".to_string(),
        page_prev_key: "VK_F9".to_string(),
        ..Default::default()
    };
    assert!(validate_keyviewer_configuration(&mut duplicate, &hotkeys).is_err());

    let mut toggle_conflict = KeyViewerConfig {
        page_next_key: "F7".to_string(),
        ..Default::default()
    };
    assert!(validate_keyviewer_configuration(&mut toggle_conflict, &hotkeys).is_err());
}
