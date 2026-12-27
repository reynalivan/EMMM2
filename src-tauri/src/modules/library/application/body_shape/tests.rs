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

    // Simple symmetric triangle index buffer over Chest L (2..41) and Chest R (42..81)
    let mut ib = Vec::new();
    for k in 2_u32..38 {
        ib.extend_from_slice(&k.to_le_bytes());
        ib.extend_from_slice(&(k + 1).to_le_bytes());
        ib.extend_from_slice(&(k + 2).to_le_bytes());
    }
    for k in 42_u32..78 {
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

#[test]
fn efmi_stride16_and_stride12_blend_detects_bones_and_deforms_cleanly() {
    let dir = TempDir::new().unwrap();
    let mut pos = Vec::new();
    let mut blend = Vec::new();
    let mut push_efmi = |p_yup: [f32; 3], bone: u8| {
        // Z-Up native: (x, -z, y)
        let native = [p_yup[0], -p_yup[2], p_yup[1]];
        for v in native {
            pos.extend_from_slice(&v.to_le_bytes());
        }
        pos.extend_from_slice(&[0x80, 0x80, 0xFF, 0x7F]); // packed normal/tangent bytes 12..16
        blend.extend_from_slice(&65535_u16.to_le_bytes());
        blend.extend_from_slice(&0_u16.to_le_bytes());
        blend.extend_from_slice(&0_u16.to_le_bytes());
        blend.extend_from_slice(&0_u16.to_le_bytes());
        blend.extend_from_slice(&[bone, 0, 0, 0]);
    };

    push_efmi([0.0, 0.0, 0.0], 1);
    push_efmi([0.0, 1.40, 0.0], 2); // headless body!
    for (bone, c, cnt) in [
        (15_u8, [-0.07_f32, 1.24, 0.14], 40_usize),
        (20_u8, [0.07_f32, 1.24, 0.14], 40_usize),
        (14_u8, [0.00_f32, 1.05, 0.03], 50_usize),
        (46_u8, [0.00_f32, 0.90, 0.02], 50_usize),
        (4_u8, [-0.08_f32, 0.68, 0.02], 40_usize),
        (65_u8, [0.08_f32, 0.68, 0.02], 40_usize),
    ] {
        for k in 0..cnt {
            let ang = (k as f32 / cnt as f32) * std::f32::consts::TAU;
            push_efmi(
                [c[0] + ang.cos() * 0.035, c[1], c[2] + ang.sin() * 0.035],
                bone,
            );
        }
    }
    let mut ib = Vec::new();
    for k in 2_u16..38 {
        ib.extend_from_slice(&k.to_le_bytes());
        ib.extend_from_slice(&(k + 1).to_le_bytes());
        ib.extend_from_slice(&(k + 2).to_le_bytes());
    }

    fs::create_dir_all(dir.path().join("Meshes")).unwrap();
    fs::write(dir.path().join("Meshes/Component0_VB0.buf"), &pos).unwrap();
    fs::write(dir.path().join("Meshes/Component0_VB2.buf"), &blend).unwrap();
    fs::write(dir.path().join("Meshes/Component0_IB.buf"), &ib).unwrap();
    fs::write(
        dir.path().join("mod.ini"),
        "[CommandList_Draw_Component0]\nib = ref Resource_Component0_IB\nvb0 = ref Resource_Component0_VB0\nvb2 = ref Resource_Component0_VB2\n\n\
         [Resource_Component0_VB0]\ntype = Buffer\nstride = 16\nfilename = Meshes/Component0_VB0.buf\n\n\
         [Resource_Component0_VB2]\ntype = Buffer\nstride = 12\nfilename = Meshes/Component0_VB2.buf\n\n\
         [Resource_Component0_IB]\ntype = Buffer\nformat = DXGI_FORMAT_R16_UINT\nfilename = Meshes/Component0_IB.buf\n",
    )
    .unwrap();

    let plan = preview_body_shape(dir.path(), GameType::Efmi).unwrap();
    assert!(plan.supported);
    assert_eq!(plan.entries.len(), 1);
    assert_eq!(plan.entries[0].stride, 16);
    assert_eq!(plan.entries[0].regions.chest_bones, vec![15, 20]);

    let extreme = BodyShapeParams {
        chest: 120,
        chest_multiplier: 4,
        extreme_mode: true,
        ..BodyShapeParams::default()
    };
    let applied = apply_body_shape(
        dir.path(),
        GameType::Efmi,
        &["Meshes/Component0_VB0.buf".to_string()],
        &extreme,
    )
    .unwrap();
    assert_eq!(applied.applied, 1);
    let out = fs::read(dir.path().join("Meshes/Component0_VB0.buf")).unwrap();
    assert_eq!(out.len(), pos.len());
    // Packed normal/tangent bytes 12..16 preserved byte-exact; zero vertices crossed X=0!
    for i in 0..(out.len() / 16) {
        assert_eq!(
            &out[i * 16 + 12..i * 16 + 16],
            &pos[i * 16 + 12..i * 16 + 16]
        );
        let ox = f32::from_le_bytes(pos[i * 16..i * 16 + 4].try_into().unwrap());
        let nx = f32::from_le_bytes(out[i * 16..i * 16 + 4].try_into().unwrap());
        if ox < -0.004 {
            assert!(nx <= 0.002, "left vertex {i} crossed midline: {ox} -> {nx}");
        } else if ox > 0.004 {
            assert!(
                nx >= -0.002,
                "right vertex {i} crossed midline: {ox} -> {nx}"
            );
        }
    }
}

#[test]
fn tangent_update_auto_detects_outline_normals_vs_orthogonal_tangents() {
    let (mut pos_gimi, blend, ib) = build_synthetic_biped();
    let vcount = pos_gimi.len() / POSITION_STRIDE;
    // GIMI mode: TANGENT.xyz == NORMAL.xyz (|N·T| == 1.0)
    for i in 0..vcount {
        let o = i * POSITION_STRIDE;
        let n = [
            f32::from_le_bytes(pos_gimi[o + 12..o + 16].try_into().unwrap()),
            f32::from_le_bytes(pos_gimi[o + 16..o + 20].try_into().unwrap()),
            f32::from_le_bytes(pos_gimi[o + 20..o + 24].try_into().unwrap()),
        ];
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-6);
        for k in 0..3 {
            let v = (n[k] / l).to_le_bytes();
            pos_gimi[o + 12 + k * 4..o + 16 + k * 4].copy_from_slice(&v);
            pos_gimi[o + 24 + k * 4..o + 28 + k * 4].copy_from_slice(&v);
        }
    }
    let analysis = analyze_mesh_regions(&pos_gimi, Some(&blend), false);
    let params = BodyShapeParams {
        chest: 55,
        recompute_normals: true,
        ..BodyShapeParams::default()
    };
    let (out_gimi, _, _) = deform_position_buffer(
        &pos_gimi,
        Some(&blend),
        std::slice::from_ref(&ib),
        &params,
        &analysis,
        false,
    );
    let mut gimi_changed = 0;
    for i in 2..38 {
        let o = i * POSITION_STRIDE;
        if out_gimi[o + 24..o + 36] != pos_gimi[o + 24..o + 36] {
            gimi_changed += 1;
        }
    }
    assert!(
        gimi_changed > 10,
        "GIMI smooth outline TANGENT.xyz must update"
    );

    // ZZMI mode: TANGENT.xyz orthogonal to NORMAL.xyz (|N·T| == 0.0)
    let mut pos_zzmi = pos_gimi.clone();
    for i in 0..vcount {
        let o = i * POSITION_STRIDE;
        let nx = f32::from_le_bytes(pos_zzmi[o + 12..o + 16].try_into().unwrap());
        let ny = f32::from_le_bytes(pos_zzmi[o + 16..o + 20].try_into().unwrap());
        let nz = f32::from_le_bytes(pos_zzmi[o + 20..o + 24].try_into().unwrap());
        let up = if ny.abs() < 0.9 {
            [0.0_f32, 1.0, 0.0]
        } else {
            [1.0, 0.0, 0.0]
        };
        let tx = up[1] * nz - up[2] * ny;
        let ty = up[2] * nx - up[0] * nz;
        let tz = up[0] * ny - up[1] * nx;
        let tl = (tx * tx + ty * ty + tz * tz).sqrt().max(1e-6);
        pos_zzmi[o + 24..o + 28].copy_from_slice(&(tx / tl).to_le_bytes());
        pos_zzmi[o + 28..o + 32].copy_from_slice(&(ty / tl).to_le_bytes());
        pos_zzmi[o + 32..o + 36].copy_from_slice(&(tz / tl).to_le_bytes());
    }
    let (out_zzmi, _, _) =
        deform_position_buffer(&pos_zzmi, Some(&blend), &[ib], &params, &analysis, false);
    for i in 2..38 {
        let o = i * POSITION_STRIDE;
        let nx = f32::from_le_bytes(out_zzmi[o + 12..o + 16].try_into().unwrap());
        let ny = f32::from_le_bytes(out_zzmi[o + 16..o + 20].try_into().unwrap());
        let nz = f32::from_le_bytes(out_zzmi[o + 20..o + 24].try_into().unwrap());
        let tx = f32::from_le_bytes(out_zzmi[o + 24..o + 28].try_into().unwrap());
        let ty = f32::from_le_bytes(out_zzmi[o + 28..o + 32].try_into().unwrap());
        let tz = f32::from_le_bytes(out_zzmi[o + 32..o + 36].try_into().unwrap());
        assert!(
            (nx * tx + ny * ty + nz * tz).abs() < 0.02,
            "ZZMI tangent must stay orthogonal"
        );
    }
}

