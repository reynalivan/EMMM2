use super::download::extract_matching_asset_prefix;
use super::matching::collect_character_tokens;
use super::*;
use crate::modules::library::application::mod3d::types::{
    Mod3dProfileId, Mod3dTextureBinding, Mod3dTextureRole,
};
use tempfile::TempDir;

/// Builds a valid 160-vertex stride-40 humanoid face Position.buf (`Y=1.35m` for Y-up,
/// `Z=1.35m` for Z-up) so tests exercise real face geometry instead of 1-vertex zero stubs.
fn sample_face_position_buf(is_z_up: bool) -> Vec<u8> {
    let mut buf = Vec::with_capacity(160 * 40);
    for i in 0..160_usize {
        let mut rec = [0_u8; 40];
        let x = ((i % 16) as f32 - 7.5) * 0.01;
        let y = 1.30 + ((i / 16) as f32) * 0.018;
        let z = 0.05_f32;
        let (rx, ry, rz) = if is_z_up { (x, -z, y) } else { (x, y, z) };
        rec[0..4].copy_from_slice(&rx.to_le_bytes());
        rec[4..8].copy_from_slice(&ry.to_le_bytes());
        rec[8..12].copy_from_slice(&rz.to_le_bytes());
        buf.extend_from_slice(&rec);
    }
    buf
}

fn sample_manifest() -> Mod3dManifest {
    Mod3dManifest {
        folder_path: "AmberMod".to_string(),
        profile_id: Mod3dProfileId::GimiToon,
        fingerprint: "abc".to_string(),
        draws: vec![Mod3dMeshDraw {
            id: "draw-0".to_string(),
            ini_rel_path: "Amber.ini".to_string(),
            section_name: "TextureOverrideAmberHead".to_string(),
            vertex_buffer: None,
            texcoord_buffer: None,
            blend_buffer: None,
            index_buffer: None,
            index_count: None,
            start_index: 0,
            base_vertex: 0,
            is_auto_draw: false,
            textures: vec![],
            condition: None,
        }],
        textures: vec![Mod3dTextureBinding {
            role: Mod3dTextureRole::Diffuse,
            rel_path: "AmberFaceHeadDiffuse.dds".to_string(),
            abs_path: "C:/mods/AmberMod/AmberFaceHeadDiffuse.dds".to_string(),
        }],
        has_emission_map: false,
        warnings: vec![],
        up_axis: "y".to_string(),
        reconstruct_normal_z: false,
        toggles: vec![],
        fallback_face_fbx: None,
        head_anchor: None,
        mod_profile: None,
    }
}

#[test]
fn binary_face_fill_prefers_mod_diffuse_override() {
    let mod_dir = TempDir::new().unwrap();
    let assets_dir = TempDir::new().unwrap();
    let app_data = TempDir::new().unwrap();

    let char_dir = assets_dir.path().join("PlayerCharacterData").join("Amber");
    std::fs::create_dir_all(&char_dir).unwrap();
    std::fs::write(
        char_dir.join("AmberFacePosition.buf"),
        sample_face_position_buf(false),
    )
    .unwrap();
    std::fs::write(char_dir.join("AmberFaceHead.ib"), vec![0u8; 6]).unwrap();
    std::fs::write(char_dir.join("AmberFaceHeadDiffuse.dds"), b"DDS ").unwrap();

    let mut manifest = sample_manifest();
    augment_manifest_with_base_assets(
        &mut manifest,
        mod_dir.path(),
        None,
        GameType::Gimi,
        app_data.path(),
        Some(assets_dir.path()),
        false,
    );

    assert_eq!(manifest.draws.len(), 2);
    let fill = &manifest.draws[1];
    assert!(fill
        .vertex_buffer
        .as_ref()
        .unwrap()
        .rel_path
        .starts_with(BASE_ASSET_PREFIX));
    assert_eq!(fill.textures[0].rel_path, "AmberFaceHeadDiffuse.dds");
}

#[test]
fn skips_disabled_folders_and_ignores_missing_configured_dir() {
    let base_dir = TempDir::new().unwrap();
    let disabled_char = base_dir.path().join("DISABLED_Amber");
    std::fs::create_dir_all(&disabled_char).unwrap();
    std::fs::write(disabled_char.join("AmberFacePosition.buf"), vec![0u8; 40]).unwrap();
    std::fs::write(disabled_char.join("AmberFaceHead.ib"), vec![0u8; 6]).unwrap();

    assert_eq!(resolve_effective_base_assets_dir(None), None);
    assert_eq!(
        resolve_effective_base_assets_dir(Some(base_dir.path())).as_deref(),
        Some(base_dir.path())
    );

    let mod_dir = TempDir::new().unwrap();
    let app_data = TempDir::new().unwrap();
    let mut manifest = sample_manifest();
    augment_manifest_with_base_assets(
        &mut manifest,
        mod_dir.path(),
        None,
        GameType::Gimi,
        app_data.path(),
        Some(base_dir.path()),
        false,
    );
    assert_eq!(manifest.draws.len(), 1);
}

