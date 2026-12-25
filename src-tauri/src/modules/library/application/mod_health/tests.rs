use super::library_rules::audit_game_mod_diagnostics_with_importer;
use super::service::{analyze_mod_health, analyze_mod_health_with_mods_root};
use super::types::{ModControlKind, ModHealthSeverity, ModHealthSupportLevel};
use crate::modules::games::api::domain::models::GameType;
use std::fs;

fn relative_paths(entries: &[super::types::ModAssetEntry]) -> Vec<&str> {
    entries
        .iter()
        .map(|entry| entry.relative_path.as_str())
        .collect()
}

#[test]
fn analyzes_active_and_inactive_assets_without_marking_metadata_or_backups_as_orphaned() {
    let folder = tempfile::tempdir().expect("mod fixture");
    fs::write(
        folder.path().join("mod.ini"),
        "[ResourceBody]\nfilename = body.dds\n",
    )
    .expect("active ini");
    fs::write(
        folder.path().join("DISABLED_alt.ini"),
        "[ResourceAlt]\nfilename = alt.dds\n",
    )
    .expect("inactive ini");
    for file in [
        "body.dds",
        "alt.dds",
        "orphan.buf",
        "preview.png",
        "info.json",
        ".mod_viewer.json",
        "mod.ini.bak",
    ] {
        fs::write(folder.path().join(file), "fixture").expect("asset fixture");
    }

    let report = analyze_mod_health(folder.path(), GameType::Gimi).expect("health report");

    assert_eq!(relative_paths(&report.manifest.referenced), ["body.dds"]);
    assert_eq!(relative_paths(&report.manifest.inactive_only), ["alt.dds"]);
    assert_eq!(relative_paths(&report.manifest.orphan), ["orphan.buf"]);
    assert_eq!(report.manifest.counts.referenced, 1);
    assert_eq!(report.manifest.counts.inactive_only, 1);
    assert_eq!(report.manifest.counts.orphan, 1);
    assert!(report
        .file_manifest
        .iter()
        .any(|entry| entry.relative_path == "body.dds" && !entry.blake3.is_empty()));
}

#[test]
fn reports_ini_structure_and_resource_problems_without_stopping_analysis() {
    let folder = tempfile::tempdir().expect("mod fixture");
    fs::write(
        folder.path().join("broken.ini"),
        "[ResourceMissing]\nfilename = missing.dds\n\n[CommandList]\nif $enabled == 1\nelse\nelse\nendif\nendif\nref ResourceUndeclared\n[Another]\nif $unclosed == 1\n[Malformed\n",
    )
    .expect("broken ini");
    fs::write(
        folder.path().join("unsafe.ini"),
        "[ResourceUnsafe]\nfilename = ../outside.dds\n",
    )
    .expect("unsafe ini");

    let report = analyze_mod_health(folder.path(), GameType::Gimi).expect("health report");
    let codes = report
        .issues
        .iter()
        .map(|issue| issue.code.as_str())
        .collect::<Vec<_>>();

    for expected in [
        "ini_raw_fallback",
        "condition_order",
        "condition_unbalanced",
        "resource_missing",
        "resource_undeclared",
        "resource_path_unsafe",
    ] {
        assert!(codes.contains(&expected), "missing {expected}: {codes:?}");
    }
    assert!(report
        .issues
        .iter()
        .any(|issue| issue.severity == ModHealthSeverity::Error && issue.line.is_some()));
}

#[test]
fn extracts_supported_cycle_controls_and_marks_srmi_experimental_without_parsing_efmi_controls() {
    let folder = tempfile::tempdir().expect("mod fixture");
    fs::write(
        folder.path().join("controls.ini"),
        "[KeyWardrobeMenu]\nkey = F1\nback = F2\ntype = cycle\n$shape = 0, 1, 2\ndefault = 1\n\n[Present]\nrun = CommandListUpdate\n\n[PresentCustom]\ncustom = 1\n",
    )
    .expect("controls ini");

    let supported = analyze_mod_health(folder.path(), GameType::Gimi).expect("supported report");
    assert_eq!(supported.support_level, ModHealthSupportLevel::Supported);
    assert!(supported.controls.iter().any(|control| {
        control.kind == ModControlKind::MenuToggle
            && control.key.as_deref() == Some("F1")
            && control.variable.as_deref() == Some("$shape")
            && control.values == ["0", "1", "2"]
            && control.default_value.as_deref() == Some("1")
    }));
    assert!(supported
        .controls
        .iter()
        .any(|control| control.kind == ModControlKind::Present));
    assert!(!supported
        .controls
        .iter()
        .any(|control| control.section == "PresentCustom"));
    assert!(supported.controls.iter().any(|control| {
        control.kind == ModControlKind::ShapeVariable
            && control.variable.as_deref() == Some("$shape")
    }));

    let experimental = analyze_mod_health(folder.path(), GameType::Srmi).expect("srmi report");
    assert_eq!(
        experimental.support_level,
        ModHealthSupportLevel::Experimental
    );
    assert!(!experimental.controls.is_empty());

    let basic = analyze_mod_health(folder.path(), GameType::Efmi).expect("efmi report");
    assert_eq!(basic.support_level, ModHealthSupportLevel::Basic);
    assert!(basic.controls.is_empty());
}

#[test]
fn treats_a_disabled_selected_mod_folder_as_inactive() {
    let parent = tempfile::tempdir().expect("mod fixture");
    let folder = parent.path().join("DISABLED Outfit");
    fs::create_dir(&folder).expect("disabled mod folder");
    fs::write(
        folder.join("mod.ini"),
        "[ResourceBody]\nfilename = body.dds\n\n[KeyOutfit]\ntype = cycle\nkey = F1\n$outfit = 0, 1\n",
    )
    .expect("inactive ini");
    fs::write(folder.join("body.dds"), "fixture").expect("asset fixture");

    let report = analyze_mod_health(&folder, GameType::Gimi).expect("health report");

    assert_eq!(
        relative_paths(&report.manifest.referenced),
        Vec::<&str>::new()
    );
    assert_eq!(relative_paths(&report.manifest.inactive_only), ["body.dds"]);
    assert!(report.controls.is_empty());
}

