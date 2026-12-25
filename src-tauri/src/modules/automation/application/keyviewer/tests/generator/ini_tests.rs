use super::*;

fn generate_keyviewer_ini_with_status(matches: &[KeyViewerPanel], resource_root: &str) -> String {
    crate::modules::automation::application::keyviewer::generator::generate_keyviewer_ini_for_resources_with_options(
        matches,
        "F7",
        crate::modules::games::api::domain::models::GameType::Gimi,
        resource_root,
        true,
        true,
    )
    .unwrap()
}

#[test]
fn keyviewer_ini_contains_stable_namespace_and_persistent_toggle() {
    let ini = generate_keyviewer_ini(&[], "F7", ".emmm_data/keybinds/active");

    assert!(ini.contains("namespace = EMMMv1"));
    assert!(ini.contains("[KeyEMMMv1_ToggleOverlay]"));
    assert!(ini.contains("key = F7"));
    assert!(ini.contains("type = cycle"));
    assert!(ini.contains("global persist $emmm_kv_active = 0"));
    assert!(ini.contains("$emmm_kv_active = 0, 1"));
}

#[test]
fn keyviewer_ini_marks_each_sentinel_with_a_per_frame_flag() {
    let matches = vec![make_panel("Albedo", &["aabb1111", "aabb2222"])];
    let ini = generate_keyviewer_ini(&matches, "F7", ".emmm_data/keybinds/active");

    assert!(ini.contains("[TextureOverride_EMMMv1_Albedo_0_S0]"));
    assert!(ini.contains("[TextureOverride_EMMMv1_Albedo_0_S1]"));
    assert!(ini.contains("hash = aabb1111"));
    assert!(ini.contains("match_priority = -100"));
    assert!(ini.contains("$emmm_kv_frame_panel = 0"));
    assert!(!ini.contains("allow_duplicate_hash"));
}

#[test]
fn keyviewer_ini_preserves_index_draw_context_on_the_observer() {
    use crate::modules::automation::application::keyviewer::matcher::{
        RuntimeSentinel, RuntimeSentinelSource,
    };
    use crate::modules::matching::api::deep_matcher::models::types::RuntimeResourceKind;

    let mut result = make_panel("Indexed", &["e811d2a1"]);
    result.match_result.sentinels = vec![RuntimeSentinel {
        hash: "e811d2a1".to_string(),
        resource_kind: RuntimeResourceKind::IndexBuffer,
        callback_slot: "ib".to_string(),
        match_first_index: Some(40179),
        source: RuntimeSentinelSource::Harvest {
            section_name: "TextureOverrideIndexed".to_string(),
            file_path: std::path::PathBuf::from("fixture.ini"),
        },
    }];

    let ini = generate_keyviewer_ini(&[result], "F7", ".emmm_data/keybinds/active");
    assert!(ini.contains("hash = e811d2a1\nmatch_first_index = 40179\nmatch_priority = -100"));
}

#[test]
fn keyviewer_ini_renders_before_resetting_detection_flags() {
    let matches = vec![make_panel("Albedo", &["aabb1111"])];
    let ini = generate_keyviewer_ini(&matches, "F7", ".emmm_data/keybinds/active");

    let render = ini.find("run = CommandList_EMMMv1_Render").unwrap();
    let reset = ini.find("post $emmm_kv_frame_panel = -1").unwrap();
    assert!(render < reset);
    assert!(!ini.contains("notification_timeout"));
    assert!(!ini.contains("$kv_active_code"));
}