#[test]
fn reuses_sibling_mod_face_mesh_with_current_mod_diffuse() {
    let mods_root = TempDir::new().unwrap();
    let char_group = mods_root.path().join("Amber");
    let target_mod = char_group.join("AmberBunnyGirl");
    let sibling_mod = char_group.join("AmberWithFace");
    std::fs::create_dir_all(&target_mod).unwrap();
    std::fs::create_dir_all(&sibling_mod).unwrap();
    std::fs::write(
        sibling_mod.join("AmberFacePosition.buf"),
        sample_face_position_buf(false),
    )
    .unwrap();
    std::fs::write(sibling_mod.join("AmberFaceHead.ib"), vec![0u8; 6]).unwrap();
    std::fs::write(sibling_mod.join("AmberFaceHeadDiffuse.dds"), b"DDS ").unwrap();

    let app_data = TempDir::new().unwrap();
    let mut manifest = sample_manifest();
    augment_manifest_with_base_assets(
        &mut manifest,
        &target_mod,
        Some(mods_root.path()),
        GameType::Gimi,
        app_data.path(),
        None,
        false,
    );

    assert_eq!(manifest.draws.len(), 2);
    let fill = &manifest.draws[1];
    assert!(fill
        .vertex_buffer
        .as_ref()
        .unwrap()
        .rel_path
        .starts_with(CROSS_MOD_ASSET_PREFIX));
    assert_eq!(fill.textures[0].rel_path, "AmberFaceHeadDiffuse.dds");
}

#[test]
fn imports_face_files_from_frame_analysis_dump() {
    let app_data = TempDir::new().unwrap();
    let mods_parent = TempDir::new().unwrap();
    let dump_dir = mods_parent.path().join("FrameAnalysis-20261220");
    std::fs::create_dir_all(&dump_dir).unwrap();
    std::fs::write(dump_dir.join("AmberFace-vb0=11111111.txt"), "stride: 40").unwrap();
    std::fs::write(dump_dir.join("AmberFace-ib=22222222.txt"), "0 1 2").unwrap();
    std::fs::write(dump_dir.join("AmberBody-vb0=33333333.txt"), "skip").unwrap();

    let res = import_face_from_frame_dump(
        app_data.path(),
        None,
        None,
        GameType::Gimi,
        "Amber",
        Some(&dump_dir),
        None,
    )
    .unwrap();
    assert_eq!(res.character_name, "Amber");
    assert_eq!(res.imported_files, 2);
    let cached = base_assets_cache_root(app_data.path())
        .join("gimi")
        .join("Amber");
    assert!(cached.join("AmberFace-vb0=11111111.txt").is_file());
    assert!(!cached.join("AmberBody-vb0=33333333.txt").is_file());
}

#[test]
fn parses_and_converts_3dmigoto_text_dump_pair() {
    let vb_txt = "\
stride: 40
vb0[0]+000 POSITION: 1.0, 2.0, 3.0
vb0[0]+012 NORMAL: 0.0, 1.0, 0.0
vb0[0]+024 TEXCOORD: 0.5, 0.25
vb0[1]+000 POSITION: 4.0, 5.0, 6.0
vb0[2]+000 POSITION: 7.0, 8.0, 9.0
";
    let ib_txt = "\
byte offset: 0
first index: 0
index count: 3
topology: trianglelist
format: DXGI_FORMAT_R32_UINT

0 1 2
";
    let (vb, ib, count) = parse_3dmigoto_text_dump_pair(vb_txt, ib_txt).unwrap();
    assert_eq!(vb.len(), 3 * 32);
    assert_eq!(ib.len(), 12);
    assert_eq!(count, 3);
}

#[test]
fn parses_and_converts_wwmi_component_fmt_and_vb() {
    let fmt_txt = "\
stride: 48
topology: trianglelist
format: DXGI_FORMAT_R16_UINT
element[0]:
  SemanticName: POSITION
  SemanticIndex: 0
  Format: R32G32B32_FLOAT
  AlignedByteOffset: 0
element[1]:
  SemanticName: NORMAL
  SemanticIndex: 0
  Format: R8G8B8A8_SNORM
  AlignedByteOffset: 16
element[2]:
  SemanticName: TEXCOORD
  SemanticIndex: 0
  Format: R16G16_FLOAT
  AlignedByteOffset: 32
";
    let mut raw_vb = vec![0_u8; 48];
    raw_vb[0..4].copy_from_slice(&1.5_f32.to_le_bytes());
    raw_vb[4..8].copy_from_slice(&2.5_f32.to_le_bytes());
    raw_vb[8..12].copy_from_slice(&3.5_f32.to_le_bytes());
    raw_vb[16] = 0;
    raw_vb[17] = 127;
    raw_vb[18] = 0;
    // 0.5 in IEEE-754 half = 0x3800, 1.0 = 0x3C00
    raw_vb[32..34].copy_from_slice(&0x3800_u16.to_le_bytes());
    raw_vb[34..36].copy_from_slice(&0x3C00_u16.to_le_bytes());

    let (packed, ib_fmt) = parse_wwmi_fmt_and_convert_vb(fmt_txt, &raw_vb).unwrap();
    assert_eq!(ib_fmt, "DXGI_FORMAT_R16_UINT");
    assert_eq!(packed.len(), 32);
    let px = f32::from_le_bytes(packed[0..4].try_into().unwrap());
    let ny = f32::from_le_bytes(packed[16..20].try_into().unwrap());
    let u = f32::from_le_bytes(packed[24..28].try_into().unwrap());
    let v = f32::from_le_bytes(packed[28..32].try_into().unwrap());
    assert!((px - 1.5).abs() < 1e-5);
    assert!((ny - 1.0).abs() < 1e-4);
    assert!((u - 0.5).abs() < 1e-4);
    assert!((v - 1.0).abs() < 1e-4);
}

