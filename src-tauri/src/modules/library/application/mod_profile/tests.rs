use super::*;
use std::fs;
use tempfile::TempDir;

/// Writes a minimal valid DX10 DDS file (148-byte header + 16-byte dummy payload) with
/// controllable dimensions and `DXGI_FORMAT` so unit tests stay fast and deterministic.
fn write_synthetic_dx10_dds(path: &Path, width: u32, height: u32, dxgi_format: u32) {
    let mut bytes = vec![0_u8; 164];
    bytes[0..4].copy_from_slice(b"DDS ");
    bytes[4..8].copy_from_slice(&124_u32.to_le_bytes()); // header size
    bytes[8..12].copy_from_slice(&0x0002_1007_u32.to_le_bytes()); // flags
    bytes[12..16].copy_from_slice(&height.to_le_bytes());
    bytes[16..20].copy_from_slice(&width.to_le_bytes());
    bytes[28..32].copy_from_slice(&1_u32.to_le_bytes()); // mipmaps
    bytes[76..80].copy_from_slice(&32_u32.to_le_bytes()); // pf size
    bytes[80..84].copy_from_slice(&0x4_u32.to_le_bytes()); // DDPF_FOURCC
    bytes[84..88].copy_from_slice(b"DX10");
    bytes[128..132].copy_from_slice(&dxgi_format.to_le_bytes());
    bytes[132..136].copy_from_slice(&3_u32.to_le_bytes()); // DIMENSION_TEXTURE2D
    bytes[140..144].copy_from_slice(&1_u32.to_le_bytes()); // arraySize
    if let Some(p) = path.parent() {
        fs::create_dir_all(p).unwrap();
    }
    fs::write(path, bytes).unwrap();
}

#[test]
fn detects_gimi_orfix_swapped_slots_and_srgb_face_normalmap() {
    let tmp = TempDir::new().unwrap();
    fs::write(
        tmp.path().join("Charlotte.ini"),
        r#"
[TextureOverrideCharlotteBody]
hash = ff554aca
ps-t0 = ResourceCharlotteBodyDiffuse
ps-t1 = ResourceCharlotteBodyLightMap
ps-t2 = ResourceCharlotteBodyShadow
run = CommandList\global\ORFix\ORFix
drawindexed = auto

[ResourceCharlotteBodyDiffuse]
filename = CharlotteBodyDiffuse.dds
[ResourceCharlotteBodyLightMap]
filename = CharlotteBodyLightMap.dds
[ResourceCharlotteBodyShadow]
filename = CharlotteBodyShadow.dds
"#,
    )
    .unwrap();
    // Swapped slots: Diffuse=98 (linear NormalMap), LightMap=99 (sRGB Albedo), Shadow=98 (linear LightMap)
    write_synthetic_dx10_dds(&tmp.path().join("CharlotteBodyDiffuse.dds"), 1024, 1024, 98);
    write_synthetic_dx10_dds(
        &tmp.path().join("CharlotteBodyLightMap.dds"),
        1024,
        1024,
        99,
    );
    write_synthetic_dx10_dds(&tmp.path().join("CharlotteBodyShadow.dds"), 1024, 1024, 98);
    write_synthetic_dx10_dds(
        &tmp.path().join("CharlotteFaceHeadNormalMap.dds"),
        1024,
        1024,
        99,
    );

    let prof = profile_mod(tmp.path(), GameType::Gimi).unwrap();
    assert_eq!(prof.shader_convention, ShaderConvention::GimiOrfixSwapped);
    assert!(prof.has_orfix);
    assert_eq!(
        prof.own_face_diffuse_rel.as_deref(),
        Some("CharlotteFaceHeadNormalMap.dds")
    );
    assert_eq!(
        prof.find_texture("CharlotteBodyDiffuse.dds").unwrap().role,
        TextureSemanticRole::NormalMap
    );
    assert_eq!(
        prof.find_texture("CharlotteBodyLightMap.dds").unwrap().role,
        TextureSemanticRole::BodyDiffuse
    );
    let shadow = prof.find_texture("CharlotteBodyShadow.dds").unwrap();
    assert_eq!(shadow.role, TextureSemanticRole::LightMap);
    assert_eq!(
        shadow.paired_diffuse_rel.as_deref(),
        Some("CharlotteBodyLightMap.dds")
    );
    assert_eq!(
        shadow.paired_normal_rel.as_deref(),
        Some("CharlotteBodyDiffuse.dds")
    );
}

#[test]
fn preserves_srmi_accidental_srgb_lightmap_and_filters_non_pot_ui_cards() {
    let tmp = TempDir::new().unwrap();
    fs::write(
        tmp.path().join("Clara.ini"),
        r#"
[TextureOverrideClaraBodyA]
hash = 12345678
ps-t0 = ResourceClaraBodyADiffuse
ps-t1 = ResourceClaraBodyALightMap
drawindexed = auto

[ResourceClaraBodyADiffuse]
filename = ClaraBodyADiffuse.dds
[ResourceClaraBodyALightMap]
filename = ClaraBodyALightMap.dds
"#,
    )
    .unwrap();
    // Both Diffuse AND LightMap saved as DXGI_99 (sRGB) -> accidental re-save, NOT swapped!
    write_synthetic_dx10_dds(&tmp.path().join("ClaraBodyADiffuse.dds"), 2048, 2048, 99);
    write_synthetic_dx10_dds(&tmp.path().join("ClaraBodyALightMap.dds"), 2048, 2048, 99);
    // Unreferenced non-POT UI portrait DDS (e.g. 904x1260 observed in real SRMI mods)
    write_synthetic_dx10_dds(&tmp.path().join("PreviewCard.dds"), 904, 1260, 99);

    let prof = profile_mod(tmp.path(), GameType::Srmi).unwrap();
    assert_eq!(prof.shader_convention, ShaderConvention::SrmiStandard);
    let diff = prof.find_texture("ClaraBodyADiffuse.dds").unwrap();
    assert_eq!(diff.role, TextureSemanticRole::BodyDiffuse);
    let lm = prof.find_texture("ClaraBodyALightMap.dds").unwrap();
    assert_eq!(lm.role, TextureSemanticRole::LightMap);
    assert!(lm.has_srgb_mismatch_warning);
    assert_eq!(
        lm.paired_diffuse_rel.as_deref(),
        Some("ClaraBodyADiffuse.dds")
    );
    assert_eq!(
        prof.find_texture("PreviewCard.dds").unwrap().role,
        TextureSemanticRole::UiOrPreview
    );
}