#[test]
fn keyviewer_ini_hides_preset_status_but_keeps_detected_character_panels() {
    let matches = vec![make_panel("Albedo", &["aabb1111"])];
    let ini = generate_keyviewer_ini(&matches, "F7", ".emmm_data/keybinds/active");

    assert!(!ini.contains(r"Resource\GIMIv8\Text = ref ResourceEMMM_Status"));
    assert!(!ini.contains(r"Resource\GIMIv8\TextParams = ref ResourceEMMM_StatusBox"));
    assert!(ini.contains(r"Resource\GIMIv8\Text = ref ResourceEMMM_KeyViewer_000"));
    assert!(ini.contains(r"run = CommandList\GIMIv8\PrintText"));
    assert!(ini.contains(r"Resource\GIMIv8\TextParams = ref ResourceEMMM_KeyViewerBox_0"));
    assert!(ini.contains("[KeyEMMMv1_ToggleOverlay]"));
    assert!(ini.contains("key = F7"));
    assert!(!ini.contains("$emmm_kv_panel_index"));
    assert!(!ini.contains("ShaderFixes\\help.ini"));
}

#[test]
fn keyviewer_and_preset_status_panels_are_independently_gated() {
    use crate::modules::automation::application::keyviewer::generator::generate_keyviewer_ini_with_options;
    use crate::modules::games::api::domain::models::GameType;

    let matches = [make_panel("Albedo", &["aabb1111"])];
    for (keyviewer_enabled, preset_status_overlay_enabled, expect_keyviewer, expect_status) in [
        (false, false, false, false),
        (true, false, true, false),
        (false, true, false, true),
        (true, true, true, true),
    ] {
        let ini = generate_keyviewer_ini_with_options(
            &matches,
            "F7",
            GameType::Gimi,
            keyviewer_enabled,
            preset_status_overlay_enabled,
        )
        .expect("overlay configuration should generate");

        assert_eq!(
            ini.contains(r"Resource\GIMIv8\Text = ref ResourceEMMM_KeyViewer_000"),
            expect_keyviewer
        );
        assert_eq!(ini.contains("[KeyEMMMv1_ToggleOverlay]"), expect_keyviewer);
        assert_eq!(
            ini.contains(r"Resource\GIMIv8\Text = ref ResourceEMMM_Status"),
            expect_status
        );
        assert!(
            !ini.contains(
                "if $emmm_kv_active == 1\n    Resource\\GIMIv8\\Text = ref ResourceEMMM_Status"
            ),
            "preset status must not be gated by the KeyViewer toggle"
        );
    }
}

#[test]
fn keyviewer_ini_uses_compact_native_scale_and_left_alignment() {
    let ini = generate_keyviewer_ini_with_status(&[make_panel("Albedo", &["aabb1111"])], "");

    assert!(ini.contains(
        "data = R32_FLOAT  -0.96 0.92 -0.30 0.46  1 1 1 1  0 0 0 0.92  0.02 0.02  1 1  0  1.00"
    ));
    assert!(ini.contains(
        "data = R32_FLOAT  -0.96 -0.24 -0.56 -0.92  1 1 1 1  0 0 0 0.92  0.02 0.02  1 3  0  0.92"
    ));
}

#[test]
fn keyviewer_ini_uses_the_same_viewport_geometry_for_every_match() {
    let matches = (0..4)
        .map(|index| make_panel(&format!("Character{index}"), &["aabb1111"]))
        .collect::<Vec<_>>();
    let ini = generate_keyviewer_ini(&matches, "F7", ".emmm_data/keybinds/active");

    let character_geometry =
        "data = R32_FLOAT  -0.96 -0.24 -0.56 -0.92  1 1 1 1  0 0 0 0.92  0.02 0.02  1 3  0  0.92";
    assert_eq!(ini.matches(character_geometry).count(), matches.len());
}

#[test]
fn keyviewer_ini_uses_one_text_file_per_character() {
    let matches = vec![make_panel("Albedo", &["aabb1111"])];
    let ini = generate_keyviewer_ini_with_status(&matches, "");

    assert!(ini.contains("[ResourceEMMM_KeyViewer_000]"));
    assert!(ini.contains("filename = keybinds/active/character_000.txt"));
    assert!(ini.contains("[ResourceEMMM_Status]"));
    assert!(ini.contains("filename = status/runtime_status.txt"));
    assert!(ini.contains("[ResourceEMMM_KeyViewerBox_0]"));
}

