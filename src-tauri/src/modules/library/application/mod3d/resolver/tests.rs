use super::*;
use tempfile::TempDir;

#[test]
fn resolves_authored_drawindexed_and_role_textures() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    std::fs::write(root.join("body.buf"), vec![0_u8; 64]).unwrap();
    std::fs::write(root.join("body.ib"), vec![0_u8; 32]).unwrap();
    std::fs::write(root.join("BodyDiffuse.dds"), b"DDS ").unwrap();
    std::fs::write(root.join("BodyLightMap.dds"), b"DDS ").unwrap();
    std::fs::write(
            root.join("mod.ini"),
            "[TextureOverrideBody]\nib = ResourceBodyIB\nvb0 = ResourceBodyVB\nps-t0 = ResourceDiffuse\nps-t1 = ResourceLightMap\ndrawindexed = 12,0,0\n\n[ResourceBodyIB]\ntype = Buffer\nformat = DXGI_FORMAT_R32_UINT\nfilename = body.ib\n\n[ResourceBodyVB]\ntype = Buffer\nstride = 40\nfilename = body.buf\n\n[ResourceDiffuse]\nfilename = BodyDiffuse.dds\n\n[ResourceLightMap]\nfilename = BodyLightMap.dds\n",
        )
        .unwrap();

    let manifest = resolve_mod_3d_manifest(root, GameType::Gimi).unwrap();
    assert_eq!(manifest.profile_id, Mod3dProfileId::GimiToon);
    assert_eq!(manifest.draws.len(), 1);
    assert_eq!(manifest.draws[0].index_count, Some(12));
    assert_eq!(
        manifest.draws[0].vertex_buffer.as_ref().unwrap().stride,
        Some(40)
    );
    assert_eq!(manifest.textures.len(), 2);
    assert!(manifest
        .textures
        .iter()
        .any(|t| t.role == Mod3dTextureRole::LightMap));
}

#[test]
fn rejects_parent_traversal_in_buffer_reader() {
    let dir = TempDir::new().unwrap();
    assert!(read_mod_3d_buffer_bytes(dir.path(), "../secret.buf").is_err());
}

#[test]
fn filters_ui_textures_and_deduces_siblings() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("toggles")).unwrap();
    std::fs::write(root.join("toggles/btn.png"), b"png").unwrap();
    std::fs::write(root.join("body.buf"), vec![0_u8; 64]).unwrap();
    std::fs::write(root.join("body.ib"), vec![0_u8; 32]).unwrap();
    std::fs::write(root.join("HeroDiffuse.dds"), b"DDS ").unwrap();
    std::fs::write(root.join("HeroLightMap.dds"), b"DDS ").unwrap();
    std::fs::write(
            root.join("mod.ini"),
            "[TextureOverrideBody]\nib = ResourceBodyIB\nvb0 = ResourceBodyVB\nps-t0 = ResourceDiffuse\nps-t1 = ResourceToggle\ndrawindexed = 12,0,0\n\n[ResourceBodyIB]\ntype = Buffer\nformat = DXGI_FORMAT_R32_UINT\nfilename = body.ib\n\n[ResourceBodyVB]\ntype = Buffer\nstride = 40\nfilename = body.buf\n\n[ResourceDiffuse]\nfilename = HeroDiffuse.dds\n\n[ResourceToggle]\nfilename = toggles/btn.png\n",
        )
        .unwrap();

    let manifest = resolve_mod_3d_manifest(root, GameType::Gimi).unwrap();
    assert!(!manifest
        .textures
        .iter()
        .any(|t| t.rel_path.contains("toggles")));
    assert!(manifest
        .textures
        .iter()
        .any(|t| t.role == Mod3dTextureRole::LightMap));
}

#[test]
fn follows_command_list_draw_and_texture_bindings() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    std::fs::write(root.join("body.buf"), vec![0_u8; 64]).unwrap();
    std::fs::write(root.join("body.ib"), vec![0_u8; 32]).unwrap();
    std::fs::write(root.join("DressDiffuse.dds"), b"DDS ").unwrap();
    std::fs::write(
            root.join("mod.ini"),
            "[TextureOverrideBody]\nib = ResourceBodyIB\nvb0 = ResourceBodyVB\nrun = CommandListDress\n\n[CommandListDress]\nps-t0 = ResourceDress\ndrawindexed = 18,0,0\n\n[ResourceBodyIB]\ntype = Buffer\nformat = DXGI_FORMAT_R32_UINT\nfilename = body.ib\n\n[ResourceBodyVB]\ntype = Buffer\nstride = 40\nfilename = body.buf\n\n[ResourceDress]\nfilename = DressDiffuse.dds\n",
        )
        .unwrap();

    let manifest = resolve_mod_3d_manifest(root, GameType::Gimi).unwrap();
    assert_eq!(manifest.draws.len(), 1);
    assert_eq!(manifest.draws[0].index_count, Some(18));
    assert!(manifest.draws[0]
        .textures
        .iter()
        .any(|t| t.rel_path == "DressDiffuse.dds"));
}