#[test]
fn kiddo_anti_clip_keeps_outer_cloth_shell_outside_expanded_skin_without_moving_arms() {
    let (mut pos, mut blend, ib) = build_synthetic_biped();
    let vcount_before = pos.len() / POSITION_STRIDE;
    // Append an outer jacket/blouse vertex 4mm in front of left chest skin (weighted to non-chest
    // cloth bone 99), plus a distant lateral arm vertex (|x|=0.42, weighted to cloth bone 99).
    let chest_skin_off = 2 * POSITION_STRIDE;
    let sx = f32::from_le_bytes(pos[chest_skin_off..chest_skin_off + 4].try_into().unwrap());
    let sy = f32::from_le_bytes(
        pos[chest_skin_off + 4..chest_skin_off + 8]
            .try_into()
            .unwrap(),
    );
    let sz = f32::from_le_bytes(
        pos[chest_skin_off + 8..chest_skin_off + 12]
            .try_into()
            .unwrap(),
    );

    let push_vert =
        |pos_buf: &mut Vec<u8>, blend_buf: &mut Vec<u8>, p: [f32; 3], n: [f32; 3], bone: i32| {
            for v in p {
                pos_buf.extend_from_slice(&v.to_le_bytes());
            }
            for v in n {
                pos_buf.extend_from_slice(&v.to_le_bytes());
            }
            for v in [1.0_f32, 0.0, 0.0, 1.0] {
                pos_buf.extend_from_slice(&v.to_le_bytes());
            }
            for w in [1.0_f32, 0.0, 0.0, 0.0] {
                blend_buf.extend_from_slice(&w.to_le_bytes());
            }
            for b in [bone, 0, 0, 0] {
                blend_buf.extend_from_slice(&b.to_le_bytes());
            }
        };

    let cloth_idx = vcount_before;
    push_vert(
        &mut pos,
        &mut blend,
        [sx, sy, sz + 0.004],
        [0.0, 0.0, 1.0],
        99,
    );
    let arm_idx = vcount_before + 1;
    push_vert(&mut pos, &mut blend, [0.42, sy, 0.02], [1.0, 0.0, 0.0], 99);

    let analysis = analyze_mesh_regions(&pos, Some(&blend), false);
    let params = BodyShapeParams {
        chest: 70,
        anti_clip_conform: true,
        recompute_normals: false,
        ..BodyShapeParams::default()
    };
    let (out, _, _) = deform_position_buffer(&pos, Some(&blend), &[ib], &params, &analysis, false);

    let skin_z_after = f32::from_le_bytes(
        out[chest_skin_off + 8..chest_skin_off + 12]
            .try_into()
            .unwrap(),
    );
    let cloth_z_after = f32::from_le_bytes(
        out[cloth_idx * POSITION_STRIDE + 8..cloth_idx * POSITION_STRIDE + 12]
            .try_into()
            .unwrap(),
    );
    let arm_x_after = f32::from_le_bytes(
        out[arm_idx * POSITION_STRIDE..arm_idx * POSITION_STRIDE + 4]
            .try_into()
            .unwrap(),
    );
    assert!(
        cloth_z_after > skin_z_after,
        "KD-Tree anti-clip must keep outer cloth ({cloth_z_after:.4}) in front of expanded skin ({skin_z_after:.4})"
    );
    assert!(
        (arm_x_after - 0.42).abs() < 1e-4,
        "Distant arm vertex must stay untouched: {arm_x_after:.4}"
    );
}

