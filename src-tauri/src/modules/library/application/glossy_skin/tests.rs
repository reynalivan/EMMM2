use super::*;
use crate::modules::library::application::mods::dds_decoder::decode_dds_to_image;
use crate::modules::library::application::mods::dds_inspector::inspect_dds_file;
use crate::modules::library::application::texture_tools::execute::encode_rgba8_dx10_dds;
use image::{Rgba, RgbaImage};
use std::fs;
use tempfile::TempDir;

fn write_rgba8_dds(path: &std::path::Path, img: &RgbaImage) -> Vec<u8> {
    let bytes = encode_rgba8_dx10_dds(std::slice::from_ref(img)).expect("encode rgba8 dds");
    fs::write(path, &bytes).expect("write dds");
    bytes
}

fn default_params(preset: GlossyPreset, grainy: bool) -> GlossySkinParams {
    GlossySkinParams {
        preset,
        scope: GlossyScope::AutoSkin,
        preserve_shadows: true,
        grainy,
        red_intensity: 190,
        blue_sharpness: 90,
        grain_spread: 24,
        generate_mipmaps: false,
        black_edge_suppression: BlackEdgeSuppression::AutoHigh,
        skin_texture_overlay: false,
        skin_tan_amount: 0,
        skin_tan_undertone: SkinTanUndertone::Warm,
        auto_sync_face: true,
        preserve_blush: true,
        subtle_face_gloss: false,
        skin_brighten_amount: 0,
        skin_contour_amount: 0,
        outfit_finish: OutfitFinishPreset::Off,
        wet_fx: WetFxParams::default(),
        recolor: RecolorParams::default(),
        recolor_layers: Vec::new(),
        custom_uv_seed: None,
        selected_cluster_id: None,
        cluster_k: None,
        selected_cluster_ids: Vec::new(),
        stocking_tint_hex: None,
        stocking_sheer: 0,
        variant_mode: false,
        variant_hotkey: None,
    }
}

#[test]
fn unsupported_game_type_returns_not_supported() {
    let dir = TempDir::new().unwrap();
    let plan =
        preview_glossy_skin(dir.path(), GameType::Efmi, &FaceSyncContext::default()).unwrap();
    assert!(!plan.supported);
    assert!(plan.unsupported_reason.is_some());
    assert!(plan.active_state.is_none());
    assert!(plan.entries.is_empty());
}

#[test]
fn gimi_apply_records_active_state_preserves_g_alpha_and_reverts_cleanly() {
    let dir = TempDir::new().unwrap();
    let size = 8_u32;
    let mut lm = RgbaImage::new(size, size);
    let mut diff = RgbaImage::new(size, size);

    for y in 0..size {
        for x in 0..size {
            if x < 4 {
                lm.put_pixel(x, y, Rgba([0, 128, 0, 180]));
                diff.put_pixel(x, y, Rgba([235, 200, 175, 255]));
            } else {
                lm.put_pixel(x, y, Rgba([255, 128, 129, 90]));
                diff.put_pixel(x, y, Rgba([40, 80, 210, 255]));
            }
        }
    }

    let lm_path = dir.path().join("LaumaBodyBLightMap.dds");
    let diff_path = dir.path().join("LaumaBodyBDiffuse.dds");
    let original_bytes = write_rgba8_dds(&lm_path, &lm);
    write_rgba8_dds(&diff_path, &diff);

    let plan =
        preview_glossy_skin(dir.path(), GameType::Gimi, &FaceSyncContext::default()).unwrap();
    assert!(plan.supported);
    assert!(plan.active_state.is_none());
    assert_eq!(plan.entries.len(), 1);
    assert_eq!(plan.entries[0].target_kind, GlossyTargetKind::GimiLightMap);
    assert_eq!(
        plan.entries[0].paired_diffuse_rel_path.as_deref(),
        Some("LaumaBodyBDiffuse.dds")
    );
    assert!(plan.entries[0].skin_coverage_pct > 10.0);

    // Apply Level 3 (Glossy) with grainy toggle OFF
    let res = apply_glossy_skin(
        dir.path(),
        GameType::Gimi,
        &[plan.entries[0].rel_path.clone()],
        &default_params(GlossyPreset::Level3, false),
        &FaceSyncContext::default(),
    )
    .unwrap();
    assert_eq!(res.applied, 1);
    assert_eq!(res.failed, 0);

    // Must be BC7 Linear (DXGI_FORMAT_BC7_UNORM = 98, is_srgb = false)
    let header = inspect_dds_file(&lm_path).unwrap();
    assert_eq!(header.dxgi_format, Some(98));
    assert!(!header.is_srgb);

    // Meta file written & preview exposes active_state
    let meta_path = dir.path().join(GLOSSY_META_FILENAME);
    assert!(meta_path.is_file());
    let after_lv3 =
        preview_glossy_skin(dir.path(), GameType::Gimi, &FaceSyncContext::default()).unwrap();
    assert_eq!(
        after_lv3.active_state,
        Some(GlossyActiveState {
            preset: GlossyPreset::Level3,
            grainy: false,
            red_intensity: 190,
            blue_sharpness: 90,
            black_edge_suppression: BlackEdgeSuppression::AutoHigh,
            skin_texture_overlay: false,
            skin_tan_amount: 0,
            skin_tan_undertone: SkinTanUndertone::Warm,
            auto_sync_face: true,
            preserve_blush: true,
            subtle_face_gloss: false,
            skin_brighten_amount: 0,
            skin_contour_amount: 0,
            outfit_finish: OutfitFinishPreset::Off,
            wet_fx: WetFxParams::default(),
            recolor: RecolorParams::default(),
            recolor_layers: Vec::new(),
            custom_uv_seed: None,
            selected_cluster_id: None,
            cluster_k: Some(4),
            selected_cluster_ids: Vec::new(),
            stocking_tint_hex: None,
            stocking_sheer: 0,
            variant_mode: false,
            variant_hotkey: None,
        })
    );

    // Check decoded pixel values (allow minor BC7 block quantization tolerance)
    let (_, decoded) = decode_dds_to_image(&lm_path).unwrap();
    let out = decoded.to_rgba8();
    let skin = out.get_pixel(0, 0);
    assert!(skin[0] >= 170 && skin[0] <= 225, "skin R={}", skin[0]);
    assert!((skin[1] as i32 - 128).abs() <= 12, "skin G={}", skin[1]);
    assert!(skin[2] >= 70, "skin B={}", skin[2]);
    assert!((skin[3] as i32 - 180).abs() <= 12, "skin A={}", skin[3]);

    let cloth = out.get_pixel(7, 0);
    assert!((cloth[0] as i32 - 255).abs() <= 12, "cloth R={}", cloth[0]);
    assert!((cloth[2] as i32 - 129).abs() <= 12, "cloth B={}", cloth[2]);

    // Write-once backup exists and matches original bytes verbatim
    let bak_path = dir.path().join("LaumaBodyBLightMap.dds.glossy.bak");
    assert!(bak_path.is_file());
    assert_eq!(fs::read(&bak_path).unwrap(), original_bytes);

    // Re-apply Level 5 with grainy ON — backup stays original, active_state updates
    let res2 = apply_glossy_skin(
        dir.path(),
        GameType::Gimi,
        &[plan.entries[0].rel_path.clone()],
        &default_params(GlossyPreset::Level5, true),
        &FaceSyncContext::default(),
    )
    .unwrap();
    assert_eq!(res2.applied, 1);
    assert_eq!(fs::read(&bak_path).unwrap(), original_bytes);
    let after_lv5 =
        preview_glossy_skin(dir.path(), GameType::Gimi, &FaceSyncContext::default()).unwrap();
    assert_eq!(
        after_lv5.active_state,
        Some(GlossyActiveState {
            preset: GlossyPreset::Level5,
            grainy: true,
            red_intensity: 224,
            blue_sharpness: 120,
            black_edge_suppression: BlackEdgeSuppression::AutoHigh,
            skin_texture_overlay: false,
            skin_tan_amount: 0,
            skin_tan_undertone: SkinTanUndertone::Warm,
            auto_sync_face: true,
            preserve_blush: true,
            subtle_face_gloss: false,
            skin_brighten_amount: 0,
            skin_contour_amount: 0,
            outfit_finish: OutfitFinishPreset::Off,
            wet_fx: WetFxParams::default(),
            recolor: RecolorParams::default(),
            recolor_layers: Vec::new(),
            custom_uv_seed: None,
            selected_cluster_id: None,
            cluster_k: Some(4),
            selected_cluster_ids: Vec::new(),
            stocking_tint_hex: None,
            stocking_sheer: 0,
            variant_mode: false,
            variant_hotkey: None,
        })
    );

    // Revert restores exact original bytes and deletes backup + meta file
    let rev = revert_glossy_skin(dir.path()).unwrap();
    assert_eq!(rev.restored, 1);
    assert_eq!(rev.failed, 0);
    assert!(!bak_path.exists());
    assert!(!meta_path.exists());
    assert_eq!(fs::read(&lm_path).unwrap(), original_bytes);
    let after_rev =
        preview_glossy_skin(dir.path(), GameType::Gimi, &FaceSyncContext::default()).unwrap();
    assert!(!after_rev.has_any_backup);
    assert!(after_rev.active_state.is_none());
}

#[test]
fn zzmi_material_map_skips_transparent_pixels_and_boosts_blue_on_skin() {
    let dir = TempDir::new().unwrap();
    let size = 8_u32;
    let mut mat = RgbaImage::new(size, size);
    let mut diff = RgbaImage::new(size, size);

    for y in 0..size {
        for x in 0..size {
            if x < 4 {
                mat.put_pixel(x, y, Rgba([0, 40, 20, 255]));
                diff.put_pixel(x, y, Rgba([235, 200, 175, 255]));
            } else {
                mat.put_pixel(x, y, Rgba([200, 40, 20, 255]));
                diff.put_pixel(x, y, Rgba([235, 200, 175, 255]));
            }
        }
    }

    let mat_path = dir.path().join("HeroBodyMaterialMap.dds");
    let diff_path = dir.path().join("HeroBodyDiffuse.dds");
    write_rgba8_dds(&mat_path, &mat);
    write_rgba8_dds(&diff_path, &diff);

    let plan =
        preview_glossy_skin(dir.path(), GameType::Zzmi, &FaceSyncContext::default()).unwrap();
    assert!(plan.supported);
    assert_eq!(plan.entries.len(), 1);
    assert_eq!(
        plan.entries[0].target_kind,
        GlossyTargetKind::ZzmiMaterialMap
    );

    let res = apply_glossy_skin(
        dir.path(),
        GameType::Zzmi,
        &[plan.entries[0].rel_path.clone()],
        &default_params(GlossyPreset::Level5, false),
        &FaceSyncContext::default(),
    )
    .unwrap();
    assert_eq!(res.applied, 1);

    let (_, decoded) = decode_dds_to_image(&mat_path).unwrap();
    let out = decoded.to_rgba8();
    let skin = out.get_pixel(0, 0);
    assert!(skin[2] > 120, "expected boosted skin B, got {}", skin[2]);
    let glass = out.get_pixel(7, 0);
    assert!(
        glass[0] > 180,
        "expected glass R preserved, got {}",
        glass[0]
    );
    assert!(
        glass[2] < 60,
        "expected glass B untouched, got {}",
        glass[2]
    );
}

#[test]
fn srmi_and_himi_lightmaps_apply_bc7_linear_and_revert() {
    for (game_type, expected_kind, prefix) in [
        (GameType::Srmi, GlossyTargetKind::SrmiLightMap, "Kafka"),
        (GameType::Himi, GlossyTargetKind::HimiLightMap, "Kiana"),
    ] {
        let dir = TempDir::new().unwrap();
        let size = 8_u32;
        let mut lm = RgbaImage::new(size, size);
        let mut diff = RgbaImage::new(size, size);
        for y in 0..size {
            for x in 0..size {
                if x < 4 {
                    lm.put_pixel(x, y, Rgba([10, 128, 10, 200]));
                    diff.put_pixel(x, y, Rgba([235, 200, 175, 255]));
                } else {
                    lm.put_pixel(x, y, Rgba([255, 128, 129, 90]));
                    diff.put_pixel(x, y, Rgba([40, 80, 210, 255]));
                }
            }
        }
        let lm_path = dir.path().join(format!("{prefix}BodyLightMap.dds"));
        let diff_path = dir.path().join(format!("{prefix}BodyDiffuse.dds"));
        let orig = write_rgba8_dds(&lm_path, &lm);
        write_rgba8_dds(&diff_path, &diff);

        let plan = preview_glossy_skin(dir.path(), game_type, &FaceSyncContext::default()).unwrap();
        assert!(plan.supported);
        assert_eq!(plan.entries.len(), 1);
        assert_eq!(plan.entries[0].target_kind, expected_kind);

        let res = apply_glossy_skin(
            dir.path(),
            game_type,
            &[plan.entries[0].rel_path.clone()],
            &default_params(GlossyPreset::Level3, false),
            &FaceSyncContext::default(),
        )
        .unwrap();
        assert_eq!(res.applied, 1);

        let header = inspect_dds_file(&lm_path).unwrap();
        assert_eq!(header.dxgi_format, Some(98));
        assert!(!header.is_srgb);

        let rev = revert_glossy_skin(dir.path()).unwrap();
        assert_eq!(rev.restored, 1);
        assert_eq!(fs::read(&lm_path).unwrap(), orig);
    }
}