#[test]
fn reports_oversized_ini_without_reading_its_contents() {
    use crate::modules::library::application::ini::document::MAX_PARSEABLE_INI_BYTES;

    let folder = tempfile::tempdir().expect("mod fixture");
    let file = fs::File::create(folder.path().join("huge.ini")).expect("large ini fixture");
    file.set_len(MAX_PARSEABLE_INI_BYTES + 1)
        .expect("make ini exceed analysis cap");

    let report = analyze_mod_health(folder.path(), GameType::Gimi).expect("health report");

    assert!(
        report
            .issues
            .iter()
            .any(|issue| issue.code == "ini_too_large"
                && issue.severity == ModHealthSeverity::Warning)
    );
}

#[test]
fn agl_nested_resources_resolve_from_the_declaring_ini() {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("nested")).unwrap();
    fs::write(
        root.path().join("nested/mod.ini"),
        "[ResourceBody]\nfilename = body.dds\n[ResourceShared]\nfilename = ../shared.dds\n",
    )
    .unwrap();
    for name in ["nested/body.dds", "body.dds", "shared.dds"] {
        fs::write(root.path().join(name), "fixture").unwrap();
    }
    let report = analyze_mod_health(root.path(), GameType::Gimi).unwrap();
    assert!(!report
        .issues
        .iter()
        .any(|issue| issue.code == "resource_missing" || issue.code == "resource_path_unsafe"));
    assert_eq!(
        relative_paths(&report.manifest.referenced),
        ["nested/body.dds", "shared.dds"]
    );
    assert_eq!(relative_paths(&report.manifest.orphan), ["body.dds"]);
}

#[test]
fn agl_other_namespaces_and_inactive_declarations_cannot_satisfy_active_refs() {
    for filename in ["b.ini", "DISABLED_b.ini"] {
        let root = tempfile::tempdir().unwrap();
        fs::write(
            root.path().join("a.ini"),
            "[CommandListA]\nref ResourceBody\n",
        )
        .unwrap();
        fs::write(
            root.path().join(filename),
            "[ResourceBody]\nfilename = body.dds\n",
        )
        .unwrap();
        fs::write(root.path().join("body.dds"), "fixture").unwrap();
        let report = analyze_mod_health(root.path(), GameType::Gimi).unwrap();
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.code == "resource_undeclared"
                    && issue.file_path.as_deref() == Some("a.ini")),
            "{filename} cannot satisfy a.ini's active local reference"
        );
    }
}

#[test]
fn agl_shared_explicit_namespaces_and_local_resources_remain_valid() {
    let root = tempfile::tempdir().unwrap();
    fs::write(
        root.path().join("a.ini"),
        "namespace = shared\n[CommandListA]\nref ResourceBody\nref Resource\\shared\\Body\n",
    )
    .unwrap();
    fs::write(
        root.path().join("b.ini"),
        "namespace = shared\n[ResourceBody]\nfilename = body.dds\n",
    )
    .unwrap();
    fs::write(
        root.path().join("local.ini"),
        "[ResourceLocal]\n[CommandListLocal]\nref ResourceLocal\n",
    )
    .unwrap();
    fs::write(root.path().join("body.dds"), "fixture").unwrap();
    let report = analyze_mod_health(root.path(), GameType::Gimi).unwrap();
    assert!(!report
        .issues
        .iter()
        .any(|issue| issue.code == "resource_undeclared"));
}

#[test]
fn flags_retexture_only_mods_with_no_geometry_buffers() {
    let root = tempfile::tempdir().unwrap();
    fs::write(
        root.path().join("recolor.ini"),
        "[ResourceBodyDiffuse]\nfilename = body.dds\n",
    )
    .unwrap();
    fs::write(root.path().join("body.dds"), "fixture").unwrap();

    let report = analyze_mod_health(root.path(), GameType::Gimi).unwrap();
    let retexture_issue = report
        .issues
        .iter()
        .find(|issue| issue.code == "retexture_no_geometry");
    assert!(retexture_issue.is_some());
    assert_eq!(retexture_issue.unwrap().severity, ModHealthSeverity::Info);
}

#[test]
fn does_not_flag_retexture_when_geometry_exists() {
    let root = tempfile::tempdir().unwrap();
    fs::write(
        root.path().join("full.ini"),
        "[ResourceBodyDiffuse]\nfilename = body.dds\n[ResourcePos]\nfilename = pos.buf\n",
    )
    .unwrap();
    fs::write(root.path().join("body.dds"), "fixture").unwrap();
    fs::write(root.path().join("pos.buf"), "fixture").unwrap();

    let report = analyze_mod_health(root.path(), GameType::Gimi).unwrap();
    assert!(!report
        .issues
        .iter()
        .any(|issue| issue.code == "retexture_no_geometry"));
}