#[test]
fn detects_zzmi_split_hash_resource_typo_and_highlightmap_synonym() {
    let tmp = TempDir::new().unwrap();
    let p1 = tmp.path().join("7f89a2b3");
    let p2 = tmp.path().join("a72cfb34");
    fs::create_dir_all(&p1).unwrap();
    fs::create_dir_all(&p2).unwrap();
    fs::write(
        p1.join("7f89a2b3.ini"),
        r#"
[TextureOverride7f89a2b3Head]
hash = d44a8015
ps-t3 = Resource_7f89a2b3-1-DiffuseMap
ps-t5 = Resource_7f89a2b3-1-LightMap
ps-t6 = Resource_7f89a2b3-1-HighLightMap
drawindexed = auto
[Resource7f89a2b3-1-DiffuseMap]
filename = 7f89a2b3-1-DiffuseMap.dds
[Resource7f89a2b3-1-LightMap]
filename = 7f89a2b3-1-LightMap.dds
[Resource7f89a2b3-1-HighLightMap]
filename = 7f89a2b3-1-HighLightMap.dds
"#,
    )
    .unwrap();
    fs::write(
        p2.join("a72cfb34.ini"),
        r#"
[TextureOverridea72cfb34Head]
hash = e30fae03
ps-t3 = Resource_a72cfb34-1-DiffuseMap
drawindexed = auto
[Resourcea72cfb34-1-DiffuseMap]
filename = a72cfb34-1-DiffuseMap.dds
"#,
    )
    .unwrap();
    write_synthetic_dx10_dds(&p1.join("7f89a2b3-1-DiffuseMap.dds"), 1024, 1024, 99);
    write_synthetic_dx10_dds(&p1.join("7f89a2b3-1-LightMap.dds"), 1024, 1024, 98);
    write_synthetic_dx10_dds(&p1.join("7f89a2b3-1-HighLightMap.dds"), 1024, 1024, 98);
    write_synthetic_dx10_dds(&p2.join("a72cfb34-1-DiffuseMap.dds"), 1024, 1024, 99);

    let prof = profile_mod(tmp.path(), GameType::Zzmi).unwrap();
    assert_eq!(prof.packaging, ModPackagingKind::SplitHashParts);
    assert_eq!(
        prof.shader_convention,
        ShaderConvention::ZzmiLegacySplitHash
    );
    assert!(prof.has_resource_underscore_typo);
    assert_eq!(
        prof.find_texture("7f89a2b3/7f89a2b3-1-HighLightMap.dds")
            .unwrap()
            .role,
        TextureSemanticRole::MaterialMap
    );
    assert_eq!(
        prof.find_texture("a72cfb34/a72cfb34-1-DiffuseMap.dds")
            .unwrap()
            .bound_slot
            .as_deref(),
        Some("ps-t3")
    );
}

#[test]
fn detects_efmi_bc5_normal_lod0_and_empty_default_swapvar_and_caches_by_fingerprint() {
    let tmp = TempDir::new().unwrap();
    fs::write(
        tmp.path().join("Mod.ini"),
        r#"
[Constants]
global persist $swapvar = 0

[TextureOverrideComponent0]
if DRAW_TYPE == 1 && $swapvar == 1
  drawindexed = 120, 0, 0
endif

[TextureOverrideComponent0_LOD0]
drawindexed = 120, 0, 0
"#,
    )
    .unwrap();
    write_synthetic_dx10_dds(&tmp.path().join("Comp0_Normal.dds"), 1024, 1024, 83); // BC5_UNORM
    write_synthetic_dx10_dds(
        &tmp.path().join("Components-0 t=aabbccdd.dds"),
        2048,
        2048,
        99,
    );

    let p1 = profile_mod(tmp.path(), GameType::Efmi).unwrap();
    assert_eq!(p1.packaging, ModPackagingKind::ComponentBased);
    assert_eq!(p1.shader_convention, ShaderConvention::EfmiComponent);
    assert!(p1.has_draw_type_guards);
    assert!(p1.has_lod_duplicates);
    assert!(p1.has_empty_default_swapvar);
    assert_eq!(
        p1.find_texture("Comp0_Normal.dds").unwrap().role,
        TextureSemanticRole::NormalMap
    );
    assert_eq!(
        p1.find_texture("Components-0 t=aabbccdd.dds").unwrap().role,
        TextureSemanticRole::BodyDiffuse
    );

    // Cache hit returns identical Arc pointer.
    let p2 = profile_mod(tmp.path(), GameType::Efmi).unwrap();
    assert!(Arc::ptr_eq(&p1, &p2));

    // Invalidation forces fresh profile build.
    invalidate_mod_profile_cache(Some(tmp.path()));
    let p3 = profile_mod(tmp.path(), GameType::Efmi).unwrap();
    assert!(!Arc::ptr_eq(&p1, &p3));
}

