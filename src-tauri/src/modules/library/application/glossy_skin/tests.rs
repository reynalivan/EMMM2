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
        skin_highlight_intensity: None,
        skin_highlight_tone: SkinHighlightTone::Auto,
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
        stocking_target: StockingTargetMode::Auto,
        variant_mode: false,
        variant_hotkey: None,
    }
}

#[test]
fn unsupported_game_type_returns_not_supported() {
    let dir = TempDir::new().unwrap();
    let plan =
        preview_glossy_skin(dir.path(), GameType::Wwmi, &FaceSyncContext::default()).unwrap();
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
            skin_highlight_intensity: None,
            skin_highlight_tone: SkinHighlightTone::Auto,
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
            stocking_target: StockingTargetMode::Auto,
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
            skin_highlight_intensity: None,
            skin_highlight_tone: SkinHighlightTone::Auto,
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
            stocking_target: StockingTargetMode::Auto,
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
        skin_highlight_intensity: None,
        skin_highlight_tone: SkinHighlightTone::Auto,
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
        stocking_target: StockingTargetMode::Auto,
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
        skin_highlight_intensity: None,
        skin_highlight_tone: SkinHighlightTone::Auto,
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
        stocking_target: StockingTargetMode::Auto,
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
            ..RecolorParams::default()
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
            ..RecolorParams::default()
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
            ..RecolorParams::default()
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
    assert!(
        !plan.has_unmatched_normal_map,
        "mods without any NormalMap on disk must not spam unmatched normal warnings"
    );

    // Adding an unrelated NormalMap (>=32x32 so it is not treated as a tiny 4x4 LUT) that cannot
    // pair with `HeroBodyLightMap.dds` triggers the warning.
    let nm_img = RgbaImage::from_pixel(32, 32, Rgba([128, 128, 255, 255]));
    write_rgba8_dds(&dir.path().join("OtherAccessoryNormalMap.dds"), &nm_img);
    crate::modules::library::application::mod_profile::invalidate_mod_profile_cache(Some(
        dir.path(),
    ));
    let plan2 =
        preview_glossy_skin(dir.path(), GameType::Zzmi, &FaceSyncContext::default()).unwrap();
    assert!(plan2.has_unmatched_normal_map);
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
        ..RecolorParams::default()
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
            ..RecolorParams::default()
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
            ..RecolorParams::default()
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
            ..RecolorParams::default()
        },
        RecolorParams {
            target: RecolorTarget::Outfit,
            preset: RecolorPreset::Emerald,
            target_hex: "#10b981".to_string(),
            strength: 100,
            custom_uv_seed: None,
            preserve_metallic: true,
            exclude_mode: false,
            ..RecolorParams::default()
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
            ..RecolorParams::default()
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
            ..RecolorParams::default()
        },
        RecolorParams {
            target: RecolorTarget::Hair,
            preset: RecolorPreset::Blue,
            target_hex: "#3b82f6".to_string(),
            strength: 100,
            custom_uv_seed: None,
            preserve_metallic: true,
            exclude_mode: false,
            ..RecolorParams::default()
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

#[test]
fn wet_cool_blue_sheer_damp_never_wraps_to_green_and_bc5_normal_reconstructs_z() {
    let mut diff = RgbaImage::from_pixel(16, 16, Rgba([165, 195, 245, 255]));
    let cloth_mask = vec![255_u8; 16 * 16];
    let wet = WetFxParams {
        preset: WetPreset::Soaked,
        density: 90,
        streak: 60,
        wet_clothes: true,
        sheer_damp: 30,
    };
    wet_fx::apply_wet_clothes_diffuse(&mut diff, &cloth_mask, &wet);
    for px in diff.pixels() {
        assert!(
            px[1] <= px[2].saturating_add(8),
            "Cool blue damp cloth must NEVER hue-wrap into green! got {:?}",
            px
        );
    }

    // Simulate BC5 2-channel XY normal map decoded with B = 0.
    let mut bc5_nm = RgbaImage::from_pixel(32, 32, Rgba([128, 128, 0, 255]));
    let skin_mask = vec![255_u8; 32 * 32];
    wet_fx::apply_wet_normal_map(&mut bc5_nm, &skin_mask, &wet);
    let mut perturbed = 0_usize;
    for px in bc5_nm.pixels() {
        if px[2] > 0 {
            perturbed += 1;
            assert!(
                px[2] >= 175,
                "BC5 normal Z must reconstruct unit hemisphere (>=175, vs broken 134), got {:?}",
                px
            );
        }
    }
    assert!(perturbed > 0, "Expected at least some wet droplet pixels");
}

#[test]
fn stocking_dark_nylon_composes_cleanly_after_recolor_with_no_chroma_spike() {
    let mut diff = RgbaImage::from_pixel(16, 16, Rgba([180, 185, 210, 255]));
    let cloth_mask = vec![255_u8; 16 * 16];
    outfit_finish::apply_outfit_finish_diffuse(
        &mut diff,
        &cloth_mask,
        OutfitFinishPreset::StockingSheen,
        Some("#1a161c"),
        75,
    );
    let px = diff.get_pixel(8, 8);
    let spread = px[0].max(px[1]).max(px[2]) - px[0].min(px[1]).min(px[2]);
    assert!(
        px[0] < 110 && spread <= 24,
        "Dark sheer nylon on cool fabric must stay neutral dark, got {:?} (spread={})",
        px,
        spread
    );
}

#[test]
fn headless_parent_folder_is_not_misclassified_as_hair() {
    assert!(!processor::is_hair_texture_name(
        "01_headless/burnicebodydiffuse.dds",
        GameType::Zzmi
    ));
    assert!(!processor::is_hair_texture_name(
        "noheadband/clorindebodylightmap.dds",
        GameType::Gimi
    ));
    assert!(processor::is_hair_texture_name(
        "0default/chioriheadlightmap.dds",
        GameType::Gimi
    ));
    assert!(processor::is_hair_texture_name(
        "burnicehairdiffuse.dds",
        GameType::Zzmi
    ));
    // SRMI & ZZMI use `*HeadADiffuse` for the character's FACE, never Hair!
    assert!(!processor::is_hair_texture_name(
        "0default/kafkaheadadiffuse.dds",
        GameType::Srmi
    ));
    assert!(!processor::is_hair_texture_name(
        "anbyheadadiffuse.dds",
        GameType::Zzmi
    ));
    assert!(processor::is_hair_texture_name(
        "blackswanhairadiffuse.dds",
        GameType::Srmi
    ));
    assert!(processor::is_hair_texture_name(
        "janehairadiffuse.dds",
        GameType::Zzmi
    ));
}

#[test]
fn srmi_lightmap_ao_r255_supports_skin_mask_hair_recolor_and_b_metal_guard() {
    let dir = TempDir::new().unwrap();
    let size = 64_u32;
    let mut lm = RgbaImage::new(size, size);
    let mut diff = RgbaImage::new(size, size);
    // Real HSR LightMap layout: R=255 (lit AO), G=100 (matte threshold), B=10 (matte) vs B=250 (gold metal).
    for y in 0..size {
        for x in 0..size {
            if x < 24 {
                // Lit bare skin (R=255 AO, G=99, B=12, A=32)
                lm.put_pixel(x, y, Rgba([255, 99, 12, 32]));
                diff.put_pixel(x, y, Rgba([238, 200, 178, 255]));
            } else if x < 52 {
                // Lit purple cloth (R=255 AO, G=98, B=15, A=175)
                lm.put_pixel(x, y, Rgba([255, 98, 15, 175]));
                diff.put_pixel(x, y, Rgba([130, 108, 198, 255]));
            } else {
                // Metallic gold buckle (R=255 AO, G=160, B=245, A=220)
                lm.put_pixel(x, y, Rgba([255, 160, 245, 220]));
                diff.put_pixel(x, y, Rgba([220, 185, 95, 255]));
            }
        }
    }
    let (mask, cov) = skin_mask::compute_skin_mask(
        GameType::Srmi,
        GlossyTargetKind::SrmiLightMap,
        &lm,
        Some(&diff),
    );
    assert!(
        cov >= 25.0 && mask[32 * size as usize + 12] > 200 && mask[32 * size as usize + 38] < 32,
        "SRMI skin_mask must detect R=255 lit skin (cov={cov:.1}%), reject cloth"
    );

    write_rgba8_dds(&dir.path().join("BlackSwanBodyALightMap.dds"), &lm);
    write_rgba8_dds(&dir.path().join("BlackSwanBodyADiffuse.dds"), &diff);
    let mut params = default_params(GlossyPreset::None, false);
    params.recolor = RecolorParams {
        target: RecolorTarget::Outfit,
        preset: RecolorPreset::Red,
        target_hex: "#dc2626".to_string(),
        strength: 95,
        preserve_metallic: true,
        ..RecolorParams::default()
    };
    let previews = preview_transformed_lightmaps(
        dir.path(),
        GameType::Srmi,
        &["BlackSwanBodyALightMap.dds".to_string()],
        &params,
        &FaceSyncContext::default(),
    )
    .unwrap();
    let out_url = previews
        .get("BlackSwanBodyADiffuse.dds")
        .expect("outfit preview");
    let b64 = out_url.strip_prefix("data:image/png;base64,").unwrap();
    let raw = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, b64).unwrap();
    let out = image::load_from_memory(&raw).unwrap().to_rgba8();
    let cloth_px = out.get_pixel(38, 32);
    let metal_px = out.get_pixel(58, 32);
    let skin_px = out.get_pixel(12, 32);
    assert!(
        cloth_px[0] > cloth_px[2] + 50,
        "SRMI R=255 lit cloth must recolor red, got {:?}",
        cloth_px
    );
    assert!(
        (metal_px[1] as i16 - 185).abs() < 35,
        "SRMI B=245 metallic buckle must stay preserved gold, got {:?}",
        metal_px
    );
    assert!(
        (skin_px[0] as i16 - 238).abs() < 15 && (skin_px[1] as i16 - 200).abs() < 15,
        "SRMI skin must stay untouched by Outfit recolor, got {:?}",
        skin_px
    );
}