#[test]
fn resolves_gimi_separated_position_texcoord_and_implicit_ib_draws_with_toggles() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    std::fs::write(root.join("HeroPosition.buf"), vec![0_u8; 80]).unwrap();
    std::fs::write(root.join("HeroTexcoord.buf"), vec![0_u8; 40]).unwrap();
    std::fs::write(root.join("HeroBlend.buf"), vec![0_u8; 64]).unwrap();
    std::fs::write(root.join("HeroHead.ib"), vec![0_u8; 36]).unwrap();
    std::fs::write(root.join("HeroBody.ib"), vec![0_u8; 48]).unwrap();
    std::fs::write(root.join("HeroDiffuse.dds"), b"DDS ").unwrap();
    std::fs::write(
        root.join("hero.ini"),
        r#"
[Constants]
global persist $Hair = 1

[KeySwapHair]
key = 9
condition = $active == 1
type = cycle
$Hair = 0,1

[TextureOverrideHeroPosition]
vb0 = ResourceHeroPosition
$active = 1

[TextureOverrideHeroBlend]
vb1 = ResourceHeroBlend

[TextureOverrideHeroTexcoord]
vb1 = ResourceHeroTexcoord

[TextureOverrideHeroHead]
ib = ResourceHeroHeadIB
ps-t0 = ResourceHeroDiffuse
if $Hair == 0
    drawindexed = 12, 0, 0
else
    drawindexed = 24, 12, 0
endif

[TextureOverrideHeroBody]
ib = ResourceHeroBodyIB
ps-t0 = ResourceHeroDiffuse

[ResourceHeroPosition]
type = Buffer
stride = 40
filename = HeroPosition.buf

[ResourceHeroBlend]
type = Buffer
stride = 32
filename = HeroBlend.buf

[ResourceHeroTexcoord]
type = Buffer
stride = 20
filename = HeroTexcoord.buf

[ResourceHeroHeadIB]
type = Buffer
format = DXGI_FORMAT_R32_UINT
filename = HeroHead.ib

[ResourceHeroBodyIB]
type = Buffer
format = DXGI_FORMAT_R32_UINT
filename = HeroBody.ib

[ResourceHeroDiffuse]
filename = HeroDiffuse.dds
"#,
    )
    .unwrap();

    let manifest = resolve_mod_3d_manifest(root, GameType::Gimi).unwrap();
    assert_eq!(manifest.toggles.len(), 1);
    assert_eq!(manifest.toggles[0].var_name, "$hair");
    assert_eq!(manifest.toggles[0].default_value, 1.0);
    assert_eq!(manifest.draws.len(), 3);

    for draw in &manifest.draws {
        assert_eq!(
            draw.vertex_buffer.as_ref().map(|b| b.rel_path.as_str()),
            Some("HeroPosition.buf")
        );
        assert_eq!(
            draw.texcoord_buffer.as_ref().map(|b| b.rel_path.as_str()),
            Some("HeroTexcoord.buf")
        );
    }
    assert_eq!(manifest.draws[0].condition.as_deref(), Some("$hair == 0"));
    assert_eq!(
        manifest.draws[1].condition.as_deref(),
        Some("!($hair == 0)")
    );
    assert!(manifest.draws[2].is_auto_draw);
    assert_eq!(manifest.draws[2].condition, None);
}

#[test]
#[ignore = "requires local GIMI mod library fixture"]
fn resolves_real_gimi_library_mods_readonly_when_present() {
    let samples = [
        (
            r"E:\Data\XXMI Launcher\GIMI\Mods\Aether\AetherRedesignMerge-Toggles7-8-9",
            true,
        ),
        (
            r"E:\Data\XXMI Launcher\GIMI\Mods\Albedo\ALBEDO 알베도 폰타인 복장 (TS)",
            false,
        ),
        (
            r"E:\Data\XXMI Launcher\GIMI\Mods\Anatasya\AnastasyaThiccMod",
            true,
        ),
        (r"E:\Data\XXMI Launcher\GIMI\Mods\Aino\Aino", true),
    ];

    for (dir_str, expect_toggles) in samples {
        let dir = Path::new(dir_str);
        if !dir.is_dir() {
            continue;
        }
        let manifest = resolve_mod_3d_manifest(dir, GameType::Gimi)
            .unwrap_or_else(|e| panic!("manifest failed for {dir_str}: {e}"));
        assert!(
            !manifest.draws.is_empty(),
            "expected resolved draws for {dir_str}"
        );
        let complete_draws = manifest
            .draws
            .iter()
            .filter(|d| d.vertex_buffer.is_some() && d.index_buffer.is_some())
            .count();
        assert!(
            complete_draws > 0,
            "expected >=1 complete vb0+ib draw for {dir_str}, got draws={}",
            manifest.draws.len()
        );
        if expect_toggles {
            assert!(
                !manifest.toggles.is_empty(),
                "expected toggles for {dir_str}"
            );
        }
    }
}