#[test]
fn imageproc_euclidean_dilation_and_connected_components_behave_accurately() {
    let w = 32_u32;
    let h = 32_u32;
    let mut mask = vec![0_u8; (w * h) as usize];
    // Single center seed at (16, 16)
    mask[(16 * w + 16) as usize] = 255;
    let dilated = uv_projection::dilate_mask_euclidean(&mask, w, h, 4.0);
    // Cardinal distance 4 is inside circle; diagonal (4, 4) -> sqrt(32)=5.66 is OUTSIDE circle!
    assert_eq!(dilated[(16 * w + 20) as usize], 255);
    assert_eq!(dilated[(20 * w + 16) as usize], 255);
    assert_eq!(dilated[(20 * w + 20) as usize], 0);

    let feathered = uv_projection::feather_mask_euclidean(&mask, w, h, 1.0, 5.0);
    assert_eq!(feathered[(16 * w + 16) as usize], 255);
    assert!(feathered[(16 * w + 19) as usize] > 0 && feathered[(16 * w + 19) as usize] < 255);
    assert_eq!(feathered[(16 * w + 22) as usize], 0);

    // Two disjoint islands -> 2 connected components.
    let mut two = vec![0_u8; (w * h) as usize];
    for y in 4..8 {
        for x in 4..8 {
            two[(y * w + x) as usize] = 255;
        }
    }
    for y in 20..24 {
        for x in 20..24 {
            two[(y * w + x) as usize] = 255;
        }
    }
    let (labels, max_id) = uv_projection::label_uv_islands(&two, w, h);
    assert_eq!(max_id, 2);
    assert_ne!(labels[(5 * w + 5) as usize], 0);
    assert_ne!(labels[(21 * w + 21) as usize], 0);
    assert_ne!(labels[(5 * w + 5) as usize], labels[(21 * w + 21) as usize]);
}