#[test]
fn efmi_srgb_albedo_supports_skin_recolor_stocking_and_wet_glints() {
    let dir = TempDir::new().unwrap();
    let tex_dir = dir.path().join("Textures");
    fs::create_dir_all(&tex_dir).unwrap();
    let mut img = RgbaImage::new(128, 128);
    for y in 0..128 {
        for x in 0..128 {
            if x < 64 {
                img.put_pixel(x, y, Rgba([238, 200, 178, 255])); // skin half
            } else {
                img.put_pixel(x, y, Rgba([60, 95, 190, 255])); // blue cloth half
            }
        }
    }
    let albedo_path = tex_dir.join("Components-0 t=a265ced0.dds");
    let (enc, _) = processor::encode_dds_srgb(&img, false);
    fs::write(&albedo_path, enc.unwrap()).unwrap();
    // Shared Endfield face SDF (9750205d) must be excluded!
    let sdf_path = tex_dir.join("Components-2 t=9750205d.dds");
    let (sdf_enc, _) = processor::encode_dds_srgb(&img, false);
    fs::write(&sdf_path, sdf_enc.unwrap()).unwrap();

    let plan =
        preview_glossy_skin(dir.path(), GameType::Efmi, &FaceSyncContext::default()).unwrap();
    assert!(plan.supported, "EFMI must be supported in Material Studio");
    assert_eq!(
        plan.entries.len(),
        1,
        "EFMI must include albedo and exclude 9750205d SDF"
    );
    assert_eq!(plan.entries[0].target_kind, GlossyTargetKind::BodyDiffuse);

    let mut params = default_params(GlossyPreset::None, false);
    params.skin_tan_amount = 55;
    params.stocking_sheer = 60;
    params.stocking_tint_hex = Some("#1a161c".to_string());
    params.wet_fx = WetFxParams {
        preset: WetPreset::Sweaty,
        density: 70,
        streak: 40,
        wet_clothes: true,
        sheer_damp: 15,
    };
    let previews = preview_transformed_lightmaps(
        dir.path(),
        GameType::Efmi,
        &[plan.entries[0].rel_path.clone()],
        &params,
        &FaceSyncContext::default(),
    )
    .unwrap();
    assert!(
        previews.contains_key(&plan.entries[0].rel_path),
        "EFMI preview must return transformed albedo PNG"
    );
}

#[test]
fn hair_recolor_never_modifies_embedded_eye_iris_on_zzmi_and_diffuse_only_sheets() {
    let dir = TempDir::new().unwrap();
    let size = 64_u32;

    // 1. ZZMI Hair sheet (MaterialMap + Diffuse) containing brown hair + embedded brown iris
    //    inside a sclera + dark pupil UV island (separated by UV gutter).
    let zz_mat = RgbaImage::from_pixel(size, size, Rgba([0, 20, 80, 255]));
    let mut zz_diff = RgbaImage::from_pixel(size, size, Rgba([0, 0, 0, 255]));
    // Large brown hair region on right half (x=24..60, y=4..60)
    for y in 4..60 {
        for x in 24..60 {
            zz_diff.put_pixel(x, y, Rgba([165, 95, 52, 255]));
        }
    }
    // Compact embedded eye island on top-left (x=4..16, y=4..16): sclera + amber/brown iris + dark pupil
    for y in 4..16 {
        for x in 4..16 {
            let px = if (8..=11).contains(&x) && (8..=11).contains(&y) {
                Rgba([22, 18, 20, 255]) // dark pupil
            } else if (6..=13).contains(&x) && (6..=13).contains(&y) {
                Rgba([165, 95, 52, 255]) // iris matching brown hair RGB!
            } else {
                Rgba([242, 242, 244, 255]) // sclera white
            };
            zz_diff.put_pixel(x, y, px);
        }
    }
    write_rgba8_dds(&dir.path().join("HeroHairMaterialMap.dds"), &zz_mat);
    write_rgba8_dds(&dir.path().join("HeroHairDiffuse.dds"), &zz_diff);

    // 2. Standalone HeadDiffuse (diffuse-only) with an iris-only disk (pupil + catchlight + crimson iris).
    let mut solo_diff = RgbaImage::from_pixel(size, size, Rgba([0, 0, 0, 255]));
    for y in 4..60 {
        for x in 24..60 {
            solo_diff.put_pixel(x, y, Rgba([190, 62, 68, 255])); // crimson hair
        }
    }
    for y in 6..16 {
        for x in 6..16 {
            let px = if (9..=11).contains(&x) && (9..=11).contains(&y) {
                Rgba([18, 16, 20, 255]) // pupil
            } else if x == 8 && y == 8 {
                Rgba([252, 252, 252, 255]) // eye catchlight
            } else {
                Rgba([190, 62, 68, 255]) // crimson iris matching hair RGB!
            };
            solo_diff.put_pixel(x, y, px);
        }
    }
    write_rgba8_dds(&dir.path().join("SoloHeadDiffuse.dds"), &solo_diff);

    let mut params = default_params(GlossyPreset::None, false);
    params.recolor = RecolorParams {
        target: RecolorTarget::Hair,
        preset: RecolorPreset::Blue,
        target_hex: "#2563eb".to_string(),
        strength: 100,
        ..RecolorParams::default()
    };

    // On ZZMI, `*HeadDiffuse` is Face (must stay 100% untouched during Hair Recolor!),
    // while `*HairMaterialMap`/`*HairDiffuse` IS Hair (hair turns Blue, embedded iris stays untouched).
    apply_glossy_skin(
        dir.path(),
        GameType::Zzmi,
        &[
            "HeroHairMaterialMap.dds".to_string(),
            "SoloHeadDiffuse.dds".to_string(),
        ],
        &params,
        &FaceSyncContext::default(),
    )
    .unwrap();

    // Verify ZZMI Hair turned Blue while embedded brown iris stayed warm brown (unmodified)!
    let (_, zz_after_img) = decode_dds_to_image(&dir.path().join("HeroHairDiffuse.dds")).unwrap();
    let zz_after = zz_after_img.to_rgba8();
    let zz_hair = zz_after.get_pixel(42, 32).0;
    let zz_iris = zz_after.get_pixel(7, 10).0;
    assert!(
        zz_hair[2] > zz_hair[0],
        "ZZMI hair must turn Blue, got {zz_hair:?}"
    );
    assert!(
        zz_iris[0] > 140 && zz_iris[0] > zz_iris[2] + 60,
        "ZZMI embedded iris must NEVER turn blue during Hair Recolor! got {zz_iris:?}"
    );

    // Verify ZZMI left SoloHeadDiffuse (Face) 100% untouched!
    let (_, zz_solo_img) = decode_dds_to_image(&dir.path().join("SoloHeadDiffuse.dds")).unwrap();
    let zz_solo_px = zz_solo_img.to_rgba8().get_pixel(42, 32).0;
    assert!(
        zz_solo_px[0] > 170 && zz_solo_px[2] < 90,
        "ZZMI *HeadDiffuse (Face) must stay 100% untouched during Hair Recolor, got {zz_solo_px:?}"
    );

    // On GIMI, standalone `*HeadDiffuse` IS Hair — verify hair turns Blue while iris-only disk stays crimson!
    apply_glossy_skin(
        dir.path(),
        GameType::Gimi,
        &["SoloHeadDiffuse.dds".to_string()],
        &params,
        &FaceSyncContext::default(),
    )
    .unwrap();
    let (_, solo_after_img) = decode_dds_to_image(&dir.path().join("SoloHeadDiffuse.dds")).unwrap();
    let solo_after = solo_after_img.to_rgba8();
    let solo_hair = solo_after.get_pixel(42, 32).0;
    let solo_iris = solo_after.get_pixel(7, 11).0;
    assert!(
        solo_hair[2] > solo_hair[0],
        "GIMI HeadDiffuse hair must turn Blue, got {solo_hair:?}"
    );
    assert!(
        solo_iris[0] > 155 && solo_iris[0] > solo_iris[2] + 70,
        "GIMI HeadDiffuse embedded iris disk must NEVER turn blue during Hair Recolor! got {solo_iris:?}"
    );
}