#[test]
fn smart_skin_detects_pale_and_dark_skin_and_rejects_pure_white_and_blue_cloth() {
    use super::skin_mask::{is_diffuse_skin_tone, is_obviously_non_skin_cloth};

    assert!(is_diffuse_skin_tone(242, 228, 224), "pale porcelain skin");
    assert!(is_diffuse_skin_tone(235, 200, 175), "medium anime skin");
    assert!(is_diffuse_skin_tone(105, 68, 48), "dark/deep skin");
    assert!(
        !is_diffuse_skin_tone(250, 250, 250),
        "pure neutral white fabric should be rejected"
    );
    assert!(
        !is_diffuse_skin_tone(40, 80, 210),
        "saturated blue cloth should be rejected"
    );
    assert!(is_obviously_non_skin_cloth(250, 250, 250));
    assert!(is_obviously_non_skin_cloth(10, 10, 10));
    assert!(is_obviously_non_skin_cloth(40, 80, 210));
}

#[test]
fn black_edge_suppression_damps_dark_shadow_seams_at_high_intensity() {
    let mut img = RgbaImage::new(2, 1);
    img.put_pixel(0, 0, Rgba([0, 12, 0, 255])); // dark shadow/seam
    img.put_pixel(1, 0, Rgba([0, 128, 0, 255])); // lit skin

    let params = ResolvedGlossyParams {
        apply_gloss: true,
        red_intensity: 224,
        blue_sharpness: 120,
        preserve_shadows: true,
        grainy: false,
        grain_spread: 0,
        scope: GlossyScope::WholeTexture,
        generate_mipmaps: false,
        suppress_black_edges: true,
        skin_texture_overlay: false,
        skin_tan_amount: 0,
        skin_tan_undertone: SkinTanUndertone::Warm,
        auto_sync_face: true,
        preserve_blush: true,
        subtle_face_gloss: false,
        skin_brighten_amount: 0,
        skin_contour_amount: 0,
        outfit_finish: OutfitFinishPreset::Off,
        wet_fx: WetFxParams::default(),
        recolor: RecolorParams::default(),
        recolor_layers: Vec::new(),
        custom_uv_seed: None,
        selected_cluster_id: None,
        cluster_k: 4,
        selected_cluster_ids: Vec::new(),
        stocking_tint_hex: None,
        stocking_sheer: 0,
        variant_mode: false,
        variant_hotkey: None,
    };

    processor::transform_pixels(
        &mut img,
        GameType::Gimi,
        GlossyTargetKind::GimiLightMap,
        None,
        &params,
    );

    assert_eq!(
        img.get_pixel(0, 0)[0],
        0,
        "dark seam R must stay suppressed"
    );
    assert_eq!(img.get_pixel(1, 0)[0], 224, "lit skin gets full R boost");
}

#[test]
fn skin_texture_overlay_adds_coherent_pore_variation() {
    let mut img = RgbaImage::from_pixel(16, 16, Rgba([0, 128, 0, 255]));
    let params = ResolvedGlossyParams {
        apply_gloss: true,
        red_intensity: 190,
        blue_sharpness: 90,
        preserve_shadows: true,
        grainy: false,
        grain_spread: 0,
        scope: GlossyScope::WholeTexture,
        generate_mipmaps: false,
        suppress_black_edges: false,
        skin_texture_overlay: true,
        skin_tan_amount: 0,
        skin_tan_undertone: SkinTanUndertone::Warm,
        auto_sync_face: true,
        preserve_blush: true,
        subtle_face_gloss: false,
        skin_brighten_amount: 0,
        skin_contour_amount: 0,
        outfit_finish: OutfitFinishPreset::Off,
        wet_fx: WetFxParams::default(),
        recolor: RecolorParams::default(),
        recolor_layers: Vec::new(),
        custom_uv_seed: None,
        selected_cluster_id: None,
        cluster_k: 4,
        selected_cluster_ids: Vec::new(),
        stocking_tint_hex: None,
        stocking_sheer: 0,
        variant_mode: false,
        variant_hotkey: None,
    };

    processor::transform_pixels(
        &mut img,
        GameType::Gimi,
        GlossyTargetKind::GimiLightMap,
        None,
        &params,
    );

    let r_values: std::collections::BTreeSet<u8> = img.pixels().map(|p| p[0]).collect();
    assert!(
        r_values.len() > 2,
        "expected varied pore micro-detail, got {:?}",
        r_values
    );
}

#[test]
fn alpha_material_id_bucket_rejects_skin_colored_cloth_with_different_alpha() {
    let mut lm = RgbaImage::new(24, 24);
    let diff = RgbaImage::from_pixel(24, 24, Rgba([235, 200, 175, 255]));
    for y in 0..24 {
        for x in 0..24 {
            let alpha = if x < 16 { 255 } else { 128 };
            lm.put_pixel(x, y, Rgba([0, 128, 0, alpha]));
        }
    }

    let (mask, _) = skin_mask::compute_skin_mask(
        GameType::Gimi,
        GlossyTargetKind::GimiLightMap,
        &lm,
        Some(&diff),
    );
    assert!(
        mask[8 * 24 + 6] > 128,
        "dominant skin alpha region must be masked"
    );
    assert!(
        mask[8 * 24 + 20] < 64,
        "different alpha material bucket must be rejected"
    );
}

#[test]
fn uv_island_voting_drops_tiny_noise_speckles() {
    let mut lm = RgbaImage::from_pixel(24, 24, Rgba([255, 128, 129, 90]));
    let mut diff = RgbaImage::from_pixel(24, 24, Rgba([40, 80, 210, 255]));
    // Single isolated 1px speckle
    lm.put_pixel(12, 12, Rgba([0, 128, 0, 255]));
    diff.put_pixel(12, 12, Rgba([235, 200, 175, 255]));

    let (mask, pct) = skin_mask::compute_skin_mask(
        GameType::Gimi,
        GlossyTargetKind::GimiLightMap,
        &lm,
        Some(&diff),
    );
    assert_eq!(mask[12 * 24 + 12], 0);
    assert_eq!(pct, 0.0);
}

#[test]
fn preview_generates_png_mask_data_url() {
    let dir = TempDir::new().unwrap();
    let lm = RgbaImage::from_pixel(16, 16, Rgba([0, 128, 0, 255]));
    let diff = RgbaImage::from_pixel(16, 16, Rgba([235, 200, 175, 255]));
    write_rgba8_dds(&dir.path().join("BodyLightMap.dds"), &lm);
    write_rgba8_dds(&dir.path().join("BodyDiffuse.dds"), &diff);

    let plan =
        preview_glossy_skin(dir.path(), GameType::Gimi, &FaceSyncContext::default()).unwrap();
    assert_eq!(plan.entries.len(), 1);
    let url = plan.entries[0]
        .mask_preview_data_url
        .as_deref()
        .expect("expected mask preview data url");
    assert!(url.starts_with("data:image/png;base64,"));
}

#[test]
fn warm_skin_tan_darkens_diffuse_as_bc7_srgb_and_reverts_cleanly() {
    let dir = TempDir::new().unwrap();
    let size = 16_u32;
    let mut lm = RgbaImage::new(size, size);
    let mut diff = RgbaImage::new(size, size);
    for y in 0..size {
        for x in 0..size {
            if x < 10 {
                lm.put_pixel(x, y, Rgba([0, 128, 0, 255]));
                diff.put_pixel(x, y, Rgba([235, 200, 175, 255]));
            } else {
                lm.put_pixel(x, y, Rgba([255, 128, 129, 90]));
                diff.put_pixel(x, y, Rgba([40, 80, 210, 255]));
            }
        }
    }
    let lm_path = dir.path().join("BodyLightMap.dds");
    let diff_path = dir.path().join("BodyDiffuse.dds");
    write_rgba8_dds(&lm_path, &lm);
    let orig_diff = write_rgba8_dds(&diff_path, &diff);

    let mut params = default_params(GlossyPreset::Level3, false);
    params.skin_tan_amount = 12;
    params.auto_sync_face = false;

    let res = apply_glossy_skin(
        dir.path(),
        GameType::Gimi,
        &["BodyLightMap.dds".to_string()],
        &params,
        &FaceSyncContext::default(),
    )
    .unwrap();
    assert_eq!(res.applied, 1);

    let header = inspect_dds_file(&diff_path).unwrap();
    assert_eq!(header.dxgi_format, Some(99), "Diffuse must be BC7 sRGB");
    assert!(header.is_srgb);

    let (_, decoded) = decode_dds_to_image(&diff_path).unwrap();
    let out = decoded.to_rgba8();
    let skin = out.get_pixel(2, 8);
    assert!(
        skin[0] < 230 && skin[2] < 160,
        "expected warm tan skin {:?}",
        skin
    );
    let cloth = out.get_pixel(14, 8);
    assert!(
        (cloth[2] as i32 - 210).abs() <= 12,
        "cloth untouched {:?}",
        cloth
    );

    let rev = revert_glossy_skin(dir.path()).unwrap();
    assert_eq!(rev.restored, 2);
    assert_eq!(fs::read(&diff_path).unwrap(), orig_diff);
}

#[test]
fn tan_only_mode_darkens_to_deep_ebony_and_syncs_face_without_modifying_lightmap() {
    let dir = TempDir::new().unwrap();
    let size = 16_u32;
    let mut lm = RgbaImage::new(size, size);
    let mut diff = RgbaImage::new(size, size);
    let face = RgbaImage::from_pixel(size, size, Rgba([242, 222, 206, 255]));
    for y in 0..size {
        for x in 0..size {
            if x < 10 {
                lm.put_pixel(x, y, Rgba([0, 128, 0, 255]));
                diff.put_pixel(x, y, Rgba([242, 222, 206, 255]));
            } else {
                lm.put_pixel(x, y, Rgba([255, 128, 129, 90]));
                diff.put_pixel(x, y, Rgba([40, 80, 210, 255]));
            }
        }
    }
    let lm_path = dir.path().join("BodyLightMap.dds");
    let diff_path = dir.path().join("BodyDiffuse.dds");
    let face_path = dir.path().join("FaceHeadDiffuse.dds");
    let orig_lm = write_rgba8_dds(&lm_path, &lm);
    let orig_diff = write_rgba8_dds(&diff_path, &diff);
    let orig_face = write_rgba8_dds(&face_path, &face);

    let mut params = default_params(GlossyPreset::None, false);
    params.skin_tan_amount = 100;
    params.skin_tan_undertone = SkinTanUndertone::Warm;

    let res = apply_glossy_skin(
        dir.path(),
        GameType::Gimi,
        &[
            "BodyLightMap.dds".to_string(),
            "FaceHeadDiffuse.dds".to_string(),
        ],
        &params,
        &FaceSyncContext::default(),
    )
    .unwrap();
    assert_eq!(res.applied, 2);

    // LightMap MUST remain untouched in Tan-Only mode.
    assert_eq!(fs::read(&lm_path).unwrap(), orig_lm);
    assert!(!dir.path().join("BodyLightMap.dds.glossy.bak").exists());

    // Body Diffuse & Face Diffuse become rich deep ebony (BC7 sRGB, natural warm brown, not flat grey/black).
    for path in [&diff_path, &face_path] {
        let header = inspect_dds_file(path).unwrap();
        assert_eq!(header.dxgi_format, Some(99));
        assert!(header.is_srgb);
        let (_, decoded) = decode_dds_to_image(path).unwrap();
        let px = decoded.to_rgba8().get_pixel(4, 8).0;
        assert!(
            px[0] > 60 && px[0] < 130,
            "expected rich ebony R, got {:?}",
            px
        );
        assert!(
            px[0].saturating_sub(px[2]) >= 35,
            "expected natural warm brown chroma (R-B >= 35), got {:?}",
            px
        );
        assert!(
            px[0] >= px[1] && px[1] >= px[2],
            "expected warm brown order, got {:?}",
            px
        );
    }

    // Revert restores both Diffuses cleanly (plus the auto-synced face sidecar INI).
    let rev = revert_glossy_skin(dir.path()).unwrap();
    assert_eq!(rev.restored, 3);
    assert_eq!(fs::read(&diff_path).unwrap(), orig_diff);
    assert_eq!(fs::read(&face_path).unwrap(), orig_face);
}