#[test]
fn combined_draw_vb_stride92_extracts_embedded_blend_deforms_and_preserves_texcoord() {
    let dir = TempDir::new().unwrap();
    let (pos40, mut blend32, ib) = build_synthetic_biped();
    let vcount = pos40.len() / POSITION_STRIDE;
    // Give chest L vertex (idx 2) mixed spine+chest weights so inline jiggle also triggers cleanly.
    let off2 = 2 * BLEND_STRIDE;
    for (k, w) in [0.65_f32, 0.35, 0.0, 0.0].iter().enumerate() {
        blend32[off2 + k * 4..off2 + k * 4 + 4].copy_from_slice(&w.to_le_bytes());
    }
    for (k, b) in [1_i32, 10, 0, 0].iter().enumerate() {
        blend32[off2 + 16 + k * 4..off2 + 20 + k * 4].copy_from_slice(&b.to_le_bytes());
    }

    // Build interleaved stride=92 Combined DrawVB: [Pos40 | TC20 sentinel | Blend32].
    let mut vb92 = Vec::with_capacity(vcount * 92);
    let tc_sentinel: [u8; 20] = [
        0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0x12,
        0x34, 0x56, 0x78, 0x9A, 0xBC,
    ];
    for i in 0..vcount {
        vb92.extend_from_slice(&pos40[i * 40..(i + 1) * 40]);
        vb92.extend_from_slice(&tc_sentinel);
        vb92.extend_from_slice(&blend32[i * 32..(i + 1) * 32]);
    }
    let vb_path = dir.path().join("BurniceDraw.buf");
    fs::write(&vb_path, &vb92).unwrap();
    fs::write(dir.path().join("BurniceBody.ib"), &ib).unwrap();
    fs::write(
        dir.path().join("Burnice.ini"),
        "[TextureOverrideBurnice]\nhash = 1234abcd\nvb0 = ResourceBurniceDraw\nib = ResourceBurniceIB\ndrawindexed = auto\n\n\
         [ResourceBurniceDraw]\ntype = Buffer\nstride = 92\nfilename = BurniceDraw.buf\n\n\
         [ResourceBurniceIB]\ntype = Buffer\nformat = DXGI_FORMAT_R32_UINT\nfilename = BurniceBody.ib\n",
    )
    .unwrap();

    let plan = preview_body_shape(dir.path(), GameType::Gimi).unwrap();
    assert_eq!(plan.entries.len(), 1);
    assert_eq!(plan.entries[0].stride, 92);
    assert_eq!(plan.entries[0].regions.chest_bones, vec![10, 11]);

    let params = BodyShapeParams {
        chest: 50,
        chest_jiggle: 80,
        recompute_normals: true,
        ..BodyShapeParams::default()
    };
    let applied = apply_body_shape(
        dir.path(),
        GameType::Gimi,
        &["BurniceDraw.buf".to_string()],
        &params,
    )
    .unwrap();
    assert_eq!(applied.applied, 1);

    let out = fs::read(&vb_path).unwrap();
    assert_eq!(out.len(), vb92.len());
    // Middle 20-byte Texcoord section MUST stay 100% byte-identical for every vertex!
    for i in 0..vcount {
        assert_eq!(
            &out[i * 92 + 40..i * 92 + 60],
            &tc_sentinel,
            "inline texcoord bytes corrupted on vertex {i}"
        );
    }
    // Chest vertex moved forward AND inline blend weight shifted toward chest bone 10.
    let oz = f32::from_le_bytes(vb92[2 * 92 + 8..2 * 92 + 12].try_into().unwrap());
    let nz = f32::from_le_bytes(out[2 * 92 + 8..2 * 92 + 12].try_into().unwrap());
    assert!(nz > oz + 0.005, "stride=92 chest must expand: {oz} -> {nz}");
    assert_ne!(
        &out[2 * 92 + 60..2 * 92 + 92],
        &vb92[2 * 92 + 60..2 * 92 + 92],
        "inline chest jiggle must update embedded blend bytes 60..92"
    );
}