#[test]
fn keyviewer_ini_allocates_a_panel_for_every_match() {
    let matches = (0..9)
        .map(|index| make_panel(&format!("Character{index}"), &["aabb1111"]))
        .collect::<Vec<_>>();
    let ini = generate_keyviewer_ini(&matches, "F7", ".emmm_data/keybinds/active");

    assert!(ini.contains("[ResourceEMMM_KeyViewerBox_8]"));
    assert!(ini.contains(r"Resource\GIMIv8\TextParams = ref ResourceEMMM_KeyViewerBox_8"));
    assert!(!ini.contains("else if $emmm_kv_panel_index"));
}

#[test]
fn keyviewer_ini_uses_one_stable_resource_directory() {
    let ini =
        generate_keyviewer_ini_with_status(&[make_panel("Albedo", &["aabb1111"])], "generations");

    assert!(ini.contains("filename = generations/status/runtime_status.txt"));
    assert!(ini.contains("filename = generations/keybinds/active/character_000.txt"));
    assert!(!ini.contains("generations/20260914-1"));
}

#[test]
fn keyviewer_ini_uses_the_selected_package_namespace() {
    use crate::modules::games::api::domain::models::GameType;

    for (game_type, namespace) in [
        (GameType::Gimi, "GIMIv8"),
        (GameType::Wwmi, "WWMIv1"),
        (GameType::Srmi, "SRMIv1"),
        (GameType::Zzmi, "ZZMIv1"),
    ] {
        let ini = generate_keyviewer_ini_for_game(
            &[make_panel("Albedo", &["aabb1111"])],
            "F7",
            game_type,
        )
        .unwrap();
        assert!(ini.contains(&format!("Resource\\{namespace}\\Text")));
        assert!(ini.contains(&format!("CommandList\\{namespace}\\PrintText")));
    }
}

#[test]
fn keyviewer_ini_rejects_unsupported_profile_and_invalid_sentinel() {
    use crate::modules::games::api::domain::models::GameType;

    assert!(generate_keyviewer_ini_for_game(&[], "F7", GameType::Efmi).is_err());
    let invalid = vec![make_panel("Bad", &["not-a-hash"])];
    assert!(generate_keyviewer_ini_for_game(&invalid, "F7", GameType::Gimi).is_err());
    assert!(generate_keyviewer_ini_for_game(&[], "F7\n[Constants]", GameType::Gimi).is_err());
}

#[test]
fn keyviewer_ini_renders_at_most_one_character_panel_per_frame_with_elif() {
    use crate::modules::games::api::domain::models::GameType;

    let matches = vec![
        make_panel("Albedo", &["aabb1111"]),
        make_panel("Amber", &["ccdd2222"]),
    ];
    let ini = generate_keyviewer_ini_for_namespace_with_options(
        &matches,
        "F7",
        GameType::Gimi,
        None,
        "generations",
        true,
        false,
    )
    .unwrap();

    assert!(ini.contains("global $emmm_kv_frame_panel = -1"));
    assert!(ini.contains("        if $emmm_kv_show == 0"));
    assert!(ini.contains("        elif $emmm_kv_show == 1"));
    assert_eq!(ini.matches("        endif").count(), 1);
}

#[test]
fn keyviewer_ini_supports_dynamic_text_namespace_including_efmi() {
    use crate::modules::games::api::domain::models::GameType;

    let panels = vec![make_panel("Endmin", &["aabb1111"])];
    let efmi_ini = generate_keyviewer_ini_for_namespace_with_options(
        &panels,
        "F7",
        GameType::Efmi,
        Some("EFMIv1"),
        "generations",
        true,
        true,
    )
    .unwrap();
    assert!(efmi_ini.contains(r"Resource\EFMIv1\Text"));
    assert!(efmi_ini.contains(r"CommandList\EFMIv1\PrintText"));

    assert!(generate_keyviewer_ini_for_namespace_with_options(
        &panels,
        "F7",
        GameType::Efmi,
        Some("Bad\nNamespace"),
        "generations",
        true,
        false,
    )
    .is_err());
}

