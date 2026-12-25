use crate::modules::automation::application::hotkeys::KeyViewerOverlayTheme;
use crate::modules::automation::application::keyviewer::generator::{
    build_keyviewer_card_pages, compute_card_dimensions, encode_card_dds, encode_card_png_data_url,
    extract_same_base_back_modifier, keybind_card_file_name, render_card_to_rgba,
    validate_dds_bytes, write_card_shader, KeybindTextOptions, SourceKeyBinding,
    KEYVIEWER_CARD_SHADER_REL_PATH,
};

use super::{make_keybinding, TempDir};

fn sample_unicode_source() -> SourceKeyBinding {
    SourceKeyBinding {
        mod_name: "emilie에밀리".to_string(),
        keybinds: vec![
            make_keybinding("KeySwap_服装切换", Some("Z"), Some("shift Z")),
            make_keybinding("KeySwap_Hair", Some("0"), None),
            make_keybinding("KeySwap_Camera", Some("VK_UP"), Some("VK_RBUTTON")),
            make_keybinding(
                "KeySwap_Pad",
                Some("XB_DPAD_RIGHT"),
                Some("XB_RIGHT_SHOULDER"),
            ),
            make_keybinding("KeySwap_Num", Some("VK_ADD"), Some("VK_SPACE")),
        ],
        cycle_summaries: Default::default(),
        control_labels: Default::default(),
        has_lock_guard: true,
        has_builtin_hud: true,
        help_key: Some("H".to_string()),
    }
}

#[test]
fn card_pages_preserve_unicode_and_compute_consistent_dimensions() {
    let source = sample_unicode_source();
    let pages = build_keyviewer_card_pages(
        "Emilie에밀리",
        &[source],
        "F7",
        "VK_PRIOR",
        "VK_NEXT",
        KeybindTextOptions {
            compact: true,
            skip_keyless: true,
            show_cycle_summary: false,
        },
    );
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0].title, "Emilie에밀리");
    let (w, h) = compute_card_dimensions(&pages[0], 100);
    assert!((690..=964).contains(&w), "unexpected HiDPI card width: {w}");
    assert_eq!(w % 4, 0, "BC7 width must be 4px aligned");
    assert_eq!(h % 4, 0, "BC7 height must be 4px aligned");
    assert!(h >= 180);

    let wide_source = SourceKeyBinding {
        mod_name: "WideMod".to_string(),
        keybinds: vec![make_keybinding(
            "KeySwap_SuperLongAccessoryToggleName",
            Some("CTRL SHIFT Z"),
            Some("ALT C"),
        )],
        cycle_summaries: Default::default(),
        control_labels: Default::default(),
        has_lock_guard: false,
        has_builtin_hud: false,
        help_key: None,
    };
    let wide_pages = build_keyviewer_card_pages(
        "Wide",
        &[wide_source],
        "F7",
        "VK_PRIOR",
        "VK_NEXT",
        KeybindTextOptions {
            compact: true,
            skip_keyless: true,
            show_cycle_summary: false,
        },
    );
    let (wide_w, _) = compute_card_dimensions(&wide_pages[0], 100);
    assert!(wide_w > 690, "expected auto-width expansion, got {wide_w}");
}

#[test]
fn card_renderer_encodes_dds_and_png_data_url_with_unicode_text() {
    let source = sample_unicode_source();
    let pages = build_keyviewer_card_pages(
        "Emilie에밀리",
        &[source],
        "F7",
        "VK_PRIOR",
        "VK_NEXT",
        KeybindTextOptions {
            compact: true,
            skip_keyless: true,
            show_cycle_summary: false,
        },
    );
    let expected_dims = compute_card_dimensions(&pages[0], 100);
    let rgba = match render_card_to_rgba(&pages[0], KeyViewerOverlayTheme::DarkGlass, 92, 100) {
        Ok(img) => img,
        Err(err) if err.to_string().contains("No usable system font") => return,
        Err(err) => panic!("unexpected card render error: {err}"),
    };
    assert_eq!(rgba.dimensions(), expected_dims);
    assert!(rgba.pixels().any(|p| p[3] > 0));

    let dds = encode_card_dds(&rgba).unwrap();
    assert!(dds.starts_with(b"DDS "));
    assert_eq!(&dds[84..88], b"DX10");
    assert_eq!(
        u32::from_le_bytes([dds[128], dds[129], dds[130], dds[131]]),
        98
    );
    assert!(dds.len() > 148);
    assert!(validate_dds_bytes(&dds, expected_dims));
    assert!(!validate_dds_bytes(&dds[..148], expected_dims));
    assert!(!validate_dds_bytes(
        &dds,
        (expected_dims.0 + 4, expected_dims.1)
    ));
    assert!(!validate_dds_bytes(b"BAD!", expected_dims));

    let data_url = encode_card_png_data_url(&rgba).unwrap();
    assert!(data_url.starts_with("data:image/png;base64,"));
}

#[test]
fn card_shader_writer_and_file_names_match_expected_layout() {
    let dir = TempDir::new().unwrap();
    let written = write_card_shader(dir.path()).unwrap();
    assert_eq!(written, dir.path().join(KEYVIEWER_CARD_SHADER_REL_PATH));
    let content = std::fs::read_to_string(written).unwrap();
    assert!(content.contains("IniParams[94]"));
    assert!(content.contains("card_tex.Load("));

    assert_eq!(keybind_card_file_name(0, 0), "character_000.dds");
    assert_eq!(keybind_card_file_name(3, 2), "character_003_p2.dds");
}

#[test]
fn extracts_same_base_back_modifier_without_duplicating_keycap() {
    assert_eq!(
        extract_same_base_back_modifier(&["6".to_string()], &["Alt+6".to_string()]).as_deref(),
        Some("Alt")
    );
    assert_eq!(
        extract_same_base_back_modifier(&["Z".to_string()], &["Shift+Z".to_string()]).as_deref(),
        Some("Shift")
    );
    assert_eq!(
        extract_same_base_back_modifier(&["C".to_string()], &["Shift+Z".to_string()]),
        None
    );
    assert_eq!(
        extract_same_base_back_modifier(&["]".to_string()], &["[".to_string()]),
        None
    );
}