#[test]
fn auto_sync_face_creates_sidecar_from_sibling_and_cleans_up_on_revert_or_disable() {
    let char_dir = TempDir::new().unwrap();
    let body_mod = char_dir.path().join("AmberOutfitMod");
    let face_sibling = char_dir.path().join("AmberFaceRefMod");
    fs::create_dir_all(&body_mod).unwrap();
    fs::create_dir_all(&face_sibling).unwrap();

    let size = 16_u32;
    let mut lm = RgbaImage::new(size, size);
    let mut diff = RgbaImage::new(size, size);
    for y in 0..size {
        for x in 0..size {
            if x < 10 {
                lm.put_pixel(x, y, Rgba([0, 128, 0, 255]));
                diff.put_pixel(x, y, Rgba([242, 222, 206, 255]));
            } else {
                lm.put_pixel(x, y, Rgba([255, 128, 129, 90]));
                diff.put_pixel(x, y, Rgba([40, 80, 210, 255]));
            }
        }
    }
    write_rgba8_dds(&body_mod.join("AmberBodyLightMap.dds"), &lm);
    write_rgba8_dds(&body_mod.join("AmberBodyDiffuse.dds"), &diff);

    // Sibling mod supplies vanilla Face Diffuse + INI hash
    let face = RgbaImage::from_pixel(size, size, Rgba([242, 222, 206, 255]));
    write_rgba8_dds(&face_sibling.join("AmberFaceHeadDiffuse.dds"), &face);
    let sibling_ini = "[TextureOverrideAmberFaceHeadDiffuse]\nhash = deadbeef\nthis = ResourceAmberFaceHeadDiffuse\n";
    fs::write(face_sibling.join("Amber.ini"), sibling_ini).unwrap();

    let plan = preview_glossy_skin(&body_mod, GameType::Gimi, &FaceSyncContext::default()).unwrap();
    assert!(!plan.has_own_face_diffuse);
    assert!(plan.auto_face_available);
    assert_eq!(plan.auto_face_source.as_deref(), Some("Sibling Mod"));
    assert_eq!(plan.auto_face_hash.as_deref(), Some("deadbeef"));

    // Apply Tan-Only with auto_sync_face = true
    let mut params = default_params(GlossyPreset::None, false);
    params.skin_tan_amount = 70;
    params.auto_sync_face = true;
    let res = apply_glossy_skin(
        &body_mod,
        GameType::Gimi,
        &["AmberBodyLightMap.dds".to_string()],
        &params,
        &FaceSyncContext::default(),
    )
    .unwrap();
    assert_eq!(res.applied, 2);

    let sidecar_ini = body_mod.join(GLOSSY_FACE_SIDECAR_INI);
    let sidecar_dds = body_mod.join(GLOSSY_FACE_SIDECAR_DDS);
    assert!(sidecar_ini.is_file());
    assert!(sidecar_dds.is_file());

    let ini_text = fs::read_to_string(&sidecar_ini).unwrap();
    assert!(ini_text.contains("hash = deadbeef"));
    assert!(ini_text.contains("match_priority = 10"));
    assert!(ini_text.contains("filename = .emmm_glossy_face.dds"));

    let header = inspect_dds_file(&sidecar_dds).unwrap();
    assert_eq!(header.dxgi_format, Some(99));
    assert!(header.is_srgb);

    // Re-applying with auto_sync_face = false removes sidecar
    params.auto_sync_face = false;
    apply_glossy_skin(
        &body_mod,
        GameType::Gimi,
        &["AmberBodyLightMap.dds".to_string()],
        &params,
        &FaceSyncContext::default(),
    )
    .unwrap();
    assert!(!sidecar_ini.exists());
    assert!(!sidecar_dds.exists());

    // Re-create sidecar and confirm revert deletes both sidecar files cleanly
    params.auto_sync_face = true;
    apply_glossy_skin(
        &body_mod,
        GameType::Gimi,
        &["AmberBodyLightMap.dds".to_string()],
        &params,
        &FaceSyncContext::default(),
    )
    .unwrap();
    assert!(sidecar_ini.is_file());
    let rev = revert_glossy_skin(&body_mod).unwrap();
    assert!(rev.restored >= 2);
    assert!(!sidecar_ini.exists());
    assert!(!sidecar_dds.exists());
}

#[test]
fn auto_sync_face_parses_real_gimi_hash_json_nested_array_and_png_base_asset() {
    let tmp = TempDir::new().unwrap();
    let body_mod = tmp.path().join("mods").join("AmberOutfit");
    let app_data = tmp.path().join("appdata");
    let cached_char = app_data
        .join("mod3d-base-assets")
        .join("gimi")
        .join("Amber");
    fs::create_dir_all(&body_mod).unwrap();
    fs::create_dir_all(&cached_char).unwrap();

    let size = 16_u32;
    let lm = RgbaImage::from_pixel(size, size, Rgba([0, 128, 0, 255]));
    let diff = RgbaImage::from_pixel(size, size, Rgba([242, 222, 206, 255]));
    write_rgba8_dds(&body_mod.join("AmberBodyLightMap.dds"), &lm);
    write_rgba8_dds(&body_mod.join("AmberBodyDiffuse.dds"), &diff);

    // Save PNG base asset + real GI-Model-Importer-Assets nested-array hash.json
    let face_png = RgbaImage::from_pixel(size, size, Rgba([242, 222, 206, 255]));
    face_png
        .save(cached_char.join("Avatar_Girl_Bow_Ambor_Tex_Face_Diffuse.png"))
        .unwrap();
    let real_hash_json = r#"[
        {
            "component_name": "Body",
            "texture_hashes": [[["Diffuse", ".dds", "ae27902d"]]]
        },
        {
            "component_name": "Face",
            "texture_hashes": [[["Diffuse", ".dds", "1d064079"]]]
        }
    ]"#;
    fs::write(cached_char.join("hash.json"), real_hash_json).unwrap();

    let ctx = FaceSyncContext {
        app_data_dir: Some(app_data),
        local_base_assets_dir: None,
    };

    let plan = preview_glossy_skin(&body_mod, GameType::Gimi, &ctx).unwrap();
    assert!(!plan.has_own_face_diffuse);
    assert!(plan.auto_face_available);
    assert_eq!(plan.auto_face_source.as_deref(), Some("Base Assets"));
    assert_eq!(plan.auto_face_hash.as_deref(), Some("1d064079"));

    let mut params = default_params(GlossyPreset::None, false);
    params.skin_tan_amount = 80;
    params.auto_sync_face = true;

    let preview_map = preview_transformed_lightmaps(
        &body_mod,
        GameType::Gimi,
        &["AmberBodyLightMap.dds".to_string()],
        &params,
        &ctx,
    )
    .unwrap();
    let auto_url = preview_map
        .get(AUTO_FACE_PREVIEW_KEY)
        .expect("expected __emmm_auto_face__ preview data url");
    assert!(auto_url.starts_with("data:image/png;base64,"));

    let res = apply_glossy_skin(
        &body_mod,
        GameType::Gimi,
        &["AmberBodyLightMap.dds".to_string()],
        &params,
        &ctx,
    )
    .unwrap();
    assert_eq!(res.applied, 2);

    let sidecar_dds = body_mod.join(GLOSSY_FACE_SIDECAR_DDS);
    let sidecar_ini = body_mod.join(GLOSSY_FACE_SIDECAR_INI);
    assert!(sidecar_dds.is_file());
    assert!(sidecar_ini.is_file());

    let header = inspect_dds_file(&sidecar_dds).unwrap();
    assert_eq!(header.dxgi_format, Some(99));
    assert!(header.is_srgb);

    let ini_text = fs::read_to_string(&sidecar_ini).unwrap();
    assert!(ini_text.contains("hash = 1d064079"));
    assert!(ini_text.contains("filename = .emmm_glossy_face.dds"));
}

#[test]
fn auto_sync_face_resolves_shared_base_character_face_for_multi_skin_variant() {
    let tmp = TempDir::new().unwrap();
    let body_mod = tmp.path().join("mods").join("AmberCNOutfit");
    let app_data = tmp.path().join("appdata");
    let variant_dir = app_data
        .join("mod3d-base-assets")
        .join("gimi")
        .join("AmberCN");
    let base_dir = app_data
        .join("mod3d-base-assets")
        .join("gimi")
        .join("Amber");
    fs::create_dir_all(&body_mod).unwrap();
    fs::create_dir_all(&variant_dir).unwrap();
    fs::create_dir_all(&base_dir).unwrap();

    let size = 16_u32;
    let lm = RgbaImage::from_pixel(size, size, Rgba([0, 128, 0, 255]));
    let diff = RgbaImage::from_pixel(size, size, Rgba([242, 222, 206, 255]));
    write_rgba8_dds(&body_mod.join("AmberCNBodyLightMap.dds"), &lm);
    write_rgba8_dds(&body_mod.join("AmberCNBodyDiffuse.dds"), &diff);
    fs::write(
        body_mod.join("AmberCN.ini"),
        "[TextureOverrideAmberCNPosition]\nhash = 557b2eff\n",
    )
    .unwrap();

    // Variant dir has ONLY body hash, NO face image and NO face hash.
    fs::write(
        variant_dir.join("hash.json"),
        r#"[{"component_name":"Body","position_vb":"557b2eff","texture_hashes":[[["Diffuse",".dds","aaaaaaaa"]]]}]"#,
    )
    .unwrap();

    // Base/main skin dir holds the shared vanilla Face PNG + Face hash.
    let face_png = RgbaImage::from_pixel(size, size, Rgba([242, 222, 206, 255]));
    face_png
        .save(base_dir.join("Avatar_Girl_Bow_Ambor_Tex_Face_Diffuse.png"))
        .unwrap();
    fs::write(
        base_dir.join("hash.json"),
        r#"[{"component_name":"Face","texture_hashes":[[["Diffuse",".dds","1d064079"]]]}]"#,
    )
    .unwrap();

    let ctx = FaceSyncContext {
        app_data_dir: Some(app_data),
        local_base_assets_dir: None,
    };

    let plan = preview_glossy_skin(&body_mod, GameType::Gimi, &ctx).unwrap();
    assert!(!plan.has_own_face_diffuse);
    assert!(plan.auto_face_available);
    assert_eq!(plan.auto_face_source.as_deref(), Some("Base Assets"));
    assert_eq!(plan.auto_face_hash.as_deref(), Some("1d064079"));

    let mut params = default_params(GlossyPreset::None, false);
    params.skin_tan_amount = 75;
    params.auto_sync_face = true;

    let res = apply_glossy_skin(
        &body_mod,
        GameType::Gimi,
        &["AmberCNBodyLightMap.dds".to_string()],
        &params,
        &ctx,
    )
    .unwrap();
    assert_eq!(res.applied, 2);

    let ini_text = fs::read_to_string(body_mod.join(GLOSSY_FACE_SIDECAR_INI)).unwrap();
    assert!(ini_text.contains("hash = 1d064079"));
    assert!(body_mod.join(GLOSSY_FACE_SIDECAR_DDS).is_file());
}