#[test]
fn hairflow_5point_tonal_ramp_ombre_accessory_guard_sheen_and_palette_extract() {
    // 1. Multi-stop anime tonal ramp + Ombre root-to-tip dip-dye across a vertical hair strip.
    let mut strip = RgbaImage::new(32, 64);
    for y in 0..64 {
        for x in 0..32 {
            // Varying strand luminance across X (shadow on left, highlight on right)
            let v = (48 + x * 5).min(235) as u8;
            strip.put_pixel(
                x,
                y,
                Rgba([v, v.saturating_sub(8), v.saturating_sub(12), 255]),
            );
        }
    }
    let full_mask = vec![255_u8; 32 * 64];
    recolor::apply_oklch_recolor(
        &mut strip,
        &full_mask,
        &RecolorParams {
            target: RecolorTarget::Hair,
            preset: RecolorPreset::Sunset,
            target_hex: "#ec7a48".to_string(),
            strength: 100,
            tip_hex: Some("#2563eb".to_string()),
            gradient_start: 45,
            gradient_fade: 30,
            gradient_mix: 95,
            strand_contrast: 20,
            ..RecolorParams::default()
        },
    );
    let top_px = strip.get_pixel(16, 6);
    let bot_px = strip.get_pixel(16, 58);
    assert!(
        top_px[0] > top_px[2] + 35,
        "Top root of Sunset ombre hair must stay warm orange, got {:?}",
        top_px
    );
    assert!(
        bot_px[2] > bot_px[0] + 30,
        "Bottom tip of dip-dye ombre hair must shift toward blue tip_hex, got {:?}",
        bot_px
    );

    // 2. Auto-Exclude Hair Accessories + Hair LightMap Sheen on a shared Head atlas.
    let dir = TempDir::new().unwrap();
    let mut h_lm = RgbaImage::new(32, 32);
    let mut h_diff = RgbaImage::new(32, 32);
    for y in 0..32 {
        for x in 0..32 {
            if x < 6 && y < 12 {
                // Minority red ribbon accessory on distinct Material-ID alpha bucket (A=32)
                h_lm.put_pixel(x, y, Rgba([20, 64, 20, 32]));
                h_diff.put_pixel(x, y, Rgba([215, 42, 48, 255]));
            } else {
                // Dominant textured brown hair strands on Material-ID alpha bucket (A=255)
                let wave = if (x + y) % 2 == 0 { 16 } else { 0 };
                h_lm.put_pixel(x, y, Rgba([24, 64, 24, 255]));
                h_diff.put_pixel(x, y, Rgba([130 + wave, 86 + wave, 58 + wave, 255]));
            }
        }
    }
    write_rgba8_dds(&dir.path().join("HeroHeadLightMap.dds"), &h_lm);
    write_rgba8_dds(&dir.path().join("HeroHeadDiffuse.dds"), &h_diff);

    let mut params = default_params(GlossyPreset::None, false);
    params.recolor_layers = vec![RecolorParams {
        target: RecolorTarget::Hair,
        preset: RecolorPreset::Midnight,
        target_hex: "#223056".to_string(),
        strength: 100,
        hair_sheen: HairSheenPreset::Silk,
        exclude_hair_accessories: true,
        ..RecolorParams::default()
    }];
    apply_glossy_skin(
        dir.path(),
        GameType::Gimi,
        &["HeroHeadLightMap.dds".to_string()],
        &params,
        &FaceSyncContext::default(),
    )
    .unwrap();

    let (_, out_diff) = decode_dds_to_image(&dir.path().join("HeroHeadDiffuse.dds")).unwrap();
    let d_rgba = out_diff.to_rgba8();
    let ribbon_px = d_rgba.get_pixel(2, 5);
    assert!(
        ribbon_px[0] > ribbon_px[2] + 80,
        "Auto-exclude hair accessory guard must keep red ribbon red, got {:?}",
        ribbon_px
    );
    let hair_px = d_rgba.get_pixel(20, 20);
    assert!(
        hair_px[2] > hair_px[0],
        "Dominant hair strands must shift to Midnight blue, got {:?}",
        hair_px
    );

    let (_, out_lm) = decode_dds_to_image(&dir.path().join("HeroHeadLightMap.dds")).unwrap();
    let lm_rgba = out_lm.to_rgba8();
    let lm_px = lm_rgba.get_pixel(20, 20);
    assert!(
        lm_px[0] > 90 && lm_px[2] > 60 && lm_px[1] >= 56 && lm_px[1] <= 72,
        "Hair Silk sheen must boost LightMap R/B while preserving G AO, got {:?}",
        lm_px
    );

    // 3. Reference-Image Hair Palette Extractor (synthetic pink-to-violet ombre hair card).
    let mut ref_img = RgbaImage::new(32, 32);
    for y in 0..32 {
        for x in 0..32 {
            let px = if y < 4 {
                Rgba([255, 244, 232, 255]) // bright highlight
            } else if y < 8 {
                Rgba([96, 36, 68, 255]) // deep plum shadow
            } else if y < 24 {
                Rgba([244, 152, 188, 255]) // sakura pink base
            } else {
                Rgba([72, 128, 236, 255]) // vibrant blue ombre tip
            };
            ref_img.put_pixel(x, y, px);
        }
    }
    let extracted = extract_hair_palette_from_rgba(&ref_img).expect("extract palette");
    assert!(extracted.base_hex.starts_with('#') && extracted.base_hex.len() == 7);
    assert!(extracted.shadow_hex.starts_with('#') && extracted.shadow_hex.len() == 7);
    assert!(extracted.highlight_hex.starts_with('#') && extracted.highlight_hex.len() == 7);
    assert!(extracted.tip_hex.starts_with('#') && extracted.tip_hex.len() == 7);
    assert!(
        extracted.suggested_gradient_mix >= 35,
        "Distinct blue bottom tip must suggest ombre gradient_mix >= 35, got {}",
        extracted.suggested_gradient_mix
    );
    assert_ne!(extracted.base_hex, extracted.tip_hex);
    assert!(extracted.sampled_pixels >= 500);
}