#[test]
fn parses_rawfallback_nonutf8_comments_inline_headers_semicolon_keys_and_duplicate_sections() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    std::fs::write(root.join("Pos.buf"), vec![0_u8; 40 * 3]).unwrap();
    std::fs::write(root.join("Head.ib"), vec![0_u8; 12]).unwrap();
    std::fs::write(root.join("color#1.png"), b"fake").unwrap();

    // Include invalid UTF-8 bytes in a comment (triggers RawFallback), inline comment on
    // section header, duplicate [Constants] block, `key = no_ctrl ;`, `if(` without space,
    // and `#` in texture filename.
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"; non-utf8 comment: ");
    bytes.extend_from_slice(&[0xC0, 0xAF, 0xFF]);
    bytes.extend_from_slice(
        b"\n[Constants]\nglobal persist $Part = 0\n\n[Constants]\nglobal persist $Extra = 1\n\n\
[KeyTogglePart]\n$Part = 0,1\nkey = no_ctrl no_Shift no_alt ;\n\n\
[TextureOverridePos] ; inline header comment\nvb0 = ResourcePos\n\n\
[TextureOverrideHead] ; main head\nib = ResourceHeadIB\nps-t0 = ResourceTexHash\n\
if($Part == 1)\ndrawindexed = 3, 0, 0\nendif\n\n\
[ResourcePos]\ntype = Buffer\nstride = 40\nfilename = Pos.buf\n\n\
[ResourceHeadIB]\ntype = Buffer\nformat = DXGI_FORMAT_R32_UINT\nfilename = Head.ib\n\n\
[ResourceTexHash]\nfilename = color#1.png\n",
    );
    std::fs::write(root.join("mod.ini"), &bytes).unwrap();

    let manifest = resolve_mod_3d_manifest(root, GameType::Gimi).unwrap();
    assert_eq!(manifest.toggles.len(), 1);
    assert_eq!(manifest.toggles[0].key.as_deref(), Some(";"));
    assert_eq!(manifest.toggles[0].default_value, 0.0);
    assert_eq!(manifest.draws.len(), 1);
    assert_eq!(manifest.draws[0].condition.as_deref(), Some("($part == 1)"));
    assert!(manifest
        .textures
        .iter()
        .any(|t| t.rel_path == "color#1.png"));
}

#[test]
fn falls_back_to_prior_component_letter_and_dress_to_body_diffuse() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    std::fs::write(root.join("Pos.buf"), vec![0_u8; 40 * 3]).unwrap();
    std::fs::write(root.join("HeroBodyC.ib"), vec![0_u8; 12]).unwrap();
    std::fs::write(root.join("HeroDress.ib"), vec![0_u8; 12]).unwrap();
    std::fs::write(root.join("HeroBodyADiffuse.dds"), b"DDS ").unwrap();
    std::fs::write(
        root.join("mod.ini"),
        "\
[TextureOverrideHeroBodyA]\nps-t0 = ResourceBodyA\n\n\
[TextureOverrideHeroBodyC]\nib = ResourceBodyCIB\nvb0 = ResourcePos\ndrawindexed = 3,0,0\n\n\
[TextureOverrideHeroDress]\nib = ResourceDressIB\nvb0 = ResourcePos\ndrawindexed = 3,0,0\n\n\
[ResourcePos]\ntype = Buffer\nstride = 40\nfilename = Pos.buf\n\n\
[ResourceBodyCIB]\ntype = Buffer\nformat = DXGI_FORMAT_R32_UINT\nfilename = HeroBodyC.ib\n\n\
[ResourceDressIB]\ntype = Buffer\nformat = DXGI_FORMAT_R32_UINT\nfilename = HeroDress.ib\n\n\
[ResourceBodyA]\nfilename = HeroBodyADiffuse.dds\n",
    )
    .unwrap();

    let manifest = resolve_mod_3d_manifest(root, GameType::Gimi).unwrap();
    assert_eq!(manifest.draws.len(), 2);
    assert!(manifest.draws[0]
        .textures
        .iter()
        .any(|t| t.rel_path == "HeroBodyADiffuse.dds"));
    assert!(manifest.draws[1]
        .textures
        .iter()
        .any(|t| t.rel_path == "HeroBodyADiffuse.dds"));
}