#[test]
fn reports_missing_library_duplicate_namespace_and_long_path_hazards() {
    let root = tempfile::tempdir().unwrap();
    let mods_root = root.path();

    let skin_a = mods_root.join("Raiden").join("SkinA");
    let skin_b = mods_root.join("Raiden").join("SkinB");
    let lib_a = mods_root.join("Libs").join("RabbitFX_v1");
    let lib_b = mods_root.join("Libs").join("RabbitFX_v2");
    fs::create_dir_all(&skin_a).unwrap();
    fs::create_dir_all(&skin_b).unwrap();
    fs::create_dir_all(&lib_a).unwrap();
    fs::create_dir_all(&lib_b).unwrap();

    fs::write(
        skin_a.join("mod.ini"),
        "namespace = Raiden\\SharedSkin\n[TextureOverrideBody]\nrun = CommandList\\ORFix\\ORFix\nrun = CommandList\\RabbitFX\\SetTextures\n",
    )
    .unwrap();
    fs::write(
        skin_b.join("mod.ini"),
        "namespace = Raiden\\SharedSkin\n[TextureOverrideBody]\nhash = deadbeef\n",
    )
    .unwrap();
    fs::write(lib_a.join("RabbitFX.ini"), "namespace = RabbitFX\n").unwrap();
    fs::write(lib_b.join("RabbitFX.ini"), "namespace = RabbitFX\n").unwrap();

    let deep_nested = skin_a
        .join("a".repeat(80))
        .join("b".repeat(80))
        .join("c".repeat(40));
    fs::create_dir_all(&deep_nested).unwrap();
    fs::write(deep_nested.join("too_long_nested.ini"), "[Constants]\n").unwrap();

    let report =
        analyze_mod_health_with_mods_root(&skin_a, Some(mods_root), GameType::Gimi).unwrap();
    let codes = report
        .issues
        .iter()
        .map(|issue| issue.code.as_str())
        .collect::<Vec<_>>();

    assert!(codes.contains(&"missing_library_dependency"), "{codes:?}");
    assert!(codes.contains(&"duplicate_library_namespace"), "{codes:?}");
    assert!(codes.contains(&"duplicate_mod_namespace"), "{codes:?}");
    assert!(codes.contains(&"path_too_long"), "{codes:?}");

    let global_audit = audit_game_mod_diagnostics_with_importer(mods_root, None).unwrap();
    let global_codes = global_audit
        .issues
        .iter()
        .map(|issue| issue.code.as_str())
        .collect::<Vec<_>>();
    assert!(global_codes.contains(&"missing_library_dependency"));
    assert!(global_codes.contains(&"duplicate_library_namespace"));
    assert!(global_codes.contains(&"duplicate_mod_namespace"));
    assert!(global_codes.contains(&"path_too_long"));
}

#[test]
fn ignores_disabled_folders_in_library_namespace_and_duplicate_scans() {
    let root = tempfile::tempdir().unwrap();
    let mods_root = root.path();

    let mod_dir = mods_root.join("Ayaka").join("SkinA");
    let lib_enabled = mods_root.join("Libs").join("ORFix");
    let lib_disabled = mods_root.join("Libs").join("DISABLED ORFixBackup");
    let disabled_peer = mods_root.join("Ayaka").join("DISABLED SkinA");
    for dir in [&mod_dir, &lib_enabled, &lib_disabled, &disabled_peer] {
        fs::create_dir_all(dir).unwrap();
    }

    fs::write(
        mod_dir.join("mod.ini"),
        "namespace = Ayaka\\Main\n[TextureOverride]\nrun = CommandList\\ORFix\\ORFix\n",
    )
    .unwrap();
    fs::write(lib_enabled.join("ORFix.ini"), "namespace = ORFix\n").unwrap();
    fs::write(lib_disabled.join("ORFix.ini"), "namespace = ORFix\n").unwrap();
    fs::write(disabled_peer.join("mod.ini"), "namespace = Ayaka\\Main\n").unwrap();

    let report =
        analyze_mod_health_with_mods_root(&mod_dir, Some(mods_root), GameType::Gimi).unwrap();
    let codes = report
        .issues
        .iter()
        .map(|issue| issue.code.as_str())
        .collect::<Vec<_>>();

    assert!(!codes.contains(&"missing_library_dependency"), "{codes:?}");
    assert!(!codes.contains(&"duplicate_library_namespace"), "{codes:?}");
    assert!(!codes.contains(&"duplicate_mod_namespace"), "{codes:?}");
}

#[test]
fn manifest_entries_infer_semantic_asset_roles() {
    let root = tempfile::tempdir().unwrap();
    let mod_dir = root.path();
    fs::write(
        mod_dir.join("mod.ini"),
        "[ResourceDiffuse]\nfilename = BodyDiffuse.dds\n[ResourceNormal]\nfilename = BodyNormalMap.dds\n[ResourceIB]\nfilename = Head.ib\n",
    )
    .unwrap();
    for file in [
        "BodyDiffuse.dds",
        "BodyNormalMap.dds",
        "LightMap.dds",
        "ShadowRamp.dds",
        "Position.buf",
        "Head.ib",
        "RandomNote.txt",
    ] {
        fs::write(mod_dir.join(file), b"fixture").unwrap();
    }

    let report = analyze_mod_health_with_mods_root(mod_dir, None, GameType::Gimi).unwrap();
    let role_for = |name: &str| {
        report
            .manifest
            .referenced
            .iter()
            .chain(report.manifest.orphan.iter())
            .find(|entry| entry.relative_path == name)
            .and_then(|entry| entry.asset_role.as_deref())
            .map(str::to_string)
    };

    assert_eq!(role_for("BodyDiffuse.dds").as_deref(), Some("Diffuse"));
    assert_eq!(role_for("BodyNormalMap.dds").as_deref(), Some("NormalMap"));
    assert_eq!(role_for("LightMap.dds").as_deref(), Some("LightMap"));
    assert_eq!(role_for("ShadowRamp.dds").as_deref(), Some("ShadowRamp"));
    assert_eq!(role_for("Position.buf").as_deref(), Some("VertexBuffer"));
    assert_eq!(role_for("Head.ib").as_deref(), Some("IndexBuffer"));
    assert_eq!(role_for("RandomNote.txt"), None);
}

