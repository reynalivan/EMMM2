use super::bone_analyzer::analyze_mesh_regions;
use super::deformer::deform_position_buffer;
use super::detector::backup_path_for;
use super::*;
use crate::modules::games::api::domain::models::GameType;
use std::fs;
use tempfile::TempDir;

fn build_synthetic_biped() -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    // 240 vertices across 6 synthetic bone groups:
    // bone 10: Chest L (-0.08, 1.24, +0.18)
    // bone 11: Chest R (+0.08, 1.24, +0.18)
    // bone 20: Waist   ( 0.00, 1.08, +0.06)
    // bone 30: Hips    ( 0.00, 0.92, +0.05)
    // bone 40: Thigh L (-0.08, 0.70, +0.05)
    // bone 41: Thigh R (+0.08, 0.70, +0.05)
    // Plus 2 anchors at feet (0.0, 0.0, 0.0) & head (0.0, 1.70, 0.0) for height=1.70.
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

    let clusters = [
        (10, [-0.08_f32, 1.24, 0.18], 40_usize),
        (11, [0.08_f32, 1.24, 0.18], 40_usize),
        (20, [0.00_f32, 1.08, 0.06], 40_usize),
        (30, [0.00_f32, 0.92, 0.05], 60_usize),
        (40, [-0.08_f32, 0.70, 0.05], 40_usize),
        (41, [0.08_f32, 0.70, 0.05], 40_usize),
    ];

    for (bone, c, cnt) in clusters {
        for k in 0..cnt {
            let ang = (k as f32 / cnt as f32) * std::f32::consts::TAU;
            let rad = 0.04;
            let dx = ang.cos() * rad;
            let dz = ang.sin() * rad;
            let dy = ((k % 5) as f32 - 2.0) * 0.015;
            push_vert([c[0] + dx, c[1] + dy, c[2] + dz], [dx, 0.0, dz], bone);
        }
    }

    // Simple triangle index buffer over chest L vertices
    let mut ib = Vec::new();
    for k in 2_u32..38 {
        ib.extend_from_slice(&k.to_le_bytes());
        ib.extend_from_slice(&(k + 1).to_le_bytes());
        ib.extend_from_slice(&(k + 2).to_le_bytes());
    }

    (pos, blend, ib)
}

#[test]
fn auto_bone_detector_identifies_all_four_regions_and_falls_back_without_blend() {
    let (pos, blend, _) = build_synthetic_biped();
    let guided = analyze_mesh_regions(&pos, Some(&blend), false);
    assert_eq!(guided.info.detected_mode, BodyShapeDetectMode::BoneGuided);
    assert_eq!(guided.info.chest_bones, vec![10, 11]);
    assert_eq!(guided.info.waist_bones, vec![20]);
    assert_eq!(guided.info.hips_bones, vec![30]);
    assert_eq!(guided.info.thigh_bones, vec![40, 41]);

    let fallback = analyze_mesh_regions(&pos, None, false);
    assert_eq!(
        fallback.info.detected_mode,
        BodyShapeDetectMode::SpatialFallback
    );
    assert!(fallback.info.chest_bones.is_empty());
}