#[test]
fn classifies_hash_only_bc5_dds_as_normal_map_and_ignores_format_tokens() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    std::fs::write(root.join("Pos.buf"), vec![0_u8; 40 * 3]).unwrap();
    std::fs::write(root.join("Body.ib"), vec![0_u8; 12]).unwrap();

    let mut bc5 = [0_u8; 148];
    bc5[0..4].copy_from_slice(b"DDS ");
    bc5[80..84].copy_from_slice(&0x4_u32.to_le_bytes());
    bc5[84..88].copy_from_slice(b"DX10");
    bc5[128..132].copy_from_slice(&83_u32.to_le_bytes());
    std::fs::write(root.join("deadbeef.dds"), bc5).unwrap();
    std::fs::write(root.join("01-2-BC7_UNORM_SRGB.dds"), b"DDS ").unwrap();

    std::fs::write(
        root.join("mod.ini"),
        "\
[TextureOverrideBody]\nib = ResourceIB\nvb0 = ResourcePos\nps-t0 = ResourceColor\nps-t1 = ResourceHash\ndrawindexed = 3,0,0\n\n\
[ResourcePos]\ntype = Buffer\nstride = 40\nfilename = Pos.buf\n\n\
[ResourceIB]\ntype = Buffer\nformat = DXGI_FORMAT_R32_UINT\nfilename = Body.ib\n\n\
[ResourceColor]\nfilename = 01-2-BC7_UNORM_SRGB.dds\n\n\
[ResourceHash]\nfilename = deadbeef.dds\n",
    )
    .unwrap();

    let manifest = resolve_mod_3d_manifest(root, GameType::Gimi).unwrap();
    assert!(manifest
        .textures
        .iter()
        .any(|t| t.rel_path == "deadbeef.dds" && t.role == Mod3dTextureRole::NormalMap));
    assert!(manifest
        .textures
        .iter()
        .any(|t| t.rel_path == "01-2-BC7_UNORM_SRGB.dds" && t.role == Mod3dTextureRole::Diffuse));
}

#[test]
fn resolves_efmi_ref_prefix_drawindexedinstanced_and_keeps_vb1_as_texcoord() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("Meshes")).unwrap();
    std::fs::write(root.join("Meshes/Component0_VB0.buf"), vec![0_u8; 16 * 6]).unwrap();
    std::fs::write(root.join("Meshes/Component0_VB1.buf"), vec![0_u8; 12 * 6]).unwrap();
    std::fs::write(root.join("Meshes/Component0_VB2.buf"), vec![0_u8; 12 * 6]).unwrap();
    std::fs::write(root.join("Meshes/Component0_IB.buf"), vec![0_u8; 2 * 6]).unwrap();
    std::fs::write(
        root.join("mod.ini"),
        "\
[CommandList_Draw_Component0]\n\
ib = ref Resource_Component0_IB\n\
vb0 = ref Resource_Component0_VB0\n\
vb1 = ref Resource_Component0_VB1\n\
vb2 = ref Resource_Component0_VB2\n\
drawindexedinstanced = 6, INSTANCE_COUNT, 0, 0, FIRST_INSTANCE\n\n\
[TextureOverride_Component0]\n\
hash = deadbeef\n\
run = CommandList_Draw_Component0\n\n\
[Resource_Component0_IB]\ntype = Buffer\nformat = DXGI_FORMAT_R16_UINT\nfilename = Meshes/Component0_IB.buf\n\n\
[Resource_Component0_VB0]\ntype = Buffer\nstride = 16\nfilename = Meshes/Component0_VB0.buf\n\n\
[Resource_Component0_VB1]\ntype = Buffer\nstride = 12\nfilename = Meshes/Component0_VB1.buf\n\n\
[Resource_Component0_VB2]\ntype = Buffer\nstride = 12\nfilename = Meshes/Component0_VB2.buf\n",
    )
    .unwrap();

    let manifest = resolve_mod_3d_manifest(root, GameType::Efmi).unwrap();
    assert_eq!(manifest.draws.len(), 1);
    let draw = &manifest.draws[0];
    assert_eq!(
        draw.vertex_buffer.as_ref().map(|b| b.rel_path.as_str()),
        Some("Meshes/Component0_VB0.buf")
    );
    assert_eq!(
        draw.texcoord_buffer.as_ref().map(|b| b.rel_path.as_str()),
        Some("Meshes/Component0_VB1.buf")
    );
    assert_eq!(
        draw.blend_buffer.as_ref().map(|b| b.rel_path.as_str()),
        Some("Meshes/Component0_VB2.buf")
    );
    assert_eq!(draw.index_count, Some(6));
}