#[test]
fn multi_skin_mod_applies_glossy_and_tan_across_shared_lightmap_and_all_diffuse_variants() {
    let dir = TempDir::new().unwrap();
    let size = 16_u32;
    let mut lm = RgbaImage::new(size, size);
    let mut diff_a = RgbaImage::new(size, size);
    let mut diff_b = RgbaImage::new(size, size);
    let mut diff_c = RgbaImage::new(size, size);
    for y in 0..size {
        for x in 0..size {
            if x < 10 {
                lm.put_pixel(x, y, Rgba([0, 128, 0, 255]));
                diff_a.put_pixel(x, y, Rgba([242, 222, 206, 255]));
                diff_b.put_pixel(x, y, Rgba([235, 200, 175, 255]));
                diff_c.put_pixel(x, y, Rgba([220, 185, 160, 255]));
            } else {
                lm.put_pixel(x, y, Rgba([255, 128, 129, 90]));
                diff_a.put_pixel(x, y, Rgba([40, 80, 210, 255]));
                diff_b.put_pixel(x, y, Rgba([20, 20, 25, 255]));
                diff_c.put_pixel(x, y, Rgba([240, 240, 245, 255]));
            }
        }
    }

    let lm_path = dir.path().join("BodyLightMap.dds");
    let diff_a_path = dir.path().join("BodyDiffuse_Default.dds");
    let diff_b_path = dir.path().join("BodyDiffuse_Black.dds");
    let diff_c_path = dir.path().join("BodyDiffuse_White.dds");
    let orig_lm = write_rgba8_dds(&lm_path, &lm);
    write_rgba8_dds(&diff_a_path, &diff_a);
    let orig_b = write_rgba8_dds(&diff_b_path, &diff_b);
    let orig_c = write_rgba8_dds(&diff_c_path, &diff_c);

    let plan =
        preview_glossy_skin(dir.path(), GameType::Gimi, &FaceSyncContext::default()).unwrap();
    let body_lm = plan
        .entries
        .iter()
        .find(|e| e.rel_path == "BodyLightMap.dds")
        .expect("expected BodyLightMap.dds");
    assert!(body_lm.paired_diffuse_rel_path.is_some());
    assert_eq!(
        plan.entries
            .iter()
            .filter(|e| e.target_kind == GlossyTargetKind::BodyDiffuse)
            .count(),
        2
    );

    let targets: Vec<String> = plan
        .entries
        .iter()
        .filter(|e| e.recommended)
        .map(|e| e.rel_path.clone())
        .collect();
    assert_eq!(targets.len(), 3);

    let mut params = default_params(GlossyPreset::Level3, false);
    params.skin_tan_amount = 60;
    params.auto_sync_face = false;
    let res = apply_glossy_skin(
        dir.path(),
        GameType::Gimi,
        &targets,
        &params,
        &FaceSyncContext::default(),
    )
    .unwrap();
    assert_eq!(res.applied, 3);

    let lm_hdr = inspect_dds_file(&lm_path).unwrap();
    assert_eq!(lm_hdr.dxgi_format, Some(98));
    assert!(!lm_hdr.is_srgb);

    for p in [&diff_a_path, &diff_b_path, &diff_c_path] {
        let hdr = inspect_dds_file(p).unwrap();
        assert_eq!(hdr.dxgi_format, Some(99));
        assert!(hdr.is_srgb);
    }

    let rev = revert_glossy_skin(dir.path()).unwrap();
    assert_eq!(rev.restored, 4);
    assert_eq!(fs::read(&lm_path).unwrap(), orig_lm);
    assert_eq!(fs::read(&diff_b_path).unwrap(), orig_b);
    assert_eq!(fs::read(&diff_c_path).unwrap(), orig_c);
}

#[test]
fn blush_guard_neck_exposure_alignment_and_subtle_face_gloss_work() {
    // 1. Preserve blush & lips retains higher R-G warmth on rosy pixels at high tan.
    let mut img_preserved = RgbaImage::from_pixel(4, 4, Rgba([235, 118, 128, 255]));
    let mut img_unpreserved = img_preserved.clone();
    processor::transform_diffuse_tan_with_ref(
        &mut img_preserved,
        None,
        85,
        SkinTanUndertone::Warm,
        None,
        true,
    );
    processor::transform_diffuse_tan_with_ref(
        &mut img_unpreserved,
        None,
        85,
        SkinTanUndertone::Warm,
        None,
        false,
    );
    let p_keep = img_preserved.get_pixel(1, 1).0;
    let p_flat = img_unpreserved.get_pixel(1, 1).0;
    assert!(
        p_keep[0] > p_flat[0],
        "preserved blush should stay brighter/fresher than unpreserved: {:?} vs {:?}",
        p_keep,
        p_flat
    );

    // 2. Neck-seam exposure alignment shifts a brighter face toward a darker body centroid.
    let mut face_dark_ref = RgbaImage::from_pixel(4, 4, Rgba([250, 232, 218, 255]));
    let mut face_no_ref = face_dark_ref.clone();
    processor::transform_diffuse_tan_with_ref(
        &mut face_dark_ref,
        None,
        50,
        SkinTanUndertone::Warm,
        Some(0.70),
        true,
    );
    processor::transform_diffuse_tan_with_ref(
        &mut face_no_ref,
        None,
        50,
        SkinTanUndertone::Warm,
        None,
        true,
    );
    assert!(
        face_dark_ref.get_pixel(1, 1)[0] < face_no_ref.get_pixel(1, 1)[0],
        "expected neck exposure alignment to darken overly bright face toward body"
    );
}

#[test]
fn sidecar_scopes_face_override_to_position_hash_skips_disabled_underscore_and_preserves_mip_count()
{
    let dir = TempDir::new().unwrap();
    let disabled_sub = dir.path().join("DISABLED_Old");
    fs::create_dir_all(&disabled_sub).unwrap();

    let size = 16_u32;
    let lm = RgbaImage::from_pixel(size, size, Rgba([0, 128, 0, 255]));
    let diff = RgbaImage::from_pixel(size, size, Rgba([242, 222, 206, 255]));
    let lm_path = dir.path().join("AmberBodyLightMap.dds");
    let diff_path = dir.path().join("AmberBodyDiffuse.dds");
    let face_path = dir.path().join("AmberFaceHeadDiffuse.dds");
    write_rgba8_dds(&lm_path, &lm);
    write_rgba8_dds(&diff_path, &diff);
    write_rgba8_dds(&face_path, &diff);
    // Should be ignored by detector because of DISABLED_ prefix.
    write_rgba8_dds(&disabled_sub.join("OldBodyLightMap.dds"), &lm);

    fs::write(
        dir.path().join("Amber.ini"),
        "[TextureOverrideAmberPosition]\nhash = a2ea4b2d\n\n[TextureOverrideAmberFaceHeadDiffuse]\nhash = 1d064079\nthis = ResourceAmberFaceHeadDiffuse\n",
    )
    .unwrap();

    let plan =
        preview_glossy_skin(dir.path(), GameType::Gimi, &FaceSyncContext::default()).unwrap();
    assert!(
        !plan
            .entries
            .iter()
            .any(|e| e.rel_path.contains("DISABLED_Old")),
        "DISABLED_ underscore folders must be skipped"
    );

    // 1-mip source DDS must remain 1-mip even when generate_mipmaps = true.
    let mut params = default_params(GlossyPreset::Level3, false);
    params.generate_mipmaps = true;
    params.skin_tan_amount = 60;
    let res = apply_glossy_skin(
        dir.path(),
        GameType::Gimi,
        &[
            "AmberBodyLightMap.dds".to_string(),
            "AmberFaceHeadDiffuse.dds".to_string(),
        ],
        &params,
        &FaceSyncContext::default(),
    )
    .unwrap();
    assert_eq!(res.applied, 2);
    assert_eq!(inspect_dds_file(&lm_path).unwrap().mipmap_count, 1);
    assert_eq!(inspect_dds_file(&diff_path).unwrap().mipmap_count, 1);
    assert_eq!(inspect_dds_file(&face_path).unwrap().mipmap_count, 1);

    // Verify face sidecar INI is scoped to $emmm_face_active using Position hash a2ea4b2d.
    let ini_text = fs::read_to_string(dir.path().join(GLOSSY_FACE_SIDECAR_INI)).unwrap();
    assert!(ini_text.contains("global $emmm_face_active = 0"));
    assert!(ini_text.contains("hash = a2ea4b2d"));
    assert!(ini_text.contains("if $emmm_face_active == 1"));
    assert!(ini_text.contains("match_priority = 10"));
}

#[test]
fn excludes_eye_iris_pupil_textures_catches_face_a_ranks_neutral_and_detects_conflicts() {
    let tmp = TempDir::new().unwrap();
    let mods_root = tmp.path();
    let amber_mod = mods_root.join("Amber").join("AmberOutfit");
    let ambercn_mod = mods_root.join("Ambercn").join("AmberCNOutfit");
    let expr_sub = amber_mod.join("bukkake");
    fs::create_dir_all(&expr_sub).unwrap();
    fs::create_dir_all(&ambercn_mod).unwrap();

    let size = 16_u32;
    let skin = RgbaImage::from_pixel(size, size, Rgba([242, 222, 206, 255]));
    write_rgba8_dds(&amber_mod.join("AinoFaceADiffuse.dds"), &skin);
    write_rgba8_dds(&amber_mod.join("DahliaEyesHeadDiffuse.dds"), &skin);
    write_rgba8_dds(&amber_mod.join("AnastasyaEyesAPupilDiffuse.dds"), &skin);
    write_rgba8_dds(&amber_mod.join("AinoEyeADiffuse.dds"), &skin);
    write_rgba8_dds(&expr_sub.join("AinoFaceADiffuse.dds"), &skin);

    fs::write(
        amber_mod.join("Amber.ini"),
        "[TextureOverrideAmberPosition]\nhash = a2ea4b2d\n\n[TextureOverrideAmberFaceHeadDiffuse]\nhash = 1d064079\nthis = ResourceAmberFace\n",
    )
    .unwrap();
    // Should be ignored because of DISABLED_ prefix.
    fs::write(
        amber_mod.join("DISABLED_old.ini"),
        "[TextureOverrideAmberFaceHeadDiffuse]\nhash = 99999999\n",
    )
    .unwrap();
    // Conflicting active variant mod on the same face hash.
    fs::write(
        ambercn_mod.join("merged.ini"),
        "[TextureOverrideAmberCNFaceHeadDiffuse]\nhash = 1d064079\nrun = CommandListAmberCNFaceHeadDiffuse\n",
    )
    .unwrap();

    let plan =
        preview_glossy_skin(&amber_mod, GameType::Gimi, &FaceSyncContext::default()).unwrap();
    let rels: Vec<&str> = plan.entries.iter().map(|e| e.rel_path.as_str()).collect();
    assert!(
        rels.contains(&"AinoFaceADiffuse.dds"),
        "FaceADiffuse must be detected: {rels:?}"
    );
    assert!(!rels.iter().any(|r| r.contains("DahliaEyesHeadDiffuse")));
    assert!(!rels
        .iter()
        .any(|r| r.contains("AnastasyaEyesAPupilDiffuse")));
    assert!(!rels.iter().any(|r| r.contains("AinoEyeADiffuse")));

    assert_eq!(plan.auto_face_hash.as_deref(), Some("1d064079"));
    assert_eq!(plan.face_hash_conflicts, vec!["Ambercn/AmberCNOutfit"]);

    // Verify neutral expression penalty ranks root neutral face ahead of subfolder/expression overlays.
    assert!(
        expression_face_penalty("ainofaceadiffuse.dds")
            < expression_face_penalty("bukkake/ainofaceadiffuse.dds")
    );
    assert!(
        expression_face_penalty("amberfaceheaddiffuse.dds")
            < expression_face_penalty("amberfaceheaddiffuseblush.dds")
    );

    // Verify leading .\ is stripped in sidecar INI filename.
    face_sync::write_mod_face_sidecar_ini(
        &amber_mod,
        GameType::Gimi,
        ".\\Sub\\AinoFaceADiffuse.dds",
        "1d064079",
    )
    .unwrap();
    let sidecar_text = fs::read_to_string(amber_mod.join(GLOSSY_FACE_SIDECAR_INI)).unwrap();
    assert!(sidecar_text.contains("filename = Sub\\AinoFaceADiffuse.dds"));
}