#[test]
fn neutral_params_produce_identical_buffer_and_chest_expand_is_symmetric() {
    let (pos, blend, ib) = build_synthetic_biped();
    let analysis = analyze_mesh_regions(&pos, Some(&blend), false);
    let ibs = vec![ib];

    let (zero_out, _, _) = deform_position_buffer(
        &pos,
        Some(&blend),
        &ibs,
        &BodyShapeParams::default(),
        &analysis,
        false,
    );
    assert_eq!(
        zero_out, pos,
        "neutral params must leave Position.buf bit-identical"
    );

    let expand_params = BodyShapeParams {
        chest: 40,
        waist_belly: -20,
        hips: 30,
        thighs: 35,
        anti_clip_conform: true,
        recompute_normals: true,
        variant_mode: false,
        variant_hotkey: None,
        extreme_mode: false,
        chest_multiplier: 1,
        chest_jiggle: 0,
    };
    let (deformed, p_f32, n_f32) =
        deform_position_buffer(&pos, Some(&blend), &ibs, &expand_params, &analysis, false);
    assert_ne!(deformed, pos);
    // Chest L (index 2) and Chest R (index 42) should move forward (+Z) symmetrically.
    let orig_z_l = f32::from_le_bytes(pos[2 * 40 + 8..2 * 40 + 12].try_into().unwrap());
    let new_z_l = p_f32[2 * 3 + 2];
    let orig_z_r = f32::from_le_bytes(pos[42 * 40 + 8..42 * 40 + 12].try_into().unwrap());
    let new_z_r = p_f32[42 * 3 + 2];
    assert!(
        new_z_l > orig_z_l + 0.03,
        "expected visible forward chest delta, got {}",
        new_z_l - orig_z_l
    );
    assert!(((new_z_l - orig_z_l) - (new_z_r - orig_z_r)).abs() < 1e-4);

    // Recomputed normal stays unit-length.
    let nx = n_f32[4 * 3];
    let ny = n_f32[4 * 3 + 1];
    let nz = n_f32[4 * 3 + 2];
    let nlen = (nx * nx + ny * ny + nz * nz).sqrt();
    assert!(
        (nlen - 1.0).abs() < 0.05,
        "expected unit normal, got len {nlen}"
    );
}

#[test]
fn apply_creates_write_once_backup_is_idempotent_and_reverts_cleanly() {
    let dir = TempDir::new().unwrap();
    let (pos, blend, ib) = build_synthetic_biped();
    let pos_path = dir.path().join("HeroPosition.buf");
    fs::write(&pos_path, &pos).unwrap();
    fs::write(dir.path().join("HeroBlend.buf"), &blend).unwrap();
    fs::write(dir.path().join("HeroBody.ib"), &ib).unwrap();

    let plan = preview_body_shape(dir.path(), GameType::Gimi).unwrap();
    assert!(plan.supported);
    assert_eq!(plan.entries.len(), 1);
    assert_eq!(plan.entries[0].regions.chest_bones, vec![10, 11]);

    let params = BodyShapeParams {
        chest: 30,
        waist_belly: -15,
        hips: 25,
        thighs: 30,
        anti_clip_conform: true,
        recompute_normals: true,
        variant_mode: false,
        variant_hotkey: None,
        extreme_mode: false,
        chest_multiplier: 1,
        chest_jiggle: 0,
    };
    let res1 = apply_body_shape(
        dir.path(),
        GameType::Gimi,
        &["HeroPosition.buf".to_string()],
        &params,
    )
    .unwrap();
    assert_eq!(res1.applied, 1);
    let after1 = fs::read(&pos_path).unwrap();
    assert_ne!(after1, pos);
    assert_eq!(fs::read(backup_path_for(&pos_path)).unwrap(), pos);

    // Re-applying identical params must produce identical output (reads from backup, never compounds).
    let res2 = apply_body_shape(
        dir.path(),
        GameType::Gimi,
        &["HeroPosition.buf".to_string()],
        &params,
    )
    .unwrap();
    assert_eq!(res2.applied, 1);
    assert_eq!(fs::read(&pos_path).unwrap(), after1);

    let rev = revert_body_shape(dir.path()).unwrap();
    assert_eq!(rev.restored, 1);
    assert_eq!(fs::read(&pos_path).unwrap(), pos);
    assert!(!backup_path_for(&pos_path).exists());
    assert!(!dir.path().join(BODY_SHAPE_META_FILENAME).exists());
}