#[test]
fn core_library_satisfies_global_orfix_and_flags_mods_shadowing() {
    use super::library_rules::audit_game_mod_diagnostics_with_importer;
    use super::service::analyze_mod_health_with_runtime_roots;

    let root = tempfile::tempdir().unwrap();
    let importer_root = root.path();
    let core_libs = importer_root.join("Core").join("GIMI").join("Libraries");
    let mods_root = importer_root.join("Mods");
    let mod_dir = mods_root.join("Furina").join("Skin");
    fs::create_dir_all(&core_libs).unwrap();
    fs::create_dir_all(&mod_dir).unwrap();
    fs::write(
        importer_root.join("d3dx.ini"),
        "[Include]\ninclude_recursive = Mods\n",
    )
    .unwrap();
    fs::write(core_libs.join("ORFix.ini"), "namespace = global\\ORFix\n").unwrap();
    fs::write(
        mod_dir.join("mod.ini"),
        "[TextureOverrideFurinaBody]\nrun = CommandList\\global\\ORFix\\ORFix\n",
    )
    .unwrap();

    let clean_report = analyze_mod_health_with_runtime_roots(
        &mod_dir,
        Some(&mods_root),
        Some(importer_root),
        GameType::Gimi,
    )
    .unwrap();
    let clean_codes: Vec<&str> = clean_report
        .issues
        .iter()
        .map(|issue| issue.code.as_str())
        .collect();
    assert!(
        !clean_codes.contains(&"missing_library_dependency"),
        "{clean_codes:?}"
    );
    assert!(
        !clean_codes.contains(&"duplicate_library_namespace"),
        "{clean_codes:?}"
    );

    let shadowing = mods_root.join("Libs").join("LegacyORFix");
    fs::create_dir_all(&shadowing).unwrap();
    fs::write(shadowing.join("ORFix.ini"), "namespace = global\\ORFix\n").unwrap();

    let dup_report = analyze_mod_health_with_runtime_roots(
        &mod_dir,
        Some(&mods_root),
        Some(importer_root),
        GameType::Gimi,
    )
    .unwrap();
    assert!(dup_report
        .issues
        .iter()
        .any(|issue| issue.code == "duplicate_library_namespace"));

    let audit = audit_game_mod_diagnostics_with_importer(&mods_root, Some(importer_root)).unwrap();
    assert!(audit
        .issues
        .iter()
        .any(|issue| issue.code == "duplicate_library_namespace"));
}

#[test]
fn supports_tracking_region_offset_healthbar_and_ignores_filename_paths() {
    let root = tempfile::tempdir().unwrap();
    let mods_root = root.path();
    let mod_dir = mods_root.join("HuTao").join("HUDMod");
    fs::create_dir_all(&mod_dir).unwrap();
    fs::write(
        mod_dir.join("mod.ini"),
        "[ResourceTex]\nfilename = .\\Textures\\region\\body.dds\n[TextureOverrideTest]\nrun = CommandList\\global\\Tracking\\Track\n$x = $\\global\\Region\\active\n$h = $\\global\\HealthBar\\pct\nrun = CommandList\\global\\Offset\\Apply\n",
    )
    .unwrap();

    let report =
        analyze_mod_health_with_mods_root(&mod_dir, Some(mods_root), GameType::Gimi).unwrap();
    let missing_msgs: Vec<&str> = report
        .issues
        .iter()
        .filter(|issue| issue.code == "missing_library_dependency")
        .map(|issue| issue.message.as_str())
        .collect();
    assert_eq!(missing_msgs.len(), 4, "{missing_msgs:?}");

    let libs = mods_root.join("Libs");
    fs::create_dir_all(&libs).unwrap();
    fs::write(libs.join("Tracking.ini"), "namespace = global\\Tracking\n").unwrap();
    fs::write(libs.join("Region.ini"), "namespace = global\\Region\n").unwrap();
    fs::write(libs.join("Offset.ini"), "namespace = global\\Offset\n").unwrap();
    fs::write(
        libs.join("HealthBar.ini"),
        "namespace = global\\HealthBar\n",
    )
    .unwrap();

    let resolved =
        analyze_mod_health_with_mods_root(&mod_dir, Some(mods_root), GameType::Gimi).unwrap();
    assert!(
        !resolved
            .issues
            .iter()
            .any(|issue| issue.code == "missing_library_dependency"),
        "{:?}",
        resolved.issues
    );
}

#[test]
fn detects_deprecated_help_ini_and_missing_orfix_hint_for_gimi() {
    let root = tempfile::tempdir().unwrap();
    let mod_dir = root.path();
    fs::write(
        mod_dir.join("mod.ini"),
        "[Present]\nResource\\ShaderFixes\\help.ini\\Notification = ResourceNotification\n[TextureOverrideBody]\nps-t0 = ResourceBodyNormalMap\nps-t1 = ResourceBodyDiffuse\n",
    )
    .unwrap();

    let gimi_report = analyze_mod_health_with_mods_root(mod_dir, None, GameType::Gimi).unwrap();
    let gimi_codes: Vec<&str> = gimi_report
        .issues
        .iter()
        .map(|issue| issue.code.as_str())
        .collect();
    assert!(
        gimi_codes.contains(&"deprecated_help_ini"),
        "{gimi_codes:?}"
    );
    assert!(gimi_codes.contains(&"missing_orfix_hint"), "{gimi_codes:?}");

    let srmi_report = analyze_mod_health_with_mods_root(mod_dir, None, GameType::Srmi).unwrap();
    assert!(!srmi_report
        .issues
        .iter()
        .any(|issue| issue.code == "missing_orfix_hint"));

    fs::write(
        mod_dir.join("mod.ini"),
        "[TextureOverrideBody]\nps-t0 = ResourceBodyNormalMap\nps-t1 = ResourceBodyDiffuse\nrun = CommandList\\global\\ORFix\\ORFix\n",
    )
    .unwrap();
    let fixed_report = analyze_mod_health_with_mods_root(mod_dir, None, GameType::Gimi).unwrap();
    assert!(!fixed_report
        .issues
        .iter()
        .any(|issue| issue.code == "missing_orfix_hint"));
}

