use crate::modules::library::api::ini::document::MAX_INI_BYTES;
use crate::modules::workspace::domain::classifier::{
    classify_folder, classify_folder_onboarding_from_scan, classify_folder_strict_from_scan,
    scan_folder_strict, NodeType,
};
use std::fs;
use tempfile::TempDir;

#[test]
fn empty_dir_is_container() {
    let tmp = TempDir::new().unwrap();
    let (node_type, _, _) = classify_folder(tmp.path());
    assert_eq!(node_type, NodeType::ContainerFolder);
}

#[test]
fn unicode_folder_names_are_classified_without_dropping_children() {
    let tmp = TempDir::new().unwrap();
    let variant_root = tmp.path().join("日本語Mod");
    fs::create_dir_all(variant_root.join("内部")).unwrap();
    fs::write(
        variant_root.join("mod.ini"),
        "[TextureOverrideTest]\nfilename=内部\\texture.dds\n",
    )
    .unwrap();

    let (nt, reasons, _warnings) = classify_folder(&variant_root);

    assert_eq!(nt, NodeType::FlatModRoot);
    assert!(reasons.iter().any(|reason| reason.contains("内部")));
}

#[test]
fn shift_jis_orchestrator_is_classified_as_variant_container() {
    let tmp = TempDir::new().unwrap();
    let variant_root = tmp.path().join("MergedMod");
    for child in ["VariantA", "VariantB"] {
        let child_path = variant_root.join(child);
        fs::create_dir_all(&child_path).unwrap();
        fs::write(
            child_path.join("DISABLED child.ini"),
            "[TextureOverrideChild]\nhash = 12345678\n",
        )
        .unwrap();
    }

    let source = "; Japanese: 日本語\n[ResourceA]\nfilename = VariantA/body.buf\n\
[ResourceB]\nfilename = VariantB/body.buf\n";
    let (encoded, _, had_errors) = encoding_rs::SHIFT_JIS.encode(source);
    assert!(!had_errors);
    fs::write(variant_root.join("merged.ini"), encoded.as_ref()).unwrap();

    let (node_type, _, _) = classify_folder(&variant_root);

    assert_eq!(node_type, NodeType::VariantContainer);
}

#[test]
fn strict_classification_reuses_a_previously_scanned_directory() {
    let tmp = TempDir::new().unwrap();
    let mod_root = tmp.path().join("Blue Dress");
    fs::create_dir_all(mod_root.join("Assets")).unwrap();
    fs::write(
        mod_root.join("mod.ini"),
        "[TextureOverrideTest]\nhash = abc\n",
    )
    .unwrap();
    fs::write(mod_root.join("mesh.buf"), b"asset").unwrap();

    let scan = scan_folder_strict(&mod_root).expect("strict folder scan");
    let reused =
        classify_folder_strict_from_scan(&scan).expect("classification from strict folder scan");

    assert_eq!(reused.0, NodeType::ModPackRoot);
    assert!(reused.2.is_empty());
    assert_eq!(scan.child_dirs, vec![mod_root.join("Assets")]);
}

#[test]
fn detects_trailing_comment_sections_dot_relative_and_dotted_subfolders() {
    let tmp = TempDir::new().unwrap();
    let mod_root = tmp.path().join("DottedAssetMod");
    fs::create_dir_all(mod_root.join("Textures").join("v1.0")).unwrap();
    fs::write(
        mod_root.join("mod.ini"),
        "[TextureOverrideBody] ; inline comment\n\
         filename = ./Textures/v1.0/body.dds\n\
         [ShaderRegexOutline]\n\
         [CommandListSwitch]\n\
         [Include]\n",
    )
    .unwrap();

    let (node_type, reasons, _warnings) = classify_folder(&mod_root);

    assert_eq!(node_type, NodeType::FlatModRoot);
    assert!(reasons
        .iter()
        .any(|reason| reason.contains("Mod ini: mod.ini")));
    assert!(reasons.iter().any(|reason| reason.contains("Textures")));
}