#[test]
fn imports_numeric_frame_analysis_draw_matching_mod_face_hash() {
    let app_data = TempDir::new().unwrap();
    let mod_dir = TempDir::new().unwrap();
    let dump_dir = TempDir::new().unwrap();

    std::fs::write(
        mod_dir.path().join("mod.ini"),
        "[TextureOverrideAmberFaceHead]\nhash = deadbeef\n",
    )
    .unwrap();
    std::fs::write(dump_dir.path().join("000010-vb0=11111111.txt"), "wrong").unwrap();
    std::fs::write(dump_dir.path().join("000010-ib=22222222.txt"), "0 1 2").unwrap();
    std::fs::write(dump_dir.path().join("000010-ps-t0=aaaaaaaa.dds"), b"DDS1").unwrap();
    std::fs::write(dump_dir.path().join("000042-vb0=33333333.txt"), "right").unwrap();
    std::fs::write(dump_dir.path().join("000042-ib=44444444.txt"), "0 1 2").unwrap();
    std::fs::write(dump_dir.path().join("000042-ps-t0=deadbeef.dds"), b"DDS2").unwrap();

    let res = import_face_from_frame_dump(
        app_data.path(),
        None,
        None,
        GameType::Gimi,
        "AmberHead",
        Some(dump_dir.path()),
        Some(mod_dir.path()),
    )
    .unwrap();
    assert_eq!(res.character_name, "Amber");
    assert_eq!(res.imported_files, 3);
    let cached = base_assets_cache_root(app_data.path())
        .join("gimi")
        .join("Amber");
    assert_eq!(
        std::fs::read_to_string(cached.join("AmberFace-vb0=33333333.txt")).unwrap(),
        "right"
    );
    let stats = get_base_assets_cache_stats(app_data.path());
    assert_eq!(stats.character_count, 1);
    assert_eq!(stats.file_count, 3);
    let deleted = clear_base_assets_cache(app_data.path()).unwrap();
    assert_eq!(deleted, 3);
    assert_eq!(get_base_assets_cache_stats(app_data.path()).file_count, 0);
}

#[test]
fn reuses_nested_sibling_mod_inside_character_group_folder() {
    let mods_root = TempDir::new().unwrap();
    let char_group = mods_root.path().join("Amber");
    let target_mod = char_group.join("BunnyOutfit");
    let sibling_mesh = char_group.join("ClassicOutfit").join("Mesh");
    std::fs::create_dir_all(&target_mod).unwrap();
    std::fs::create_dir_all(&sibling_mesh).unwrap();
    std::fs::write(
        sibling_mesh.join("AmberFacePosition.buf"),
        sample_face_position_buf(false),
    )
    .unwrap();
    std::fs::write(sibling_mesh.join("AmberFaceHead.ib"), vec![0u8; 6]).unwrap();

    let app_data = TempDir::new().unwrap();
    let mut manifest = sample_manifest();
    augment_manifest_with_base_assets(
        &mut manifest,
        &target_mod,
        Some(mods_root.path()),
        GameType::Gimi,
        app_data.path(),
        None,
        false,
    );
    assert_eq!(manifest.draws.len(), 2);
    assert!(manifest.draws[1]
        .vertex_buffer
        .as_ref()
        .unwrap()
        .rel_path
        .starts_with(CROSS_MOD_ASSET_PREFIX));
}

#[test]
fn augments_wwmi_manifest_with_missing_components() {
    let mod_dir = TempDir::new().unwrap();
    let assets_dir = TempDir::new().unwrap();
    let app_data = TempDir::new().unwrap();
    let char_dir = assets_dir.path().join("PlayerCharacterData").join("Aalto");
    std::fs::create_dir_all(&char_dir).unwrap();
    let fmt_txt = "stride: 48\ntopology: trianglelist\nformat: DXGI_FORMAT_R16_UINT\nelement[0]:\n  SemanticName: POSITION\n  SemanticIndex: 0\n  Format: R32G32B32_FLOAT\n  AlignedByteOffset: 0\n";
    std::fs::write(char_dir.join("Component 0.fmt"), fmt_txt).unwrap();
    std::fs::write(char_dir.join("Component 0.vb"), vec![0u8; 48 * 3]).unwrap();
    std::fs::write(char_dir.join("Component 0.ib"), vec![0u8; 6]).unwrap();

    let mut manifest = sample_manifest();
    manifest.profile_id = Mod3dProfileId::WwmiNormalData;
    manifest.draws[0].section_name = "TextureOverrideAaltoBody".to_string();
    augment_manifest_with_base_assets(
        &mut manifest,
        mod_dir.path(),
        None,
        GameType::Wwmi,
        app_data.path(),
        Some(assets_dir.path()),
        false,
    );
    assert_eq!(manifest.draws.len(), 2);
    assert!(manifest.draws[1].id.contains("wwmi-Aalto-component-0"));
}