#[test]
fn detects_missing_orfix_hint_for_indirect_resource_filenames_and_requires_run_call() {
    let root = tempfile::tempdir().unwrap();
    let mod_dir = root.path();
    fs::write(
        mod_dir.join("mod.ini"),
        "[Resource_1234abcd]\nfilename = BodyNormalMap.dds\n[Resource_5678ef01]\nfilename = BodyDiffuse.dds\n[TextureOverrideBody]\n; run = CommandList\\global\\ORFix\\ORFix\nps-t0 = Resource_1234abcd\nps-t1 = Resource_5678ef01\n",
    )
    .unwrap();

    let hinted = analyze_mod_health_with_mods_root(mod_dir, None, GameType::Gimi).unwrap();
    assert!(hinted
        .issues
        .iter()
        .any(|issue| issue.code == "missing_orfix_hint"));

    fs::write(
        mod_dir.join("mod.ini"),
        "[Resource_1234abcd]\nfilename = BodyNormalMap.dds\n[Resource_5678ef01]\nfilename = BodyDiffuse.dds\n[TextureOverrideBody]\npost run = CommandList\\global\\ORFix\\ORFix\nps-t0 = Resource_1234abcd\nps-t1 = Resource_5678ef01\n",
    )
    .unwrap();
    let resolved = analyze_mod_health_with_mods_root(mod_dir, None, GameType::Gimi).unwrap();
    assert!(!resolved
        .issues
        .iter()
        .any(|issue| issue.code == "missing_orfix_hint"));
}

#[test]
fn dedup_physical_roots_prunes_duplicates_and_nested_children() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Mods");
    let nested = root.join("Characters").join("Hero");
    let other = dir.path().join("Core");
    fs::create_dir_all(&nested).unwrap();
    fs::create_dir_all(&other).unwrap();

    let deduped = super::library_rules::dedup_physical_roots(&[
        nested,
        root.clone(),
        root.clone(),
        other.clone(),
    ]);
    assert_eq!(deduped.len(), 2);
    assert!(deduped.contains(&other.canonicalize().unwrap()));
    assert!(deduped.contains(&root.canonicalize().unwrap()));
}

#[test]
fn handles_else_if_chains_camel_case_asset_roles_slash_resources_and_disabled_long_paths() {
    let root = tempfile::tempdir().unwrap();
    let mods_root = root.path();
    let mod_dir = mods_root.join("Ayaka");
    let disabled_sub = mod_dir
        .join("DISABLED Backup Archive")
        .join("nested_".repeat(32));
    fs::create_dir_all(&disabled_sub).unwrap();

    fs::write(mod_dir.join("BodyNormal.dds"), b"dds").unwrap();
    fs::write(mod_dir.join("BaseColor.dds"), b"dds").unwrap();
    fs::write(mod_dir.join("BodyMask.dds"), b"dds").unwrap();
    fs::write(disabled_sub.join("backup.dds"), b"dds").unwrap();
    fs::write(disabled_sub.join("disabled_part.ini"), "[Constants]\n").unwrap();

    fs::write(
        mod_dir.join("mod.ini"),
        "[Constants]\n\
         global $mode = 0\n\
         [ResourceBodyNormal]\n\
         filename = BodyNormal.dds\n\
         [ResourceBaseColor]\n\
         filename = BaseColor.dds\n\
         [ResourceBodyMask]\n\
         filename = BodyMask.dds\n\
         [TextureOverrideAyaka]\n\
         if $mode == 0\n\
             ps-t0 = ResourceBodyNormal\n\
         else if $mode == 1\n\
             ps-t1 = ResourceBaseColor\n\
         else if $mode == 2\n\
             ps-t2 = ResourceBodyMask\n\
         else\n\
             ps-t0 = Resource/ExternalMod/FallbackTex\n\
         endif\n",
    )
    .unwrap();

    let report =
        analyze_mod_health_with_mods_root(&mod_dir, Some(mods_root), GameType::Gimi).unwrap();
    assert!(
        !report
            .issues
            .iter()
            .any(|issue| issue.code == "condition_order"),
        "else if chain must not emit condition_order errors: {:?}",
        report.issues
    );
    assert!(
        !report
            .issues
            .iter()
            .any(|issue| issue.code == "path_too_long"),
        "disabled subfolder assets must not emit path_too_long warnings: {:?}",
        report.issues
    );

    let role_for = |rel: &str| -> Option<&str> {
        report
            .manifest
            .referenced
            .iter()
            .find(|entry| entry.relative_path == rel)
            .and_then(|entry| entry.asset_role.as_deref())
    };
    assert_eq!(role_for("BodyNormal.dds"), Some("NormalMap"));
    assert_eq!(role_for("BaseColor.dds"), Some("Diffuse"));
    assert_eq!(role_for("BodyMask.dds"), Some("Mask"));
    assert!(
        report
            .manifest
            .external_reference
            .iter()
            .all(|entry| entry.asset_role.is_none()),
        "external references should not receive guessed asset_role: {:?}",
        report.manifest.external_reference
    );
}