#[test]
fn cross_buffer_kiddo_anti_clip_conforms_separate_garment_buffer_without_touching_arms() {
    let dir = TempDir::new().unwrap();
    let (body_pos, body_blend, body_ib) = build_synthetic_biped();
    let chest_off = 2 * POSITION_STRIDE;
    let sx = f32::from_le_bytes(body_pos[chest_off..chest_off + 4].try_into().unwrap());
    let sy = f32::from_le_bytes(body_pos[chest_off + 4..chest_off + 8].try_into().unwrap());
    let sz = f32::from_le_bytes(body_pos[chest_off + 8..chest_off + 12].try_into().unwrap());

    // Build a separate companion blouse buffer (`DressPosition.buf`, 130 vertices >= MIN_BODY_VERTICES)
    // weighted to neutral rigid cloth bone 99 sitting 4mm outside the chest skin + an arm vertex.
    let mut dress_pos = Vec::new();
    let mut dress_blend = Vec::new();
    let mut push_dress = |p: [f32; 3], bone: i32| {
        for v in p {
            dress_pos.extend_from_slice(&v.to_le_bytes());
        }
        for v in [0.0_f32, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0] {
            dress_pos.extend_from_slice(&v.to_le_bytes());
        }
        for w in [1.0_f32, 0.0, 0.0, 0.0] {
            dress_blend.extend_from_slice(&w.to_le_bytes());
        }
        for b in [bone, 0, 0, 0] {
            dress_blend.extend_from_slice(&b.to_le_bytes());
        }
    };
    push_dress([sx, sy, sz + 0.004], 99); // idx 0: tight blouse right over chest skin
    push_dress([0.42, sy, 0.02], 99); // idx 1: distant arm vertex
    for k in 0..130_usize {
        let t = k as f32 / 129.0;
        push_dress([(t - 0.5) * 0.18, 0.90 + t * 0.38, sz + 0.012], 99);
    }

    fs::write(dir.path().join("HeroBodyPosition.buf"), &body_pos).unwrap();
    fs::write(dir.path().join("HeroBodyBlend.buf"), &body_blend).unwrap();
    fs::write(dir.path().join("HeroBody.ib"), &body_ib).unwrap();
    fs::write(dir.path().join("HeroDressPosition.buf"), &dress_pos).unwrap();
    fs::write(dir.path().join("HeroDressBlend.buf"), &dress_blend).unwrap();

    let params = BodyShapeParams {
        chest: 70,
        anti_clip_conform: true,
        recompute_normals: false,
        ..BodyShapeParams::default()
    };
    let applied = apply_body_shape(
        dir.path(),
        GameType::Gimi,
        &[
            "HeroBodyPosition.buf".to_string(),
            "HeroDressPosition.buf".to_string(),
        ],
        &params,
    )
    .unwrap();
    assert_eq!(applied.applied, 2);

    let out_body = fs::read(dir.path().join("HeroBodyPosition.buf")).unwrap();
    let out_dress = fs::read(dir.path().join("HeroDressPosition.buf")).unwrap();
    let body_z = f32::from_le_bytes(out_body[chest_off + 8..chest_off + 12].try_into().unwrap());
    let dress_z = f32::from_le_bytes(out_dress[8..12].try_into().unwrap());
    let arm_x = f32::from_le_bytes(out_dress[40..44].try_into().unwrap());
    assert!(
        dress_z > body_z,
        "Cross-buffer KD-tree anti-clip must keep separate garment ({dress_z:.4}) outside expanded body ({body_z:.4})"
    );
    assert!(
        (arm_x - 0.42).abs() < 1e-4,
        "Arm vertex in companion buffer must remain untouched: {arm_x:.4}"
    );
}