#[test]
fn reuses_disabled_sibling_mod_face_mesh() {
    let mods_root = TempDir::new().unwrap();
    let char_group = mods_root.path().join("Amber");
    let target_mod = char_group.join("AmberBunny");
    let disabled_sibling = char_group.join("DISABLED AmberOld");
    std::fs::create_dir_all(&target_mod).unwrap();
    std::fs::create_dir_all(&disabled_sibling).unwrap();
    std::fs::write(
        disabled_sibling.join("AmberFacePosition.buf"),
        sample_face_position_buf(false),
    )
    .unwrap();
    std::fs::write(disabled_sibling.join("AmberFaceHead.ib"), vec![0u8; 6]).unwrap();

    let app_data = TempDir::new().unwrap();
    let mut manifest = sample_manifest();
    augment_manifest_with_base_assets(
        &mut manifest,
        &target_mod,
        Some(mods_root.path()),
        GameType::Gimi,
        app_data.path(),
        None,
        false,
    );
    assert_eq!(manifest.draws.len(), 2);
    assert!(manifest.draws[1]
        .vertex_buffer
        .as_ref()
        .unwrap()
        .rel_path
        .starts_with(CROSS_MOD_ASSET_PREFIX));
}

#[test]
fn resolves_fbx_face_fill_with_mod_diffuse_priority() {
    let mod_dir = TempDir::new().unwrap();
    let assets_dir = TempDir::new().unwrap();
    let app_data = TempDir::new().unwrap();
    let char_dir = assets_dir.path().join("Amber").join("Default");
    std::fs::create_dir_all(&char_dir).unwrap();
    std::fs::write(char_dir.join("Avatar_Girl_Bow_Ambor.fbx"), b"Kaydara").unwrap();
    std::fs::write(
        char_dir.join("Avatar_Girl_Bow_Ambor_Tex_Face_Diffuse.png"),
        b"PNG",
    )
    .unwrap();

    let mut manifest = sample_manifest();
    augment_manifest_with_base_assets(
        &mut manifest,
        mod_dir.path(),
        None,
        GameType::Gimi,
        app_data.path(),
        Some(assets_dir.path()),
        false,
    );
    let fbx = manifest.fallback_face_fbx.expect("should resolve fbx fill");
    assert!(fbx.fbx_rel_path.starts_with(BASE_ASSET_PREFIX));
    assert_eq!(
        fbx.diffuse_rel_path.as_deref(),
        Some("AmberFaceHeadDiffuse.dds")
    );
}

#[test]
fn extracts_fbx_and_face_diffuse_from_github_html() {
    let html = r#"
        <a href="/zeroruka/GI-Assets/blob/main/Models/Characters/Amber/Default/Avatar_Girl_Bow_Ambor.fbx">fbx</a>
        <a href="/zeroruka/GI-Assets/blob/main/Models/Characters/Amber/Default/Avatar_Girl_Bow_Ambor_Tex_Face_Diffuse.png">face</a>
        <a href="/zeroruka/GI-Assets/blob/main/Models/Characters/Amber/Default/Avatar_Girl_Bow_Ambor_Tex_Body_Diffuse.png">body</a>
    "#;
    let paths = extract_gimi_fbx_paths_from_html(html, "Models/Characters/Amber/Default/");
    assert_eq!(paths.len(), 2);
    assert!(paths[0].ends_with(".fbx"));
    assert!(paths[1].contains("Face_Diffuse.png"));
}

#[test]
fn matches_gi_assets_default_subdir_and_root_level_layout() {
    let paths = vec![
        "Models/Characters/Amber/Alternate/alt.fbx".to_string(),
        "Models/Characters/Amber/Default/Avatar_Girl_Bow_Ambor.fbx".to_string(),
        "Models/Characters/Chiori/Materials/Avatar_Mat_Face.json".to_string(),
        "Models/Characters/Chiori/NPC_Avatar_Girl_Sword_Chiori.fbx".to_string(),
        "Models/Characters/Chiori/Avatar_Girl_Sword_Chiori_Tex_Face_Diffuse.png".to_string(),
    ];
    let amber =
        super::download::extract_matching_asset_prefix(&paths, true, &["amber".to_string()]);
    assert_eq!(
        amber,
        Some((
            "Amber".to_string(),
            "Models/Characters/Amber/Default/".to_string()
        ))
    );
    let chiori =
        super::download::extract_matching_asset_prefix(&paths, true, &["chiori".to_string()]);
    assert_eq!(
        chiori,
        Some((
            "Chiori".to_string(),
            "Models/Characters/Chiori/".to_string()
        ))
    );
    assert_eq!(
        super::download::encode_github_path("Models/Characters/Aether/Cs_Player #1.fbx"),
        "Models/Characters/Aether/Cs_Player%20%231.fbx"
    );
}