#[test]
fn recognizes_math_and_regeneffect_libraries_and_flags_syntax_errors() {
    let root = tempfile::tempdir().unwrap();
    let mods_root = root.path();
    let mod_dir = mods_root.join("DemoMod");
    let libs_dir = mods_root.join("Libs");
    fs::create_dir_all(&mod_dir).unwrap();
    fs::create_dir_all(&libs_dir).unwrap();
    fs::write(
        mod_dir.join("mod.ini"),
        "[TextureOverrideBody] ; inline comment allowed\nif $swapvar ==\n  run = CommandList\\math\\cos\\run\n  $\\global\\regenEffect\\regenActive = 1\nendif\n",
    )
    .unwrap();

    let report =
        analyze_mod_health_with_mods_root(&mod_dir, Some(mods_root), GameType::Gimi).unwrap();
    assert!(
        !report.issues.iter().any(|i| i.code == "section_malformed"),
        "inline comment header must not fail: {:?}",
        report.issues
    );
    assert!(
        report.issues.iter().any(|i| i.code == "ini_syntax_error"),
        "expected tree-sitter syntax diagnostic: {:?}",
        report.issues
    );
    let missing_count = report
        .issues
        .iter()
        .filter(|i| i.code == "missing_library_dependency")
        .count();
    assert_eq!(missing_count, 2, "{:?}", report.issues);

    fs::write(libs_dir.join("_math.ini"), "namespace = math\n").unwrap();
    fs::write(
        libs_dir.join("regenEffect.ini"),
        "namespace = global\\regenEffect\n",
    )
    .unwrap();
    let resolved =
        analyze_mod_health_with_mods_root(&mod_dir, Some(mods_root), GameType::Gimi).unwrap();
    assert!(
        !resolved
            .issues
            .iter()
            .any(|i| i.code == "missing_library_dependency"),
        "{:?}",
        resolved.issues
    );
}

#[test]
fn detects_core_importer_namespace_shadow_without_flagging_child_namespaces() {
    let root = tempfile::tempdir().unwrap();
    let mods_root = root.path();

    let shadow_mod = mods_root.join("BadMod");
    let valid_mod = mods_root.join("ValidMod");
    fs::create_dir_all(&shadow_mod).unwrap();
    fs::create_dir_all(&valid_mod).unwrap();

    fs::write(shadow_mod.join("bad.ini"), "namespace = GIMIv8\n").unwrap();
    fs::write(
        valid_mod.join("ok.ini"),
        "namespace = GIMI\\RaidenSkin\n[TextureOverride]\nrun = CommandList\\GIMI\\SetTextures\n",
    )
    .unwrap();

    let single =
        analyze_mod_health_with_mods_root(&shadow_mod, Some(mods_root), GameType::Gimi).unwrap();
    assert!(
        single
            .issues
            .iter()
            .any(|i| i.code == "core_importer_namespace_shadow"),
        "{:?}",
        single.issues
    );

    let ok_single =
        analyze_mod_health_with_mods_root(&valid_mod, Some(mods_root), GameType::Gimi).unwrap();
    assert!(
        !ok_single
            .issues
            .iter()
            .any(|i| i.code == "core_importer_namespace_shadow"),
        "{:?}",
        ok_single.issues
    );

    let audit = audit_game_mod_diagnostics_with_importer(mods_root, None).unwrap();
    let shadow_issues: Vec<_> = audit
        .issues
        .iter()
        .filter(|i| i.code == "core_importer_namespace_shadow")
        .collect();
    assert_eq!(shadow_issues.len(), 1, "{shadow_issues:?}");
    assert_eq!(
        shadow_issues[0].file_path.as_deref(),
        Some("BadMod/bad.ini")
    );
}

#[test]
fn detects_library_bundled_inside_mod_folder_but_allows_standalone_and_buffervalues() {
    let root = tempfile::tempdir().unwrap();
    let mods_root = root.path();

    let bundled_mod = mods_root.join("Raiden").join("CoolSkin");
    let nested_lib = bundled_mod.join("libs");
    let standalone = mods_root.join("Raiden").join("RabbitFX");
    let managed = mods_root.join("BufferValues");
    for dir in [&bundled_mod, &nested_lib, &standalone, &managed] {
        fs::create_dir_all(dir).unwrap();
    }

    fs::write(bundled_mod.join("mod.ini"), "namespace = Raiden\\Cool\n").unwrap();
    fs::write(bundled_mod.join("body.dds"), b"DDS").unwrap();
    fs::write(nested_lib.join("ORFix.ini"), "namespace = global\\ORFix\n").unwrap();
    fs::write(standalone.join("RabbitFX.ini"), "namespace = RabbitFX\n").unwrap();
    fs::write(managed.join("SlotFix.ini"), "namespace = SlotFix\n").unwrap();

    let single =
        analyze_mod_health_with_mods_root(&bundled_mod, Some(mods_root), GameType::Gimi).unwrap();
    assert!(
        single
            .issues
            .iter()
            .any(|i| i.code == "library_bundled_in_mod"
                && i.file_path.as_deref() == Some("libs/ORFix.ini")),
        "{:?}",
        single.issues
    );

    let audit = audit_game_mod_diagnostics_with_importer(mods_root, None).unwrap();
    let bundled_issues: Vec<_> = audit
        .issues
        .iter()
        .filter(|i| i.code == "library_bundled_in_mod")
        .collect();
    assert_eq!(bundled_issues.len(), 1, "{bundled_issues:?}");
    assert_eq!(
        bundled_issues[0].file_path.as_deref(),
        Some("Raiden/CoolSkin/libs/ORFix.ini")
    );
}

fn write_synthetic_dds(path: &std::path::Path, width: u32, height: u32, mips: u32, dxgi: u32) {
    let mut buf = vec![0_u8; 148];
    buf[0..4].copy_from_slice(b"DDS ");
    buf[4..8].copy_from_slice(&124_u32.to_le_bytes());
    buf[12..16].copy_from_slice(&height.to_le_bytes());
    buf[16..20].copy_from_slice(&width.to_le_bytes());
    buf[28..32].copy_from_slice(&mips.to_le_bytes());
    buf[84..88].copy_from_slice(b"DX10");
    buf[128..132].copy_from_slice(&dxgi.to_le_bytes());
    fs::write(path, buf).unwrap();
}