#[test]
fn character_named_albedo_lightmap_and_diffuse_are_classified_correctly() {
    let dir = TempDir::new().unwrap();
    let size = 16_u32;
    let lm = RgbaImage::from_pixel(size, size, Rgba([0, 128, 0, 255]));
    let diff = RgbaImage::from_pixel(size, size, Rgba([242, 222, 206, 255]));
    write_rgba8_dds(&dir.path().join("AlbedoBodyLightMap.dds"), &lm);
    write_rgba8_dds(&dir.path().join("AlbedoBodyDiffuse.dds"), &diff);
    write_rgba8_dds(&dir.path().join("AlbedoFaceHeadDiffuse.dds"), &diff);

    let plan =
        preview_glossy_skin(dir.path(), GameType::Gimi, &FaceSyncContext::default()).unwrap();
    let body = plan
        .entries
        .iter()
        .find(|e| e.rel_path == "AlbedoBodyLightMap.dds")
        .expect("AlbedoBodyLightMap.dds must be detected as GimiLightMap, not skipped as albedo diffuse");
    assert_eq!(body.target_kind, GlossyTargetKind::GimiLightMap);
    assert_eq!(
        body.paired_diffuse_rel_path.as_deref(),
        Some("AlbedoBodyDiffuse.dds")
    );
    assert!(plan
        .entries
        .iter()
        .any(|e| e.rel_path == "AlbedoFaceHeadDiffuse.dds"
            && e.target_kind == GlossyTargetKind::FaceDiffuse));
}

#[test]
fn skin_brightening_lightens_and_contour_shading_enhances_depth() {
    let mut base = RgbaImage::new(8, 8);
    for y in 0..8 {
        for x in 0..8 {
            if x < 4 {
                base.put_pixel(x, y, Rgba([180, 138, 112, 255])); // shadow/crevice
            } else {
                base.put_pixel(x, y, Rgba([228, 192, 168, 255])); // raised curve
            }
        }
    }

    let mut brightened = base.clone();
    processor::apply_skin_brighten_and_contour(
        &mut brightened,
        None,
        75,
        0,
        SkinTanUndertone::Cool,
        true,
    );
    assert!(
        brightened.get_pixel(1, 1)[0] > base.get_pixel(1, 1)[0] + 15,
        "brightening must lift lightness significantly"
    );

    let mut contoured = base.clone();
    processor::apply_skin_brighten_and_contour(
        &mut contoured,
        None,
        0,
        80,
        SkinTanUndertone::Warm,
        true,
    );
    let orig_gap = base.get_pixel(6, 1)[0] as i32 - base.get_pixel(1, 1)[0] as i32;
    let new_gap = contoured.get_pixel(6, 1)[0] as i32 - contoured.get_pixel(1, 1)[0] as i32;
    assert!(
        new_gap > orig_gap,
        "contour AO shading must increase shadow-to-highlight depth ({new_gap} vs {orig_gap})"
    );
}

#[test]
fn material_segment_clusters_materials_and_picks_uv_island_by_alpha_bucket() {
    let size = 24_u32;
    let mut lm = RgbaImage::new(size, size);
    let mut diff = RgbaImage::new(size, size);
    for y in 0..size {
        for x in 0..size {
            if x < 8 {
                // Skin
                lm.put_pixel(x, y, Rgba([0, 128, 0, 255]));
                diff.put_pixel(x, y, Rgba([235, 200, 175, 255]));
            } else if x < 16 {
                // Blue cloth (different alpha bucket)
                lm.put_pixel(x, y, Rgba([0, 60, 20, 120]));
                diff.put_pixel(x, y, Rgba([35, 85, 210, 255]));
            } else {
                // Metallic trim
                lm.put_pixel(x, y, Rgba([220, 230, 180, 200]));
                diff.put_pixel(x, y, Rgba([210, 190, 110, 255]));
            }
        }
    }

    let (_, clusters, _) = material_segment::cluster_materials(
        GameType::Gimi,
        GlossyTargetKind::GimiLightMap,
        "herobodylightmap.dds",
        &lm,
        Some(&diff),
        3,
    );
    assert!(clusters.len() >= 2, "expected multiple material clusters");

    let (uv_mask, cov, _) =
        material_segment::pick_uv_island_mask(&lm, Some(&diff), false, 0.5, 0.5, 0.14);
    assert!(
        cov > 10.0 && cov < 60.0,
        "unexpected UV island coverage={cov}"
    );
    assert_eq!(uv_mask[(12 * size + 12) as usize], 255);
    assert_eq!(
        uv_mask[(12 * size + 2) as usize],
        0,
        "skin in a different alpha bucket must not leak into cloth UV pick"
    );
}

#[test]
fn wet_fx_boosts_droplets_darkens_wet_clothes_and_perturbs_normal_preserving_alpha() {
    let size = 64_u32;
    let total = (size * size) as usize;
    let mut lm = RgbaImage::from_pixel(size, size, Rgba([0, 128, 0, 255]));
    let mut diff = RgbaImage::from_pixel(size, size, Rgba([80, 120, 200, 255]));
    let mut nm = RgbaImage::from_pixel(size, size, Rgba([128, 128, 255, 190]));
    let skin_mask = vec![255_u8; total];
    let cloth_mask = vec![255_u8; total];
    let params = WetFxParams {
        preset: WetPreset::Soaked,
        density: 95,
        streak: 80,
        wet_clothes: true,
        sheer_damp: 20,
    };

    wet_fx::apply_wet_lightmap(
        &mut lm,
        GlossyTargetKind::GimiLightMap,
        &skin_mask,
        Some(&cloth_mask),
        &params,
    );
    let boosted = lm.pixels().filter(|p| p[0] > 40 || p[2] > 40).count();
    assert!(boosted > 0, "expected wet droplet highlights on LightMap");

    wet_fx::apply_wet_clothes_diffuse(&mut diff, &cloth_mask, &params);
    assert!(
        diff.get_pixel(10, 10)[2] < 195,
        "wet clothes diffuse should darken fabric"
    );

    wet_fx::apply_wet_normal_map(&mut nm, &skin_mask, &params);
    let perturbed = nm
        .pixels()
        .filter(|p| (p[0] as i32 - 128).abs() > 2 || (p[1] as i32 - 128).abs() > 2)
        .count();
    assert!(perturbed > 0, "expected perturbed normal slopes");
    assert!(
        nm.pixels().all(|p| p[3] == 190),
        "normal map alpha channel must stay untouched"
    );
}

#[test]
fn outfit_finish_latex_boosts_cloth_without_touching_skin_or_zzmi_transparent() {
    let mut lm = RgbaImage::new(2, 1);
    lm.put_pixel(0, 0, Rgba([0, 40, 20, 255])); // skin
    lm.put_pixel(1, 0, Rgba([0, 40, 20, 255])); // cloth
    let cloth_mask = [0_u8, 255_u8];

    outfit_finish::apply_outfit_finish_lightmap(
        &mut lm,
        GlossyTargetKind::GimiLightMap,
        &cloth_mask,
        OutfitFinishPreset::Latex,
        0,
    );
    assert_eq!(lm.get_pixel(0, 0)[0], 0, "skin must stay untouched");
    assert!(lm.get_pixel(1, 0)[0] >= 180, "cloth R must boost for Latex");
    assert!(lm.get_pixel(1, 0)[2] >= 120, "cloth B must boost for Latex");

    let mut mat = RgbaImage::from_pixel(1, 1, Rgba([180, 40, 20, 255]));
    outfit_finish::apply_outfit_finish_lightmap(
        &mut mat,
        GlossyTargetKind::ZzmiMaterialMap,
        &[255_u8],
        OutfitFinishPreset::Latex,
        0,
    );
    assert_eq!(
        mat.get_pixel(0, 0)[2],
        20,
        "ZZMI MaterialMap transparency R>16 must be protected"
    );

    // Independent Stocking works even when OutfitFinishPreset is Off.
    let mut lm_stocking = RgbaImage::from_pixel(2, 1, Rgba([0, 40, 20, 255]));
    outfit_finish::apply_outfit_finish_lightmap(
        &mut lm_stocking,
        GlossyTargetKind::GimiLightMap,
        &cloth_mask,
        OutfitFinishPreset::Off,
        60,
    );
    assert!(
        lm_stocking.get_pixel(1, 0)[0] >= 160,
        "independent stocking must boost cloth sheen"
    );
    let mut diff_stocking = RgbaImage::from_pixel(2, 1, Rgba([230, 200, 180, 255]));
    outfit_finish::apply_outfit_finish_diffuse(
        &mut diff_stocking,
        &cloth_mask,
        OutfitFinishPreset::Off,
        Some("#1a161c"),
        60,
    );
    assert!(
        diff_stocking.get_pixel(1, 0)[0] < 160,
        "independent stocking sheer must tint cloth even when outfit finish is Off"
    );
    assert_eq!(
        diff_stocking.get_pixel(0, 0)[0],
        230,
        "skin pixel must stay untouched by independent stocking"
    );
}

#[test]
fn oklch_recolor_shifts_hue_and_keeps_black_and_white_natural() {
    let base = RgbaImage::from_pixel(4, 4, Rgba([200, 48, 48, 255]));
    let mask = vec![255_u8; 16];

    let mut blue = base.clone();
    recolor::apply_oklch_recolor(
        &mut blue,
        &mask,
        &RecolorParams {
            target: RecolorTarget::Hair,
            preset: RecolorPreset::Blue,
            target_hex: "#3b82f6".to_string(),
            strength: 100,
            custom_uv_seed: None,
            preserve_metallic: true,
            exclude_mode: false,
        },
    );
    let bp = blue.get_pixel(0, 0);
    assert!(
        bp[2] > bp[0],
        "expected blue > red after recolor, got {:?}",
        bp
    );

    let mut black = base.clone();
    recolor::apply_oklch_recolor(
        &mut black,
        &mask,
        &RecolorParams {
            target: RecolorTarget::Hair,
            preset: RecolorPreset::Black,
            target_hex: "#1e1b22".to_string(),
            strength: 100,
            custom_uv_seed: None,
            preserve_metallic: true,
            exclude_mode: false,
        },
    );
    let kp = black.get_pixel(0, 0);
    let k_max = kp[0].max(kp[1]).max(kp[2]);
    assert!(
        k_max > 15 && k_max < 110,
        "black must stay non-flat, got {:?}",
        kp
    );

    let mut white = base;
    recolor::apply_oklch_recolor(
        &mut white,
        &mask,
        &RecolorParams {
            target: RecolorTarget::Hair,
            preset: RecolorPreset::White,
            target_hex: "#f1f5f9".to_string(),
            strength: 100,
            custom_uv_seed: None,
            preserve_metallic: true,
            exclude_mode: false,
        },
    );
    let wp = white.get_pixel(0, 0);
    assert!(
        wp[0] > 180 && wp[0] < 252 && wp[1] < 252 && wp[2] < 252,
        "white must stay bright without clipping, got {:?}",
        wp
    );
}

#[test]
fn resolve_paired_normal_map_handles_case_and_underscores() {
    let dir = TempDir::new().unwrap();
    let nm_path = dir.path().join("Hero_Body_normal_map.dds");
    fs::write(&nm_path, b"dummy").unwrap();
    let found = detector::resolve_paired_normal_map(dir.path(), "HeroBodyLightMap.dds");
    assert_eq!(found.as_deref(), Some("Hero_Body_normal_map.dds"));
}

#[test]
fn custom_uv_without_seed_does_not_trigger_diffuse_fx() {
    let mut p = default_params(GlossyPreset::None, false);
    p.recolor.target = RecolorTarget::CustomUv;
    p.recolor.strength = 90;
    p.custom_uv_seed = None;
    assert!(!p.resolved(GameType::Gimi).has_diffuse_fx());

    p.custom_uv_seed = Some(CustomUvSeed {
        u: 0.5,
        v: 0.5,
        tolerance: 0.14,
    });
    assert!(p.resolved(GameType::Gimi).has_diffuse_fx());
}

#[test]
fn ini_path_traversal_outside_mod_root_is_rejected() {
    let outer = TempDir::new().unwrap();
    let mod_dir = outer.path().join("ModA");
    fs::create_dir_all(&mod_dir).unwrap();
    let outside_dds = outer.path().join("EscapeLightMap.dds");
    let img = RgbaImage::from_pixel(4, 4, Rgba([0, 128, 0, 255]));
    write_rgba8_dds(&outside_dds, &img);

    fs::write(
        mod_dir.join("mod.ini"),
        "[ResourceEscapeLightMap]\nfilename = ..\\EscapeLightMap.dds\n",
    )
    .unwrap();

    let plan = detector::scan_targets_light(&mod_dir, GameType::Gimi);
    assert!(
        plan.entries.is_empty(),
        "INI filename escaping mod_root must be rejected, got {:?}",
        plan.entries.iter().map(|e| &e.rel_path).collect::<Vec<_>>()
    );
}