#[test]
fn cached_fbx_face_fill_includes_game_slug_prefix_and_reads_from_cache_root() {
    let mod_dir = TempDir::new().unwrap();
    let app_data = TempDir::new().unwrap();
    let char_dir = base_assets_cache_root(app_data.path())
        .join("gimi")
        .join("Eula");
    std::fs::create_dir_all(&char_dir).unwrap();
    std::fs::write(
        char_dir.join("NPC_Avatar_Lady_Claymore_Eula (merge).fbx"),
        b"KaydaraFBX",
    )
    .unwrap();

    let mut manifest = sample_manifest();
    manifest.draws[0].section_name = "TextureOverrideEulaBody".to_string();
    manifest.textures.clear();
    augment_manifest_with_base_assets(
        &mut manifest,
        mod_dir.path(),
        None,
        GameType::Gimi,
        app_data.path(),
        None,
        false,
    );
    let fbx = manifest
        .fallback_face_fbx
        .expect("should resolve cached fbx");
    assert_eq!(
        fbx.fbx_rel_path,
        "cachedbaseasset::gimi/Eula/NPC_Avatar_Lady_Claymore_Eula (merge).fbx"
    );
    let stripped = fbx
        .fbx_rel_path
        .strip_prefix(CACHED_BASE_ASSET_PREFIX)
        .unwrap();
    let bytes = crate::modules::library::application::mod3d::read_mod_3d_buffer_bytes(
        &base_assets_cache_root(app_data.path()),
        stripped,
    )
    .expect("cache root + slug-prefixed path must be readable");
    assert_eq!(bytes, b"KaydaraFBX");
}

#[test]
fn collects_parent_folder_token_and_character_aliases() {
    let mods_root = TempDir::new().unwrap();
    let mod_dir = mods_root.path().join("RaidenShogun").join("CustomOutfit");
    std::fs::create_dir_all(&mod_dir).unwrap();
    let mut manifest = sample_manifest();
    manifest.draws[0].section_name = "TextureOverrideCustomMesh".to_string();

    let tokens = collect_character_tokens(&manifest, &mod_dir, Some(mods_root.path()));
    let lower: Vec<String> = tokens.iter().map(|t| t.to_ascii_lowercase()).collect();
    assert!(lower.contains(&"raidenshogun".to_string()));
    assert!(lower.contains(&"raiden".to_string()));
    assert!(lower.contains(&"shogun".to_string()));
}

#[test]
fn augments_efmi_and_himi_from_local_and_sibling_mods() {
    // EFMI uses WWMI-style Component N.fmt/.vb/.ib layout.
    let efmi_mod = TempDir::new().unwrap();
    let efmi_assets = TempDir::new().unwrap();
    let app_data = TempDir::new().unwrap();
    let char_dir = efmi_assets
        .path()
        .join("PlayerCharacterData")
        .join("Endmin");
    std::fs::create_dir_all(&char_dir).unwrap();
    let fmt_txt = "stride: 48\ntopology: trianglelist\nformat: DXGI_FORMAT_R16_UINT\nelement[0]:\n  SemanticName: POSITION\n  SemanticIndex: 0\n  Format: R32G32B32_FLOAT\n  AlignedByteOffset: 0\n";
    std::fs::write(char_dir.join("Component 0.fmt"), fmt_txt).unwrap();
    std::fs::write(char_dir.join("Component 0.vb"), vec![0u8; 48 * 3]).unwrap();
    std::fs::write(char_dir.join("Component 0.ib"), vec![0u8; 6]).unwrap();

    let mut efmi_manifest = sample_manifest();
    efmi_manifest.profile_id = Mod3dProfileId::GenericUnlit;
    efmi_manifest.draws[0].section_name = "TextureOverrideEndminBody".to_string();
    augment_manifest_with_base_assets(
        &mut efmi_manifest,
        efmi_mod.path(),
        None,
        GameType::Efmi,
        app_data.path(),
        Some(efmi_assets.path()),
        false,
    );
    assert_eq!(efmi_manifest.draws.len(), 2);

    // HIMI cross-mod reuse from sibling DISABLED mod.
    let himi_root = TempDir::new().unwrap();
    let himi_target = himi_root.path().join("Kiana").join("NewOutfit");
    let himi_sibling = himi_root.path().join("Kiana").join("DISABLED OldOutfit");
    std::fs::create_dir_all(&himi_target).unwrap();
    std::fs::create_dir_all(&himi_sibling).unwrap();
    std::fs::write(
        himi_sibling.join("KianaHeadPosition.buf"),
        sample_face_position_buf(false),
    )
    .unwrap();
    std::fs::write(himi_sibling.join("KianaHead.ib"), vec![0u8; 6]).unwrap();

    let mut himi_manifest = sample_manifest();
    himi_manifest.profile_id = Mod3dProfileId::GenericUnlit;
    himi_manifest.draws[0].section_name = "TextureOverrideBody".to_string();
    augment_manifest_with_base_assets(
        &mut himi_manifest,
        &himi_target,
        Some(himi_root.path()),
        GameType::Himi,
        app_data.path(),
        None,
        false,
    );
    assert_eq!(himi_manifest.draws.len(), 2);
}