#[test]
fn perf_profile_classifies_light_medium_heavy_and_overkill_tiers() {
    use super::types::ModPerfTier;

    // Light: small 1K BC7 texture with mipmaps.
    let light_dir = tempfile::tempdir().unwrap();
    write_synthetic_dds(&light_dir.path().join("body.dds"), 1024, 1024, 10, 98);
    // Backup and disabled DDS must be ignored.
    write_synthetic_dds(&light_dir.path().join("huge.dds.bak"), 8192, 8192, 1, 98);
    let disabled_sub = light_dir.path().join("DISABLED alt");
    fs::create_dir_all(&disabled_sub).unwrap();
    write_synthetic_dds(&disabled_sub.join("alt.dds"), 8192, 8192, 1, 98);
    let light = analyze_mod_health_with_mods_root(light_dir.path(), None, GameType::Gimi)
        .unwrap()
        .perf_profile
        .unwrap();
    assert_eq!(light.tier, ModPerfTier::Light);
    assert_eq!(light.texture_count, 1);
    assert!(!light.can_optimize_textures);

    // Medium: single 4K BC7 texture with mipmaps (~21 MB).
    let medium_dir = tempfile::tempdir().unwrap();
    write_synthetic_dds(&medium_dir.path().join("diffuse.dds"), 4096, 4096, 12, 98);
    let medium = analyze_mod_health_with_mods_root(medium_dir.path(), None, GameType::Gimi)
        .unwrap()
        .perf_profile
        .unwrap();
    assert_eq!(medium.tier, ModPerfTier::Medium);
    assert_eq!(medium.large_texture_count, 1);
    assert!(medium.can_optimize_textures);
    assert_eq!(medium.recommended_max_dim, Some(2048));
    assert!(medium.est_savable_vram_bytes > 0);

    // Heavy: two 4K BC7 textures with mipmaps.
    let heavy_dir = tempfile::tempdir().unwrap();
    write_synthetic_dds(&heavy_dir.path().join("a.dds"), 4096, 4096, 12, 98);
    write_synthetic_dds(&heavy_dir.path().join("b.dds"), 4096, 4096, 12, 98);
    let heavy = analyze_mod_health_with_mods_root(heavy_dir.path(), None, GameType::Gimi)
        .unwrap()
        .perf_profile
        .unwrap();
    assert_eq!(heavy.tier, ModPerfTier::Heavy);
    assert_eq!(heavy.large_texture_count, 2);
    assert!(heavy.can_optimize_textures);

    // Overkill: single 8K texture.
    let overkill_dir = tempfile::tempdir().unwrap();
    write_synthetic_dds(&overkill_dir.path().join("ultra.dds"), 8192, 8192, 13, 98);
    let overkill = analyze_mod_health_with_mods_root(overkill_dir.path(), None, GameType::Gimi)
        .unwrap()
        .perf_profile
        .unwrap();
    assert_eq!(overkill.tier, ModPerfTier::Overkill);
    assert_eq!(overkill.peak_texture_dim, 8192);
    assert!(overkill.can_optimize_textures);

    // Protected linear map only: still flagged Medium, but Optimize button stays off.
    let linear_only_dir = tempfile::tempdir().unwrap();
    write_synthetic_dds(
        &linear_only_dir.path().join("BodyNormalMap.dds"),
        4096,
        4096,
        12,
        98,
    );
    let linear_only =
        analyze_mod_health_with_mods_root(linear_only_dir.path(), None, GameType::Gimi)
            .unwrap()
            .perf_profile
            .unwrap();
    assert_eq!(linear_only.tier, ModPerfTier::Medium);
    assert!(!linear_only.can_optimize_textures);
    assert_eq!(linear_only.est_savable_vram_bytes, 0);
}

#[test]
fn flags_corrupt_encoding_ini_in_workspace_diagnostics() {
    let mods = tempfile::tempdir().unwrap();
    let corrupt_dir = mods.path().join("CorruptMod");
    let valid_dir = mods.path().join("ValidMod");
    fs::create_dir_all(&corrupt_dir).unwrap();
    fs::create_dir_all(&valid_dir).unwrap();

    // Invalid UTF-8 BOM / binary NUL bytes should trigger ini_encoding_error.
    fs::write(
        corrupt_dir.join("broken.ini"),
        b"\xEF\xBB\xBF[TextureOverride]\n\xFF\xFE\x00\x81",
    )
    .unwrap();
    fs::write(
        valid_dir.join("ok.ini"),
        "namespace = ValidMod\\Skin\n[TextureOverrideBody]\nhash = deadbeef\n",
    )
    .unwrap();

    let report =
        super::library_rules::audit_game_mod_diagnostics_with_importer(mods.path(), None).unwrap();
    let encoding_issues: Vec<_> = report
        .issues
        .iter()
        .filter(|i| i.code == "ini_encoding_error")
        .collect();
    assert_eq!(encoding_issues.len(), 1);
    assert_eq!(encoding_issues[0].severity, ModHealthSeverity::Error);
    assert_eq!(
        encoding_issues[0].file_path.as_deref(),
        Some("CorruptMod/broken.ini")
    );
}