#[test]
fn all_20_builtin_recolor_presets_produce_distinct_tonal_outputs() {
    use std::collections::HashSet;

    let presets = [
        RecolorPreset::Ink,
        RecolorPreset::Silver,
        RecolorPreset::Sakura,
        RecolorPreset::Violet,
        RecolorPreset::Chestnut,
        RecolorPreset::Honey,
        RecolorPreset::Ocean,
        RecolorPreset::Lavender,
        RecolorPreset::Crimson,
        RecolorPreset::Midnight,
        RecolorPreset::Emerald,
        RecolorPreset::Platinum,
        RecolorPreset::Copper,
        RecolorPreset::Mint,
        RecolorPreset::RoseGold,
        RecolorPreset::AshGray,
        RecolorPreset::Sunset,
        RecolorPreset::Frost,
        RecolorPreset::Burgundy,
        RecolorPreset::Matcha,
    ];
    let mut base = RgbaImage::new(16, 32);
    for y in 0..32 {
        let v = (40 + y * 6).min(245) as u8;
        for x in 0..16 {
            base.put_pixel(x, y, Rgba([v, v, v, 255]));
        }
    }
    let full_mask = vec![255_u8; 16 * 32];
    let mut unique_mid = HashSet::new();
    for preset in presets {
        let mut img = base.clone();
        recolor::apply_oklch_recolor(
            &mut img,
            &full_mask,
            &RecolorParams {
                target: RecolorTarget::Hair,
                preset,
                strength: 100,
                ..RecolorParams::default()
            },
        );
        let mid = img.get_pixel(8, 14);
        let hi = img.get_pixel(8, 30);
        unique_mid.insert((mid[0], mid[1], mid[2]));
        if preset == RecolorPreset::Ink {
            assert!(
                mid[0] < 90 && hi[0] > hi[2],
                "Ink must stay dark in midtone and carry warm gold highlight, got mid={mid:?} hi={hi:?}"
            );
        }
    }
    assert_eq!(
        unique_mid.len(),
        20,
        "All 20 built-in presets must produce 20 unique tonal midtones"
    );
}

#[test]
fn hair_recolor_prevents_opposite_hue_flip_across_dark_white_saturated_and_white_gutter_hairs() {
    let mk_ramp = |lo: [u8; 3], mid: [u8; 3], hi: [u8; 3]| -> RgbaImage {
        let mut img = RgbaImage::new(32, 32);
        for y in 0..32 {
            let rgb = if y < 8 {
                lo
            } else if y < 24 {
                mid
            } else {
                hi
            };
            for x in 0..32 {
                img.put_pixel(x, y, Rgba([rgb[0], rgb[1], rgb[2], 255]));
            }
        }
        img
    };
    let full_mask = vec![255_u8; 32 * 32];

    // 1. White/Silver hair (Anby/Robin archetype) + Ink at default 85% must stay dark Ink, NEVER khaki/blonde!
    let mut white_to_ink = mk_ramp([185, 190, 210], [220, 224, 236], [244, 246, 250]);
    recolor::apply_oklch_recolor(
        &mut white_to_ink,
        &full_mask,
        &RecolorParams {
            target: RecolorTarget::Hair,
            preset: RecolorPreset::Ink,
            strength: 85,
            ..RecolorParams::default()
        },
    );
    let ink_hi = white_to_ink.get_pixel(16, 28);
    let (ink_l, ink_c, _) = color_math::srgb_to_oklch(ink_hi[0], ink_hi[1], ink_hi[2]);
    assert!(
        ink_l < 0.48 && ink_c < 0.035,
        "White hair -> Ink highlight must stay dark neutral ink, got {ink_hi:?} (L={ink_l:.2}, C={ink_c:.3})"
    );

    // 2. White hair + Crimson at 85% must stay deep vivid red, NEVER washed-out baby pink!
    let mut white_to_crimson = mk_ramp([185, 190, 210], [220, 224, 236], [244, 246, 250]);
    recolor::apply_oklch_recolor(
        &mut white_to_crimson,
        &full_mask,
        &RecolorParams {
            target: RecolorTarget::Hair,
            preset: RecolorPreset::Crimson,
            strength: 85,
            ..RecolorParams::default()
        },
    );
    let cr_mid = white_to_crimson.get_pixel(16, 16);
    let cr_hi = white_to_crimson.get_pixel(16, 28);
    assert!(
        cr_mid[0] > cr_mid[1] + 75 && cr_hi[0] > cr_hi[1] + 55,
        "White hair -> Crimson must stay deep crimson red, got mid={cr_mid:?} hi={cr_hi:?}"
    );

    // 3. Vibrant Green hair + Sakura (opposite hue!) at default 85% must stay pink, NEVER muddy yellow/olive!
    let mut green_to_sakura = mk_ramp([24, 120, 52], [45, 185, 85], [110, 225, 130]);
    recolor::apply_oklch_recolor(
        &mut green_to_sakura,
        &full_mask,
        &RecolorParams {
            target: RecolorTarget::Hair,
            preset: RecolorPreset::Sakura,
            strength: 85,
            ..RecolorParams::default()
        },
    );
    let sk_mid = green_to_sakura.get_pixel(16, 16);
    let sk_hi = green_to_sakura.get_pixel(16, 28);
    assert!(
        sk_mid[0] > sk_mid[1] + 45 && sk_hi[0] > sk_hi[1] + 20,
        "Green hair -> Sakura must stay true pink (zero green/olive flip), got mid={sk_mid:?} hi={sk_hi:?}"
    );

    // 4. Vibrant Red hair + Mint & Silver at 85% must neutralize red completely!
    let mut red_to_mint = mk_ramp([140, 20, 30], [210, 35, 45], [240, 85, 95]);
    recolor::apply_oklch_recolor(
        &mut red_to_mint,
        &full_mask,
        &RecolorParams {
            target: RecolorTarget::Hair,
            preset: RecolorPreset::Mint,
            strength: 85,
            ..RecolorParams::default()
        },
    );
    let mt = red_to_mint.get_pixel(16, 16);
    assert!(
        mt[1] > mt[0] + 50 && mt[2] > mt[0] + 45,
        "Red hair -> Mint must stay clean mint-teal, got {mt:?}"
    );

    let mut red_to_silver = mk_ramp([140, 20, 30], [210, 35, 45], [240, 85, 95]);
    recolor::apply_oklch_recolor(
        &mut red_to_silver,
        &full_mask,
        &RecolorParams {
            target: RecolorTarget::Hair,
            preset: RecolorPreset::Silver,
            strength: 85,
            ..RecolorParams::default()
        },
    );
    let sv = red_to_silver.get_pixel(16, 16);
    let (_, sv_c, _) = color_math::srgb_to_oklch(sv[0], sv[1], sv[2]);
    assert!(
        sv_c < 0.035 && sv[2] >= sv[0],
        "Red hair -> Silver must stay cool neutral silver with zero red leak, got {sv:?} (C={sv_c:.3})"
    );

    // 5. Dark navy hair on 65% pure-white UV gutter (Clorinde archetype) + Honey at 85% must lift cleanly!
    let mut clorinde = RgbaImage::from_pixel(64, 64, Rgba([255, 255, 255, 255]));
    for y in 4..28 {
        for x in 4..28 {
            let v = if y < 12 {
                38
            } else if y < 20 {
                52
            } else {
                70
            };
            clorinde.put_pixel(x, y, Rgba([v, v + 6, v + 24, 255]));
        }
    }
    let mask64 = vec![255_u8; 64 * 64];
    recolor::apply_oklch_recolor(
        &mut clorinde,
        &mask64,
        &RecolorParams {
            target: RecolorTarget::Hair,
            preset: RecolorPreset::Honey,
            strength: 85,
            ..RecolorParams::default()
        },
    );
    let ch = clorinde.get_pixel(16, 16);
    let (ch_l, _, _) = color_math::srgb_to_oklch(ch[0], ch[1], ch[2]);
    assert!(
        ch_l > 0.72 && ch[0] > ch[2] + 60,
        "Dark hair on 65% white gutter -> Honey must lift to warm golden blonde, got {ch:?} (L={ch_l:.2})"
    );
}

#[test]
fn dark_skin_baseline_damps_double_darkening_and_warm_gold_highlight_lifts_sheen() {
    use crate::modules::library::application::mod_profile::SkinBaselineProfile;

    let dark_base = RgbaImage::from_pixel(16, 16, Rgba([148, 102, 78, 255]));
    let mut uncalibrated = dark_base.clone();
    let mut calibrated = dark_base.clone();
    let baseline = SkinBaselineProfile {
        base_skin_l: 0.54,
        base_skin_chroma: 0.06,
        is_naturally_dark_skin: true,
        sampled_skin_px: 256,
    };

    processor::transform_diffuse_tan_with_ref_and_baseline(
        &mut uncalibrated,
        None,
        65,
        SkinTanUndertone::Warm,
        None,
        true,
        None,
    );
    processor::transform_diffuse_tan_with_ref_and_baseline(
        &mut calibrated,
        None,
        65,
        SkinTanUndertone::Warm,
        None,
        true,
        Some(baseline),
    );
    let p_uncal = uncalibrated.get_pixel(8, 8);
    let p_cal = calibrated.get_pixel(8, 8);
    let (l_uncal, _, _) = color_math::srgb_to_oklch(p_uncal[0], p_uncal[1], p_uncal[2]);
    let (l_cal, _, _) = color_math::srgb_to_oklch(p_cal[0], p_cal[1], p_cal[2]);
    assert!(
        l_cal > l_uncal + 0.03,
        "Dark-skin baseline calibration must preserve luminous bronze (l_cal={l_cal:.3} > l_uncal={l_uncal:.3})"
    );

    // WarmGold Skin Highlight lifts lit skin peak while preserving golden chroma (never ashy grey).
    let mut hl_img = calibrated.clone();
    processor::apply_skin_highlight_diffuse(
        &mut hl_img,
        None,
        80,
        SkinHighlightTone::WarmGold,
        SkinTanUndertone::Warm,
        true,
        false,
        true,
    );
    let p_hl = hl_img.get_pixel(8, 8);
    let (l_hl, c_hl, _) = color_math::srgb_to_oklch(p_hl[0], p_hl[1], p_hl[2]);
    assert!(
        l_hl > l_cal + 0.015 && c_hl >= 0.045,
        "WarmGold highlight must visibly brighten bronze skin without bleaching chroma: L {l_cal:.3}->{l_hl:.3}, C={c_hl:.3}"
    );
}