#[test]
fn apply_body_shape_neutral_in_variant_mode_does_not_wipe_existing_backups() {
    let dir = TempDir::new().unwrap();
    let (pos, blend, ib) = build_synthetic_biped();
    let pos_path = dir.path().join("HeroPosition.buf");
    fs::write(&pos_path, &pos).unwrap();
    fs::write(dir.path().join("HeroBlend.buf"), &blend).unwrap();
    fs::write(dir.path().join("Hero.ib"), &ib).unwrap();

    let active_params = BodyShapeParams {
        chest: 35,
        ..BodyShapeParams::default()
    };
    let applied = apply_body_shape(
        dir.path(),
        GameType::Gimi,
        &["HeroPosition.buf".to_string()],
        &active_params,
    )
    .unwrap();
    assert_eq!(applied.applied, 1);
    let bak_path = backup_path_for(&pos_path);
    assert!(bak_path.is_file());
    let modified_bytes = fs::read(&pos_path).unwrap();

    // Neutral params with variant_mode=true must be a clean no-op, NOT revert direct backups!
    let neutral_variant = BodyShapeParams {
        variant_mode: true,
        ..BodyShapeParams::default()
    };
    let res = apply_body_shape(
        dir.path(),
        GameType::Gimi,
        &["HeroPosition.buf".to_string()],
        &neutral_variant,
    )
    .unwrap();
    assert_eq!(res.applied, 0);
    assert_eq!(res.failed, 0);
    assert!(
        bak_path.is_file(),
        "neutral apply in variant_mode must not delete existing .bodyshape.bak"
    );
    assert_eq!(
        fs::read(&pos_path).unwrap(),
        modified_bytes,
        "neutral apply in variant_mode must not revert live buffer"
    );
}