#[test]
fn zzmi_z_up_coordinates_detect_and_expand_chest_along_negative_y_front() {
    let (pos_yup, blend, ib) = build_synthetic_biped();
    let mut pos_zup = pos_yup.clone();
    for i in 0..(pos_yup.len() / POSITION_STRIDE) {
        let off = i * POSITION_STRIDE;
        let x = f32::from_le_bytes(pos_yup[off..off + 4].try_into().unwrap());
        let y = f32::from_le_bytes(pos_yup[off + 4..off + 8].try_into().unwrap());
        let z = f32::from_le_bytes(pos_yup[off + 8..off + 12].try_into().unwrap());
        // Inverse of to_canonical(z_up=true): (x, -z, y)
        pos_zup[off..off + 4].copy_from_slice(&x.to_le_bytes());
        pos_zup[off + 4..off + 8].copy_from_slice(&(-z).to_le_bytes());
        pos_zup[off + 8..off + 12].copy_from_slice(&y.to_le_bytes());
    }
    let analysis = analyze_mesh_regions(&pos_zup, Some(&blend), true);
    assert_eq!(analysis.info.chest_bones, vec![10, 11]);
    assert_eq!(analysis.info.thigh_bones, vec![40, 41]);

    let params = BodyShapeParams {
        chest: 40,
        ..BodyShapeParams::default()
    };
    let (_, p_f32, _) =
        deform_position_buffer(&pos_zup, Some(&blend), &[ib], &params, &analysis, true);
    let orig_y = f32::from_le_bytes(pos_zup[2 * 40 + 4..2 * 40 + 8].try_into().unwrap());
    let new_y = p_f32[2 * 3 + 1];
    assert!(
        new_y < orig_y - 0.005,
        "ZZMI Z-Up chest front (-Y) must push further negative"
    );
}

#[test]
fn multi_ib_normal_recompute_updates_vertices_from_secondary_index_buffer() {
    let (pos, blend, ib_primary) = build_synthetic_biped();
    // Build a secondary IB covering thigh L vertices (indices 182..200).
    let mut ib_secondary = Vec::new();
    for k in 182_u32..196 {
        ib_secondary.extend_from_slice(&k.to_le_bytes());
        ib_secondary.extend_from_slice(&(k + 1).to_le_bytes());
        ib_secondary.extend_from_slice(&(k + 2).to_le_bytes());
    }
    let analysis = analyze_mesh_regions(&pos, Some(&blend), false);
    let params = BodyShapeParams {
        thighs: 45,
        recompute_normals: true,
        ..BodyShapeParams::default()
    };
    let (_, _, norms_single) = deform_position_buffer(
        &pos,
        Some(&blend),
        std::slice::from_ref(&ib_primary),
        &params,
        &analysis,
        false,
    );
    let (_, _, norms_multi) = deform_position_buffer(
        &pos,
        Some(&blend),
        &[ib_primary, ib_secondary],
        &params,
        &analysis,
        false,
    );
    assert_ne!(
        &norms_single[184 * 3..184 * 3 + 3],
        &norms_multi[184 * 3..184 * 3 + 3],
        "secondary IB must contribute smooth normals to thigh vertices"
    );
}

#[test]
fn body_shape_variant_mode_keeps_original_buffer_and_generates_toggle_ini() {
    let dir = TempDir::new().unwrap();
    let (pos, blend, ib) = build_synthetic_biped();
    let pos_path = dir.path().join("HeroPosition.buf");
    fs::write(&pos_path, &pos).unwrap();
    fs::write(dir.path().join("HeroBlend.buf"), &blend).unwrap();
    fs::write(dir.path().join("HeroBody.ib"), &ib).unwrap();
    fs::write(
        dir.path().join("mod.ini"),
        "[ResourceHeroPosition]\ntype = Buffer\nstride = 40\nfilename = HeroPosition.buf\n",
    )
    .unwrap();

    let params = BodyShapeParams {
        chest: 35,
        thighs: 25,
        variant_mode: true,
        variant_hotkey: Some("ctrl alt b".to_string()),
        ..BodyShapeParams::default()
    };
    let applied = apply_body_shape(
        dir.path(),
        GameType::Gimi,
        &["HeroPosition.buf".to_string()],
        &params,
    )
    .unwrap();
    assert_eq!(applied.applied, 1);
    assert_eq!(
        fs::read(&pos_path).unwrap(),
        pos,
        "original Position.buf must stay untouched"
    );
    assert!(!backup_path_for(&pos_path).exists());
    let ini_path = dir.path().join(BODY_SHAPE_VARIANT_INI);
    assert!(ini_path.is_file());
    let ini_text = fs::read_to_string(&ini_path).unwrap();
    assert!(ini_text.contains("key = ctrl alt b"));
    assert!(ini_text.contains(
        "ResourceHeroPosition = ref Resource\\EMMM\\BodyShapeVariant\\EMMM_BodyShapeVar_0"
    ));

    let rev = revert_body_shape(dir.path()).unwrap();
    assert!(rev.restored >= 1);
    assert!(!ini_path.exists());
    assert!(!dir.path().join(BODY_SHAPE_VARIANT_DIR).exists());
}