#[test]
fn zzmi_material_map_with_whole_body_r_roughness_receives_glossy_and_wet() {
    let dir = TempDir::new().unwrap();
    let size = 16_u32;
    // 100% of texels have R=128 (roughness/ID channel, NOT sparse transparency cutout).
    let mat = RgbaImage::from_pixel(size, size, Rgba([128, 40, 20, 255]));
    let diff = RgbaImage::from_pixel(size, size, Rgba([235, 200, 175, 255]));
    let mat_path = dir.path().join("HeroBodyMaterialMap.dds");
    write_rgba8_dds(&mat_path, &mat);
    write_rgba8_dds(&dir.path().join("HeroBodyDiffuse.dds"), &diff);

    let mut params = default_params(GlossyPreset::Level4, false);
    params.auto_sync_face = false;
    let res = apply_glossy_skin(
        dir.path(),
        GameType::Zzmi,
        &["HeroBodyMaterialMap.dds".to_string()],
        &params,
        &FaceSyncContext::default(),
    )
    .unwrap();
    assert_eq!(res.applied, 1);
    let (_, decoded) = decode_dds_to_image(&mat_path).unwrap();
    let out = decoded.to_rgba8();
    let px = out.get_pixel(4, 4);
    assert!(
        px[2] >= 150,
        "Whole-body R=128 ZZMI MaterialMap must boost B specular instead of skipping R>16, got {px:?}"
    );
}

#[test]
fn hair_recolor_3d_root_to_tip_map_overrides_2d_uv_direction_for_ombre() {
    let mut img = RgbaImage::from_pixel(16, 16, Rgba([120, 120, 130, 255]));
    let mask = vec![255_u8; 16 * 16];
    // Simulate upside-down hair UV island: top UV rows (y=0..4) are 3D tips (255),
    // bottom UV rows (y=12..16) are 3D crown roots (0).
    let mut root_to_tip = vec![0_u8; 16 * 16];
    for y in 0..16_usize {
        let val = (((15 - y) as f32 / 15.0) * 255.0).round() as u8;
        for x in 0..16_usize {
            root_to_tip[y * 16 + x] = val;
        }
    }
    let params = RecolorParams {
        target: RecolorTarget::Hair,
        preset: RecolorPreset::Blue,
        strength: 95,
        tip_hex: Some("#f472b6".to_string()),
        gradient_mix: 100,
        gradient_start: 35,
        gradient_fade: 45,
        ..RecolorParams::default()
    };
    recolor::apply_oklch_recolor_with_height_map(&mut img, &mask, &params, Some(&root_to_tip));

    let top_tip = img.get_pixel(8, 1); // 3D tip -> Sakura pink (R > B)
    let bot_root = img.get_pixel(8, 14); // 3D root -> Azure blue (B > R)
    assert!(
        top_tip[0] > top_tip[2] && bot_root[2] > bot_root[0],
        "3D root-to-tip map must drive flipped UV ombre: top_tip={top_tip:?}, bot_root={bot_root:?}"
    );
}

#[test]
fn apply_glossy_skin_decode_failure_leaves_zero_orphaned_bak_and_untouched_original() {
    let dir = TempDir::new().unwrap();
    // 1. Corrupt diffuse-only face DDS must NOT create an orphaned `.glossy.bak`.
    let face_path = dir.path().join("HeroFaceDiffuse.dds");
    let corrupt_bytes = b"not a valid dds file".to_vec();
    fs::write(&face_path, &corrupt_bytes).unwrap();

    let mut tan_params = default_params(GlossyPreset::None, false);
    tan_params.skin_tan_amount = 45;
    tan_params.auto_sync_face = false;

    let res = apply_glossy_skin(
        dir.path(),
        GameType::Gimi,
        &["HeroFaceDiffuse.dds".to_string()],
        &tan_params,
        &FaceSyncContext::default(),
    )
    .unwrap();
    assert_eq!(res.applied, 0);
    assert_eq!(res.failed, 1);
    assert!(
        !detector::backup_path_for(&face_path).exists(),
        "corrupt diffuse-only target must not leave orphaned .glossy.bak"
    );
    assert_eq!(fs::read(&face_path).unwrap(), corrupt_bytes);

    // 2. Valid LightMap paired with corrupt Diffuse: failing paired Diffuse stage must leave
    // BOTH originals untouched with zero orphaned `.glossy.bak` and `applied == 0`.
    let dir2 = TempDir::new().unwrap();
    let lm = RgbaImage::from_pixel(8, 8, Rgba([0, 128, 0, 180]));
    let lm_path = dir2.path().join("HeroBodyLightMap.dds");
    let diff_path = dir2.path().join("HeroBodyDiffuse.dds");
    let orig_lm = write_rgba8_dds(&lm_path, &lm);
    fs::write(&diff_path, &corrupt_bytes).unwrap();

    let mut both_params = default_params(GlossyPreset::Level3, false);
    both_params.skin_tan_amount = 40;
    both_params.auto_sync_face = false;
    let res2 = apply_glossy_skin(
        dir2.path(),
        GameType::Gimi,
        &["HeroBodyLightMap.dds".to_string()],
        &both_params,
        &FaceSyncContext::default(),
    )
    .unwrap();
    assert_eq!(res2.applied, 0);
    assert_eq!(res2.failed, 1);
    assert!(!detector::backup_path_for(&lm_path).exists());
    assert!(!detector::backup_path_for(&diff_path).exists());
    assert_eq!(fs::read(&lm_path).unwrap(), orig_lm);
    assert_eq!(fs::read(&diff_path).unwrap(), corrupt_bytes);
}

