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
        ..Default::default()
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
        ..Default::default()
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
            ..Default::default()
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
            ..Default::default()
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
            ..Default::default()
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
                ..Default::default()
            },
            SourceKeyBinding {
                mod_name: "Keyed mod".to_string(),
                keybinds: vec![make_keybinding("KeyToggle", Some("1"), None)],
                ..Default::default()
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
            ..Default::default()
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
        ..Default::default()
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
                ..Default::default()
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
            ..Default::default()
        }],
        "F7",
    );

    assert!(text.contains("[KeyToggle] Hold: H | Back: J"));
    assert!(text.contains("[Cape] Key: K"));
}

#[test]
fn keybind_text_compact_mode_uses_option2_key_label_with_inferred_vars_and_fallback() {
    use std::collections::BTreeMap;

    let mut cycles = BTreeMap::new();
    cycles.insert("keyswap01".to_string(), "[5 states]".to_string());
    let mut labels = BTreeMap::new();
    labels.insert("keyswap01".to_string(), "Tail".to_string());
    labels.insert("keyswap03".to_string(), "Back".to_string());
    labels.insert("keyswap15".to_string(), "Head".to_string());
    labels.insert("keyswap07".to_string(), "Neck".to_string());

    let text = generate_keybind_text_with_options(
        "OdetteVariety(Thicc)",
        &[SourceKeyBinding {
            mod_name: "OdetteVT".to_string(),
            keybinds: vec![
                make_keybinding("KeySwap01", Some("c"), Some("shift z")),
                make_keybinding("KeySwap03", Some("0"), Some("no_alt a")),
                make_keybinding("KeySwap15", Some("["), None),
                make_keybinding("KeySwap07", Some("]"), None),
                make_keybinding("KeySwap09", Some("no_ctrl no_alt VK_OEM_3"), None),
            ],
            cycle_summaries: cycles,
            control_labels: labels,
            ..Default::default()
        }],
        "F7",
        KeybindTextOptions {
            compact: true,
            skip_keyless: false,
            show_cycle_summary: false,
        },
    );

    assert!(text.contains("C | Shift+Z : Tail"), "{text}");
    assert!(text.contains("0 | A       : Back"), "{text}");
    assert!(text.contains("[           : Head"), "{text}");
    assert!(text.contains("]           : Neck"), "{text}");
    assert!(text.contains("`           : KeySwap09"), "{text}");
    assert!(!text.contains("no_alt"), "{text}");
    assert!(!text.contains("no_ctrl"), "{text}");
    assert!(!text.contains("VK_OEM_3"), "{text}");
    assert!(!text.contains("[5 states]"), "{text}");
    assert!(!text.contains("Key:"));
}

#[test]
fn keybind_text_handles_audit_edge_cases_merge_pin_align_vk_xb_and_listener_filter() {
    let mut womb_a = make_keybinding("KeyWomb", Some("n"), Some(","));
    womb_a.condition = Some("$active == 1 && $lock == 0".to_string());
    let mut womb_b = make_keybinding("KeyWomb", Some("."), Some(","));
    womb_b.condition = Some("$active == 1 && $lock == 0".to_string());
    let lock = make_keybinding("Key Lock Toggles", Some("alt ."), None);
    let reset = make_keybinding("Keyreset", Some("VK_Backspace"), None);
    let plus = make_keybinding("KeySwapPlus", Some("+"), None);
    let pgup = make_keybinding("KeyPage", Some("VK_PGUP"), Some("VK_PGDN"));
    let xb = make_keybinding("KeySkill", Some("e"), None);
    let mut xb_cond = xb.clone();
    xb_cond.condition =
        Some("($ActiveAino == 1) && (($time_ms - $SkillPressTime) > 1000)".to_string());

    let text = generate_keybind_text_with_options(
        "AuditMod",
        &[SourceKeyBinding {
            mod_name: "emilie에밀리".to_string(),
            keybinds: vec![reset, womb_a, womb_b, plus, pgup, lock, xb_cond],
            has_lock_guard: true,
            has_builtin_hud: true,
            help_key: Some("no_modifiers /".to_string()),
            ..Default::default()
        }],
        "F7",
        KeybindTextOptions {
            compact: true,
            skip_keyless: true,
            show_cycle_summary: false,
        },
    );

    assert!(text.contains("Note: Unlock with Alt+."), "{text}");
    assert!(text.contains("Mod menu: /"), "{text}");
    assert!(text.contains("N, . | ,"), "{text}");
    assert!(text.contains(": Womb"), "{text}");
    assert!(text.contains("Bksp"), "{text}");
    assert!(text.contains("PgUp | PgDn"), "{text}");
    assert!(text.contains("+"), "{text}");
    let lock_pos = text.find("Lock Toggles").unwrap();
    let womb_pos = text.find("Womb").unwrap();
    let reset_pos = text.find("Reset").unwrap();
    assert!(lock_pos < womb_pos && womb_pos < reset_pos, "{text}");

    let conflicts = crate::modules::automation::application::keyviewer::generator::detect_source_binding_conflicts(&[
        SourceKeyBinding {
            mod_name: "AbilityTimer".to_string(),
            keybinds: vec![make_keybinding("KeySkill", Some("e"), None)],
            ..Default::default()
        },
        SourceKeyBinding {
            mod_name: "OutfitMod".to_string(),
            keybinds: vec![make_keybinding("KeyHat", Some("e"), None)],
            ..Default::default()
        },
    ]);
    assert!(
        conflicts.is_empty(),
        "game listener E must not flag conflict: {conflicts:?}"
    );

    let single_swap = generate_keybind_text_with_options(
        "Aloy",
        &[SourceKeyBinding {
            mod_name: "betterhairaloy".to_string(),
            keybinds: vec![make_keybinding("KeySwap", Some("vk_right"), Some("alt <"))],
            ..Default::default()
        }],
        "F7",
        KeybindTextOptions {
            compact: true,
            skip_keyless: true,
            show_cycle_summary: false,
        },
    );
    assert!(
        single_swap.contains("Right | Alt+< : Variant"),
        "{single_swap}"
    );
}