fn write_synthetic_vb0_stride40(path: &Path, points: &[[f32; 3]]) {
    let mut bytes = Vec::with_capacity(points.len() * 40);
    for p in points {
        bytes.extend_from_slice(&p[0].to_le_bytes());
        bytes.extend_from_slice(&p[1].to_le_bytes());
        bytes.extend_from_slice(&p[2].to_le_bytes());
        bytes.extend_from_slice(&[0_u8; 28]);
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
}

#[test]
fn opaque_alpha_diffuse_never_triggers_hoyo_lightmap_and_multi_peak_lightmap_passes() {
    use image::{Rgba, RgbaImage};

    // 1. Solid opaque A=255 shaded warm skin/cloth Diffuse (V1 opaque-alpha trap!).
    let mut diff = RgbaImage::new(64, 64);
    for y in 0..64_u32 {
        for x in 0..64_u32 {
            let shade = 0.55 + 0.45 * ((x + y) as f32 / 126.0);
            let r = (235.0 * shade) as u8;
            let g = (188.0 * shade) as u8;
            let b = (158.0 * shade) as u8;
            diff.put_pixel(x, y, Rgba([r, g, b, 255]));
        }
    }
    let st_diff = channel_math::probe_channel_stats_from_rgba(&diff);
    assert_eq!(st_diff.distinct_alpha_peaks, 1);
    assert!(!st_diff.looks_like_hoyo_lightmap());
    assert!(st_diff.looks_like_natural_diffuse());

    // 2. Real HoYo LightMap: 3 discrete Material-ID alpha buckets (0, 128, 255) + decorrelated PBR.
    let mut lm = RgbaImage::new(64, 64);
    for y in 0..64_u32 {
        for x in 0..64_u32 {
            let (r, g, b, a) = if y < 22 {
                (12, 128, 18, 255) // skin
            } else if y < 44 {
                (210, 90, 40, 128) // metallic trim
            } else {
                (45, 220, 180, 0) // cloth specular
            };
            lm.put_pixel(x, y, Rgba([r, g, b, a]));
        }
    }
    let st_lm = channel_math::probe_channel_stats_from_rgba(&lm);
    assert!(st_lm.distinct_alpha_peaks >= 3);
    assert!(st_lm.looks_like_hoyo_lightmap());
    assert!(!st_lm.looks_like_natural_diffuse());
}

#[test]
fn blue_anime_dress_diffuse_never_triggers_normal_map_while_tangent_normals_pass() {
    use image::{Rgba, RgbaImage};

    // 1. Furina/Ganyu-style shaded blue anime dress (high B, moderate std_b — V1 false-normal trap!).
    let mut dress = RgbaImage::new(64, 64);
    for y in 0..64_u32 {
        for x in 0..64_u32 {
            let shade = 0.50 + 0.50 * (x as f32 / 63.0);
            let r = (76.0 * shade) as u8;
            let g = (132.0 * shade) as u8;
            let b = (232.0 * shade) as u8;
            dress.put_pixel(x, y, Rgba([r, g, b, 255]));
        }
    }
    let st_dress = channel_math::probe_channel_stats_from_rgba(&dress);
    assert!(!st_dress.looks_like_tangent_normal());
    assert!(st_dress.looks_like_natural_diffuse());

    // 1B. 50/50 peach-skin + blue-cloth atlas (mean RGB ≈ (137, 140, 192)!) must NEVER look like NormalMap!
    let mut skin_blue = RgbaImage::new(64, 64);
    for y in 0..64_u32 {
        for x in 0..64_u32 {
            if x < 32 {
                skin_blue.put_pixel(x, y, Rgba([235, 200, 175, 255]));
            } else {
                skin_blue.put_pixel(x, y, Rgba([40, 80, 210, 255]));
            }
        }
    }
    let st_sb = channel_math::probe_channel_stats_from_rgba(&skin_blue);
    assert!(!st_sb.looks_like_tangent_normal());

    // 2. Genuine 3-channel tangent-space NormalMap (unit-length vectors centered around (128,128,255)).
    let mut nm3 = RgbaImage::new(64, 64);
    for y in 0..64_u32 {
        for x in 0..64_u32 {
            let nx = ((x as f32 / 63.0) - 0.5) * 0.45;
            let ny = ((y as f32 / 63.0) - 0.5) * 0.45;
            let nz = (1.0 - nx * nx - ny * ny).max(0.0).sqrt();
            let r = ((nx * 0.5 + 0.5) * 255.0).round() as u8;
            let g = ((ny * 0.5 + 0.5) * 255.0).round() as u8;
            let b = ((nz * 0.5 + 0.5) * 255.0).round() as u8;
            nm3.put_pixel(x, y, Rgba([r, g, b, 255]));
        }
    }
    let st_nm3 = channel_math::probe_channel_stats_from_rgba(&nm3);
    assert!(st_nm3.looks_like_tangent_normal());

    // 3. Genuine 2-channel XY NormalMap (`B = 0` constant, `(R,G)` centered around 128).
    let mut nm2 = RgbaImage::new(64, 64);
    for y in 0..64_u32 {
        for x in 0..64_u32 {
            let r = (104 + (x % 48)) as u8;
            let g = (104 + (y % 48)) as u8;
            nm2.put_pixel(x, y, Rgba([r, g, 0, 255]));
        }
    }
    let st_nm2 = channel_math::probe_channel_stats_from_rgba(&nm2);
    assert!(st_nm2.looks_like_tangent_normal());
}

#[test]
fn word_boundary_tokenizer_prevents_glow_skirt_and_face_accessory_false_detections() {
    let tmp = TempDir::new().unwrap();
    fs::write(
        tmp.path().join("Mod.ini"),
        r#"
[TextureOverrideBody]
hash = aabbccdd
ps-t0 = ResourceGlowSkirt
ps-t1 = ResourceBodyLM
drawindexed = auto

[TextureOverrideAcc]
hash = 11223344
ps-t0 = ResourceFaceAcc
drawindexed = auto

[ResourceGlowSkirt]
filename = GlowSkirtDiffuse.dds
[ResourceBodyLM]
filename = BodyLightMap.dds
[ResourceFaceAcc]
filename = FaceAccessoryDiffuse.dds
"#,
    )
    .unwrap();
    write_synthetic_dx10_dds(&tmp.path().join("GlowSkirtDiffuse.dds"), 1024, 1024, 99);
    write_synthetic_dx10_dds(&tmp.path().join("BodyLightMap.dds"), 1024, 1024, 98);
    write_synthetic_dx10_dds(&tmp.path().join("FaceAccessoryDiffuse.dds"), 1024, 1024, 99);

    let prof = profile_mod(tmp.path(), GameType::Gimi).unwrap();
    // `GlowSkirtDiffuse.dds` must stay BodyDiffuse, NOT EmissionOrFx!
    let glow_skirt = prof.find_texture("GlowSkirtDiffuse.dds").unwrap();
    assert_eq!(glow_skirt.role, TextureSemanticRole::BodyDiffuse);
    assert_ne!(glow_skirt.confidence, RoleConfidence::Ambiguous);

    // `FaceAccessoryDiffuse.dds` must NOT steal `own_face_diffuse_rel`!
    let face_acc = prof.find_texture("FaceAccessoryDiffuse.dds").unwrap();
    assert_eq!(face_acc.role, TextureSemanticRole::BodyDiffuse);
    assert_eq!(prof.own_face_diffuse_rel, None);
}

#[test]
fn commandlist_call_graph_classifies_and_pairs_generic_filenames_across_subfolders() {
    let tmp = TempDir::new().unwrap();
    fs::write(
        tmp.path().join("Mod.ini"),
        r#"
[TextureOverrideCharBody]
hash = 1234abcd
run = CommandListBindBody
drawindexed = 120, 0, 0

[CommandListBindBody]
ps-t0 = ResourceTexA
ps-t1 = ResourceTexB

[ResourceTexA]
filename = SubA/tex_01.dds
[ResourceTexB]
filename = SubB/tex_02.dds
"#,
    )
    .unwrap();
    write_synthetic_dx10_dds(&tmp.path().join("SubA/tex_01.dds"), 1024, 1024, 99);
    write_synthetic_dx10_dds(&tmp.path().join("SubB/tex_02.dds"), 1024, 1024, 98);

    let prof = profile_mod(tmp.path(), GameType::Srmi).unwrap();
    let tex_a = prof.find_texture("SubA/tex_01.dds").unwrap();
    let tex_b = prof.find_texture("SubB/tex_02.dds").unwrap();
    assert_eq!(tex_a.role, TextureSemanticRole::BodyDiffuse);
    assert_eq!(tex_a.bound_slot.as_deref(), Some("ps-t0"));
    assert_eq!(tex_b.role, TextureSemanticRole::LightMap);
    assert_eq!(tex_b.bound_slot.as_deref(), Some("ps-t1"));
    assert_eq!(tex_b.paired_diffuse_rel.as_deref(), Some("SubA/tex_01.dds"));
    assert_eq!(
        tex_a.paired_lightmap_rel.as_deref(),
        Some("SubB/tex_02.dds")
    );
}

#[test]
fn geometry_probe_detects_floating_hair_cap_and_weapon_attached_from_vb0() {
    // 1. Standalone elevated hair cap (`y in [1.35, 1.72]`, no torso below).
    let tmp_cap = TempDir::new().unwrap();
    let cap_pts: Vec<[f32; 3]> = (0..64)
        .map(|i| {
            let t = i as f32 / 63.0;
            [
                (t - 0.5) * 0.24,
                1.38 + (i % 8) as f32 * 0.04,
                (t - 0.5) * 0.22,
            ]
        })
        .collect();
    write_synthetic_vb0_stride40(&tmp_cap.path().join("Part0.buf"), &cap_pts);
    fs::write(
        tmp_cap.path().join("Cap.ini"),
        r#"
[TextureOverridePart0]
hash = 11112222
vb0 = ResourcePart0
drawindexed = 64, 0, 0
[ResourcePart0]
stride = 40
filename = Part0.buf
"#,
    )
    .unwrap();
    let prof_cap = profile_mod(tmp_cap.path(), GameType::Gimi).unwrap();
    assert_eq!(prof_cap.body_archetype, BodyArchetype::FloatingHairCap);

    // 2. Full character body + laterally offset side weapon (no "weapon" string in section/file!).
    let tmp_wp = TempDir::new().unwrap();
    let body_pts: Vec<[f32; 3]> = (0..128)
        .map(|i| {
            let t = i as f32 / 127.0;
            [((i % 8) as f32 / 7.0 - 0.5) * 0.36, t * 1.62, 0.0]
        })
        .collect();
    let weapon_pts: Vec<[f32; 3]> = (0..48)
        .map(|i| {
            let t = i as f32 / 47.0;
            [0.98 + (i % 4) as f32 * 0.04, 0.25 + t * 1.15, 0.05]
        })
        .collect();
    write_synthetic_vb0_stride40(&tmp_wp.path().join("MeshA.buf"), &body_pts);
    write_synthetic_vb0_stride40(&tmp_wp.path().join("MeshB.buf"), &weapon_pts);
    write_synthetic_dx10_dds(&tmp_wp.path().join("TexB.dds"), 512, 512, 99);
    fs::write(
        tmp_wp.path().join("Char.ini"),
        r#"
[TextureOverrideMeshA]
hash = 22223333
vb0 = ResourceMeshA
drawindexed = 128, 0, 0
[TextureOverrideMeshB]
hash = 44445555
vb0 = ResourceMeshB
ps-t0 = ResourceTexB
drawindexed = 48, 0, 0
[ResourceMeshA]
stride = 40
filename = MeshA.buf
[ResourceMeshB]
stride = 40
filename = MeshB.buf
[ResourceTexB]
filename = TexB.dds
"#,
    )
    .unwrap();
    let prof_wp = profile_mod(tmp_wp.path(), GameType::Gimi).unwrap();
    assert_eq!(prof_wp.body_archetype, BodyArchetype::WeaponAttached);
    assert_eq!(prof_wp.texture_anatomy("TexB.dds"), DrawAnatomyKind::Weapon);
}

#[test]
fn ambiguous_unreferenced_texture_is_flagged_ambiguous_with_margin_guard() {
    let tmp = TempDir::new().unwrap();
    // Unreferenced linear DDS with zero role tokens -> tight/zero margin -> Ambiguous!
    write_synthetic_dx10_dds(&tmp.path().join("mystery_blob.dds"), 512, 512, 98);
    let prof = profile_mod(tmp.path(), GameType::Gimi).unwrap();
    let entry = prof.find_texture("mystery_blob.dds").unwrap();
    assert_eq!(entry.confidence, RoleConfidence::Ambiguous);
    assert!(entry.score_margin < texture_classifier::AMBIGUITY_MARGIN);
    assert_eq!(prof.to_summary().ambiguous_texture_count, 1);
}

#[test]
fn uv_anatomy_map_isolates_legs_and_excludes_weapon_regions() {
    let w = 64_u32;
    let h = 64_u32;
    let mut flags = vec![0_u8; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            let idx = (y * w + x) as usize;
            if x < 24 {
                flags[idx] = uv_projection::UV_REGION_LEGS;
            } else if y < 32 {
                flags[idx] = uv_projection::UV_REGION_TORSO;
            } else {
                flags[idx] = uv_projection::UV_REGION_WEAPON;
            }
        }
    }
    let map = uv_projection::UvAnatomyMap {
        width: w,
        height: h,
        flags,
    };
    let legs = map
        .region_mask(uv_projection::UV_REGION_LEGS, w, h)
        .unwrap();
    assert_eq!(legs[(16 * w + 10) as usize], 255);
    assert_eq!(legs[(16 * w + 48) as usize], 0);
    assert_eq!(legs[(48 * w + 48) as usize], 0);

    let keep = uv_projection::UV_REGION_LEGS | uv_projection::UV_REGION_TORSO;
    let no_weapon = map
        .exclude_only_mask(uv_projection::UV_REGION_WEAPON, keep, w, h)
        .unwrap();
    assert_eq!(no_weapon[(16 * w + 10) as usize], 255);
    assert_eq!(no_weapon[(16 * w + 48) as usize], 255);
    assert_eq!(no_weapon[(48 * w + 48) as usize], 0);
}