#[test]
fn multi_variant_upsert_maps_body_shape_and_paired_blend_with_spaces_and_preserves_on_failure() {
    use crate::modules::library::application::body_shape::BodyShapeParams;

    let dir = TempDir::new().unwrap();
    let sub = dir.path().join("My Outfit__Set 1");
    fs::create_dir_all(&sub).unwrap();

    // Build minimal synthetic biped Position.buf (stride 40), Blend.buf (stride 32), and .ib
    let mut pos = Vec::new();
    let mut blend = Vec::new();
    let mut push_vert = |p: [f32; 3], n: [f32; 3], bone: i32| {
        for v in p {
            pos.extend_from_slice(&v.to_le_bytes());
        }
        for v in n {
            pos.extend_from_slice(&v.to_le_bytes());
        }
        for v in [1.0_f32, 0.0, 0.0, 1.0] {
            pos.extend_from_slice(&v.to_le_bytes());
        }
        for w in [1.0_f32, 0.0, 0.0, 0.0] {
            blend.extend_from_slice(&w.to_le_bytes());
        }
        for b in [bone, 0, 0, 0] {
            blend.extend_from_slice(&b.to_le_bytes());
        }
    };
    push_vert([0.0, 0.0, 0.0], [0.0, 1.0, 0.0], 1);
    push_vert([0.0, 1.70, 0.0], [0.0, 1.0, 0.0], 2);
    for (bone, c, cnt) in [
        (10, [-0.08_f32, 1.24, 0.18], 40_usize),
        (11, [0.08_f32, 1.24, 0.18], 40_usize),
        (20, [0.00_f32, 1.08, 0.06], 40_usize),
        (30, [0.00_f32, 0.92, 0.05], 60_usize),
        (40, [-0.08_f32, 0.70, 0.05], 40_usize),
        (41, [0.08_f32, 0.70, 0.05], 40_usize),
    ] {
        for k in 0..cnt {
            let ang = (k as f32 / cnt as f32) * std::f32::consts::TAU;
            let dx = ang.cos() * 0.04;
            let dz = ang.sin() * 0.04;
            let dy = ((k % 5) as f32 - 2.0) * 0.015;
            push_vert([c[0] + dx, c[1] + dy, c[2] + dz], [dx, 0.0, dz], bone);
        }
    }
    let mut ib = Vec::new();
    for k in 2_u32..38 {
        ib.extend_from_slice(&k.to_le_bytes());
        ib.extend_from_slice(&(k + 1).to_le_bytes());
        ib.extend_from_slice(&(k + 2).to_le_bytes());
    }

    let pos_rel = "My Outfit__Set 1/Hero Body Position.buf";
    let blend_rel = "My Outfit__Set 1/Hero Body Blend.buf";
    fs::write(sub.join("Hero Body Position.buf"), &pos).unwrap();
    fs::write(sub.join("Hero Body Blend.buf"), &blend).unwrap();
    fs::write(sub.join("Hero Body.ib"), &ib).unwrap();
    fs::write(
        dir.path().join("mod.ini"),
        "[ResourceHeroPos]\ntype = Buffer\nstride = 40\nfilename = My Outfit__Set 1\\Hero Body Position.buf\n\
         [ResourceHeroBlend]\ntype = Buffer\nstride = 32\nfilename = My Outfit__Set 1\\Hero Body Blend.buf\n\
         [ResourceHeroIB]\ntype = Buffer\nformat = DXGI_FORMAT_R32_UINT\nfilename = My Outfit__Set 1\\Hero Body.ib\n",
    )
    .unwrap();

    let body_params = BodyShapeParams {
        chest: 40,
        chest_jiggle: 80,
        ..BodyShapeParams::default()
    };
    let created = variants::upsert_variant(
        dir.path(),
        GameType::Gimi,
        variants::StudioVariantUpsertInput {
            id: Some("curvy_v1".to_string()),
            name: "Curvy + Jiggle".to_string(),
            glossy_params: default_params(GlossyPreset::None, false),
            body_params: Some(body_params.clone()),
            target_paths: Vec::new(),
            body_paths: vec![pos_rel.to_string()],
        },
        &FaceSyncContext::default(),
    )
    .unwrap();

    let entry = &created.manifest.variants[0];
    assert!(
        entry.styled_files.contains_key(pos_rel),
        "Position.buf with spaces/__ must be mapped losslessly: {:?}",
        entry.styled_files
    );
    assert!(
        entry.styled_files.contains_key(blend_rel),
        "Paired Blend.buf with spaces/__ must be mapped via EMMM_BodyShapeOrig_/Var_: {:?}",
        entry.styled_files
    );
    let var_dir = dir.path().join(variants::VARIANTS_DIR).join("curvy_v1");
    let pos_var_file = var_dir.join(&entry.styled_files[pos_rel]);
    let saved_pos_var_bytes = fs::read(&pos_var_file).unwrap();

    // Now trigger a failed update to the SAME variant id (corrupt DDS target) and verify
    // the previously saved `.emmm_variants/curvy_v1/` directory is preserved intact!
    fs::write(dir.path().join("BrokenLightMap.dds"), b"corrupt dds").unwrap();
    let mut bad_glossy = default_params(GlossyPreset::Level3, false);
    bad_glossy.auto_sync_face = false;
    let failed_update = variants::upsert_variant(
        dir.path(),
        GameType::Gimi,
        variants::StudioVariantUpsertInput {
            id: Some("curvy_v1".to_string()),
            name: "Curvy Broken Update".to_string(),
            glossy_params: bad_glossy,
            body_params: Some(body_params),
            target_paths: vec!["BrokenLightMap.dds".to_string()],
            body_paths: vec![pos_rel.to_string()],
        },
        &FaceSyncContext::default(),
    );
    assert!(
        failed_update.is_err(),
        "failed variant stage must return an error instead of overwriting existing variant"
    );
    assert_eq!(
        fs::read(&pos_var_file).unwrap(),
        saved_pos_var_bytes,
        "existing variant files must remain intact after a failed update"
    );
    let leftover_tmps: Vec<_> = fs::read_dir(dir.path().join(variants::VARIANTS_DIR))
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(".tmp_"))
        .collect();
    assert!(
        leftover_tmps.is_empty(),
        "failed update must clean up temporary staging dirs"
    );
}

#[test]
fn sanitize_face_hash_candidate_rejects_traversal_query_fragment_and_slashes() {
    for bad in [
        "",
        "   ",
        ".",
        "..",
        "../secret",
        "foo..bar",
        "foo/bar",
        r"foo\bar",
        "HuTao?raw=1",
        "HuTao#frag",
        "Hu%20Tao",
        "HuTao\nEvil",
        "HuTao\0",
    ] {
        assert!(
            face_sync::sanitize_face_hash_candidate(bad).is_none(),
            "unsafe candidate {bad:?} must be rejected"
        );
    }
    assert_eq!(
        face_sync::sanitize_face_hash_candidate("Raiden Shogun").as_deref(),
        Some("Raiden%20Shogun")
    );
    assert_eq!(
        face_sync::sanitize_face_hash_candidate("Dr. Ratio").as_deref(),
        Some("Dr.%20Ratio")
    );
    assert_eq!(
        face_sync::sanitize_face_hash_candidate("Furina").as_deref(),
        Some("Furina")
    );
}

#[test]
fn validate_face_hash_url_enforces_https_port443_and_github_raw_hosts() {
    let ok_raw = reqwest::Url::parse(
        "https://raw.githubusercontent.com/SilentNightSound/GI-Model-Importer-Assets/main/PlayerCharacterData/Furina/hash.json",
    )
    .unwrap();
    assert!(face_sync::validate_face_hash_url(&ok_raw).is_ok());

    let ok_obj =
        reqwest::Url::parse("https://objects.githubusercontent.com/some/object/hash.json").unwrap();
    assert!(face_sync::validate_face_hash_url(&ok_obj).is_ok());

    for bad_url in [
        "http://raw.githubusercontent.com/a/b/hash.json",
        "https://raw.githubusercontent.com:8443/a/b/hash.json",
        "https://user:pass@raw.githubusercontent.com/a/b/hash.json",
        "https://evil.example.com/hash.json",
        "https://127.0.0.1/hash.json",
    ] {
        let parsed = reqwest::Url::parse(bad_url).unwrap();
        assert!(
            face_sync::validate_face_hash_url(&parsed).is_err(),
            "unsafe face hash URL must be rejected: {bad_url}"
        );
    }
}

#[test]
fn preview_transformed_lightmaps_uses_fast_png_and_consistent_caches() {
    use base64::Engine;

    let dir = TempDir::new().unwrap();
    let lm = RgbaImage::from_pixel(16, 16, Rgba([0, 140, 0, 180]));
    let diff = RgbaImage::from_pixel(16, 16, Rgba([235, 200, 175, 255]));
    write_rgba8_dds(&dir.path().join("HeroBodyLightMap.dds"), &lm);
    write_rgba8_dds(&dir.path().join("HeroBodyDiffuse.dds"), &diff);

    let mut params = default_params(GlossyPreset::Level3, false);
    params.skin_tan_amount = 35;
    params.auto_sync_face = false;

    let first = preview_transformed_lightmaps(
        dir.path(),
        GameType::Gimi,
        &["HeroBodyLightMap.dds".to_string()],
        &params,
        &FaceSyncContext::default(),
    )
    .unwrap();
    let second = preview_transformed_lightmaps(
        dir.path(),
        GameType::Gimi,
        &["HeroBodyLightMap.dds".to_string()],
        &params,
        &FaceSyncContext::default(),
    )
    .unwrap();
    assert_eq!(first, second, "cached preview output must be deterministic");
    let lm_url = first
        .get("HeroBodyLightMap.dds")
        .expect("lightmap preview data url");
    let b64 = lm_url
        .strip_prefix("data:image/png;base64,")
        .expect("PNG data URL prefix");
    let png_bytes = base64::engine::general_purpose::STANDARD
        .decode(b64)
        .expect("valid base64");
    let decoded = image::load_from_memory(&png_bytes).expect("valid PNG image");
    assert_eq!(decoded.width(), 16);
    assert_eq!(decoded.height(), 16);
}