#[test]
fn keyviewer_ini_applies_layout_position_and_scale() {
    use crate::modules::automation::application::hotkeys::KeyViewerOverlayPosition;
    use crate::modules::games::api::domain::models::GameType;

    let panels = vec![make_panel("Ayaka", &["aabb1111"])];
    let ini = generate_keyviewer_ini_for_namespace_with_layout(
        &panels,
        "F7",
        GameType::Gimi,
        None,
        "generations",
        true,
        false,
        KeyViewerLayoutOptions {
            overlay_position: KeyViewerOverlayPosition::TopRight,
            overlay_scale_pct: 120,
            ..KeyViewerLayoutOptions::default()
        },
    )
    .unwrap();

    assert!(ini.contains("0.56 0.92 0.96 0.24"));
    // Right-anchored top panel uses TextPrinter h_anchor=3, v_anchor=1, h_align=2.
    assert!(ini.contains("3 1  2  1.20"), "{ini}");
}

#[test]
fn keyviewer_ini_emits_paging_only_when_a_panel_spans_multiple_pages() {
    use crate::modules::games::api::domain::models::GameType;

    let panels = vec![
        make_panel("Albedo", &["aabb1111"]),
        make_panel("Amber", &["ccdd2222"]),
        make_panel("Ayaka", &["eeff3333"]),
    ];
    let ini = generate_keyviewer_ini_for_namespace_with_layout_and_pages(
        &panels,
        "F7",
        GameType::Gimi,
        None,
        "generations",
        true,
        false,
        KeyViewerLayoutOptions::default(),
        &[3, 1, 2],
    )
    .unwrap();

    assert!(ini.contains("global $emmm_kv_page_000 = 0"));
    assert!(!ini.contains("global $emmm_kv_page_001 = 0"));
    assert!(ini.contains("global $emmm_kv_page_002 = 0"));
    assert!(ini.contains("[KeyEMMMv1_Page_000]"));
    assert!(!ini.contains("[KeyEMMMv1_Page_001]"));
    assert!(ini.contains("[KeyEMMMv1_Page_002]"));
    assert!(ini.contains("condition = $emmm_kv_active == 1 && $emmm_kv_last == 0"));
    assert!(ini.contains("$emmm_kv_page_000 = 0, 1, 2"));
    assert!(ini.contains("$emmm_kv_page_002 = 0, 1"));
    assert!(ini.contains("key = VK_NEXT"));
    assert!(ini.contains("back = VK_PRIOR"));
    assert!(ini.contains("if $emmm_kv_page_000 == 0"));
    assert!(ini.contains("elif $emmm_kv_page_000 == 2"));
    assert!(ini.contains("if $emmm_kv_page_002 == 0"));
    assert!(ini.contains("elif $emmm_kv_page_002 == 1"));
    assert!(ini.contains("filename = generations/keybinds/active/character_000_p2.txt"));
    assert!(!ini.contains("character_001_p1.txt"));
    assert!(ini.contains("filename = generations/keybinds/active/character_002_p1.txt"));
}

#[test]
fn keyviewer_ini_compensates_ultrawide_width_and_clamps_offsets() {
    use crate::modules::automation::application::hotkeys::{
        KeyViewerAspectRatio, KeyViewerOverlayPosition,
    };
    use crate::modules::games::api::domain::models::GameType;

    let panels = vec![make_panel("Ayaka", &["aabb1111"])];
    let ini = generate_keyviewer_ini_for_namespace_with_layout(
        &panels,
        "F7",
        GameType::Gimi,
        None,
        "generations",
        true,
        false,
        KeyViewerLayoutOptions {
            overlay_position: KeyViewerOverlayPosition::TopRight,
            overlay_scale_pct: 100,
            overlay_aspect_ratio: KeyViewerAspectRatio::Ultrawide21x9,
            overlay_width_pct: 20,
            overlay_offset_x_pct: 40,
            overlay_offset_y_pct: 40,
            ..KeyViewerLayoutOptions::default()
        },
    )
    .unwrap();

    // 21:9 compensates 0.40 width -> ~0.30, and clamping keeps bounds inside [-0.98, 0.98].
    assert!(ini.contains("0.68 0.98 0.98 0.30"), "{ini}");
}