#[test]
fn matches_player_weapon_npc_and_enemy_asset_prefixes() {
    let tree = vec![
        "PlayerCharacterData/Furina/hash.json".to_string(),
        "WeaponData/Swords/Mistsplitter/hash.json".to_string(),
        "NPCData/Katheryne/hash.json".to_string(),
        "EnemyData/RuinGuard/hash.json".to_string(),
    ];
    assert_eq!(
        extract_matching_asset_prefix(&tree, false, &["furina".into()]),
        Some(("Furina".into(), "PlayerCharacterData/Furina/".into()))
    );
    assert_eq!(
        extract_matching_asset_prefix(&tree, false, &["mistsplitter".into()]),
        Some((
            "Mistsplitter".into(),
            "WeaponData/Swords/Mistsplitter/".into()
        ))
    );
    assert_eq!(
        extract_matching_asset_prefix(&tree, false, &["katheryne".into()]),
        Some(("Katheryne".into(), "NPCData/Katheryne/".into()))
    );
    assert_eq!(
        extract_matching_asset_prefix(&tree, false, &["ruinguard".into()]),
        Some(("RuinGuard".into(), "EnemyData/RuinGuard/".into()))
    );
}

#[test]
fn falls_back_to_template_fbx_when_character_only_has_cached_face_dds() {
    let mod_dir = TempDir::new().unwrap();
    let app_data = TempDir::new().unwrap();
    let gimi_cache = base_assets_cache_root(app_data.path()).join("gimi");

    // Newer character (e.g. Aino) has FaceDiffuse.dds from mirror, but no dedicated `.fbx`.
    let aino_dir = gimi_cache.join("Aino");
    std::fs::create_dir_all(&aino_dir).unwrap();
    std::fs::write(aino_dir.join("AinoFaceADiffuse.dds"), b"DDS ").unwrap();

    // Cached template FBXs from other characters.
    let ganyu_dir = gimi_cache.join("Ganyu");
    let eula_dir = gimi_cache.join("Eula");
    std::fs::create_dir_all(&ganyu_dir).unwrap();
    std::fs::create_dir_all(&eula_dir).unwrap();
    std::fs::write(
        ganyu_dir.join("Avatar_Girl_Bow_Ganyu (merge).fbx"),
        b"KaydaraFBX-Girl",
    )
    .unwrap();
    std::fs::write(
        eula_dir.join("NPC_Avatar_Lady_Claymore_Eula (merge).fbx"),
        b"KaydaraFBX-Lady",
    )
    .unwrap();

    let mut manifest = sample_manifest();
    manifest.draws[0].section_name = "TextureOverrideAinoBody".to_string();
    manifest.textures.clear();
    augment_manifest_with_base_assets(
        &mut manifest,
        mod_dir.path(),
        None,
        GameType::Gimi,
        app_data.path(),
        None,
        false,
    );
    let fbx = manifest
        .fallback_face_fbx
        .expect("should fall back to cached template FBX");
    assert_eq!(
        fbx.fbx_rel_path,
        "cachedbaseasset::gimi/Ganyu/Avatar_Girl_Bow_Ganyu (merge).fbx"
    );
    assert_eq!(
        fbx.diffuse_rel_path.as_deref(),
        Some("cachedbaseasset::gimi/Aino/AinoFaceADiffuse.dds")
    );
    assert_eq!(fbx.character_name, "Aino");

    // Girl character without dedicated `.fbx` (e.g. Columbina) prefers Girl template when only classic FBXs are cached;
    // tall-female Lady character (e.g. Beidou) prefers Lady template (Eula).
    let beidou_dir = gimi_cache.join("Beidou");
    std::fs::create_dir_all(&beidou_dir).unwrap();
    std::fs::write(beidou_dir.join("BeidouFaceHeadDiffuse.dds"), b"DDS ").unwrap();
    let mut beidou_manifest = sample_manifest();
    beidou_manifest.draws[0].section_name = "TextureOverrideBeidouBody".to_string();
    beidou_manifest.textures.clear();
    augment_manifest_with_base_assets(
        &mut beidou_manifest,
        mod_dir.path(),
        None,
        GameType::Gimi,
        app_data.path(),
        None,
        false,
    );
    let beidou_fbx = beidou_manifest
        .fallback_face_fbx
        .expect("should resolve Lady template FBX for Beidou");
    assert_eq!(
        beidou_fbx.fbx_rel_path,
        "cachedbaseasset::gimi/Eula/NPC_Avatar_Lady_Claymore_Eula (merge).fbx"
    );
    assert_eq!(
        beidou_fbx.diffuse_rel_path.as_deref(),
        Some("cachedbaseasset::gimi/Beidou/BeidouFaceHeadDiffuse.dds")
    );
}

#[test]
fn expands_quickimportxxmi_aliases_and_strips_extended_part_suffixes() {
    assert_eq!(
        extract_character_token("KazuhaPonytailHead").as_deref(),
        Some("Kazuha")
    );
    assert_eq!(
        extract_character_token("FurinaJacketBody").as_deref(),
        Some("Furina")
    );
    assert_eq!(
        extract_character_token("NaviaHatHead").as_deref(),
        Some("Navia")
    );
    assert_eq!(
        extract_character_token("YaeBackHair").as_deref(),
        Some("Yae")
    );

    let mut seen = std::collections::BTreeSet::new();
    let mut tokens = Vec::new();
    push_token_with_aliases(&mut seen, &mut tokens, "TravelerBoy".to_string());
    assert!(tokens.iter().any(|t| t == "Aether"));

    let mut seen = std::collections::BTreeSet::new();
    let mut tokens = Vec::new();
    push_token_with_aliases(&mut seen, &mut tokens, "TravelerFemale".to_string());
    assert!(tokens.iter().any(|t| t == "Lumine"));

    let mut seen = std::collections::BTreeSet::new();
    let mut tokens = Vec::new();
    push_token_with_aliases(&mut seen, &mut tokens, "PhainonKhaslana".to_string());
    assert!(tokens.iter().any(|t| t == "PhainonDemiurge"));
    assert!(tokens.iter().any(|t| t == "Phainon"));

    let mut seen = std::collections::BTreeSet::new();
    let mut tokens = Vec::new();
    push_token_with_aliases(&mut seen, &mut tokens, "HutaoCherriesSnowLaden".to_string());
    assert!(tokens.iter().any(|t| t == "HutaoCherry"));
    assert!(tokens.iter().any(|t| t == "Hutao"));
}