#[test]
fn v4_eye_island_guard_protects_shaded_sclera_while_keeping_pale_cheeks_and_smooth_blush() {
    // 1. Build a 128x128 synthetic FaceDiffuse:
    //    - Broad pale porcelain cheek skin (`[245, 224, 214]`) across the canvas (Zibai case)
    //    - Compact eye at `(32..48, 32..44)`: dark lash/iris rim (`[30, 25, 35]`) enclosing shaded sclera (`[212, 210, 215]`)
    let mut face = RgbaImage::from_pixel(128, 128, Rgba([245, 224, 214, 255]));
    for y in 30..46_u32 {
        for x in 30..50_u32 {
            let on_rim = y <= 32 || y >= 43 || x <= 32 || x >= 47;
            let in_pupil = (37..=42).contains(&x) && (35..=40).contains(&y);
            if on_rim || in_pupil {
                face.put_pixel(x, y, Rgba([32, 24, 34, 255]));
            } else {
                // Shaded anime sclera (previously darkened into enlarged iris!)
                face.put_pixel(x, y, Rgba([212, 210, 216, 255]));
            }
        }
    }
    let mut mask = vec![255_u8; 128 * 128];
    eye_guard::exclude_face_eye_islands(&mut mask, &face);
    // Shaded sclera inside eye must be strongly suppressed (0), while distant pale cheek stays 255!
    assert_eq!(
        mask[37 * 128 + 34],
        0,
        "Shaded sclera adjacent to lashes/iris must be excluded from skin tan"
    );
    assert_eq!(
        mask[96 * 128 + 96],
        255,
        "Broad pale cheek far from eye island must stay fully included (fixes Zibai belang)"
    );

    // 2. Continuous blush blend weight transitions smoothly across cheek rosy chroma (fixes Kuki/Ayaka2 cutout).
    let w_neutral = color_math::blush_blend_weight(true, 0.04, 0.72);
    let w_mid = color_math::blush_blend_weight(true, 0.085, 0.42);
    let w_strong = color_math::blush_blend_weight(true, 0.14, 0.42);
    assert!(w_neutral < 0.1);
    assert!(w_mid > w_neutral && w_mid < w_strong);
    assert!(w_strong > 0.75);
    assert_eq!(color_math::blush_blend_weight(false, 0.14, 0.42), 0.0);

    // 3. White cloth & pastel pink/lavender cloth must be rejected by diffuse skin filter.
    assert!(!skin_mask::is_diffuse_skin_tone(242, 240, 238)); // crisp white cloth
    assert!(!skin_mask::is_diffuse_skin_tone(235, 195, 218)); // pastel lavender-pink cloth/hair
    assert!(skin_mask::is_diffuse_skin_tone(242, 214, 198)); // true warm porcelain skin
}

#[test]
fn hair_recolor_ombre_renormalizes_compressed_3d_height_map_with_collapsed_origin_verts() {
    // Reproduces GIMI AmberBunnyGirl (`AmberHeadDiffuse.dds`) where hidden toggle vertices at
    // `(0,0,0)` crushed the entire hair 3D height range into `[11..98]` (all below 52% = 133).
    let mut img = RgbaImage::from_pixel(32, 32, Rgba([130, 125, 135, 255]));
    let mask = vec![255_u8; 32 * 32];
    let mut compressed_hmap = vec![0_u8; 32 * 32];
    for y in 0..32_usize {
        let val = (11.0 + (y as f32 / 31.0) * 87.0).round() as u8; // 11..=98
        for x in 0..32_usize {
            compressed_hmap[y * 32 + x] = val;
        }
    }
    let params = RecolorParams {
        target: RecolorTarget::Hair,
        preset: RecolorPreset::Custom,
        target_hex: "#2563eb".to_string(),
        strength: 90,
        tip_hex: Some("#ec4899".to_string()),
        gradient_start: 52,
        gradient_fade: 35,
        gradient_mix: 90,
        ..RecolorParams::default()
    };
    recolor::apply_oklch_recolor_with_height_map(&mut img, &mask, &params, Some(&compressed_hmap));

    let root_px = img.get_pixel(16, 2);
    let tip_px = img.get_pixel(16, 29);
    assert!(
        root_px[2] > root_px[0] + 40,
        "Hair crown (compressed height 16) must stay blue: {root_px:?}"
    );
    assert!(
        tip_px[0] > tip_px[2] + 30,
        "Hair tips (compressed height 92) must shift strongly to pink ombre after post-mask renormalization: {tip_px:?}"
    );
}

#[test]
fn hair_recolor_ombre_uses_vivid_oklch_arc_instead_of_muddy_gray_midpoint() {
    // Blue (#2563eb) -> Yellow (#facc15) in linear OKLab crosses near-zero chroma at dip_w ~ 0.5;
    // shortest-arc OKLCH interpolation must keep vivid chroma at the transition midpoint.
    let mut img = RgbaImage::from_pixel(16, 32, Rgba([140, 140, 140, 255]));
    let mask = vec![255_u8; 16 * 32];
    let params = RecolorParams {
        target: RecolorTarget::Hair,
        preset: RecolorPreset::Custom,
        target_hex: "#2563eb".to_string(),
        strength: 100,
        tip_hex: Some("#facc15".to_string()),
        gradient_start: 20,
        gradient_fade: 60,
        gradient_mix: 100,
        ..RecolorParams::default()
    };
    recolor::apply_oklch_recolor(&mut img, &mask, &params);
    // Midpoint row (y=16 -> v_local ~ 0.516, dip_w ~ 0.54)
    let mid = img.get_pixel(8, 16);
    let (_, ma, mb) = color_math::srgb_to_oklab(mid[0], mid[1], mid[2]);
    let mid_chroma = ma.hypot(mb);
    assert!(
        mid_chroma >= 0.08,
        "Midpoint of Blue->Yellow ombre must preserve vivid OKLCH chroma >= 0.08 (not muddy gray), got C={mid_chroma:.4}, rgb={mid:?}"
    );
}

#[test]
fn hair_recolor_ombre_falls_back_to_2d_island_for_unprojected_pixels() {
    // Reproduces GIMI Alice/Aether/Albedo/ZZMI Caesar where 45%-80% of hair pixels have no 3D
    // projection coverage (`coverage = 0`): unprojected right hair island must fall back to its
    // 2D vertical UV gradient instead of being forced to `v_local = 0.0` (zero ombre).
    let mut img = RgbaImage::from_pixel(32, 32, Rgba([130, 125, 135, 255]));
    let mut mask = vec![0_u8; 32 * 32];
    let mut heights = vec![0_u8; 32 * 32];
    let mut coverage = vec![0_u8; 32 * 32];
    for y in 2..30_usize {
        for x in 2..14_usize {
            // Left hair island: projected in 3D
            mask[y * 32 + x] = 255;
            heights[y * 32 + x] = (((y - 2) as f32 / 27.0) * 255.0).round() as u8;
            coverage[y * 32 + x] = 255;
        }
        for x in 18..30_usize {
            // Right hair island: unprojected in 3D (coverage = 0, height = 0)
            mask[y * 32 + x] = 255;
            heights[y * 32 + x] = 0;
            coverage[y * 32 + x] = 0;
        }
    }
    let params = RecolorParams {
        target: RecolorTarget::Hair,
        preset: RecolorPreset::Custom,
        target_hex: "#2563eb".to_string(),
        strength: 95,
        tip_hex: Some("#ec4899".to_string()),
        gradient_start: 42,
        gradient_fade: 32,
        gradient_mix: 90,
        ..RecolorParams::default()
    };
    recolor::apply_oklch_recolor_with_projected_height(
        &mut img,
        &mask,
        &params,
        Some(&heights),
        Some(&coverage),
    );
    let right_root = img.get_pixel(24, 4);
    let right_tip = img.get_pixel(24, 27);
    assert!(
        right_root[2] > right_root[0] + 40,
        "Unprojected right hair island root must stay blue: {right_root:?}"
    );
    assert!(
        right_tip[0] > right_tip[2] + 30,
        "Unprojected right hair island tip must fall back to 2D island ombre (pink): {right_tip:?}"
    );
}