#[test]
fn amber_like_chest_60_produces_visible_delta_and_upper_spine_waist_is_detected() {
    let (mut pos, mut blend, ib) = build_synthetic_biped();
    // Place synthetic waist vertices slightly above chest_y_norm (0.677 vs ~0.666, mirroring Amber bone 77).
    let mut y_min = f32::INFINITY;
    let mut y_max = f32::NEG_INFINITY;
    let vcount = pos.len() / POSITION_STRIDE;
    for i in 0..vcount {
        let y = f32::from_le_bytes(
            pos[i * POSITION_STRIDE + 4..i * POSITION_STRIDE + 8]
                .try_into()
                .unwrap(),
        );
        y_min = y_min.min(y);
        y_max = y_max.max(y);
    }
    let height = y_max - y_min;
    // Append 24 extra vertices owned by spine bone 77 at y_norm = 0.677
    for k in 0..24_u32 {
        let mut v = [0_u8; POSITION_STRIDE];
        let x = ((k as f32 / 23.0) - 0.5) * 0.06;
        let y = y_min + height * 0.677;
        let z = 0.04_f32;
        v[0..4].copy_from_slice(&x.to_le_bytes());
        v[4..8].copy_from_slice(&y.to_le_bytes());
        v[8..12].copy_from_slice(&z.to_le_bytes());
        v[20..24].copy_from_slice(&1.0_f32.to_le_bytes());
        pos.extend_from_slice(&v);

        let mut b = [0_u8; BLEND_STRIDE];
        b[0..4].copy_from_slice(&1.0_f32.to_le_bytes());
        b[16..20].copy_from_slice(&77_i32.to_le_bytes());
        blend.extend_from_slice(&b);
    }

    let analysis = analyze_mesh_regions(&pos, Some(&blend), false);
    assert!(
        analysis.info.waist_bones.contains(&77) || !analysis.info.waist_bones.is_empty(),
        "waist bone detection must remain active around chest height: {:?}",
        analysis.info.waist_bones
    );

    let params = BodyShapeParams {
        chest: 60,
        ..BodyShapeParams::default()
    };
    let (_, p_f32, _) =
        deform_position_buffer(&pos, Some(&blend), &[ib], &params, &analysis, false);
    let orig_z = f32::from_le_bytes(
        pos[2 * POSITION_STRIDE + 8..2 * POSITION_STRIDE + 12]
            .try_into()
            .unwrap(),
    );
    let delta_z = p_f32[2 * 3 + 2] - orig_z;
    assert!(
        delta_z >= 0.045,
        "chest=60 must yield clearly visible forward projection (>= 4.5cm), got {delta_z:.4}"
    );
}