#[test]
fn skips_oversized_ini_files_above_max_ini_bytes() {
    let tmp = TempDir::new().unwrap();
    let mod_root = tmp.path().join("OversizedIni");
    fs::create_dir_all(&mod_root).unwrap();
    let file = fs::File::create(mod_root.join("huge.ini")).unwrap();
    file.set_len(MAX_INI_BYTES + 1).unwrap();

    let (node_type, _reasons, _warnings) = classify_folder(&mod_root);

    assert_eq!(node_type, NodeType::ContainerFolder);
}

#[test]
fn strict_and_onboarding_classification_support_windows_1252_and_non_blocking_bad_encoding() {
    let tmp = TempDir::new().unwrap();

    let win1252_dir = tmp.path().join("CitlaliMod");
    fs::create_dir_all(&win1252_dir).unwrap();
    let mut win1252_ini = b"; ".to_vec();
    win1252_ini.extend_from_slice(&[0x93]);
    win1252_ini.extend_from_slice(b"barefoot toggle");
    win1252_ini.extend_from_slice(&[0x94, b'\n']);
    win1252_ini.extend_from_slice(b"[TextureOverrideCitlali]\nhash = 1234abcd\n");
    fs::write(win1252_dir.join("Citlali.ini"), win1252_ini).unwrap();

    let win_scan = scan_folder_strict(&win1252_dir).unwrap();
    let (win_node, _, win_warnings) = classify_folder_strict_from_scan(&win_scan).unwrap();
    assert_eq!(win_node, NodeType::FlatModRoot);
    assert!(win_warnings.is_empty());

    let corrupt_dir = tmp.path().join("ExoticEncodingMod");
    fs::create_dir_all(&corrupt_dir).unwrap();
    let mut bad_bytes = vec![0x81_u8];
    bad_bytes.extend_from_slice(b"\n[TextureOverrideBroken]\nhash = 9999\n");
    fs::write(corrupt_dir.join("broken.ini"), bad_bytes).unwrap();

    let bad_scan = scan_folder_strict(&corrupt_dir).unwrap();
    assert!(classify_folder_strict_from_scan(&bad_scan).is_err());

    let (onboard_node, _, onboard_warnings) =
        classify_folder_onboarding_from_scan(&bad_scan).unwrap();
    assert_eq!(onboard_node, NodeType::FlatModRoot);
    assert!(onboard_warnings
        .iter()
        .any(|warning| warning.contains("Lossy INI encoding")));
}

#[test]
fn ignores_os_desktop_ini_and_suppresses_warnings_for_disabled_items() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path().join("MixedDisabled");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("desktop.ini"), [0xFF_u8, 0xFE, 0x81]).unwrap();
    fs::write(dir.join("DISABLED_desktop.ini"), [0x81_u8]).unwrap();
    fs::write(dir.join("DISABLEDMod.ini"), []).unwrap();

    let scan = scan_folder_strict(&dir).unwrap();
    let (node, _, warnings) = classify_folder_onboarding_from_scan(&scan).unwrap();
    assert_eq!(node, NodeType::FlatModRoot);
    assert!(
        warnings.is_empty(),
        "expected no warnings, got {warnings:?}"
    );

    fs::write(dir.join("active_empty.ini"), []).unwrap();
    let scan_active = scan_folder_strict(&dir).unwrap();
    let (_, _, active_warnings) = classify_folder_onboarding_from_scan(&scan_active).unwrap();
    assert_eq!(active_warnings.len(), 1);
    assert!(active_warnings[0].contains("Corrupt INI file: active_empty.ini"));

    assert!(super::is_disabled_relative_path(
        "Ambercn/DISABLED Amber_Mod"
    ));
    assert!(super::is_disabled_relative_path(
        "Ambercn/DISABLED_Amber_Mod"
    ));
    assert!(super::is_disabled_relative_path(
        "Ambercn/DISABLED-Amber_Mod"
    ));
    assert!(super::is_disabled_relative_path("DISABLED/nested/mod"));
    assert!(!super::is_disabled_relative_path("Ambercn/Active_Mod"));
}