#[test]
fn srmi_porcelain_skin_bucket_beats_larger_dark_cloth_bucket() {
    // Reproduces `SRMI Bronya`: cool rosy porcelain nude body (`[226, 214, 229]`,
    // meanLab=(86.8, +6.2, -5.9), A=8) must be detected as skin and beat dark cloth (`[155, 134, 126]`,
    // meanLab=(58.7, +6.9, +5.3), A=104).
    let (w, h) = (64_u32, 64_u32);
    let mut lm = RgbaImage::new(w, h);
    let mut diff = RgbaImage::new(w, h);
    for y in 0..h {
        for x in 0..w {
            if x < 36 {
                // Larger dark brown cloth/tights bucket (A=104, bucket 6)
                lm.put_pixel(x, y, Rgba([255, 100, 0, 104]));
                diff.put_pixel(x, y, Rgba([155, 134, 126, 255]));
            } else {
                // Cool rosy porcelain nude body skin bucket (A=8, bucket 0)
                lm.put_pixel(x, y, Rgba([255, 100, 0, 8]));
                diff.put_pixel(x, y, Rgba([226, 214, 229, 255]));
            }
        }
    }
    let (mask, _cov) = skin_mask::compute_skin_mask(
        GameType::Srmi,
        GlossyTargetKind::SrmiLightMap,
        &lm,
        Some(&diff),
    );
    let dark_cloth = mask[32 * w as usize + 16];
    let porcelain_body = mask[32 * w as usize + 50];
    assert!(
        porcelain_body > 200,
        "Cool rosy porcelain A=8 body skin must be masked as skin, got {porcelain_body}"
    );
    assert!(
        dark_cloth < 32,
        "Dark brown A=104 cloth bucket must be excluded from skin mask, got {dark_cloth}"
    );
}

#[test]
fn weiszfeld_hair_palette_suppresses_sky_and_skin_outliers_and_preserves_ombre_tip() {
    // 64x64 image:
    // - top 14 rows: bright pale sky-blue backdrop outlier
    // - middle 8 rows (center-ish): anime peach skin outlier
    // - main hair body: deep crimson red with subtle highlight/shadow shading
    // - bottom 14 rows: vibrant gold ombre tip
    let mut img = RgbaImage::new(64, 64);
    for y in 0..64 {
        for x in 0..64 {
            let px = if y < 14 {
                Rgba([168, 214, 248, 255]) // bright sky outlier
            } else if y < 22 && (16..48).contains(&x) {
                Rgba([242, 200, 174, 255]) // peach skin outlier
            } else if y < 24 {
                Rgba([235, 118, 128, 255]) // crimson highlight
            } else if y < 30 {
                Rgba([88, 18, 32, 255]) // deep crimson shadow
            } else if y < 50 {
                Rgba([186, 36, 56, 255]) // crimson base
            } else {
                Rgba([242, 198, 64, 255]) // distinct gold ombre tip
            };
            img.put_pixel(x, y, px);
        }
    }

    let extracted = extract_hair_palette_from_rgba(&img).expect("extract crimson-to-gold palette");
    let base_rgb = recolor::parse_hex_rgb(&extracted.base_hex);
    let tip_rgb = recolor::parse_hex_rgb(&extracted.tip_hex);
    assert!(
        base_rgb.0 > base_rgb.2 + 70 && base_rgb.0 > base_rgb.1 + 60,
        "Weiszfeld dominant cluster must stay crimson red despite sky/skin outliers, got base={} ({base_rgb:?})",
        extracted.base_hex
    );
    assert!(
        tip_rgb.0 > 180 && tip_rgb.1 > 140 && tip_rgb.2 < 120,
        "Gold ombre tip must be extracted accurately, got tip={} ({tip_rgb:?})",
        extracted.tip_hex
    );
    assert!(
        extracted.suggested_gradient_mix >= 35,
        "Crimson->gold ombre must suggest gradient mix >= 35, got {}",
        extracted.suggested_gradient_mix
    );
}

#[test]
fn strand_depth_zero_is_bit_identical_and_nonzero_separates_uv_islands_in_oklab_l() {
    // Two disconnected 16x16 UV islands side-by-side inside a 64x32 image, filled identically.
    let w = 64_usize;
    let h = 32_usize;
    let mut base_img = RgbaImage::new(w as u32, h as u32);
    let mut mask = vec![0_u8; w * h];
    for y in 0..h {
        for x in 0..w {
            base_img.put_pixel(x as u32, y as u32, Rgba([150, 150, 160, 255]));
            let in_island_a = (4..20).contains(&x) && (6..26).contains(&y);
            let in_island_b = (40..56).contains(&x) && (6..26).contains(&y);
            if in_island_a || in_island_b {
                mask[y * w + x] = 255;
            }
        }
    }

    // 1. Default strand_depth == 0 must be bit-identical whether set explicitly or via Default.
    let mut out_default = base_img.clone();
    recolor::apply_oklch_recolor_with_projected_height(
        &mut out_default,
        &mask,
        &RecolorParams {
            target: RecolorTarget::Hair,
            preset: RecolorPreset::Blue,
            strength: 90,
            ..RecolorParams::default()
        },
        None,
        None,
    );
    let mut out_zero = base_img.clone();
    recolor::apply_oklch_recolor_with_projected_height(
        &mut out_zero,
        &mask,
        &RecolorParams {
            target: RecolorTarget::Hair,
            preset: RecolorPreset::Blue,
            strength: 90,
            strand_depth: 0,
            ..RecolorParams::default()
        },
        None,
        None,
    );
    assert_eq!(out_default.as_raw(), out_zero.as_raw());
    let px_a0 = out_zero.get_pixel(12, 16);
    let px_b0 = out_zero.get_pixel(48, 16);
    assert_eq!(
        px_a0, px_b0,
        "Identical islands must remain identical at strand_depth=0"
    );

    // 2. strand_depth > 0 must introduce deterministic OKLab L separation between distinct islands.
    let mut out_depth = base_img;
    recolor::apply_oklch_recolor_with_projected_height(
        &mut out_depth,
        &mask,
        &RecolorParams {
            target: RecolorTarget::Hair,
            preset: RecolorPreset::Blue,
            strength: 90,
            strand_depth: 100,
            ..RecolorParams::default()
        },
        None,
        None,
    );
    let px_a1 = out_depth.get_pixel(12, 16);
    let px_b1 = out_depth.get_pixel(48, 16);
    let la = color_math::srgb_to_oklab(px_a1[0], px_a1[1], px_a1[2]).0;
    let lb = color_math::srgb_to_oklab(px_b1[0], px_b1[1], px_b1[2]).0;
    assert_ne!(
        px_a1, px_b1,
        "Disconnected islands must receive deterministic lightness separation at strand_depth=100"
    );
    assert!(
        (la - lb).abs() <= 0.12 && (la - lb).abs() > 0.002,
        "Inter-island OKLab L delta must be bounded within +-0.055 per island, got |{la:.4} - {lb:.4}|"
    );

    // 3. Re-running with same parameters is completely deterministic.
    let mut out_depth_repeat =
        RgbaImage::from_pixel(w as u32, h as u32, Rgba([150, 150, 160, 255]));
    recolor::apply_oklch_recolor_with_projected_height(
        &mut out_depth_repeat,
        &mask,
        &RecolorParams {
            target: RecolorTarget::Hair,
            preset: RecolorPreset::Blue,
            strength: 90,
            strand_depth: 100,
            ..RecolorParams::default()
        },
        None,
        None,
    );
    assert_eq!(out_depth.as_raw(), out_depth_repeat.as_raw());

    // 4. Outfit target must ignore strand_depth (Hair only).
    let mut out_outfit_zero = RgbaImage::from_pixel(w as u32, h as u32, Rgba([150, 150, 160, 255]));
    let mut out_outfit_depth = out_outfit_zero.clone();
    recolor::apply_oklch_recolor_with_projected_height(
        &mut out_outfit_zero,
        &mask,
        &RecolorParams {
            target: RecolorTarget::Outfit,
            preset: RecolorPreset::Blue,
            strength: 90,
            strand_depth: 0,
            ..RecolorParams::default()
        },
        None,
        None,
    );
    recolor::apply_oklch_recolor_with_projected_height(
        &mut out_outfit_depth,
        &mask,
        &RecolorParams {
            target: RecolorTarget::Outfit,
            preset: RecolorPreset::Blue,
            strength: 90,
            strand_depth: 100,
            ..RecolorParams::default()
        },
        None,
        None,
    );
    assert_eq!(out_outfit_zero.as_raw(), out_outfit_depth.as_raw());
}