#[test]
fn face_delete_and_weapon_in_head_never_misclassify_face_or_hair_and_variants_isolate() {
    let tmp = TempDir::new().unwrap();
    fs::write(
        tmp.path().join("Mod.ini"),
        r#"
[TextureOverrideFace]
hash = 1111aaaa
ps-t0 = ResourceFaceDelete
drawindexed = auto

[TextureOverrideGuitar]
hash = 2222bbbb
ps-t0 = ResourceAxeGuitar
drawindexed = auto

[ResourceFaceDelete]
filename = XinyanFaceDelete.dds
[ResourceAxeGuitar]
filename = XinyanAxeGuitarHeadDiffuse.dds
"#,
    )
    .unwrap();
    write_synthetic_dx10_dds(&tmp.path().join("XinyanFaceDelete.dds"), 1024, 1024, 99);
    write_synthetic_dx10_dds(
        &tmp.path().join("XinyanAxeGuitarHeadDiffuse.dds"),
        1024,
        1024,
        99,
    );
    // Two variant subdirs with 1-to-N sibling diffuses sharing one LightMap.
    write_synthetic_dx10_dds(
        &tmp.path().join("VariantA/BodyLightMap.dds"),
        1024,
        1024,
        98,
    );
    write_synthetic_dx10_dds(&tmp.path().join("VariantA/BodyDiffuse.dds"), 1024, 1024, 99);
    write_synthetic_dx10_dds(
        &tmp.path().join("VariantA/BodyDiffuse2.dds"),
        1024,
        1024,
        99,
    );
    write_synthetic_dx10_dds(&tmp.path().join("VariantB/BodyDiffuse.dds"), 1024, 1024, 99);

    let prof = profile_mod(tmp.path(), GameType::Gimi).unwrap();
    assert_eq!(
        prof.find_texture("XinyanFaceDelete.dds").unwrap().role,
        TextureSemanticRole::TransparencyMask
    );
    assert_eq!(prof.own_face_diffuse_rel, None);
    let guitar = prof.find_texture("XinyanAxeGuitarHeadDiffuse.dds").unwrap();
    assert_ne!(guitar.role, TextureSemanticRole::HairDiffuse);

    let lm_a = prof.find_texture("VariantA/BodyLightMap.dds").unwrap();
    assert_eq!(lm_a.variant_group, "VariantA");
    assert_eq!(lm_a.paired_diffuse_rels.len(), 2);
    assert!(prof.variant_groups.len() >= 2);
}