#[test]
fn wet_fx_applies_and_reverts_paired_normal_map_and_persists_uv_seed() {
    let dir = TempDir::new().unwrap();
    let size = 16_u32;
    let lm = RgbaImage::from_pixel(size, size, Rgba([0, 128, 0, 255]));
    let diff = RgbaImage::from_pixel(size, size, Rgba([235, 200, 175, 255]));
    let nm = RgbaImage::from_pixel(size, size, Rgba([128, 128, 255, 200]));

    let lm_path = dir.path().join("HeroBodyLightMap.dds");
    let diff_path = dir.path().join("HeroBodyDiffuse.dds");
    let nm_path = dir.path().join("HeroBodyNormalMap.dds");
    write_rgba8_dds(&lm_path, &lm);
    write_rgba8_dds(&diff_path, &diff);
    let orig_nm = write_rgba8_dds(&nm_path, &nm);

    let mut params = default_params(GlossyPreset::Level3, false);
    params.wet_fx = WetFxParams {
        preset: WetPreset::Sweaty,
        density: 80,
        streak: 50,
        wet_clothes: false,
        sheer_damp: 0,
    };
    params.custom_uv_seed = Some(CustomUvSeed {
        u: 0.4,
        v: 0.6,
        tolerance: 0.16,
    });

    let res = apply_glossy_skin(
        dir.path(),
        GameType::Gimi,
        &["HeroBodyLightMap.dds".to_string()],
        &params,
        &FaceSyncContext::default(),
    )
    .unwrap();
    assert_eq!(res.applied, 1);
    assert!(detector::backup_path_for(&nm_path).is_file());

    let state = read_glossy_active_state(dir.path()).expect("meta written");
    assert_eq!(state.custom_uv_seed, params.custom_uv_seed);

    let rev = revert_glossy_skin(dir.path()).unwrap();
    assert!(rev.restored >= 2);
    assert_eq!(fs::read(&nm_path).unwrap(), orig_nm);
    assert!(!detector::backup_path_for(&nm_path).exists());
}

#[test]
fn detector_pairs_numbered_lightmaps_and_aux_maps_including_nomal_typo() {
    let dir = TempDir::new().unwrap();
    let img = RgbaImage::from_pixel(4, 4, Rgba([0, 128, 0, 255]));
    write_rgba8_dds(&dir.path().join("ArlecchinoBodyDiffuse.dds"), &img);
    write_rgba8_dds(&dir.path().join("ArlecchinoBodyLightMap2.dds"), &img);
    write_rgba8_dds(&dir.path().join("ArlecchinoBodyNomalMap.dds"), &img);
    write_rgba8_dds(&dir.path().join("ArlecchinoBodyMetalMap.dds"), &img);
    write_rgba8_dds(&dir.path().join("ArlecchinoBodyTransparencyMask.dds"), &img);

    let plan = detector::scan_targets_light(dir.path(), GameType::Gimi);
    let lm_entry = plan
        .entries
        .iter()
        .find(|e| e.rel_path == "ArlecchinoBodyLightMap2.dds")
        .expect("lightmap found");
    assert_eq!(
        lm_entry.paired_diffuse_rel_path.as_deref(),
        Some("ArlecchinoBodyDiffuse.dds"),
        "numbered LightMap2 must fall back to base BodyDiffuse"
    );
    assert_eq!(
        detector::resolve_paired_normal_map(dir.path(), "ArlecchinoBodyLightMap2.dds").as_deref(),
        Some("ArlecchinoBodyNomalMap.dds")
    );
    assert_eq!(
        detector::resolve_paired_metal_map(dir.path(), "ArlecchinoBodyLightMap2.dds").as_deref(),
        Some("ArlecchinoBodyMetalMap.dds")
    );
    assert_eq!(
        detector::resolve_paired_transparency_mask(dir.path(), "ArlecchinoBodyLightMap2.dds")
            .as_deref(),
        Some("ArlecchinoBodyTransparencyMask.dds")
    );
}

#[test]
fn smart_material_v2_stratifies_alpha_buckets_uses_metal_map_and_skips_gutter() {
    let size = 24_u32;
    let mut lm = RgbaImage::from_pixel(size, size, Rgba([0, 0, 0, 0]));
    let mut diff = RgbaImage::from_pixel(size, size, Rgba([0, 0, 0, 255]));
    let mut metal = RgbaImage::from_pixel(size, size, Rgba([0, 0, 0, 255]));

    for y in 0..size {
        for x in 0..size {
            if x < 6 {
                // Empty UV gutter stays (0,0,0) — must be excluded from coverage.
                continue;
            } else if x < 12 {
                // Skin (Alpha band 76)
                lm.put_pixel(x, y, Rgba([0, 128, 0, 76]));
                diff.put_pixel(x, y, Rgba([235, 200, 175, 255]));
            } else if x < 18 {
                // Same RGB as skin, DIFFERENT Alpha ID (128) — must separate into its own cluster!
                lm.put_pixel(x, y, Rgba([0, 128, 0, 128]));
                diff.put_pixel(x, y, Rgba([235, 200, 175, 255]));
            } else {
                // Metal trim flagged by paired MetalMap
                lm.put_pixel(x, y, Rgba([120, 128, 120, 255]));
                diff.put_pixel(x, y, Rgba([200, 180, 120, 255]));
                metal.put_pixel(x, y, Rgba([240, 240, 240, 255]));
            }
        }
    }

    let aux = material_segment::MaterialAuxMaps {
        normal_map: None,
        metal_map: Some(&metal),
        transparency_mask: None,
    };
    let (labels, infos, _) = material_segment::cluster_materials_with_aux(
        GameType::Gimi,
        GlossyTargetKind::GimiLightMap,
        "herobodylightmap.dds",
        &lm,
        Some(&diff),
        &aux,
        3,
    );
    assert_eq!(labels[(12 * size + 2) as usize], u8::MAX, "gutter ignored");
    assert!(
        infos
            .iter()
            .any(|c| c.label == material_segment::MaterialClusterLabel::Metallic),
        "paired MetalMap must force Metallic cluster label, got {:?}",
        infos
    );
    let skin_id = labels[(12 * size + 9) as usize];
    let cloth_id = labels[(12 * size + 15) as usize];
    assert_ne!(
        skin_id, cloth_id,
        "identical RGB pixels in different LightMap Alpha IDs must separate"
    );

    let mut mask = material_segment::build_cluster_mask(&labels, size, size, size, size, cloth_id);
    assert_eq!(mask[(12 * size + 15) as usize], 255);
    assert_eq!(mask[(12 * size + 9) as usize], 0);

    let trans = RgbaImage::from_pixel(size, size, Rgba([120, 120, 120, 255]));
    material_segment::apply_transparency_protection(&mut mask, &trans, size, size);
    assert_eq!(
        mask[(12 * size + 15) as usize],
        0,
        "semi-transparent mask must zero out protected pixels"
    );

    let multi = material_segment::build_multi_cluster_mask(
        &labels,
        size,
        size,
        size,
        size,
        &[skin_id, cloth_id],
    );
    assert_eq!(multi[(12 * size + 9) as usize], 255);
    assert_eq!(multi[(12 * size + 15) as usize], 255);
    let iso_png =
        material_segment::encode_cluster_preview_with_highlight(&diff, &labels, &[cloth_id]);
    assert!(iso_png.is_some_and(|s| s.starts_with("data:image/png;base64,")));
}

#[test]
fn preview_detects_zzmi_slotfix_and_unmatched_normal_map() {
    let dir = TempDir::new().unwrap();
    let img = RgbaImage::from_pixel(4, 4, Rgba([0, 128, 0, 255]));
    write_rgba8_dds(&dir.path().join("HeroBodyLightMap.dds"), &img);
    fs::write(
        dir.path().join("mod.ini"),
        "[TextureOverrideBody]\nResource\\ZZMI\\Diffuse = ref ResourceBodyDiffuse\nrun = CommandList\\ZZMI\\SetTextures\n",
    )
    .unwrap();
    let plan =
        preview_glossy_skin(dir.path(), GameType::Zzmi, &FaceSyncContext::default()).unwrap();
    assert!(plan.has_zzmi_slotfix);
    assert!(plan.has_unmatched_normal_map);
}

#[test]
fn stocking_sheer_nylon_tint_blends_diffuse_and_preserves_skin_mask() {
    let mut diff = RgbaImage::from_pixel(2, 1, Rgba([238, 200, 178, 255]));
    let mask = [0_u8, 255_u8];
    outfit_finish::apply_outfit_finish_diffuse(
        &mut diff,
        &mask,
        OutfitFinishPreset::StockingSheen,
        Some("#1a161c"),
        65,
    );
    assert_eq!(diff.get_pixel(0, 0).0, [238, 200, 178, 255]);
    assert!(
        diff.get_pixel(1, 0)[0] < 180,
        "black sheer stocking must darken masked pixel, got {:?}",
        diff.get_pixel(1, 0)
    );
}

#[test]
fn variant_mode_generates_sidecar_ini_without_overwriting_original_and_reverts() {
    let dir = TempDir::new().unwrap();
    let orig_lm = RgbaImage::from_pixel(8, 8, Rgba([0, 128, 0, 255]));
    let orig_diff = RgbaImage::from_pixel(8, 8, Rgba([238, 198, 174, 255]));
    let lm_path = dir.path().join("HeroBodyLightMap.dds");
    let diff_path = dir.path().join("HeroBodyDiffuse.dds");
    write_rgba8_dds(&lm_path, &orig_lm);
    write_rgba8_dds(&diff_path, &orig_diff);
    let orig_lm_bytes = fs::read(&lm_path).unwrap();

    fs::write(
        dir.path().join("mod.ini"),
        "[ResourceHeroBodyLightMap]\nfilename = HeroBodyLightMap.dds\n[ResourceHeroBodyDiffuse]\nfilename = HeroBodyDiffuse.dds\n",
    )
    .unwrap();

    assert_eq!(
        variant_ini::sanitize_variant_hotkey(Some("ctrl alt f8")),
        "ctrl alt f8"
    );
    assert_eq!(
        variant_ini::sanitize_variant_hotkey(Some("bad;key\n")),
        variant_ini::DEFAULT_VARIANT_HOTKEY
    );

    let mut p = default_params(GlossyPreset::Level3, false);
    p.variant_mode = true;
    p.variant_hotkey = Some("ctrl alt g".to_string());
    let applied = apply_glossy_skin(
        dir.path(),
        GameType::Gimi,
        &["HeroBodyLightMap.dds".to_string()],
        &p,
        &FaceSyncContext::default(),
    )
    .unwrap();
    assert!(applied.applied > 0);
    assert_eq!(
        fs::read(&lm_path).unwrap(),
        orig_lm_bytes,
        "original DDS must remain untouched in variant mode"
    );
    let ini_path = dir.path().join(variant_ini::GLOSSY_VARIANT_INI);
    assert!(ini_path.is_file());
    let ini_text = fs::read_to_string(&ini_path).unwrap();
    assert!(ini_text.contains("key = ctrl alt g"));
    assert!(ini_text.contains("ResourceHeroBodyLightMap"));
    assert!(!detector::backup_path_for(&lm_path).is_file());

    let rev = revert_glossy_skin(dir.path()).unwrap();
    assert!(rev.restored > 0);
    assert!(!ini_path.is_file());
    assert!(!dir.path().join(variant_ini::GLOSSY_VARIANT_DIR).exists());
}

#[test]
fn variant_ini_skips_disabled_folders_and_handles_lowercase_resource_with_namespace() {
    let dir = TempDir::new().unwrap();
    let disabled_dir = dir.path().join("DISABLED_Alt");
    fs::create_dir_all(&disabled_dir).unwrap();
    fs::write(
        disabled_dir.join("alt.ini"),
        "[ResourceDisabledLightMap]\nfilename = HeroBodyLightMap.dds\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("active.ini"),
        "namespace = CustomMod\\Hero\n[resourceHeroBodyLightMap]\nfilename = HeroBodyLightMap.dds\n",
    )
    .unwrap();

    let mut styled = std::collections::BTreeMap::new();
    styled.insert(
        "HeroBodyLightMap.dds".to_string(),
        "HeroBodyLightMap.dds".to_string(),
    );
    let warn = variant_ini::write_variant_sidecar_ini(dir.path(), "ctrl alt g", &styled).unwrap();
    assert!(warn.is_none());
    let text = fs::read_to_string(dir.path().join(variant_ini::GLOSSY_VARIANT_INI)).unwrap();
    assert!(
        !text.contains("ResourceDisabledLightMap"),
        "DISABLED subfolder INI must be ignored, got:\n{text}"
    );
    assert!(
        text.contains("Resource\\CustomMod\\Hero\\HeroBodyLightMap = ref"),
        "lowercase [resource...] with namespace must normalize cleanly, got:\n{text}"
    );
}

