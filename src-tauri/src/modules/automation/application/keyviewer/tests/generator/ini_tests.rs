use super::*;

fn generate_keyviewer_ini_with_status(matches: &[KeyViewerPanel], resource_root: &str) -> String {
    crate::modules::automation::application::keyviewer::generator::generate_keyviewer_ini_for_resources_with_options(
        matches,
        "F7",
        crate::modules::games::domain::models::GameType::Gimi,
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
    assert!(ini.contains("$emmm_kv_detect_000 = 1"));
    assert!(!ini.contains("allow_duplicate_hash"));
}

#[test]
fn keyviewer_ini_preserves_index_draw_context_on_the_observer() {
    use crate::modules::automation::application::keyviewer::matcher::{
        RuntimeSentinel, RuntimeSentinelSource,
    };
    use crate::modules::matching::application::deep_matcher::models::types::RuntimeResourceKind;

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
    let reset = ini.find("post $emmm_kv_detect_000 = 0").unwrap();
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
    use crate::modules::games::domain::models::GameType;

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
        "data = R32_FLOAT  -0.96 0.92 -0.30 0.46  1 1 1 1  0 0 0 0.92  0.02 0.02  0 3  0  1.00"
    ));
    assert!(ini.contains(
        "data = R32_FLOAT  -0.96 -0.24 -0.56 -0.92  1 1 1 1  0 0 0 0.92  0.02 0.02  0 3  0  0.92"
    ));
}

#[test]
fn keyviewer_ini_uses_the_same_viewport_geometry_for_every_match() {
    let matches = (0..4)
        .map(|index| make_panel(&format!("Character{index}"), &["aabb1111"]))
        .collect::<Vec<_>>();
    let ini = generate_keyviewer_ini(&matches, "F7", ".emmm_data/keybinds/active");

    let character_geometry =
        "data = R32_FLOAT  -0.96 -0.24 -0.56 -0.92  1 1 1 1  0 0 0 0.92  0.02 0.02  0 3  0  0.92";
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
    use crate::modules::games::domain::models::GameType;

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
    use crate::modules::games::domain::models::GameType;

    assert!(generate_keyviewer_ini_for_game(&[], "F7", GameType::Efmi).is_err());
    let invalid = vec![make_panel("Bad", &["not-a-hash"])];
    assert!(generate_keyviewer_ini_for_game(&invalid, "F7", GameType::Gimi).is_err());
    assert!(generate_keyviewer_ini_for_game(&[], "F7\n[Constants]", GameType::Gimi).is_err());
}

#[test]
fn keyviewer_ini_renders_at_most_one_character_panel_per_frame_with_elif() {
    use crate::modules::games::domain::models::GameType;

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

    assert!(ini.contains("    if $emmm_kv_detect_000 == 1"));
    assert!(ini.contains("    elif $emmm_kv_detect_001 == 1"));
    assert_eq!(ini.matches("    endif").count(), 1);
}

#[test]
fn keyviewer_ini_supports_dynamic_text_namespace_including_efmi() {
    use crate::modules::games::domain::models::GameType;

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
