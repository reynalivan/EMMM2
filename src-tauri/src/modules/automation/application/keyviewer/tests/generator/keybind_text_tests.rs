use super::*;

#[test]
fn keybind_text_preserves_key_and_negative_modifier_back_binding() {
    let keybinds = vec![SourceKeyBinding {
        mod_name: "Arlecchino".to_string(),
        keybinds: vec![make_keybinding(
            "KeyToggleBody",
            Some("CTRL+["),
            Some("NO_CTRL+ALT+]"),
        )],
    }];

    let text = generate_keybind_text("Arlecchino", &keybinds, "F7");

    assert!(text.contains("Key: CTRL+[ | Back: NO_CTRL+ALT+]"));
    assert!(!text.contains("[Body]"));
    assert!(text.contains("[F7] Toggle Overlay"));
}

#[test]
fn keybind_text_shows_section_names_only_when_necessary() {
    let keybinds = vec![SourceKeyBinding {
        mod_name: "Test".to_string(),
        keybinds: vec![
            make_keybinding("KeyToggleBody", Some("1"), None),
            make_keybinding("KeySwap_Head", Some("2"), None),
        ],
    }];

    let text = generate_keybind_text("Test", &keybinds, "F7");

    assert!(text.contains("[Body] Key: 1"));
    assert!(text.contains("[Head] Key: 2"));
}

#[test]
fn keybind_text_labels_only_true_toggle_bindings_as_toggle() {
    let mut toggle = make_keybinding("KeyToggle", Some("N"), None);
    toggle.binding_type = Some("toggle".to_string());
    let text = generate_keybind_text(
        "Arlecchino",
        &[SourceKeyBinding {
            mod_name: "Arlecchino".to_string(),
            keybinds: vec![toggle],
        }],
        "F7",
    );

    assert!(text.contains("Toggle: N"));
    assert!(!text.contains("Key: N"));
}

#[test]
fn keybind_text_shows_empty_state_when_no_mod_has_a_switcher_key() {
    let text = generate_keybind_text("Empty", &[], "F7");

    assert!(text.contains("Empty"));
    assert!(text.contains("No switcher key on this mod"));
    assert!(text.contains("[F7] Toggle Overlay"));
}

#[test]
fn keybind_text_shows_empty_state_for_a_mod_without_switcher_keys() {
    let text = generate_keybind_text(
        "Character",
        &[SourceKeyBinding {
            mod_name: "Keyless mod".to_string(),
            keybinds: Vec::new(),
        }],
        "F7",
    );

    assert!(text.contains("No switcher key on this mod"));
    assert!(!text.contains("[Mod: Keyless mod]"));
}

#[test]
fn keybind_text_does_not_treat_blank_key_fields_as_a_switcher_key() {
    let text = generate_keybind_text(
        "Character",
        &[SourceKeyBinding {
            mod_name: "Keyless mod".to_string(),
            keybinds: vec![
                make_keybinding("KeyToggle", Some(" "), None),
                make_keybinding("KeyCycle", None, Some("")),
            ],
        }],
        "F7",
    );

    assert!(text.contains("No switcher key on this mod"));
    assert!(!text.contains("[KeyToggle]"));
    assert!(!text.contains("[KeyCycle]"));
}

#[test]
fn keybind_text_labels_a_keyless_mod_alongside_a_mod_with_keys() {
    let text = generate_keybind_text(
        "Character",
        &[
            SourceKeyBinding {
                mod_name: "Keyless mod".to_string(),
                keybinds: Vec::new(),
            },
            SourceKeyBinding {
                mod_name: "Keyed mod".to_string(),
                keybinds: vec![make_keybinding("KeyToggle", Some("1"), None)],
            },
        ],
        "F7",
    );

    assert!(text.contains("[Mod: Keyless mod]\nNo switcher key on this mod"));
    assert!(text.contains("[Mod: Keyed mod]\nKey: 1"));
}

#[test]
fn keybind_text_enforces_the_overlay_size_and_line_limits_for_untrusted_text() {
    let mut bindings = Vec::new();
    for index in 0..100 {
        bindings.push(make_keybinding(
            &format!("Key{index}"),
            Some(&"K".repeat(256)),
            Some(&"NO_CTRL+ALT+X".repeat(32)),
        ));
    }
    let text = generate_keybind_text(
        &"Character".repeat(2_000),
        &[SourceKeyBinding {
            mod_name: "Large mod".to_string(),
            keybinds: bindings,
        }],
        &"F7".repeat(128),
    );

    assert!(text.len() <= 8 * 1024);
    assert!(text.lines().count() <= 60);
    assert!(text.contains("... (truncated;"));
    assert!(text.ends_with("..."));
}

#[test]
fn write_keybind_files_creates_one_file_per_character() {
    let dir = TempDir::new().unwrap();
    let mut panel = make_panel("Albedo", &["aabb1111", "aabb2222"]);
    panel.sources = vec![SourceKeyBinding {
        mod_name: "Albedo".to_string(),
        keybinds: vec![make_keybinding("KeyToggle", Some("1"), None)],
    }];

    let written = write_keybind_files(dir.path(), &[panel], "F7").unwrap();

    assert_eq!(written.len(), 1);
    assert!(dir.path().join("character_000.txt").exists());
    assert!(!dir.path().join("character_001.txt").exists());
    assert!(!dir.path().join("_fallback.txt").exists());

    let content = std::fs::read_to_string(dir.path().join("character_000.txt")).unwrap();
    assert!(content.contains("Albedo"));
}

#[test]
fn write_keybind_files_with_no_matches_writes_nothing() {
    let dir = TempDir::new().unwrap();
    let written = write_keybind_files(dir.path(), &[], "F7").unwrap();
    assert!(written.is_empty());
}

#[test]
fn write_keybind_files_keeps_same_named_panels_with_their_own_sources() {
    let directory = TempDir::new().unwrap();
    let panels = ["F1", "F2"]
        .into_iter()
        .map(|key| {
            let mut panel = make_panel("Character", &["abcdef12"]);
            panel.sources = vec![SourceKeyBinding {
                mod_name: "Same name".to_string(),
                keybinds: vec![make_keybinding("KeyFixture", Some(key), None)],
            }];
            panel
        })
        .collect::<Vec<_>>();
    let files = write_keybind_files(directory.path(), &panels, "F7").unwrap();
    assert!(std::fs::read_to_string(&files[0])
        .unwrap()
        .contains("Key: F1"));
    assert!(std::fs::read_to_string(&files[1])
        .unwrap()
        .contains("Key: F2"));
}

#[test]
fn keybind_text_labels_hold_bindings_and_keeps_bare_prefix_sections() {
    let mut hold = make_keybinding("KeyToggle", Some("H"), Some("J"));
    hold.binding_type = Some("hold".to_string());
    let text = generate_keybind_text(
        "Char",
        &[SourceKeyBinding {
            mod_name: "Mod".to_string(),
            keybinds: vec![hold, make_keybinding("KeySwap_Cape", Some("K"), None)],
        }],
        "F7",
    );

    assert!(text.contains("[KeyToggle] Hold: H | Back: J"));
    assert!(text.contains("[Cape] Key: K"));
}