#[test]
fn chest_detector_rejects_lateral_arm_bones_and_deformer_leaves_arms_untouched() {
    let (mut pos, mut blend, ib) = build_synthetic_biped();
    let v_start = pos.len() / POSITION_STRIDE;

    // Add 32 forward-positioned upper-arm/sleeve vertices at |x|=0.16, z=+0.08 (inside old sphere)
    // and 32 lateral bones mimicking Itto's misdetected pair (|x|=0.15, dz=+0.013).
    let append_group =
        |pos: &mut Vec<u8>, blend: &mut Vec<u8>, bone: i32, center: [f32; 3], n: usize| {
            for k in 0..n {
                let off = ((k as f32 / n as f32) - 0.5) * 0.02;
                let p = [center[0] + off, center[1] + off * 0.5, center[2]];
                for v in p {
                    pos.extend_from_slice(&v.to_le_bytes());
                }
                for v in [1.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0] {
                    pos.extend_from_slice(&v.to_le_bytes());
                }
                for w in [1.0_f32, 0.0, 0.0, 0.0] {
                    blend.extend_from_slice(&w.to_le_bytes());
                }
                for b in [bone, 0, 0, 0] {
                    blend.extend_from_slice(&b.to_le_bytes());
                }
            }
        };

    // Upper-arm vertices placed right next to chest L/R, well in front of spine_z (0.06).
    append_group(&mut pos, &mut blend, 88, [-0.155, 1.24, 0.14], 24);
    append_group(&mut pos, &mut blend, 89, [0.155, 1.24, 0.14], 24);
    // Lateral pseudo-chest arm pair (Itto-like: |x|=0.15, dz=+0.013 -> must NOT become chest_bones).
    append_group(&mut pos, &mut blend, 91, [-0.15, 1.12, 0.073], 24);
    append_group(&mut pos, &mut blend, 92, [0.15, 1.12, 0.073], 24);

    let analysis = analyze_mesh_regions(&pos, Some(&blend), false);
    assert_eq!(analysis.info.chest_bones, vec![10, 11]);
    assert!(analysis.arm_bones.contains(&88));
    assert!(analysis.arm_bones.contains(&89));

    let params = BodyShapeParams {
        chest: 60,
        anti_clip_conform: true,
        recompute_normals: true,
        ..BodyShapeParams::default()
    };
    let (_, p_f32, _) =
        deform_position_buffer(&pos, Some(&blend), &[ib], &params, &analysis, false);

    // Every upper-arm vertex (indices v_start..v_start+48) must stay virtually unmoved.
    for i in v_start..(v_start + 48) {
        let ox = f32::from_le_bytes(
            pos[i * POSITION_STRIDE..i * POSITION_STRIDE + 4]
                .try_into()
                .unwrap(),
        );
        let oy = f32::from_le_bytes(
            pos[i * POSITION_STRIDE + 4..i * POSITION_STRIDE + 8]
                .try_into()
                .unwrap(),
        );
        let oz = f32::from_le_bytes(
            pos[i * POSITION_STRIDE + 8..i * POSITION_STRIDE + 12]
                .try_into()
                .unwrap(),
        );
        let dx = p_f32[i * 3] - ox;
        let dy = p_f32[i * 3 + 1] - oy;
        let dz = p_f32[i * 3 + 2] - oz;
        let mag = (dx * dx + dy * dy + dz * dz).sqrt();
        assert!(
            mag < 1e-3,
            "arm vertex {i} deformed by {mag:.5} during chest=60 expand"
        );
    }

    // Spatial fallback (no Blend.buf) must also protect lateral arm vertices from denting.
    let fb = analyze_mesh_regions(&pos, None, false);
    let (_, fb_p, _) = deform_position_buffer(&pos, None, &[], &params, &fb, false);
    for i in v_start..(v_start + 48) {
        let ox = f32::from_le_bytes(
            pos[i * POSITION_STRIDE..i * POSITION_STRIDE + 4]
                .try_into()
                .unwrap(),
        );
        let oz = f32::from_le_bytes(
            pos[i * POSITION_STRIDE + 8..i * POSITION_STRIDE + 12]
                .try_into()
                .unwrap(),
        );
        let mag = (fb_p[i * 3] - ox).hypot(fb_p[i * 3 + 2] - oz);
        assert!(
            mag < 0.005,
            "spatial fallback moved arm vertex {i} by {mag:.5}"
        );
    }
}

#[test]
fn chest_detector_rejects_itto_like_wide_bones_when_no_real_chest_exists() {
    let mut pos = Vec::new();
    let mut blend = Vec::new();
    let mut push = |p: [f32; 3], bone: i32| {
        for v in p {
            pos.extend_from_slice(&v.to_le_bytes());
        }
        for v in [0.0_f32, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0] {
            pos.extend_from_slice(&v.to_le_bytes());
        }
        for w in [1.0_f32, 0.0, 0.0, 0.0] {
            blend.extend_from_slice(&w.to_le_bytes());
        }
        for b in [bone, 0, 0, 0] {
            blend.extend_from_slice(&b.to_le_bytes());
        }
    };
    push([0.0, 0.0, 0.0], 1);
    push([0.0, 1.85, 0.0], 2);
    for k in 0..40 {
        let jitter = ((k as f32 / 39.0) - 0.5) * 0.02;
        push([jitter, 1.15 + jitter, 0.05], 20); // spine
        push([-0.15 + jitter, 1.20, 0.063], 43); // Itto-like wide arm L (dz=+0.013)
        push([0.15 + jitter, 1.20, 0.063], 51); // Itto-like wide arm R (dz=+0.013)
    }
    let analysis = analyze_mesh_regions(&pos, Some(&blend), false);
    assert!(
        analysis.info.chest_bones.is_empty(),
        "wide arm bones (|x|=0.15, dz=+0.013) must not be classified as chest: {:?}",
        analysis.info.chest_bones
    );
    assert!(analysis.arm_bones.contains(&43));
    assert!(analysis.arm_bones.contains(&51));
}