#[test]
fn text_dump_parser_rejects_excessive_vertex_index_and_still_parses_valid_dump() {
    let over_cap_vb = "stride: 40\nvb0[600000]+000 POSITION: 1.0, 2.0, 3.0\n";
    let huge_vb = "stride: 40\nvb0[999999999]+000 POSITION: 1.0, 2.0, 3.0\n";
    let ib = "0 1 2\n";
    assert!(
        parse_3dmigoto_text_dump_pair(over_cap_vb, ib).is_none(),
        "vertex index above MAX_TEXT_DUMP_VERTICES must be rejected cleanly"
    );
    assert!(
        parse_3dmigoto_text_dump_pair(huge_vb, ib).is_none(),
        "huge vb0[999999999] index must be rejected without OOM or panic"
    );

    let valid_vb = "\
stride: 40
vb0[0]+000 POSITION: 1.0, 2.0, 3.0
vb0[1]+000 POSITION: 4.0, 5.0, 6.0
vb0[2]+000 POSITION: 7.0, 8.0, 9.0
";
    let (vb_bytes, ib_bytes, count) =
        parse_3dmigoto_text_dump_pair(valid_vb, ib).expect("valid dump must still parse");
    assert_eq!(vb_bytes.len(), 3 * 32);
    assert_eq!(ib_bytes.len(), 12);
    assert_eq!(count, 3);
}

#[test]
fn v4_entity_gate_blocks_partner_face_injection_and_srmi_pairs_sibling_hair() {
    use crate::modules::library::application::mod_profile::{
        BodyArchetype, ModEntityKind, ModPackagingKind, ModProfileSummary, ShaderConvention,
    };

    // 1. PartnerOrSummon (`Yaoyao Kawaii Yuegui`) must NEVER receive a human face draw or FBX!
    let mod_dir = TempDir::new().unwrap();
    let assets_dir = TempDir::new().unwrap();
    let app_data = TempDir::new().unwrap();
    let char_dir = assets_dir.path().join("PlayerCharacterData").join("Amber");
    std::fs::create_dir_all(&char_dir).unwrap();
    std::fs::write(
        char_dir.join("AmberFacePosition.buf"),
        sample_face_position_buf(false),
    )
    .unwrap();
    std::fs::write(char_dir.join("AmberFaceHead.ib"), vec![0u8; 6]).unwrap();

    let mut partner_manifest = sample_manifest();
    partner_manifest.mod_profile = Some(ModProfileSummary {
        fingerprint: "test-partner".to_string(),
        packaging: ModPackagingKind::SingleMod,
        shader_convention: ShaderConvention::GimiClassic,
        body_archetype: BodyArchetype::BodyPartOnly,
        entity_kind: ModEntityKind::PartnerOrSummon,
        has_orfix: false,
        has_srgb_lightmap_mismatch: false,
        ambiguous_texture_count: 0,
        is_naturally_dark_skin: false,
        variant_count: 1,
        diagnostic_badges: vec!["Partner / Summon".to_string()],
    });
    augment_manifest_with_base_assets(
        &mut partner_manifest,
        mod_dir.path(),
        None,
        GameType::Gimi,
        app_data.path(),
        Some(assets_dir.path()),
        false,
    );
    assert_eq!(
        partner_manifest.draws.len(),
        1,
        "PartnerOrSummon must never get humanoid face injection"
    );

    // 2. SRMI body-only mod pairs both Head AND Hair from sibling mod (`Himeko`/`Robin`).
    let mods_root = TempDir::new().unwrap();
    let char_group = mods_root.path().join("Himeko");
    let target_mod = char_group.join("HimekoBodyOnly");
    let sibling_mod = char_group.join("DISABLED HimekoFull");
    std::fs::create_dir_all(&target_mod).unwrap();
    std::fs::create_dir_all(&sibling_mod).unwrap();
    std::fs::write(
        sibling_mod.join("HimekoHeadPosition.buf"),
        sample_face_position_buf(false),
    )
    .unwrap();
    std::fs::write(sibling_mod.join("HimekoHeadA.ib"), vec![0u8; 6]).unwrap();
    std::fs::write(sibling_mod.join("HimekoHeadADiffuse.dds"), b"DDS ").unwrap();
    std::fs::write(sibling_mod.join("HimekoHairPosition.buf"), vec![0u8; 40]).unwrap();
    std::fs::write(sibling_mod.join("HimekoHairA.ib"), vec![0u8; 6]).unwrap();
    std::fs::write(sibling_mod.join("HimekoHairADiffuse.dds"), b"DDS ").unwrap();

    let mut srmi_manifest = sample_manifest();
    srmi_manifest.draws[0].section_name = "TextureOverrideHimekoBodyA".to_string();
    srmi_manifest.textures.clear();
    augment_manifest_with_base_assets(
        &mut srmi_manifest,
        &target_mod,
        Some(mods_root.path()),
        GameType::Srmi,
        app_data.path(),
        None,
        false,
    );
    assert!(
        srmi_manifest
            .draws
            .iter()
            .any(|d| d.section_name.to_ascii_lowercase().contains("facefill")),
        "SRMI body-only mod must receive sibling Head/Face"
    );
    assert!(
        srmi_manifest
            .draws
            .iter()
            .any(|d| d.section_name.to_ascii_lowercase().contains("hairfill")),
        "SRMI body-only mod must receive sibling Hair mesh"
    );
}