#[test]
fn skin_baseline_and_zzmi_mat_r_cutout_probe_detect_dark_skin_and_roughness_channel() {
    use image::{Rgba, RgbaImage};

    let dark_img = RgbaImage::from_pixel(32, 32, Rgba([150, 102, 78, 255]));
    let dark_base = channel_math::probe_skin_baseline_from_rgba(&dark_img).unwrap();
    assert!(
        dark_base.is_naturally_dark_skin,
        "Candace/Dehya bronze skin L={:.3} must be flagged naturally dark",
        dark_base.base_skin_l
    );

    let pale_img = RgbaImage::from_pixel(32, 32, Rgba([242, 212, 194, 255]));
    let pale_base = channel_math::probe_skin_baseline_from_rgba(&pale_img).unwrap();
    assert!(
        !pale_base.is_naturally_dark_skin,
        "Pale skin L={:.3} must NOT be flagged naturally dark",
        pale_base.base_skin_l
    );

    let whole_r = RgbaImage::from_pixel(16, 16, Rgba([128, 40, 20, 255]));
    assert!(!channel_math::probe_zzmi_mat_r_is_cutout_from_rgba(
        &whole_r
    ));
    let mut split_r = RgbaImage::from_pixel(16, 16, Rgba([0, 40, 20, 255]));
    for y in 0..16 {
        for x in 8..16 {
            split_r.put_pixel(x, y, Rgba([200, 40, 20, 255]));
        }
    }
    assert!(channel_math::probe_zzmi_mat_r_is_cutout_from_rgba(&split_r));
}

#[test]
fn infer_tc_uv_layout_supports_zzmi_stride24_efmi_f16_and_legs_above_shoes() {
    // ZZMI stride=24: bytes 0..4 COLOR (constant 0xFF), bytes 4..12 f32 UV, bytes 12..24 pad.
    let mut tc24 = Vec::new();
    for i in 0..32_usize {
        let u = (i % 8) as f32 / 7.0;
        let v = (i / 8) as f32 / 3.0;
        tc24.extend_from_slice(&[255_u8, 255, 255, 255]);
        tc24.extend_from_slice(&u.to_le_bytes());
        tc24.extend_from_slice(&v.to_le_bytes());
        tc24.extend_from_slice(&[0_u8; 12]);
    }
    let samples: Vec<usize> = (0..32).collect();
    let (off, is_f16) = uv_projection::infer_tc_uv_layout(&tc24, 24, &samples).unwrap();
    assert_eq!((off, is_f16), (4, false));

    // Legs-above-shoes mask zeroes pure UV_REGION_FEET_SHOES while keeping UV_REGION_LEGS.
    let w = 32_u32;
    let h = 32_u32;
    let mut flags = vec![0_u8; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            let idx = (y * w + x) as usize;
            flags[idx] = if y < 16 {
                uv_projection::UV_REGION_LEGS
            } else {
                uv_projection::UV_REGION_FEET_SHOES
            };
        }
    }
    let map = uv_projection::UvAnatomyMap {
        width: w,
        height: h,
        flags,
    };
    let legs = map.legs_above_shoes_mask(w, h).unwrap();
    assert_eq!(legs[(4 * w + 16) as usize], 255);
    assert_eq!(legs[(26 * w + 16) as usize], 0);
}