#[test]
fn keybind_text_sanitizes_non_ascii_and_renders_cycle_summaries_and_pages() {
    use crate::modules::automation::application::keyviewer::generator::{
        generate_keybind_pages_with_options, keybind_page_file_name,
    };
    use std::collections::BTreeMap;

    let mut cycles = BTreeMap::new();
    cycles.insert("keyswap_jacket".to_string(), "(Coat / No Coat)".to_string());
    let single = generate_keybind_text_with_options(
        "Ayaka — 绫华",
        &[SourceKeyBinding {
            mod_name: "绫华".to_string(),
            keybinds: vec![make_keybinding("KeySwap_Jacket", Some("K"), Some("J"))],
            cycle_summaries: cycles,
            control_labels: BTreeMap::new(),
            ..Default::default()
        }],
        "F7",
        KeybindTextOptions {
            compact: true,
            skip_keyless: false,
            show_cycle_summary: true,
        },
    );
    assert!(
        single.is_ascii(),
        "runtime text must be pure ASCII: {single}"
    );
    assert!(single.contains("Ayaka -"));
    assert!(single.contains("K | J (Coat / No Coat)"), "{single}");

    let many: Vec<KeyBinding> = (0..80)
        .map(|i| make_keybinding(&format!("KeyOpt{i}"), Some("1"), None))
        .collect();
    let pages = generate_keybind_pages_with_options(
        "Furina",
        &[SourceKeyBinding {
            mod_name: "FurinaPack".to_string(),
            keybinds: many,
            ..Default::default()
        }],
        "F7",
        KeybindTextOptions {
            compact: true,
            skip_keyless: true,
            show_cycle_summary: false,
        },
    );
    assert_eq!(pages.len(), 2);
    assert!(pages[0].contains("[F7] Toggle | [PGUP/PGDN] Page 1/2"));
    assert!(pages[1].contains("[F7] Toggle | [PGUP/PGDN] Page 2/2"));
    assert_eq!(keybind_page_file_name(0, 0), "character_000.txt");
    assert_eq!(keybind_page_file_name(0, 1), "character_000_p1.txt");
}

#[test]
fn keybind_text_detects_cross_mod_conflicts_adds_vk_hints_and_custom_page_footer() {
    use crate::modules::automation::application::keyviewer::generator::{
        detect_source_binding_conflicts, generate_keybind_pages_with_config,
    };

    let sources = vec![
        SourceKeyBinding {
            mod_name: "JacketMod".to_string(),
            keybinds: vec![make_keybinding(
                "KeySwap_Coat",
                Some("no_ctrl no_alt no_shift VK_OEM_3"),
                None,
            )],
            ..Default::default()
        },
        SourceKeyBinding {
            mod_name: "HatMod".to_string(),
            keybinds: vec![make_keybinding(
                "KeySwap_Hat",
                Some("no_modifiers VK_OEM_3"),
                None,
            )],
            ..Default::default()
        },
    ];

    let conflicts = detect_source_binding_conflicts(&sources);
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].canonical_key, "no_alt no_ctrl no_shift OEM_3");
    assert_eq!(conflicts[0].entries.len(), 2);

    let text = generate_keybind_text("Raiden", &sources, "F7");
    assert!(text.contains("VK_OEM_3 (`)"), "{text}");
    assert!(text.contains("[CONFLICT]"), "{text}");

    let many: Vec<KeyBinding> = (0..80)
        .map(|i| make_keybinding(&format!("KeyOpt{i}"), Some("1"), None))
        .collect();
    let pages = generate_keybind_pages_with_config(
        "Raiden",
        &[SourceKeyBinding {
            mod_name: "Pack".to_string(),
            keybinds: many,
            ..Default::default()
        }],
        "F7",
        "[",
        "]",
        KeybindTextOptions {
            compact: true,
            skip_keyless: true,
            show_cycle_summary: false,
        },
    );
    assert_eq!(pages.len(), 2);
    assert!(
        pages[0].contains("[F7] Toggle | [[/]] Page 1/2"),
        "{:?}",
        pages[0]
    );
}