#[test]
fn rejects_pillow_prop_face_and_extracts_efmi_template_face() {
    // 1. `CitlaliIdlePillowFacePosition.buf` (14 verts at waist Y=0.75m) must NEVER hijack face fill!
    let mods_root = TempDir::new().unwrap();
    let char_group = mods_root.path().join("Citlali");
    let target_mod = char_group.join("CatgirlCitlali");
    let prop_sibling = char_group.join("PillowPropMod");
    std::fs::create_dir_all(&target_mod).unwrap();
    std::fs::create_dir_all(&prop_sibling).unwrap();
    let mut pillow_vb = Vec::with_capacity(14 * 40);
    for _ in 0..14 {
        let mut rec = [0_u8; 40];
        rec[4..8].copy_from_slice(&0.75_f32.to_le_bytes());
        pillow_vb.extend_from_slice(&rec);
    }
    std::fs::write(
        prop_sibling.join("CitlaliIdlePillowFacePosition.buf"),
        &pillow_vb,
    )
    .unwrap();
    std::fs::write(
        prop_sibling.join("CitlaliIdlePillowFaceHead.ib"),
        vec![0u8; 42],
    )
    .unwrap();

    let app_data = TempDir::new().unwrap();
    let mut gimi_manifest = sample_manifest();
    gimi_manifest.draws[0].section_name = "TextureOverrideCitlaliHead".to_string();
    augment_manifest_with_base_assets(
        &mut gimi_manifest,
        &target_mod,
        Some(mods_root.path()),
        GameType::Gimi,
        app_data.path(),
        None,
        false,
    );
    assert_eq!(
        gimi_manifest.draws.len(),
        1,
        "14-vert waist pillow prop must NOT be reused as Citlali's face"
    );

    // 2. EFMI mod without face (`Ardelia`) extracts sibling EFMI template face (`Perlica`).
    let efmi_root = TempDir::new().unwrap();
    let ardelia_mod = efmi_root.path().join("ardelia");
    let perlica_mod = efmi_root.path().join("Perlica").join("PerlicaMod");
    let meshes_dir = perlica_mod.join("Meshes");
    let tex_dir = perlica_mod.join("Textures");
    std::fs::create_dir_all(&ardelia_mod).unwrap();
    std::fs::create_dir_all(&meshes_dir).unwrap();
    std::fs::create_dir_all(&tex_dir).unwrap();

    // Synthetic Perlica Component1 face shell (900 verts, Z-up -> canonical Y=1.427..1.628, Z=+0.08)
    let mut face_vb0 = Vec::with_capacity(900 * 16);
    for i in 0..900_usize {
        let mut rec = [0_u8; 16];
        let x = ((i % 30) as f32 - 14.5) * 0.005;
        let cy = 1.427 + ((i / 30) as f32 / 29.0) * 0.201;
        let cz = if i % 2 == 0 { 0.085_f32 } else { -0.02_f32 };
        let (rx, ry, rz) = (x, -cz, cy);
        rec[0..4].copy_from_slice(&rx.to_le_bytes());
        rec[4..8].copy_from_slice(&ry.to_le_bytes());
        rec[8..12].copy_from_slice(&rz.to_le_bytes());
        face_vb0.extend_from_slice(&rec);
    }
    std::fs::write(meshes_dir.join("Component1_VB0.buf"), &face_vb0).unwrap();
    std::fs::write(meshes_dir.join("Component1_VB1.buf"), vec![0u8; 900 * 12]).unwrap();
    std::fs::write(meshes_dir.join("Component1_IB.buf"), vec![0u8; 1800]).unwrap();
    std::fs::write(tex_dir.join("Components-1 Diffuse.png"), b"PNG ").unwrap();

    let mut efmi_manifest = sample_manifest();
    efmi_manifest.profile_id = Mod3dProfileId::GenericUnlit;
    efmi_manifest.up_axis = "z".to_string();
    efmi_manifest.draws[0].section_name = "TextureOverride278e343e".to_string();
    augment_manifest_with_base_assets(
        &mut efmi_manifest,
        &ardelia_mod,
        Some(efmi_root.path()),
        GameType::Efmi,
        app_data.path(),
        None,
        false,
    );
    assert!(
        efmi_manifest
            .draws
            .iter()
            .any(|d| d.id.starts_with("baseasset-efmi-template-") && d.id.ends_with("-face")),
        "Face-less EFMI mod must receive reusable EFMI template face draw"
    );
}