#[test]
fn v4_entity_classifier_and_orfix_3slot_contract_handle_non_humanoids_and_special_maps() {
    // 1. Partner / Summon (`Kawaii Yuegui`) must block face injection & body shape.
    let tmp_partner = TempDir::new().unwrap();
    let yuegui_dir = tmp_partner.path().join("Kawaii Yuegui");
    let small_pts: Vec<[f32; 3]> = (0..32)
        .map(|i| [((i % 4) as f32 - 1.5) * 0.1, (i as f32 / 31.0) * 0.5, 0.0])
        .collect();
    write_synthetic_vb0_stride40(&yuegui_dir.join("YueguiPosition.buf"), &small_pts);
    fs::write(
        yuegui_dir.join("Yuegui.ini"),
        "[TextureOverrideYuegui]\nhash = 12345678\nvb0 = ResourceYueguiPos\ndrawindexed = auto\n[ResourceYueguiPos]\nstride = 40\nfilename = YueguiPosition.buf\n",
    )
    .unwrap();
    let p_partner = profile_mod(&yuegui_dir, GameType::Gimi).unwrap();
    assert_eq!(p_partner.entity_kind, ModEntityKind::PartnerOrSummon);
    assert!(!p_partner.entity_kind.allows_face_injection());
    assert!(!p_partner.entity_kind.allows_body_shape());

    // 2. WeaponOnly (`74688145_weapon`) and LOD Companion (`ardeliaLOD` + helper `IBSkip.ini`).
    let tmp_weap = TempDir::new().unwrap();
    let weap_dir = tmp_weap.path().join("74688145_weapon");
    write_synthetic_vb0_stride40(&weap_dir.join("WeaponPosition.buf"), &small_pts);
    fs::write(
        weap_dir.join("mod.ini"),
        "[TextureOverrideWeapon]\nhash = aabbccdd\nvb0 = ResourcePos\ndrawindexed = auto\n[ResourcePos]\nstride = 40\nfilename = WeaponPosition.buf\n",
    )
    .unwrap();
    let p_weap = profile_mod(&weap_dir, GameType::Zzmi).unwrap();
    assert_eq!(p_weap.entity_kind, ModEntityKind::WeaponOnly);
    assert!(!p_weap.entity_kind.allows_face_injection());

    let tmp_lod = TempDir::new().unwrap();
    let lod_dir = tmp_lod.path().join("ardeliaLOD");
    fs::create_dir_all(&lod_dir).unwrap();
    fs::write(
        lod_dir.join("IBSkip.ini"),
        "[TextureOverrideSkip]\nhash = 11111111\nhandling = skip\n",
    )
    .unwrap();
    fs::write(
        lod_dir.join("ardeliaLOD.ini"),
        "[TextureOverrideComp0]\nhash = 22222222\n",
    )
    .unwrap();
    let p_lod = profile_mod(&lod_dir, GameType::Efmi).unwrap();
    assert_eq!(p_lod.entity_kind, ModEntityKind::LodCompanion);

    // 3. GIMI 3-slot ORFix contract (`ps-t0=NormalMap, ps-t1=Diffuse, ps-t2=LightMap`)
    // even when modder names `BodyANormalMap.dds` (sRGB 99) on ps-t1 and `BodyADiffuse.dds` (linear 98) on ps-t2.
    let tmp_orfix = TempDir::new().unwrap();
    fs::write(
        tmp_orfix.path().join("Jahoda.ini"),
        r#"
[TextureOverrideJahodaBody]
hash = 11223344
ps-t0 = ResourceBodyRealNM
ps-t1 = ResourceBodySwappedDiff
ps-t2 = ResourceBodySwappedLM
run = CommandList\global\ORFix\ORFix
drawindexed = auto

[ResourceBodyRealNM]
filename = JahodaBodyALightMap.dds
[ResourceBodySwappedDiff]
filename = JahodaBodyANormalMap.dds
[ResourceBodySwappedLM]
filename = JahodaBodyADiffuse.dds
"#,
    )
    .unwrap();
    write_synthetic_dx10_dds(
        &tmp_orfix.path().join("JahodaBodyALightMap.dds"),
        512,
        512,
        98,
    );
    write_synthetic_dx10_dds(
        &tmp_orfix.path().join("JahodaBodyANormalMap.dds"),
        512,
        512,
        99,
    );
    write_synthetic_dx10_dds(
        &tmp_orfix.path().join("JahodaBodyADiffuse.dds"),
        512,
        512,
        98,
    );
    let p_orfix = profile_mod(tmp_orfix.path(), GameType::Gimi).unwrap();
    assert_eq!(
        p_orfix
            .find_texture("JahodaBodyALightMap.dds")
            .unwrap()
            .role,
        TextureSemanticRole::NormalMap
    );
    assert_eq!(
        p_orfix
            .find_texture("JahodaBodyANormalMap.dds")
            .unwrap()
            .role,
        TextureSemanticRole::BodyDiffuse
    );
    assert_eq!(
        p_orfix.find_texture("JahodaBodyADiffuse.dds").unwrap().role,
        TextureSemanticRole::LightMap
    );

    // 4. StockingMap, PointOrRampMap, and SRMI HeadADiffuse -> FaceDiffuse.
    let tmp_srmi = TempDir::new().unwrap();
    fs::write(
        tmp_srmi.path().join("Robin.ini"),
        r#"
[TextureOverrideRobinHeadA]
hash = 12341234
ps-t0 = ResourceHeadA
ps-t1 = ResourceStocking
ps-t2 = ResourcePoint
drawindexed = auto
[ResourceHeadA]
filename = RobinHeadADiffuse.dds
[ResourceStocking]
filename = NatashaStockingMap.dds
[ResourcePoint]
filename = NicolePointMap.dds
"#,
    )
    .unwrap();
    write_synthetic_dx10_dds(&tmp_srmi.path().join("RobinHeadADiffuse.dds"), 512, 512, 99);
    write_synthetic_dx10_dds(
        &tmp_srmi.path().join("NatashaStockingMap.dds"),
        512,
        512,
        98,
    );
    write_synthetic_dx10_dds(&tmp_srmi.path().join("NicolePointMap.dds"), 512, 512, 98);
    let p_srmi = profile_mod(tmp_srmi.path(), GameType::Srmi).unwrap();
    assert_eq!(
        p_srmi.find_texture("RobinHeadADiffuse.dds").unwrap().role,
        TextureSemanticRole::FaceDiffuse
    );
    assert_eq!(
        p_srmi.find_texture("NatashaStockingMap.dds").unwrap().role,
        TextureSemanticRole::StockingMap
    );
    assert_eq!(
        p_srmi.find_texture("NicolePointMap.dds").unwrap().role,
        TextureSemanticRole::PointOrRampMap
    );

    // 5. P80 lit-skin baseline: pale anime character with heavy AO shadows must NOT trigger dark skin!
    use image::{Rgba, RgbaImage};
    let mut shaded_pale = RgbaImage::new(64, 64);
    for y in 0..64_u32 {
        for x in 0..64_u32 {
            // 65% deep AO shadow skin + 35% lit porcelain peach skin
            if y < 42 {
                shaded_pale.put_pixel(x, y, Rgba([135, 96, 82, 255]));
            } else {
                shaded_pale.put_pixel(x, y, Rgba([242, 210, 190, 255]));
            }
        }
    }
    let baseline = channel_math::probe_skin_baseline_from_rgba(&shaded_pale).unwrap();
    assert!(
        !baseline.is_naturally_dark_skin,
        "Lit porcelain skin with 65% AO shadows must stay light via P80 band, got L={:.3}",
        baseline.base_skin_l
    );
}