#[test]
fn status_banner_moves_clear_when_inward_top_right_panel_spans_upper_center() {
    use crate::modules::automation::application::hotkeys::{
        KeyViewerAspectRatio, KeyViewerOverlayPosition,
    };
    use crate::modules::games::api::domain::models::GameType;

    let panels = vec![make_panel("Ayaka", &["aabb1111"])];
    let ini = generate_keyviewer_ini_for_namespace_with_layout(
        &panels,
        "F7",
        GameType::Gimi,
        None,
        "generations",
        true,
        true,
        KeyViewerLayoutOptions {
            overlay_position: KeyViewerOverlayPosition::TopRight,
            overlay_scale_pct: 100,
            overlay_aspect_ratio: KeyViewerAspectRatio::Compact16x10,
            overlay_width_pct: 40,
            overlay_offset_x_pct: -40,
            overlay_offset_y_pct: 0,
            ..KeyViewerLayoutOptions::default()
        },
    )
    .unwrap();

    let parse_rect = |section: &str| -> (f32, f32, f32, f32) {
        let block = ini.split(section).nth(1).expect("missing section");
        let data_line = block
            .lines()
            .find(|line| line.starts_with("data = R32_FLOAT"))
            .expect("missing data line");
        let nums: Vec<f32> = data_line
            .trim_start_matches("data = R32_FLOAT")
            .split_whitespace()
            .take(4)
            .map(|token| token.parse::<f32>().unwrap())
            .collect();
        (nums[0], nums[1], nums[2], nums[3])
    };
    let (s_left, s_top, s_right, s_bottom) = parse_rect("[ResourceEMMM_StatusBox]");
    let (p_left, p_top, p_right, p_bottom) = parse_rect("[ResourceEMMM_KeyViewerBox_0]");
    let overlaps = s_left < p_right && s_right > p_left && s_bottom < p_top && s_top > p_bottom;
    assert!(
        !overlaps,
        "status box ({s_left}, {s_top}, {s_right}, {s_bottom}) must not overlap panel ({p_left}, {p_top}, {p_right}, {p_bottom})"
    );
}

#[test]
fn keyviewer_ini_emits_custom_page_keys_and_theme_opacity_text_params() {
    use crate::modules::automation::application::hotkeys::KeyViewerOverlayTheme;
    use crate::modules::games::api::domain::models::GameType;

    let panels = vec![make_panel("Furina", &["aabb1111"])];
    let ini = generate_keyviewer_ini_for_namespace_with_layout_pages_and_keys(
        &panels,
        "F7",
        "[",
        "]",
        GameType::Gimi,
        None,
        "generations",
        true,
        false,
        KeyViewerLayoutOptions {
            overlay_bg_opacity_pct: 65,
            overlay_theme: KeyViewerOverlayTheme::AmberContrast,
            ..KeyViewerLayoutOptions::default()
        },
        &[2],
    )
    .unwrap();

    assert!(
        ini.contains("[KeyEMMMv1_Page_000]\nkey = ]\nback = [\n"),
        "{ini}"
    );
    assert!(
        ini.contains("1.00 0.85 0.46 1.00  0.07 0.07 0.09 0.65  0.02 0.02"),
        "{ini}"
    );
    assert!(!ini.contains("CustomShaderEMMM_Card"), "{ini}");
}