#[test]
fn ao_neck_shadow_survives_gimi_pass2_and_cloth_alpha_rejected() {
    let size = 64_u32;
    let mut lm = RgbaImage::from_pixel(size, size, Rgba([0, 0, 0, 0]));
    let mut diff = RgbaImage::from_pixel(size, size, Rgba([30, 50, 120, 255]));

    // Main torso island (alpha = 180)
    for y in 0..32 {
        for x in 0..32 {
            lm.put_pixel(x, y, Rgba([0, 128, 0, 180]));
            diff.put_pixel(x, y, Rgba([235, 200, 175, 255]));
        }
    }

    // Neck skin island sharing skin Material-ID alpha (180) with under-chin AO strip (g=96, r/b=30)
    for y in 8..24 {
        for x in 40..56 {
            lm.put_pixel(x, y, Rgba([0, 120, 0, 180]));
            diff.put_pixel(x, y, Rgba([228, 190, 165, 255]));
        }
    }
    for y in 24..28 {
        for x in 40..56 {
            lm.put_pixel(x, y, Rgba([30, 96, 30, 180]));
            diff.put_pixel(x, y, Rgba([218, 178, 152, 255]));
        }
    }

    // Cloth island with unrelated alpha bucket (240)
    for y in 40..56 {
        for x in 0..32 {
            lm.put_pixel(x, y, Rgba([255, 128, 129, 240]));
            diff.put_pixel(x, y, Rgba([40, 80, 210, 255]));
        }
    }

    let (mask, _) = skin_mask::compute_skin_mask(
        GameType::Gimi,
        GlossyTargetKind::GimiLightMap,
        &lm,
        Some(&diff),
    );
    assert!(
        mask[(16 * size + 48) as usize] > 128,
        "neck skin island must be retained"
    );
    assert!(
        mask[(25 * size + 48) as usize] > 128,
        "under-chin AO neck shadow must survive GIMI Pass 2 expansion"
    );
    assert_eq!(
        mask[(48 * size + 16) as usize],
        0,
        "cloth island must remain masked out"
    );
}

#[test]
fn small_high_seed_ratio_neck_strip_survives_island_voting() {
    let size = 256_u32;
    let mut lm = RgbaImage::from_pixel(size, size, Rgba([0, 0, 0, 0]));
    let diff = RgbaImage::from_pixel(size, size, Rgba([235, 200, 175, 255]));

    // Large body island so gtotal/4500 = 14 (> 12px strip area)
    for y in 10..70 {
        for x in 10..70 {
            lm.put_pixel(x, y, Rgba([0, 128, 0, 180]));
        }
    }
    // Isolated 4x3 (12px) UV-padded neck strip (area < min_area 14, yet >= 10 and ratio == 1.0)
    for y in 120..123 {
        for x in 120..124 {
            lm.put_pixel(x, y, Rgba([0, 128, 0, 180]));
        }
    }

    let (mask, _) = skin_mask::compute_skin_mask(
        GameType::Gimi,
        GlossyTargetKind::GimiLightMap,
        &lm,
        Some(&diff),
    );
    assert!(
        mask[(121 * size + 121) as usize] > 128,
        "small coherent neck strip with high seed ratio must survive island voting"
    );
    // Keep diff referenced unambiguously
    let _ = diff.dimensions();
}

#[test]
fn hair_recolor_ignores_body_cluster_override_and_skips_face_and_body() {
    let dir = TempDir::new().unwrap();
    let size = 16_u32;

    let body_lm = RgbaImage::from_pixel(size, size, Rgba([80, 128, 129, 90]));
    let body_diff = RgbaImage::from_pixel(size, size, Rgba([40, 80, 210, 255]));
    let head_lm = RgbaImage::from_pixel(size, size, Rgba([80, 128, 129, 90]));
    let head_diff = RgbaImage::from_pixel(size, size, Rgba([200, 40, 40, 255]));
    let face_diff = RgbaImage::from_pixel(size, size, Rgba([235, 200, 175, 255]));

    let body_diff_path = dir.path().join("AmberBodyDiffuse.dds");
    let head_diff_path = dir.path().join("AmberHeadDiffuse.dds");
    let face_diff_path = dir.path().join("AmberFaceHeadDiffuse.dds");
    write_rgba8_dds(&dir.path().join("AmberBodyLightMap.dds"), &body_lm);
    write_rgba8_dds(&body_diff_path, &body_diff);
    write_rgba8_dds(&dir.path().join("AmberHeadLightMap.dds"), &head_lm);
    write_rgba8_dds(&head_diff_path, &head_diff);
    write_rgba8_dds(&face_diff_path, &face_diff);

    let mut params = default_params(GlossyPreset::None, false);
    params.recolor = RecolorParams {
        target: RecolorTarget::Hair,
        preset: RecolorPreset::Blue,
        target_hex: "#2563eb".to_string(),
        strength: 100,
        custom_uv_seed: None,
        preserve_metallic: true,
        exclude_mode: false,
    };
    // Simulate a leftover Body cluster selection that must NOT hijack Hair recolor.
    params.selected_cluster_ids = vec![0];

    let res = apply_glossy_skin(
        dir.path(),
        GameType::Gimi,
        &[
            "AmberBodyLightMap.dds".to_string(),
            "AmberHeadLightMap.dds".to_string(),
            "AmberFaceHeadDiffuse.dds".to_string(),
        ],
        &params,
        &FaceSyncContext::default(),
    )
    .unwrap();
    assert!(res.applied >= 1);

    let (_, head_after_img) = decode_dds_to_image(&head_diff_path).unwrap();
    let head_after = head_after_img.to_rgba8();
    let hp = head_after.get_pixel(8, 8).0;
    assert!(
        hp[2] > hp[0],
        "AmberHeadDiffuse.dds must shift from red toward blue, got {hp:?}"
    );

    let (_, body_after_img) = decode_dds_to_image(&body_diff_path).unwrap();
    let body_after = body_after_img.to_rgba8();
    let bp = body_after.get_pixel(8, 8).0;
    assert!(
        bp[2] > 180 && bp[0] < 70,
        "AmberBodyDiffuse.dds must stay untouched during Hair recolor, got {bp:?}"
    );

    let (_, face_after_img) = decode_dds_to_image(&face_diff_path).unwrap();
    let face_after = face_after_img.to_rgba8();
    let fp = face_after.get_pixel(8, 8).0;
    assert!(
        fp[0] > 210 && fp[1] > 180 && fp[2] > 155,
        "AmberFaceHeadDiffuse.dds must stay untouched during Hair recolor, got {fp:?}"
    );
}

#[test]
fn gimi_ao_zero_green_neck_island_is_detected_without_leaking_black_cloth() {
    let size = 64_u32;
    let mut lm = RgbaImage::from_pixel(size, size, Rgba([0, 0, 0, 0]));
    let mut diff = RgbaImage::from_pixel(size, size, Rgba([30, 30, 35, 255]));

    // Torso skin (G=128, A=255)
    for y in 0..32 {
        for x in 0..32 {
            lm.put_pixel(x, y, Rgba([0, 128, 0, 255]));
            diff.put_pixel(x, y, Rgba([245, 210, 190, 255]));
        }
    }

    // Disconnected upper neck island with G=0 permanent AO shadow (exact Amber pattern)
    for y in 8..20 {
        for x in 40..54 {
            lm.put_pixel(x, y, Rgba([0, 0, 0, 255]));
            diff.put_pixel(x, y, Rgba([245, 210, 190, 255]));
        }
    }

    // Black cloth sharing G=0, A=255 must NOT leak into skin mask
    for y in 40..56 {
        for x in 40..56 {
            lm.put_pixel(x, y, Rgba([0, 0, 0, 255]));
            diff.put_pixel(x, y, Rgba([30, 30, 35, 255]));
        }
    }

    let (mask, _) = skin_mask::compute_skin_mask(
        GameType::Gimi,
        GlossyTargetKind::GimiLightMap,
        &lm,
        Some(&diff),
    );
    assert!(
        mask[(14 * size + 47) as usize] > 128,
        "disconnected G=0 AO-shadowed neck skin with matching alpha & diffuse must be masked"
    );
    assert_eq!(
        mask[(48 * size + 48) as usize],
        0,
        "black cloth sharing G=0 and A=255 must remain excluded"
    );
}

#[test]
fn dark_and_black_hair_recolor_lifts_lightness_and_chroma_without_clipping_highlights() {
    let mut img = RgbaImage::new(32, 32);
    for y in 0..32 {
        for x in 0..32 {
            let px = if y < 2 {
                // Dark line art must stay dark.
                Rgba([12, 12, 12, 255])
            } else if y >= 28 {
                // Bright specular highlight must not clip to pure white.
                Rgba([200, 200, 208, 255])
            } else {
                // Nearly achromatic black/charcoal base hair (like Wriothesley / dark mods).
                Rgba([62, 58, 60, 255])
            };
            img.put_pixel(x, y, px);
        }
    }
    let full = vec![255_u8; 32 * 32];

    let mut blonde = img.clone();
    recolor::apply_oklch_recolor(
        &mut blonde,
        &full,
        &RecolorParams {
            target: RecolorTarget::Hair,
            preset: RecolorPreset::Blonde,
            target_hex: "#f5d07a".to_string(),
            strength: 100,
            custom_uv_seed: None,
            preserve_metallic: true,
            exclude_mode: false,
        },
    );
    let mid_b = color_math::srgb_to_oklch(
        blonde.get_pixel(16, 16)[0],
        blonde.get_pixel(16, 16)[1],
        blonde.get_pixel(16, 16)[2],
    );
    let line_b = color_math::srgb_to_oklch(
        blonde.get_pixel(16, 0)[0],
        blonde.get_pixel(16, 0)[1],
        blonde.get_pixel(16, 0)[2],
    );
    let hi_b = color_math::srgb_to_oklch(
        blonde.get_pixel(16, 30)[0],
        blonde.get_pixel(16, 30)[1],
        blonde.get_pixel(16, 30)[2],
    );
    assert!(
        mid_b.0 >= 0.78 && mid_b.1 >= 0.08,
        "black hair -> Blonde must lift visibly, got L={:.2} C={:.3}",
        mid_b.0,
        mid_b.1
    );
    assert!(
        line_b.0 < 0.25,
        "line art must stay dark, got L={:.2}",
        line_b.0
    );
    assert!(
        hi_b.0 < 0.96,
        "highlights must not blow out flat white, got L={:.2}",
        hi_b.0
    );

    let mut blue = img;
    recolor::apply_oklch_recolor(
        &mut blue,
        &full,
        &RecolorParams {
            target: RecolorTarget::Hair,
            preset: RecolorPreset::Blue,
            target_hex: "#3b82f6".to_string(),
            strength: 100,
            custom_uv_seed: None,
            preserve_metallic: true,
            exclude_mode: false,
        },
    );
    let mid_bl = color_math::srgb_to_oklch(
        blue.get_pixel(16, 16)[0],
        blue.get_pixel(16, 16)[1],
        blue.get_pixel(16, 16)[2],
    );
    assert!(
        mid_bl.1 >= 0.12 && blue.get_pixel(16, 16)[2] > blue.get_pixel(16, 16)[0],
        "black hair -> Blue must be vivid blue, got L={:.2} C={:.3}",
        mid_bl.0,
        mid_bl.1
    );
}