#[test]
fn detects_empty_ini_corrupt_assets_missing_refs_invalid_hash_conditions_and_missing_mod_ini() {
    let mods = tempfile::tempdir().unwrap();
    let broken_mod = mods.path().join("BrokenMod");
    let orphan_mod = mods.path().join("OrphanAssetMod");
    let valid_mod = mods.path().join("ValidMod");
    let helper_dir = mods.path().join("BufferValues");
    fs::create_dir_all(&broken_mod).unwrap();
    fs::create_dir_all(&orphan_mod).unwrap();
    fs::create_dir_all(&valid_mod).unwrap();
    fs::create_dir_all(&helper_dir).unwrap();

    // 0-byte INI
    fs::write(broken_mod.join("empty.ini"), "").unwrap();
    // Corrupt DDS + 0-byte buffer
    fs::write(broken_mod.join("bad.dds"), b"NOPE").unwrap();
    fs::write(broken_mod.join("empty.buf"), b"").unwrap();
    // INI with missing resource, invalid hash, unbalanced if, missing CommandList
    fs::write(
        broken_mod.join("main.ini"),
        "\
[TextureOverrideBad]
hash = xyz
if $swapvar == 1
run = CommandListMissing

[ResourceMissingTex]
filename = gone.dds
",
    )
    .unwrap();
    // Valid DDS inside folder with NO active .ini
    let mut valid_dds = vec![0_u8; 128];
    valid_dds[..4].copy_from_slice(b"DDS ");
    valid_dds[4..8].copy_from_slice(&124_u32.to_le_bytes());
    valid_dds[12..16].copy_from_slice(&64_u32.to_le_bytes());
    valid_dds[16..20].copy_from_slice(&64_u32.to_le_bytes());
    fs::write(orphan_mod.join("texture.dds"), &valid_dds).unwrap();
    // Helper folder with DDS and no INI should NOT warn
    fs::write(helper_dir.join("shared.dds"), &valid_dds).unwrap();
    // Valid mod with valid hash, matching if/endif, existing file
    fs::write(valid_mod.join("body.dds"), &valid_dds).unwrap();
    fs::write(
        valid_mod.join("valid.ini"),
        "\
[TextureOverrideBody]
hash = deadbeef
if $var == 1
  run = CommandListApply
endif

[CommandListApply]
ps-t0 = ResourceBody

[ResourceBody]
filename = body.dds
",
    )
    .unwrap();

    // Zero-dimension DDS header, misaligned .buf stride, and CustomShader missing/0-byte HLSL
    let mut zero_dim_dds = valid_dds.clone();
    zero_dim_dds[12..16].copy_from_slice(&0_u32.to_le_bytes());
    fs::write(broken_mod.join("zero_dim.dds"), &zero_dim_dds).unwrap();
    fs::write(broken_mod.join("odd.buf"), vec![0_u8; 10]).unwrap();
    fs::write(broken_mod.join("empty.hlsl"), b"").unwrap();
    fs::write(
        broken_mod.join("checks.ini"),
        "\
[ResourceOddBuf]
stride = 4
filename = odd.buf

[CustomShaderTest]
ps = missing.hlsl
vs = empty.hlsl
",
    )
    .unwrap();

    let report =
        super::library_rules::audit_game_mod_diagnostics_with_importer(mods.path(), None).unwrap();
    let has_code = |code: &str, file_substr: &str| {
        report
            .issues
            .iter()
            .any(|i| i.code == code && i.file_path.as_deref().unwrap_or("").contains(file_substr))
    };

    assert!(has_code("ini_empty", "BrokenMod/empty.ini"));
    assert!(has_code("asset_corrupt", "BrokenMod/bad.dds"));
    assert!(has_code("asset_corrupt", "BrokenMod/zero_dim.dds"));
    assert!(has_code("asset_corrupt", "BrokenMod/empty.buf"));
    assert!(has_code("asset_corrupt", "BrokenMod/checks.ini")); // odd.buf stride + empty.hlsl
    assert!(has_code("resource_missing", "BrokenMod/main.ini"));
    assert!(has_code("resource_missing", "BrokenMod/checks.ini")); // missing.hlsl
    assert!(has_code("invalid_hash", "BrokenMod/main.ini"));
    assert!(has_code("condition_unbalanced", "BrokenMod/main.ini"));
    assert!(has_code("missing_commandlist_target", "BrokenMod/main.ini"));
    assert!(has_code("missing_mod_ini", "OrphanAssetMod"));
    assert!(!has_code("missing_mod_ini", "BufferValues"));
    assert!(!has_code("invalid_hash", "ValidMod"));
    assert!(!has_code("resource_missing", "ValidMod"));
    assert!(!has_code("asset_corrupt", "ValidMod"));
}

#[test]
fn scans_workspace_heavy_and_overkill_mods_sorted_by_weight() {
    let mods = tempfile::tempdir().unwrap();
    let light_dir = mods.path().join("LightMod");
    let heavy_dir = mods.path().join("HeavyMod");
    let overkill_dir = mods.path().join("OverkillMod");
    fs::create_dir_all(&light_dir).unwrap();
    fs::create_dir_all(&heavy_dir).unwrap();
    fs::create_dir_all(&overkill_dir).unwrap();

    fs::write(
        light_dir.join("main.ini"),
        "[TextureOverrideA]\nhash = deadbeef\n",
    )
    .unwrap();
    write_synthetic_dds(&light_dir.join("tex.dds"), 1024, 1024, 10, 98);

    fs::write(
        heavy_dir.join("main.ini"),
        "[TextureOverrideB]\nhash = deadbeef\n",
    )
    .unwrap();
    write_synthetic_dds(&heavy_dir.join("a.dds"), 4096, 4096, 12, 98);
    write_synthetic_dds(&heavy_dir.join("b.dds"), 4096, 4096, 12, 98);

    fs::write(
        overkill_dir.join("main.ini"),
        "[TextureOverrideC]\nhash = deadbeef\n",
    )
    .unwrap();
    write_synthetic_dds(&overkill_dir.join("ultra.dds"), 8192, 8192, 13, 98);

    let report = super::workspace_perf_scan::scan_workspace_heavy_mods(mods.path()).unwrap();
    assert_eq!(report.scanned_mod_count, 3);
    assert_eq!(report.overkill_count, 1);
    assert_eq!(report.heavy_count, 1);
    assert_eq!(report.heavy_mods.len(), 2);
    assert_eq!(report.heavy_mods[0].name, "OverkillMod");
    assert_eq!(report.heavy_mods[1].name, "HeavyMod");
    assert!(report.total_savable_vram_bytes > 0);
}