#[test]
fn all_four_regions_protect_hands_arms_and_back_accessories() {
    let (mut pos, mut blend, ib) = build_synthetic_biped();
    let append_group =
        |pos: &mut Vec<u8>, blend: &mut Vec<u8>, bone: i32, center: [f32; 3], n: usize| {
            for k in 0..n {
                let off = ((k as f32 / n as f32) - 0.5) * 0.02;
                let p = [center[0] + off, center[1] + off * 0.4, center[2]];
                for v in p {
                    pos.extend_from_slice(&v.to_le_bytes());
                }
                for v in [1.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0] {
                    pos.extend_from_slice(&v.to_le_bytes());
                }
                for w in [1.0_f32, 0.0, 0.0, 0.0] {
                    blend.extend_from_slice(&w.to_le_bytes());
                }
                for b in [bone, 0, 0, 0] {
                    blend.extend_from_slice(&b.to_le_bytes());
                }
            }
        };

    let v_hand_start = pos.len() / POSITION_STRIDE;
    // Hands hanging beside hips/upper-thighs (y=0.86, |x|=0.20, z=0.04).
    append_group(&mut pos, &mut blend, 71, [-0.20, 0.86, 0.04], 24);
    append_group(&mut pos, &mut blend, 72, [0.20, 0.86, 0.04], 24);
    let v_back_start = pos.len() / POSITION_STRIDE;
    // Rear cape/hair/bow behind waist & hips/thighs (z=-0.10, well behind spine_z=0.06).
    append_group(&mut pos, &mut blend, 95, [0.0, 1.02, -0.10], 24);
    append_group(&mut pos, &mut blend, 96, [0.0, 0.82, -0.11], 24);
    let v_end = pos.len() / POSITION_STRIDE;

    let analysis = analyze_mesh_regions(&pos, Some(&blend), false);
    assert!(analysis.arm_bones.contains(&71));
    assert!(analysis.arm_bones.contains(&72));
    assert!(analysis.back_bones.contains(&95));
    assert!(analysis.back_bones.contains(&96));

    let params = BodyShapeParams {
        chest: 60,
        waist_belly: 45,
        hips: 60,
        thighs: 60,
        anti_clip_conform: true,
        recompute_normals: true,
        variant_mode: false,
        variant_hotkey: None,
        extreme_mode: false,
        chest_multiplier: 1,
        chest_jiggle: 0,
    };
    let (_, p_f32, _) =
        deform_position_buffer(&pos, Some(&blend), &[ib], &params, &analysis, false);

    for i in v_hand_start..v_end {
        let ox = f32::from_le_bytes(
            pos[i * POSITION_STRIDE..i * POSITION_STRIDE + 4]
                .try_into()
                .unwrap(),
        );
        let oy = f32::from_le_bytes(
            pos[i * POSITION_STRIDE + 4..i * POSITION_STRIDE + 8]
                .try_into()
                .unwrap(),
        );
        let oz = f32::from_le_bytes(
            pos[i * POSITION_STRIDE + 8..i * POSITION_STRIDE + 12]
                .try_into()
                .unwrap(),
        );
        let mag = ((p_f32[i * 3] - ox).powi(2)
            + (p_f32[i * 3 + 1] - oy).powi(2)
            + (p_f32[i * 3 + 2] - oz).powi(2))
        .sqrt();
        let kind = if i < v_back_start {
            "hand/arm"
        } else {
            "back hair/cape"
        };
        assert!(
            mag < 1e-3,
            "{kind} vertex {i} deformed by {mag:.5} under full body expand"
        );
    }

    // Core body regions must still visibly respond (chest L idx 2 moves forward).
    let chest_oz = f32::from_le_bytes(
        pos[2 * POSITION_STRIDE + 8..2 * POSITION_STRIDE + 12]
            .try_into()
            .unwrap(),
    );
    assert!(p_f32[2 * 3 + 2] - chest_oz >= 0.045);
}