#[test]
fn project_hair_root_to_tip_skips_collapsed_origin_vertices_and_preserves_full_range() {
    let tmp = TempDir::new().unwrap();
    fs::write(
        tmp.path().join("Amber.ini"),
        r#"
[TextureOverrideAmberPosition]
hash = 11223344
vb0 = ResourceAmberPosition

[TextureOverrideAmberTexcoord]
hash = 11223345
vb1 = ResourceAmberTexcoord

[TextureOverrideAmberHead]
hash = 11223346
ib = ResourceAmberHeadIB
ps-t0 = ResourceAmberHeadDiff
drawindexed = 42, 0, 0

[ResourceAmberPosition]
type = Buffer
stride = 40
filename = AmberPos.buf

[ResourceAmberTexcoord]
type = Buffer
stride = 12
filename = AmberTc.buf

[ResourceAmberHeadIB]
type = Buffer
format = DXGI_FORMAT_R32_UINT
filename = AmberHead.ib

[ResourceAmberHeadDiff]
filename = AmberHeadDiffuse.dds
"#,
    )
    .unwrap();
    write_synthetic_dx10_dds(&tmp.path().join("AmberHeadDiffuse.dds"), 64, 64, 99);

    // Build 18 vertices:
    // - 12 real hair strip vertices spanning Y = 1.20 (tips, v=0.85) .. 1.60 (crown, v=0.15)
    // - 6 hidden toggle vertices collapsed at (0, 0, 0) (exact AmberBunnyGirl failure mode)
    let mut vb = Vec::<u8>::new();
    let mut tc = Vec::<u8>::new();
    let mut push_vert = |x: f32, y: f32, z: f32, u: f32, v: f32| {
        for val in [x, y, z, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0] {
            vb.extend_from_slice(&val.to_le_bytes());
        }
        tc.extend_from_slice(&[255, 255, 255, 255]); // COLOR0 at offset 0
        tc.extend_from_slice(&u.to_le_bytes());
        tc.extend_from_slice(&v.to_le_bytes());
    };
    // Real hair quad split into 4 vertical strips across u=0.1..0.9, v=0.15..0.85
    let rows = [(1.60_f32, 0.15_f32), (1.40, 0.50), (1.20, 0.85)];
    for &(y, v) in &rows {
        for &u in &[0.1_f32, 0.35, 0.65, 0.9] {
            push_vert((u - 0.5) * 0.3, y, 0.05, u, v);
        }
    }
    // Hidden collapsed origin vertices
    for _ in 0..6 {
        push_vert(0.0, 0.0, 0.0, 0.0, 0.0);
    }
    let mut ib = Vec::<u8>::new();
    for r in 0..2_u32 {
        for c in 0..3_u32 {
            let a = r * 4 + c;
            let b = a + 1;
            let d = (r + 1) * 4 + c;
            let e = d + 1;
            for idx in [a, b, d, b, e, d] {
                ib.extend_from_slice(&idx.to_le_bytes());
            }
        }
    }
    // Collapsed toggle triangles at origin
    for idx in [12_u32, 13, 14, 15, 16, 17] {
        ib.extend_from_slice(&idx.to_le_bytes());
    }
    fs::write(tmp.path().join("AmberPos.buf"), &vb).unwrap();
    fs::write(tmp.path().join("AmberTc.buf"), &tc).unwrap();
    fs::write(tmp.path().join("AmberHead.ib"), &ib).unwrap();

    let hmap = uv_projection::project_hair_root_to_tip_map(
        tmp.path(),
        "AmberHeadDiffuse.dds",
        GameType::Gimi,
        64,
        64,
    )
    .expect("3D hair height map must be produced");
    // Sample near hair crown (v=0.20 -> row 13) and hair tips (v=0.80 -> row 51)
    let crown_val = hmap[13 * 64 + 32];
    let tip_val = hmap[51 * 64 + 32];
    assert!(
        crown_val < 60 && tip_val >= 200,
        "Collapsed (0,0,0) vertices must NOT compress hair height map: crown={crown_val}, tip={tip_val}"
    );
}

#[test]
fn efmi_component_filename_maps_dedicated_hair_texture_to_head_hair_anatomy() {
    let tmp = TempDir::new().unwrap();
    fs::create_dir_all(tmp.path().join("Meshes")).unwrap();
    fs::create_dir_all(tmp.path().join("Textures")).unwrap();
    fs::write(
        tmp.path().join("mod.ini"),
        r#"
[CommandList_Draw_Component0]
ib = ref Resource_Component0_IB
vb0 = ref Resource_Component0_VB0
drawindexedinstanced = 24, 1, 0, 0, 0

[CommandList_Draw_Component1]
ib = ref Resource_Component1_IB
vb0 = ref Resource_Component1_VB0
drawindexedinstanced = 24, 1, 0, 0, 0

[Resource_Component0_VB0]
type = Buffer
stride = 40
filename = Meshes/Component0_VB0.buf

[Resource_Component1_VB0]
type = Buffer
stride = 40
filename = Meshes/Component1_VB0.buf

[Resource_Texture0]
filename = Textures/Components-0 t=aaaa1111.dds

[Resource_Texture1]
filename = Textures/Components-1 t=bbbb2222.dds

[TextureOverride_Texture0]
hash = aaaa1111
this = Resource_Texture0

[TextureOverride_Texture1]
hash = bbbb2222
this = Resource_Texture1
"#,
    )
    .unwrap();

    // EFMI is Z-up: Component0 = TorsoBody (z=0.0..1.35), Component1 = Hair (z=1.32..1.65)
    let write_zup_vb = |path: &Path, z_min: f32, z_max: f32| {
        let mut bytes = Vec::new();
        for i in 0..32_usize {
            let t = i as f32 / 31.0;
            let x = (t - 0.5) * 0.28;
            let y = 0.02;
            let z = z_min + (z_max - z_min) * t;
            for f in [x, y, z, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 1.0] {
                bytes.extend_from_slice(&f.to_le_bytes());
            }
        }
        fs::write(path, bytes).unwrap();
    };
    write_zup_vb(&tmp.path().join("Meshes/Component0_VB0.buf"), 0.0, 1.35);
    write_zup_vb(&tmp.path().join("Meshes/Component1_VB0.buf"), 1.32, 1.65);
    write_synthetic_dx10_dds(
        &tmp.path().join("Textures/Components-0 t=aaaa1111.dds"),
        512,
        512,
        99,
    );
    write_synthetic_dx10_dds(
        &tmp.path().join("Textures/Components-1 t=bbbb2222.dds"),
        512,
        512,
        99,
    );

    let prof = profile_mod(tmp.path(), GameType::Efmi).unwrap();
    assert_eq!(
        prof.texture_anatomy("Textures/Components-1 t=bbbb2222.dds"),
        DrawAnatomyKind::HeadHair,
        "EFMI dedicated hair component texture must inherit HeadHair anatomy from Component1_VB0"
    );
    assert_eq!(
        prof.texture_anatomy("Textures/Components-0 t=aaaa1111.dds"),
        DrawAnatomyKind::TorsoBody,
        "EFMI body component texture must remain TorsoBody"
    );
}