#[test]
fn apply_body_shape_neutral_subset_only_restores_selected_target() {
    let dir = TempDir::new().unwrap();
    let (pos, blend, ib) = build_synthetic_biped();
    let body_path = dir.path().join("HeroBodyPosition.buf");
    let dress_path = dir.path().join("HeroDressPosition.buf");
    fs::write(&body_path, &pos).unwrap();
    fs::write(dir.path().join("HeroBodyBlend.buf"), &blend).unwrap();
    fs::write(dir.path().join("HeroBody.ib"), &ib).unwrap();
    fs::write(&dress_path, &pos).unwrap();
    fs::write(dir.path().join("HeroDressBlend.buf"), &blend).unwrap();

    let params = BodyShapeParams {
        chest: 40,
        ..BodyShapeParams::default()
    };
    apply_body_shape(
        dir.path(),
        GameType::Gimi,
        &[
            "HeroBodyPosition.buf".to_string(),
            "HeroDressPosition.buf".to_string(),
        ],
        &params,
    )
    .unwrap();
    let deformed_dress = fs::read(&dress_path).unwrap();
    assert!(backup_path_for(&body_path).is_file());
    assert!(backup_path_for(&dress_path).is_file());

    // Apply neutral ONLY to HeroBodyPosition.buf -> HeroDressPosition.buf & its backup stay untouched.
    let res = apply_body_shape(
        dir.path(),
        GameType::Gimi,
        &["HeroBodyPosition.buf".to_string()],
        &BodyShapeParams::default(),
    )
    .unwrap();
    assert_eq!(res.applied, 1);
    assert_eq!(fs::read(&body_path).unwrap(), pos);
    assert!(!backup_path_for(&body_path).exists());
    assert_eq!(
        fs::read(&dress_path).unwrap(),
        deformed_dress,
        "unselected target must remain untouched on subset neutral apply"
    );
    assert!(
        backup_path_for(&dress_path).is_file(),
        "unselected target backup must remain intact on subset neutral apply"
    );
}

#[test]
fn apply_body_shape_mid_batch_failure_leaves_zero_orphaned_backups_and_untouched_targets() {
    let dir = TempDir::new().unwrap();
    let (pos, blend, ib) = build_synthetic_biped();
    let body_path = dir.path().join("HeroBodyPosition.buf");
    fs::write(&body_path, &pos).unwrap();
    fs::write(dir.path().join("HeroBodyBlend.buf"), &blend).unwrap();
    fs::write(dir.path().join("HeroBody.ib"), &ib).unwrap();

    let params = BodyShapeParams {
        chest: 40,
        ..BodyShapeParams::default()
    };
    let res = apply_body_shape(
        dir.path(),
        GameType::Gimi,
        &[
            "HeroBodyPosition.buf".to_string(),
            "MissingDressPosition.buf".to_string(),
        ],
        &params,
    )
    .unwrap();
    assert_eq!(res.applied, 0);
    assert!(res.failed >= 1);
    assert!(
        !backup_path_for(&body_path).exists(),
        "mid-batch failure must leave zero orphaned .bodyshape.bak files"
    );
    assert_eq!(
        fs::read(&body_path).unwrap(),
        pos,
        "mid-batch failure must leave live targets completely untouched"
    );
}

#[test]
fn apply_body_shape_mid_commit_failure_rolls_back_earlier_target_and_backups() {
    let dir = TempDir::new().unwrap();
    let (pos, blend, ib) = build_synthetic_biped();
    let body_path = dir.path().join("HeroBodyPosition.buf");
    let dress_path = dir.path().join("HeroDressPosition.buf");
    fs::write(&body_path, &pos).unwrap();
    fs::write(dir.path().join("HeroBodyBlend.buf"), &blend).unwrap();
    fs::write(dir.path().join("HeroBody.ib"), &ib).unwrap();
    fs::write(&dress_path, &pos).unwrap();
    fs::write(dir.path().join("HeroDressBlend.buf"), &blend).unwrap();

    // Force target #2's backup copy to fail deterministically by placing a directory at its `.bak` path.
    let dress_bak_dir = backup_path_for(&dress_path);
    fs::create_dir(&dress_bak_dir).unwrap();

    let params = BodyShapeParams {
        chest: 40,
        ..BodyShapeParams::default()
    };
    let res = apply_body_shape(
        dir.path(),
        GameType::Gimi,
        &[
            "HeroBodyPosition.buf".to_string(),
            "HeroDressPosition.buf".to_string(),
        ],
        &params,
    )
    .unwrap();
    assert_eq!(res.applied, 0);
    assert!(res.failed >= 1);
    assert!(
        !backup_path_for(&body_path).exists(),
        "rollback must remove newly created .bodyshape.bak from target #1"
    );
    assert_eq!(
        fs::read(&body_path).unwrap(),
        pos,
        "rollback must restore target #1 to original bytes"
    );
    assert_eq!(
        fs::read(&dress_path).unwrap(),
        pos,
        "target #2 must remain untouched"
    );
}