#[test]
fn outfit_recolor_skips_skin_and_head_while_applying_multi_target_with_hair() {
    let dir = TempDir::new().unwrap();
    // Create body LightMap (left half skin G=128 A=255, right half cloth G=64 A=128) + matching diffuse.
    let mut body_lm = RgbaImage::new(16, 16);
    let mut body_diff = RgbaImage::new(16, 16);
    for y in 0..16 {
        for x in 0..16 {
            if x < 8 {
                body_lm.put_pixel(x, y, Rgba([0, 128, 0, 255]));
                body_diff.put_pixel(x, y, Rgba([242, 200, 178, 255])); // skin tone
            } else {
                body_lm.put_pixel(x, y, Rgba([0, 64, 0, 128]));
                body_diff.put_pixel(x, y, Rgba([210, 60, 70, 255])); // red cloth
            }
        }
    }
    let mut head_lm = RgbaImage::new(16, 16);
    let mut head_diff = RgbaImage::new(16, 16);
    for y in 0..16 {
        for x in 0..16 {
            head_lm.put_pixel(x, y, Rgba([0, 64, 0, 255]));
            head_diff.put_pixel(x, y, Rgba([190, 90, 60, 255])); // brownish hair
        }
    }
    write_rgba8_dds(&dir.path().join("HeroBodyLightMap.dds"), &body_lm);
    write_rgba8_dds(&dir.path().join("HeroBodyDiffuse.dds"), &body_diff);
    write_rgba8_dds(&dir.path().join("HeroHeadLightMap.dds"), &head_lm);
    write_rgba8_dds(&dir.path().join("HeroHeadDiffuse.dds"), &head_diff);

    // Multi-target: Hair -> Blue AND Outfit -> Emerald in a single Apply!
    let mut p = default_params(GlossyPreset::None, false);
    p.recolor_layers = vec![
        RecolorParams {
            target: RecolorTarget::Hair,
            preset: RecolorPreset::Blue,
            target_hex: "#3b82f6".to_string(),
            strength: 100,
            custom_uv_seed: None,
            preserve_metallic: true,
            exclude_mode: false,
        },
        RecolorParams {
            target: RecolorTarget::Outfit,
            preset: RecolorPreset::Emerald,
            target_hex: "#10b981".to_string(),
            strength: 100,
            custom_uv_seed: None,
            preserve_metallic: true,
            exclude_mode: false,
        },
    ];
    let res = apply_glossy_skin(
        dir.path(),
        GameType::Gimi,
        &[
            "HeroBodyLightMap.dds".to_string(),
            "HeroHeadLightMap.dds".to_string(),
        ],
        &p,
        &FaceSyncContext::default(),
    )
    .unwrap();
    assert!(res.applied >= 2);

    let (_, b_dec) = decode_dds_to_image(&dir.path().join("HeroBodyDiffuse.dds")).unwrap();
    let b_out = b_dec.to_rgba8();
    // Left half (skin) MUST remain warm skin (R > G > B), untouched by Outfit Emerald!
    let skin_px = b_out.get_pixel(2, 8);
    assert!(
        skin_px[0] > skin_px[1] && skin_px[0] >= 220,
        "skin pixel must stay untouched by Outfit recolor, got {:?}",
        skin_px
    );
    // Right half (cloth) MUST shift toward Emerald (G > R).
    let cloth_px = b_out.get_pixel(12, 8);
    assert!(
        cloth_px[1] > cloth_px[0],
        "cloth pixel must shift toward Emerald, got {:?}",
        cloth_px
    );

    // Head/Hair sheet MUST shift toward Blue (B > R), NOT Emerald!
    let (_, h_dec) = decode_dds_to_image(&dir.path().join("HeroHeadDiffuse.dds")).unwrap();
    let h_out = h_dec.to_rgba8();
    let hair_px = h_out.get_pixel(8, 8);
    assert!(
        hair_px[2] > hair_px[0] && hair_px[2] > hair_px[1],
        "hair pixel must shift toward Blue, got {:?}",
        hair_px
    );
}

#[test]
fn multi_variant_upsert_delete_and_cycle_ini_keep_original_untouched() {
    let dir = TempDir::new().unwrap();
    let mut lm = RgbaImage::new(8, 8);
    let mut diff = RgbaImage::new(8, 8);
    for y in 0..8 {
        for x in 0..8 {
            lm.put_pixel(x, y, Rgba([0, 180, 0, 255]));
            diff.put_pixel(x, y, Rgba([242, 200, 178, 255]));
        }
    }
    let orig_lm = write_rgba8_dds(&dir.path().join("HeroBodyLightMap.dds"), &lm);
    let orig_diff = write_rgba8_dds(&dir.path().join("HeroBodyDiffuse.dds"), &diff);
    fs::write(
        dir.path().join("mod.ini"),
        "[ResourceHeroBodyLightMap]\nfilename = HeroBodyLightMap.dds\n[ResourceHeroBodyDiffuse]\nfilename = HeroBodyDiffuse.dds\n",
    )
    .unwrap();

    let mut p1 = default_params(GlossyPreset::Level3, false);
    p1.skin_tan_amount = 30;
    let r1 = variants::upsert_variant(
        dir.path(),
        GameType::Gimi,
        variants::StudioVariantUpsertInput {
            id: None,
            name: "Warm Glow".to_string(),
            glossy_params: p1,
            body_params: None,
            target_paths: vec!["HeroBodyLightMap.dds".to_string()],
            body_paths: Vec::new(),
        },
        &FaceSyncContext::default(),
    )
    .unwrap();
    assert_eq!(r1.manifest.variants.len(), 1);
    let v1_id = r1.manifest.variants[0].id.clone();

    let mut p2 = default_params(GlossyPreset::Level5, false);
    p2.skin_tan_amount = 75;
    let r2 = variants::upsert_variant(
        dir.path(),
        GameType::Gimi,
        variants::StudioVariantUpsertInput {
            id: None,
            name: "Bronze Tan".to_string(),
            glossy_params: p2,
            body_params: None,
            target_paths: vec!["HeroBodyLightMap.dds".to_string()],
            body_paths: Vec::new(),
        },
        &FaceSyncContext::default(),
    )
    .unwrap();
    assert_eq!(r2.manifest.variants.len(), 2);

    // Original mod files MUST remain byte-identical!
    assert_eq!(
        fs::read(dir.path().join("HeroBodyLightMap.dds")).unwrap(),
        orig_lm
    );
    assert_eq!(
        fs::read(dir.path().join("HeroBodyDiffuse.dds")).unwrap(),
        orig_diff
    );

    // Generated sidecar cycles 0,1,2 with both key and back!
    let ini = fs::read_to_string(dir.path().join(variant_ini::GLOSSY_VARIANT_INI)).unwrap();
    assert!(ini.contains("global persist $emmm_variant = 1"));
    assert!(ini.contains("$emmm_variant = 0,1,2"));
    assert!(ini.contains("key = ctrl alt v"));
    assert!(ini.contains("back = ctrl alt shift v"));

    // Updating hotkeys refreshes the INI cleanly.
    let rh = variants::set_variant_hotkeys(dir.path(), "f8", "shift f8").unwrap();
    assert_eq!(rh.manifest.cycle_key, "f8");
    let ini2 = fs::read_to_string(dir.path().join(variant_ini::GLOSSY_VARIANT_INI)).unwrap();
    assert!(ini2.contains("key = f8"));
    assert!(ini2.contains("back = shift f8"));

    // Deleting v1 leaves v2 only and cycles 0,1.
    let rd = variants::delete_variant(dir.path(), &v1_id).unwrap();
    assert_eq!(rd.manifest.variants.len(), 1);
    let ini3 = fs::read_to_string(dir.path().join(variant_ini::GLOSSY_VARIANT_INI)).unwrap();
    assert!(ini3.contains("$emmm_variant = 0,1"));
}

#[test]
fn bright_hair_shading_metal_guard_eye_guard_and_exclude_shield() {
    // 1. Bright White hair preserves clear root-to-highlight shading contrast.
    let mut white_hair = RgbaImage::new(16, 16);
    for y in 0..16 {
        for x in 0..16 {
            let v = if x < 8 { 55 } else { 215 };
            white_hair.put_pixel(
                x,
                y,
                Rgba([v, v.saturating_sub(15), v.saturating_sub(20), 255]),
            );
        }
    }
    let full_mask = vec![255_u8; 16 * 16];
    recolor::apply_oklch_recolor(
        &mut white_hair,
        &full_mask,
        &RecolorParams {
            target: RecolorTarget::Hair,
            preset: RecolorPreset::White,
            target_hex: "#f1f5f9".to_string(),
            strength: 100,
            custom_uv_seed: None,
            preserve_metallic: true,
            exclude_mode: false,
        },
    );
    let dark_l = color_math::srgb_to_oklch(
        white_hair.get_pixel(2, 8)[0],
        white_hair.get_pixel(2, 8)[1],
        white_hair.get_pixel(2, 8)[2],
    )
    .0;
    let hi_l = color_math::srgb_to_oklch(
        white_hair.get_pixel(12, 8)[0],
        white_hair.get_pixel(12, 8)[1],
        white_hair.get_pixel(12, 8)[2],
    )
    .0;
    assert!(
        hi_l - dark_l >= 0.30,
        "White hair must preserve shadow contrast, got dark={dark_l:.2} hi={hi_l:.2}"
    );

    // 2. Outfit metallic guard leaves gold trim (`LightMap.R = 240`) untouched while dyeing cloth.
    let dir = TempDir::new().unwrap();
    let mut lm = RgbaImage::new(16, 16);
    let mut diff = RgbaImage::new(16, 16);
    for y in 0..16 {
        for x in 0..16 {
            if x < 4 {
                lm.put_pixel(x, y, Rgba([240, 64, 180, 255])); // gold metal trim
                diff.put_pixel(x, y, Rgba([230, 190, 70, 255]));
            } else {
                lm.put_pixel(x, y, Rgba([0, 64, 0, 128])); // red cloth
                diff.put_pixel(x, y, Rgba([210, 60, 70, 255]));
            }
        }
    }
    write_rgba8_dds(&dir.path().join("UnitBodyLightMap.dds"), &lm);
    write_rgba8_dds(&dir.path().join("UnitBodyDiffuse.dds"), &diff);

    // 3. Head sheet eye/flat-mat minority bucket (`R=0, G=12, B=0, A=255`) stays untouched by Hair recolor.
    let mut h_lm = RgbaImage::new(16, 16);
    let mut h_diff = RgbaImage::new(16, 16);
    for y in 0..16 {
        for x in 0..16 {
            if x < 2 && y < 4 {
                h_lm.put_pixel(x, y, Rgba([0, 12, 0, 255])); // embedded eye island (<12%)
                h_diff.put_pixel(x, y, Rgba([160, 95, 50, 255])); // brown eye
            } else {
                h_lm.put_pixel(x, y, Rgba([0, 64, 0, 255])); // hair
                h_diff.put_pixel(x, y, Rgba([160, 95, 50, 255])); // matching brown hair
            }
        }
    }
    write_rgba8_dds(&dir.path().join("UnitHeadLightMap.dds"), &h_lm);
    write_rgba8_dds(&dir.path().join("UnitHeadDiffuse.dds"), &h_diff);

    let mut p = default_params(GlossyPreset::None, false);
    p.recolor_layers = vec![
        RecolorParams {
            target: RecolorTarget::Outfit,
            preset: RecolorPreset::Blue,
            target_hex: "#3b82f6".to_string(),
            strength: 100,
            custom_uv_seed: None,
            preserve_metallic: true,
            exclude_mode: false,
        },
        RecolorParams {
            target: RecolorTarget::Hair,
            preset: RecolorPreset::Blue,
            target_hex: "#3b82f6".to_string(),
            strength: 100,
            custom_uv_seed: None,
            preserve_metallic: true,
            exclude_mode: false,
        },
    ];
    apply_glossy_skin(
        dir.path(),
        GameType::Gimi,
        &[
            "UnitBodyLightMap.dds".to_string(),
            "UnitHeadLightMap.dds".to_string(),
        ],
        &p,
        &FaceSyncContext::default(),
    )
    .unwrap();

    let (_, b_out) = decode_dds_to_image(&dir.path().join("UnitBodyDiffuse.dds")).unwrap();
    let b_rgba = b_out.to_rgba8();
    let gold_px = b_rgba.get_pixel(1, 8);
    assert!(
        gold_px[0] > gold_px[2] && gold_px[0] >= 200,
        "Gold metal trim must stay protected, got {:?}",
        gold_px
    );
    let cloth_px = b_rgba.get_pixel(10, 8);
    assert!(
        cloth_px[2] > cloth_px[0],
        "Cloth must shift to Blue, got {:?}",
        cloth_px
    );

    let (_, h_out) = decode_dds_to_image(&dir.path().join("UnitHeadDiffuse.dds")).unwrap();
    let h_rgba = h_out.to_rgba8();
    let eye_px = h_rgba.get_pixel(0, 1);
    assert!(
        eye_px[0] > eye_px[2],
        "Embedded brown eye island must stay untouched by Hair recolor, got {:?}",
        eye_px
    );
    let hair_px = h_rgba.get_pixel(10, 8);
    assert!(
        hair_px[2] > hair_px[0],
        "Brown hair must shift to Blue, got {:?}",
        hair_px
    );
}