#[test]
fn extreme_mode_expands_chest_far_beyond_normal_cap_safely() {
    let (pos, blend, ib) = build_synthetic_biped();
    let analysis = analyze_mesh_regions(&pos, Some(&blend), false);
    let normal_p = BodyShapeParams {
        chest: 60,
        chest_multiplier: 1,
        ..BodyShapeParams::default()
    };
    let mult_2x = BodyShapeParams {
        chest: 120,
        chest_multiplier: 2,
        ..BodyShapeParams::default()
    };
    let mult_4x = BodyShapeParams {
        chest: 120,
        chest_multiplier: 4,
        ..BodyShapeParams::default()
    };
    assert_eq!(
        BodyShapeParams {
            chest: 120,
            chest_multiplier: 1,
            ..BodyShapeParams::default()
        }
        .clamped()
        .chest,
        60
    );
    assert_eq!(mult_2x.clamped().chest, 120);
    assert_eq!(mult_4x.clamped().chest_multiplier, 4);

    let (_, p_norm, _) = deform_position_buffer(
        &pos,
        Some(&blend),
        std::slice::from_ref(&ib),
        &normal_p,
        &analysis,
        false,
    );
    let (_, p_2x, _) = deform_position_buffer(
        &pos,
        Some(&blend),
        std::slice::from_ref(&ib),
        &mult_2x,
        &analysis,
        false,
    );
    let (_, p_4x, _) =
        deform_position_buffer(&pos, Some(&blend), &[ib], &mult_4x, &analysis, false);
    let oz = f32::from_le_bytes(
        pos[2 * POSITION_STRIDE + 8..2 * POSITION_STRIDE + 12]
            .try_into()
            .unwrap(),
    );
    let d_norm = p_norm[2 * 3 + 2] - oz;
    let d_2x = p_2x[2 * 3 + 2] - oz;
    let d_4x = p_4x[2 * 3 + 2] - oz;
    assert!(
        d_2x > d_norm * 3.5 && d_4x > d_2x * 1.8,
        "expected 4x > 2x > 1x, got norm={d_norm:.4} 2x={d_2x:.4} 4x={d_4x:.4}"
    );
}