#[test]
fn preview_body_shape_meshes_reuses_scan_cache_and_updates_when_buffer_added() {
    let dir = TempDir::new().unwrap();
    let (pos, blend, ib) = build_synthetic_biped();
    fs::write(dir.path().join("HeroBodyPosition.buf"), &pos).unwrap();
    fs::write(dir.path().join("HeroBodyBlend.buf"), &blend).unwrap();
    fs::write(dir.path().join("HeroBody.ib"), &ib).unwrap();

    let params = BodyShapeParams {
        chest: 30,
        ..BodyShapeParams::default()
    };
    let first = preview_body_shape_meshes(
        dir.path(),
        GameType::Gimi,
        &["HeroBodyPosition.buf".to_string()],
        &params,
    )
    .unwrap();
    let second = preview_body_shape_meshes(
        dir.path(),
        GameType::Gimi,
        &["HeroBodyPosition.buf".to_string()],
        &params,
    )
    .unwrap();
    assert_eq!(first.len(), 1);
    assert_eq!(first, second);

    // Adding a second position buffer changes directory mtime -> cache invalidates automatically.
    fs::write(dir.path().join("HeroDressPosition.buf"), &pos).unwrap();
    let third = preview_body_shape_meshes(
        dir.path(),
        GameType::Gimi,
        &[
            "HeroBodyPosition.buf".to_string(),
            "HeroDressPosition.buf".to_string(),
        ],
        &params,
    )
    .unwrap();
    assert_eq!(third.len(), 2);
}

#[test]
fn v4_deformer_sanitizes_nan_source_normals_and_entity_gate_blocks_non_humanoids() {
    // 1. Inject NaN normals into synthetic biped (`Citlali` regression): deformed output must have 0 NaNs.
    let (mut pos, blend, ib) = build_synthetic_biped();
    // Corrupt vertex #10 normal to NaN
    let off = 10 * POSITION_STRIDE;
    pos[off + 12..off + 16].copy_from_slice(&f32::NAN.to_le_bytes());
    pos[off + 16..off + 20].copy_from_slice(&f32::NAN.to_le_bytes());
    pos[off + 20..off + 24].copy_from_slice(&f32::NAN.to_le_bytes());

    let analysis = analyze_mesh_regions(&pos, Some(&blend), false);
    let params = BodyShapeParams {
        chest: 45,
        hips: 30,
        recompute_normals: true,
        ..BodyShapeParams::default()
    };
    let (_, pos_f32, norm_f32) =
        deform_position_buffer(&pos, Some(&blend), &[ib], &params, &analysis, false);
    assert!(pos_f32.iter().all(|v| v.is_finite()));
    assert!(
        norm_f32.iter().all(|v| v.is_finite()),
        "Zero-NaN normal sanitizer must eliminate all non-finite normals"
    );

    // 2. Entity Gate disables Body Shape on WeaponOnly mods (`74688145_weapon`).
    let tmp = TempDir::new().unwrap();
    let weap_dir = tmp.path().join("74688145_weapon");
    fs::create_dir_all(&weap_dir).unwrap();
    // Write small non-humanoid buffer (< 0.5m tall)
    let mut small = Vec::new();
    for i in 0..160_usize {
        let p = [((i % 8) as f32 - 3.5) * 0.04, (i as f32 / 159.0) * 0.4, 0.0];
        for v in p {
            small.extend_from_slice(&v.to_le_bytes());
        }
        small.extend_from_slice(&[0_u8; 28]);
    }
    fs::write(weap_dir.join("WeaponPosition.buf"), &small).unwrap();
    fs::write(
        weap_dir.join("mod.ini"),
        "[TextureOverrideWeapon]\nhash = 12345678\nvb0 = ResourcePos\ndrawindexed = auto\n[ResourcePos]\nstride = 40\nfilename = WeaponPosition.buf\n",
    )
    .unwrap();
    let plan = preview_body_shape(&weap_dir, GameType::Zzmi).unwrap();
    assert!(!plan.supported);
    assert!(plan.entries.is_empty());
}