#[test]
fn keyviewer_ini_card_image_mode_emits_shader_dds_resources_and_iniparams_guard() {
    use crate::modules::automation::application::hotkeys::{
        KeyViewerOverlayPosition, KeyViewerRenderMode,
    };
    use crate::modules::automation::application::keyviewer::generator::generate_keyviewer_ini_for_namespace_with_layout_pages_keys_and_cards;
    use crate::modules::games::api::domain::models::GameType;

    let panels = vec![make_panel("Emilie", &["aabb1111"])];
    let ini = generate_keyviewer_ini_for_namespace_with_layout_pages_keys_and_cards(
        &panels,
        "F7",
        "VK_PRIOR",
        "VK_NEXT",
        GameType::Gimi,
        None,
        "generations/g1",
        true,
        false,
        KeyViewerLayoutOptions {
            overlay_position: KeyViewerOverlayPosition::BottomLeft,
            render_mode: KeyViewerRenderMode::CardImage,
            ..KeyViewerLayoutOptions::default()
        },
        &[2],
        &[vec![(460, 260), (460, 420)]],
    )
    .unwrap();

    assert!(ini.contains("local $emmm_bak_x94 = x94"), "{ini}");
    assert!(ini.contains("local $emmm_bak_x95 = x95"), "{ini}");
    assert!(ini.contains("local $emmm_bak_z95 = z95"), "{ini}");
    assert!(ini.contains("x94 = $emmm_bak_x94"), "{ini}");
    assert!(ini.contains("x95 = $emmm_bak_x95"), "{ini}");
    assert!(ini.contains("z95 = $emmm_bak_z95"), "{ini}");
    assert!(ini.contains("z95 = 460"), "{ini}");
    assert!(ini.contains("w95 = 260"), "{ini}");
    assert!(ini.contains("if $emmm_kv_show >= 0"), "{ini}");
    assert!(ini.contains("[CustomShaderEMMM_Card]"), "{ini}");
    assert!(ini.contains("depth_enable = false"), "{ini}");
    assert!(ini.contains("if res_height > 0 && res_width > 0"), "{ini}");
    assert!(ini.contains("global $emmm_kv_frame_panel = -1"), "{ini}");
    assert!(ini.contains("global $emmm_kv_grace = 0"), "{ini}");
    assert!(ini.contains("$emmm_kv_grace = 8"), "{ini}");
    assert!(
        ini.contains("vs = generations/g1/shaders/EMMMKeyViewerCard.hlsl"),
        "{ini}"
    );
    assert!(ini.contains("blend = add src_alpha inv_src_alpha"), "{ini}");
    assert!(ini.contains("post ps-t100 = null"), "{ini}");
    assert!(
        ini.contains("ps-t100 = ref ResourceEMMM_KeyViewerCard_000"),
        "{ini}"
    );
    assert!(
        ini.contains("ps-t100 = ref ResourceEMMM_KeyViewerCard_000_P1"),
        "{ini}"
    );
    assert!(
        ini.contains("filename = generations/g1/keybinds/active/character_000.dds"),
        "{ini}"
    );
    assert!(
        ini.contains("filename = generations/g1/keybinds/active/character_000_p1.dds"),
        "{ini}"
    );
    assert!(ini.contains("run = CustomShaderEMMM_Card"), "{ini}");
    assert!(!ini.contains("PrintText"), "{ini}");
}

#[test]
fn keyviewer_ini_caps_sentinels_per_panel_to_two() {
    use crate::modules::games::api::domain::models::GameType;

    let panels = vec![make_panel(
        "DenseChar",
        &["11111111", "22222222", "33333333", "44444444"],
    )];
    let ini = generate_keyviewer_ini_for_namespace_with_options(
        &panels,
        "F7",
        GameType::Gimi,
        None,
        "generations",
        true,
        false,
    )
    .unwrap();

    assert!(ini.contains("_S0]"), "{ini}");
    assert!(ini.contains("_S1]"), "{ini}");
    assert!(!ini.contains("_S2]"), "{ini}");
    assert!(!ini.contains("_S3]"), "{ini}");
}