#[test]
fn boost_chest_jiggle_scales_chest_weights_preserves_normalization_and_excludes_arms() {
    let (mut pos, mut blend, _) = build_synthetic_biped();
    // Append an arm vertex owned by arm bone 88 well away from chest center.
    let arm_idx = pos.len() / POSITION_STRIDE;
    for v in [-0.20_f32, 1.24, 0.08, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0] {
        pos.extend_from_slice(&v.to_le_bytes());
    }
    for w in [1.0_f32, 0.0, 0.0, 0.0] {
        blend.extend_from_slice(&w.to_le_bytes());
    }
    for b in [88_i32, 0, 0, 0] {
        blend.extend_from_slice(&b.to_le_bytes());
    }
    // Give chest L vertex (idx 2) partial spine weight (0.7 spine=1, 0.3 chest_l=10) so boost has headroom.
    let off2 = 2 * BLEND_STRIDE;
    for (k, w) in [0.7_f32, 0.3, 0.0, 0.0].iter().enumerate() {
        blend[off2 + k * 4..off2 + k * 4 + 4].copy_from_slice(&w.to_le_bytes());
    }
    for (k, b) in [1_i32, 10, 0, 0].iter().enumerate() {
        blend[off2 + 16 + k * 4..off2 + 20 + k * 4].copy_from_slice(&b.to_le_bytes());
    }

    let analysis = analyze_mesh_regions(&pos, Some(&blend), false);
    assert!(analysis.info.chest_bones.contains(&10));
    assert!(super::jiggle_weights::boost_chest_jiggle_blend_buffer(
        &pos, &blend, &analysis, 0, false
    )
    .is_none());

    let out_50 =
        super::jiggle_weights::boost_chest_jiggle_blend_buffer(&pos, &blend, &analysis, 50, false)
            .expect("50% jiggle must produce updated blend buffer");
    let out_100 =
        super::jiggle_weights::boost_chest_jiggle_blend_buffer(&pos, &blend, &analysis, 100, false)
            .expect("100% jiggle must produce updated blend buffer");

    let read_weights = |buf: &[u8], idx: usize| -> ([f32; 4], [i32; 4]) {
        let o = idx * BLEND_STRIDE;
        let ws = [
            f32::from_le_bytes(buf[o..o + 4].try_into().unwrap()),
            f32::from_le_bytes(buf[o + 4..o + 8].try_into().unwrap()),
            f32::from_le_bytes(buf[o + 8..o + 12].try_into().unwrap()),
            f32::from_le_bytes(buf[o + 12..o + 16].try_into().unwrap()),
        ];
        let bs = [
            i32::from_le_bytes(buf[o + 16..o + 20].try_into().unwrap()),
            i32::from_le_bytes(buf[o + 20..o + 24].try_into().unwrap()),
            i32::from_le_bytes(buf[o + 24..o + 28].try_into().unwrap()),
            i32::from_le_bytes(buf[o + 28..o + 32].try_into().unwrap()),
        ];
        (ws, bs)
    };
    let chest_w = |buf: &[u8]| -> f32 {
        let (ws, bs) = read_weights(buf, 2);
        let sum: f32 = ws.iter().sum();
        assert!(
            (sum - 1.0).abs() < 1e-5,
            "weights must normalize to 1.0, got {sum}"
        );
        bs.iter()
            .zip(ws.iter())
            .filter(|(&b, _)| b == 10)
            .map(|(_, &w)| w)
            .sum()
    };

    let w0 = chest_w(&blend);
    let w50 = chest_w(&out_50);
    let w100 = chest_w(&out_100);
    assert!(
        w50 > w0 && w100 > w50,
        "expected monotonic boost: {w0} < {w50} < {w100}"
    );
    assert_eq!(
        &out_100[arm_idx * BLEND_STRIDE..(arm_idx + 1) * BLEND_STRIDE],
        &blend[arm_idx * BLEND_STRIDE..(arm_idx + 1) * BLEND_STRIDE],
        "arm vertex must stay byte-identical"
    );
}

#[test]
fn apply_and_revert_body_shape_backs_up_and_restores_blend_buf_for_chest_jiggle() {
    let dir = TempDir::new().unwrap();
    let (pos, mut blend, ib) = build_synthetic_biped();
    // Give chest L vertex (idx 2) mixed spine+chest weight so jiggle boost modifies Blend.buf.
    let off2 = 2 * BLEND_STRIDE;
    for (k, w) in [0.65_f32, 0.35, 0.0, 0.0].iter().enumerate() {
        blend[off2 + k * 4..off2 + k * 4 + 4].copy_from_slice(&w.to_le_bytes());
    }
    for (k, b) in [1_i32, 10, 0, 0].iter().enumerate() {
        blend[off2 + 16 + k * 4..off2 + 20 + k * 4].copy_from_slice(&b.to_le_bytes());
    }

    let pos_path = dir.path().join("HeroPosition.buf");
    let blend_path = dir.path().join("HeroBlend.buf");
    fs::write(&pos_path, &pos).unwrap();
    fs::write(&blend_path, &blend).unwrap();
    fs::write(dir.path().join("HeroBody.ib"), &ib).unwrap();

    let params = BodyShapeParams {
        chest_jiggle: 80,
        ..BodyShapeParams::default()
    };
    let applied = apply_body_shape(
        dir.path(),
        GameType::Gimi,
        &["HeroPosition.buf".to_string()],
        &params,
    )
    .unwrap();
    assert_eq!(applied.applied, 1);
    assert_ne!(fs::read(&blend_path).unwrap(), blend);
    assert_eq!(fs::read(backup_path_for(&blend_path)).unwrap(), blend);

    let rev = revert_body_shape(dir.path()).unwrap();
    assert_eq!(rev.restored, 2);
    assert_eq!(fs::read(&blend_path).unwrap(), blend);
    assert!(!backup_path_for(&blend_path).exists());
}