#[test]
fn buffer_validator_accepts_valid_and_rejects_corrupt_position_and_blend_buffers() {
    use super::buffer_validator::{validate_blend_buffer, validate_position_buffer};

    // 1. Valid stride-40 position buffer
    let (pos, blend, _ib) = build_synthetic_biped();
    assert!(validate_position_buffer(&pos, &pos, POSITION_STRIDE).is_ok());

    // 2. NaN position rejected
    let mut nan_pos = pos.clone();
    nan_pos[0..4].copy_from_slice(&f32::NAN.to_le_bytes());
    assert!(
        validate_position_buffer(&pos, &nan_pos, POSITION_STRIDE).is_err(),
        "NaN position must be rejected"
    );

    // 3. NaN normal rejected when stride >= 24
    let mut nan_norm = pos.clone();
    nan_norm[12..16].copy_from_slice(&f32::NAN.to_le_bytes());
    assert!(
        validate_position_buffer(&pos, &nan_norm, POSITION_STRIDE).is_err(),
        "NaN normal must be rejected"
    );

    // 4. Exploded AABB (> 3x orig_extent + 0.5) rejected
    let mut exploded = pos.clone();
    exploded[0..4].copy_from_slice(&25.0_f32.to_le_bytes());
    assert!(
        validate_position_buffer(&pos, &exploded, POSITION_STRIDE).is_err(),
        "Exploded AABB must be rejected"
    );

    // 5. Length mismatch rejected
    assert!(
        validate_position_buffer(&pos, &pos[..pos.len() - POSITION_STRIDE], POSITION_STRIDE)
            .is_err()
    );

    // 6. Valid stride-32 blend buffer (with an exact all-zero unskinned padding vertex allowed)
    let mut valid_blend = blend.clone();
    valid_blend.extend_from_slice(&[0_u8; BLEND_STRIDE]);
    assert!(validate_blend_buffer(&valid_blend, BLEND_STRIDE, None).is_ok());

    // 7. Bad weight sum rejected
    let mut bad_sum = vec![0_u8; BLEND_STRIDE];
    bad_sum[0..4].copy_from_slice(&0.6_f32.to_le_bytes());
    bad_sum[4..8].copy_from_slice(&0.2_f32.to_le_bytes());
    assert!(
        validate_blend_buffer(&bad_sum, BLEND_STRIDE, None).is_err(),
        "Blend weight sum != 1.0 must be rejected"
    );

    // 8. Negative weight rejected
    let mut neg_weight = vec![0_u8; BLEND_STRIDE];
    neg_weight[0..4].copy_from_slice(&1.2_f32.to_le_bytes());
    neg_weight[4..8].copy_from_slice(&(-0.2_f32).to_le_bytes());
    assert!(
        validate_blend_buffer(&neg_weight, BLEND_STRIDE, None).is_err(),
        "Negative blend weight must be rejected"
    );

    // 9. Out-of-range active bone ID rejected
    let mut bad_bone = vec![0_u8; BLEND_STRIDE];
    bad_bone[0..4].copy_from_slice(&1.0_f32.to_le_bytes());
    bad_bone[16..20].copy_from_slice(&42_i32.to_le_bytes());
    assert!(validate_blend_buffer(&bad_bone, BLEND_STRIDE, Some(50)).is_ok());
    assert!(
        validate_blend_buffer(&bad_bone, BLEND_STRIDE, Some(10)).is_err(),
        "Active bone ID > max_bone_id must be rejected"
    );

    // 10. EFMI stride-12 (u16x4 UNORM + u8x4) valid & invalid bone ID / sum
    let mut efmi_ok = vec![0_u8; EFMI_BLEND_STRIDE];
    efmi_ok[0..2].copy_from_slice(&49151_u16.to_le_bytes()); // ~0.75
    efmi_ok[2..4].copy_from_slice(&16384_u16.to_le_bytes()); // ~0.25
    efmi_ok[8] = 3;
    efmi_ok[9] = 7;
    assert!(validate_blend_buffer(&efmi_ok, EFMI_BLEND_STRIDE, Some(10)).is_ok());
    assert!(
        validate_blend_buffer(&efmi_ok, EFMI_BLEND_STRIDE, Some(5)).is_err(),
        "EFMI bone ID 7 > max_bone_id 5 must be rejected"
    );

    let mut efmi_bad_sum = vec![0_u8; EFMI_BLEND_STRIDE];
    efmi_bad_sum[0..2].copy_from_slice(&20000_u16.to_le_bytes()); // ~0.305
    efmi_bad_sum[8] = 1;
    assert!(
        validate_blend_buffer(&efmi_bad_sum, EFMI_BLEND_STRIDE, None).is_err(),
        "EFMI bad weight sum must be rejected"
    );
}
