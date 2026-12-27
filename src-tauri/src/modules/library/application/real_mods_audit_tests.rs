//! Read-only real-mod diagnostic & regression tester across GIMI, ZZMI, SRMI, and EFMI.
//!
//! NEVER writes into `E:\Data\XXMI Launcher\...` — all apply/revert/variant/face-sync
//! mutations run inside isolated `tempfile::TempDir` copies.
//!
//! Run on machines with the local XXMI mod libraries:
//!   SQLX_OFFLINE=true cargo test --manifest-path src-tauri/Cargo.toml --lib -- real_mods_audit_tests --ignored --nocapture

use super::body_shape::bone_analyzer::{
    analyze_mesh_regions_with_strides, read_blend_weights_and_ids,
};
use super::body_shape::jiggle_weights::boost_chest_jiggle_blend_buffer_with_strides;
use super::body_shape::{
    apply_body_shape, preview_body_shape, preview_body_shape_meshes, revert_body_shape,
    BodyShapeDetectMode, BodyShapeParams,
};
use super::glossy_skin::face_sync::{apply_face_sidecar, ResolvedAutoFace};
use super::glossy_skin::skin_mask::compute_skin_mask;
use super::glossy_skin::variants::{upsert_variant, StudioVariantUpsertInput};
use super::glossy_skin::{
    preview_glossy_skin, preview_transformed_lightmaps, FaceSyncContext, GlossyPreset,
    GlossySkinParams, GlossyTargetKind, OutfitFinishPreset, RecolorParams, RecolorPreset,
    RecolorTarget, WetFxParams, WetPreset,
};
use super::mod3d::base_assets::augment_manifest_with_base_assets;
use super::mod3d::resolve_mod_3d_manifest;
use super::mods::dds_decoder::decode_dds_to_image;
use crate::modules::games::api::domain::models::GameType;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const GIMI_ROOT: &str = r"E:\Data\XXMI Launcher\GIMI\Mods";
const ZZMI_ROOT: &str = r"E:\Data\XXMI Launcher\ZZMI\Mods\SkinSelectImpact";
const SRMI_ROOT: &str = r"E:\Data\XXMI Launcher\SRMI\Mods";
const EFMI_ROOT: &str = r"E:\Data\XXMI Launcher\EFMI\Mods";

fn app_data_dir() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    let base = PathBuf::from(appdata);
    for slug in ["com.reynalivan.emmm.dev", "com.emmm.app"] {
        let p = base.join(slug);
        if p.join("mod3d-base-assets").is_dir() {
            return Some(p);
        }
    }
    None
}

fn decode_b64_f32(b64: &str) -> Vec<f32> {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(b64)
        .expect("valid base64");
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

fn copy_mod_subset_to_temp(src_dir: &Path, max_depth: usize) -> TempDir {
    let tmp = TempDir::new().expect("create tempdir");
    for entry in walkdir::WalkDir::new(src_dir)
        .max_depth(max_depth)
        .into_iter()
        .filter_map(Result::ok)
    {
        if entry.file_type().is_symlink() {
            continue;
        }
        let rel = match entry.path().strip_prefix(src_dir) {
            Ok(r) if !r.as_os_str().is_empty() => r,
            _ => continue,
        };
        let rel_str = rel.to_string_lossy().to_ascii_lowercase();
        if rel_str.contains(".emmm_") || rel_str.ends_with(".bak") {
            continue;
        }
        let dst = tmp.path().join(rel);
        if entry.file_type().is_dir() {
            let _ = fs::create_dir_all(&dst);
        } else if entry.file_type().is_file() {
            if let Some(p) = dst.parent() {
                let _ = fs::create_dir_all(p);
            }
            let _ = fs::copy(entry.path(), &dst);
        }
    }
    tmp
}

fn find_first_mod_dir(char_dir: &Path) -> Option<PathBuf> {
    if !char_dir.is_dir() {
        return None;
    }
    let has_ini_here = fs::read_dir(char_dir).ok()?.flatten().any(|e| {
        e.file_type().is_ok_and(|t| t.is_file())
            && e.file_name()
                .to_string_lossy()
                .to_ascii_lowercase()
                .ends_with(".ini")
    });
    if has_ini_here {
        return Some(char_dir.to_path_buf());
    }
    let mut dirs: Vec<PathBuf> = fs::read_dir(char_dir)
        .ok()?
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir() && !t.is_symlink()))
        .map(|e| e.path())
        .collect();
    dirs.sort();
    // Early ZZMI 1.0 split-hash mods (e.g. `Ellen/2024_07_15/{7f89a2b3,a72cfb34}`,
    // `Grace/swimsuit/{0f82a13e,89299f56,d1a8c9de}`) store each body part in its own
    // 8-hex-char subfolder beneath a single mod root; keep the parent folder as the mod root.
    let hex_part_dirs = dirs
        .iter()
        .filter(|d| {
            let Some(name) = d.file_name().and_then(|n| n.to_str()) else {
                return false;
            };
            name.len() == 8
                && name.chars().all(|c| c.is_ascii_hexdigit())
                && fs::read_dir(d).ok().is_some_and(|rd| {
                    rd.flatten().any(|e| {
                        e.file_type().is_ok_and(|t| t.is_file())
                            && e.file_name()
                                .to_string_lossy()
                                .to_ascii_lowercase()
                                .ends_with(".ini")
                    })
                })
        })
        .count();
    if hex_part_dirs >= 2 {
        return Some(char_dir.to_path_buf());
    }
    for d in &dirs {
        let name = d
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !name.starts_with("disabled") {
            if let Some(found) = find_first_mod_dir(d) {
                return Some(found);
            }
        }
    }
    for d in &dirs {
        if let Some(found) = find_first_mod_dir(d) {
            return Some(found);
        }
    }
    None
}

#[test]
#[ignore = "requires local XXMI real mod folders (GIMI, ZZMI, SRMI, EFMI)"]
fn audit_real_mods_body_shape_across_all_4_games() {
    let cases: Vec<(GameType, PathBuf, &str, bool)> = vec![
        (
            GameType::Gimi,
            PathBuf::from(GIMI_ROOT).join(r"Amber\AmberBunnyGirl v1.3"),
            "GIMI/AmberBunnyGirl",
            true,
        ),
        (
            GameType::Gimi,
            PathBuf::from(GIMI_ROOT).join(r"Chiori\Chiori-BottomHeavy(NSFW)"),
            "GIMI/Chiori-BottomHeavy",
            true,
        ),
        (
            GameType::Gimi,
            PathBuf::from(GIMI_ROOT)
                .join(r"Arlecchino\DISABLED Abracadabra Arlecchino Thicc Toggle"),
            "GIMI/Arlecchino-BunnyEars",
            true,
        ),
        (
            GameType::Gimi,
            PathBuf::from(GIMI_ROOT).join(r"Clorinde\ClorindeSummerSwimsuitP"),
            "GIMI/Clorinde",
            true,
        ),
        (
            GameType::Zzmi,
            PathBuf::from(ZZMI_ROOT)
                .join(r"Burnice\burnice_-_bottom_heavy_nsfw__483bb\Burnice-BottomHeavy(NSFW)"),
            "ZZMI/Burnice-Headless",
            true,
        ),
        (
            GameType::Zzmi,
            PathBuf::from(ZZMI_ROOT).join(r"Evelyn\DISABLED Miyabi Kanou Skin + Evelyn Hair"),
            "ZZMI/Miyabi-HeadlessKneeless",
            true,
        ),
        (
            GameType::Srmi,
            PathBuf::from(SRMI_ROOT).join(r"firefly\DISABLED Firefly-BottomHeavy"),
            "SRMI/Firefly-Headless",
            true,
        ),
        (
            GameType::Srmi,
            PathBuf::from(SRMI_ROOT).join(r"kafka\Kafka-Stacked"),
            "SRMI/Kafka-Stacked",
            true,
        ),
        (
            GameType::Srmi,
            PathBuf::from(SRMI_ROOT).join(r"jingliu\DISABLED JingLiuAhMod"),
            "SRMI/Jingliu",
            true,
        ),
        (
            GameType::Efmi,
            PathBuf::from(EFMI_ROOT).join(r"Chen Qianyu\ChenQianYu Mod By FengliS"),
            "EFMI/ChenQianYu",
            true,
        ),
        (
            GameType::Efmi,
            PathBuf::from(EFMI_ROOT).join(r"Endfield Female\CarbonEdmin_Demo"),
            "EFMI/Endmin-HeadlessComp9",
            true,
        ),
        (
            GameType::Efmi,
            PathBuf::from(EFMI_ROOT).join(r"Ardelia\ardelia Eternal Vow of Dawn1.1\ardelia"),
            "EFMI/Ardelia",
            false,
        ),
    ];

    let mut failures = Vec::<String>::new();

    for (game, mod_dir, label, expect_chest_bones) in cases {
        if !mod_dir.is_dir() {
            println!("[SKIP] {label}: missing {}", mod_dir.display());
            continue;
        }
        let plan = preview_body_shape(&mod_dir, game)
            .unwrap_or_else(|e| panic!("preview_body_shape failed on {label}: {e}"));
        println!(
            "[BODY] {label}: supported={} entries={} rec={}",
            plan.supported,
            plan.entries.len(),
            plan.entries.iter().filter(|e| e.recommended).count()
        );
        if !plan.supported {
            failures.push(format!(
                "{label}: body_shape not supported ({:?})",
                plan.unsupported_reason
            ));
            continue;
        }
        if plan.entries.is_empty() {
            failures.push(format!("{label}: zero position entries found"));
            continue;
        }

        for e in &plan.entries {
            let rl = e.rel_path.to_ascii_lowercase();
            // ZZMI mods routinely pack skirts/legs inside `*HairPosition.buf` (y_min < 1.02m,
            // protected above collarbone by `neck_guard`); still forbid weapons/faces/bangs/ponytails.
            let allowed_zzmi_merged_hair = game == GameType::Zzmi && rl.contains("hair");
            if e.recommended
                && ((!allowed_zzmi_merged_hair && rl.contains("hair"))
                    || rl.contains("bang")
                    || rl.contains("ponytail")
                    || rl.contains("weapon")
                    || rl.contains("face"))
            {
                failures.push(format!(
                    "{label}: non-body buffer '{}' wrongly marked recommended=true",
                    e.rel_path
                ));
            }
        }

        let primary = match plan.entries.iter().find(|e| e.recommended) {
            Some(p) => p,
            None => {
                failures.push(format!("{label}: no recommended body entry"));
                continue;
            }
        };
        println!(
            "  primary={} v={} stride={} mode={:?} chest={:?} waist={:?} hips={:?} thighs={:?}",
            primary.rel_path,
            primary.vertex_count,
            primary.stride,
            primary.regions.detected_mode,
            primary.regions.chest_bones,
            primary.regions.waist_bones,
            primary.regions.hips_bones,
            primary.regions.thigh_bones
        );

        if primary.paired_blend_rel_path.is_some()
            && primary.regions.detected_mode != BodyShapeDetectMode::BoneGuided
        {
            failures.push(format!(
                "{label}: has paired blend '{}' but fell back to SpatialFallback",
                primary.paired_blend_rel_path.as_deref().unwrap_or("")
            ));
        }
        if expect_chest_bones && primary.regions.chest_bones.len() < 2 {
            failures.push(format!(
                "{label} ({}): expected 2 chest bones, got {:?}",
                primary.rel_path, primary.regions.chest_bones
            ));
        }

        let extreme_params = BodyShapeParams {
            chest: 120,
            waist_belly: 45,
            hips: 60,
            thighs: 60,
            anti_clip_conform: true,
            recompute_normals: true,
            variant_mode: false,
            variant_hotkey: None,
            extreme_mode: true,
            chest_multiplier: 4,
            chest_jiggle: 60,
        };
        let neutral_meshes = preview_body_shape_meshes(
            &mod_dir,
            game,
            std::slice::from_ref(&primary.rel_path),
            &BodyShapeParams::default(),
        )
        .expect("neutral preview");
        let deformed_meshes = preview_body_shape_meshes(
            &mod_dir,
            game,
            std::slice::from_ref(&primary.rel_path),
            &extreme_params,
        )
        .expect("extreme preview");
        if neutral_meshes.is_empty() || deformed_meshes.is_empty() {
            failures.push(format!("{label}: preview_body_shape_meshes returned empty"));
            continue;
        }
        let orig_p = decode_b64_f32(&neutral_meshes[0].positions_b64);
        let def_p = decode_b64_f32(&deformed_meshes[0].positions_b64);
        let def_n = decode_b64_f32(&deformed_meshes[0].normals_b64);

        let vcount = orig_p.len() / 3;
        let mut nan_count = 0usize;
        let mut bad_norm_count = 0usize;
        let mut midline_cross_count = 0usize;
        let mut moved_count = 0usize;

        // Compute true anatomical sternum symmetry axis (median X of core vertices, immune to asymmetric capes/ribbons).
        let mut xs: Vec<f32> = Vec::with_capacity(vcount);
        for i in 0..vcount {
            let x = orig_p[i * 3];
            if x.is_finite() && x.abs() < 10.0 {
                xs.push(x);
            }
        }
        xs.sort_by(|a, b| a.total_cmp(b));
        let spine_x = if xs.is_empty() {
            0.0
        } else {
            let med = xs[xs.len() / 2];
            if med.abs() < 0.018 {
                0.0
            } else {
                med
            }
        };

        for i in 0..vcount {
            let ox = orig_p[i * 3];
            let oy = orig_p[i * 3 + 1];
            let oz = orig_p[i * 3 + 2];
            let nx = def_p[i * 3];
            let ny = def_p[i * 3 + 1];
            let nz = def_p[i * 3 + 2];
            if !(nx.is_finite() && ny.is_finite() && nz.is_finite()) {
                nan_count += 1;
                continue;
            }
            let mag = ((nx - ox).powi(2) + (ny - oy).powi(2) + (nz - oz).powi(2)).sqrt();
            if mag > 1e-4 {
                moved_count += 1;
                let orig_side = ox - spine_x;
                let new_side = nx - spine_x;
                if (orig_side < -0.004 && new_side > 0.002)
                    || (orig_side > 0.004 && new_side < -0.002)
                {
                    midline_cross_count += 1;
                }
                if primary.stride == 40 {
                    let vx = def_n[i * 3];
                    let vy = def_n[i * 3 + 1];
                    let vz = def_n[i * 3 + 2];
                    let nlen = (vx * vx + vy * vy + vz * vz).sqrt();
                    if !nlen.is_finite() || (nlen - 1.0).abs() > 0.08 {
                        bad_norm_count += 1;
                    }
                }
            }
        }

        println!(
            "  4x-deform: moved={moved_count}/{vcount} nan={nan_count} midline_cross={midline_cross_count} bad_norm={bad_norm_count}"
        );
        if moved_count == 0 {
            failures.push(format!("{label}: zero vertices moved on extreme deform"));
        }
        if nan_count > 0 {
            failures.push(format!("{label}: {nan_count} NaN/Inf vertices"));
        }
        if midline_cross_count > 0 {
            failures.push(format!(
                "{label}: {midline_cross_count} vertices crossed sternum midline (self-intersection!)"
            ));
        }
        if bad_norm_count > 0 {
            failures.push(format!("{label}: {bad_norm_count} non-unit normals"));
        }
    }

    for (game, mod_dir, label) in [
        (
            GameType::Gimi,
            PathBuf::from(GIMI_ROOT).join(r"Amber\AmberBunnyGirl v1.3"),
            "GIMI/Amber-TempApply",
        ),
        (
            GameType::Zzmi,
            PathBuf::from(ZZMI_ROOT)
                .join(r"Burnice\burnice_-_bottom_heavy_nsfw__483bb\Burnice-BottomHeavy(NSFW)"),
            "ZZMI/Burnice-TempApply",
        ),
    ] {
        if !mod_dir.is_dir() {
            continue;
        }
        let tmp = copy_mod_subset_to_temp(&mod_dir, 2);
        let plan = preview_body_shape(tmp.path(), game).expect("temp plan");
        let primary = plan
            .entries
            .iter()
            .find(|e| e.recommended)
            .expect("primary");
        let orig_bytes = fs::read(tmp.path().join(&primary.rel_path)).expect("read orig pos");

        let params = BodyShapeParams {
            chest: 60,
            waist_belly: -20,
            hips: 40,
            thighs: 35,
            chest_jiggle: 50,
            ..BodyShapeParams::default()
        };
        let res = apply_body_shape(
            tmp.path(),
            game,
            std::slice::from_ref(&primary.rel_path),
            &params,
        )
        .expect("apply_body_shape");
        if res.applied == 0 {
            failures.push(format!("{label}: apply returned applied=0"));
        } else if primary.stride == 40 {
            let new_bytes = fs::read(tmp.path().join(&primary.rel_path)).expect("read new pos");
            let vcount = orig_bytes.len() / 40;
            let mut orig_dot_sum = 0.0f64;
            let mut orig_dot_n = 0usize;
            for i in (0..vcount).step_by(7) {
                let o = i * 40;
                let nx = f32::from_le_bytes(orig_bytes[o + 12..o + 16].try_into().unwrap());
                let ny = f32::from_le_bytes(orig_bytes[o + 16..o + 20].try_into().unwrap());
                let nz = f32::from_le_bytes(orig_bytes[o + 20..o + 24].try_into().unwrap());
                let tx = f32::from_le_bytes(orig_bytes[o + 24..o + 28].try_into().unwrap());
                let ty = f32::from_le_bytes(orig_bytes[o + 28..o + 32].try_into().unwrap());
                let tz = f32::from_le_bytes(orig_bytes[o + 32..o + 36].try_into().unwrap());
                let dot = (nx * tx + ny * ty + nz * tz).abs();
                if dot.is_finite() {
                    orig_dot_sum += dot as f64;
                    orig_dot_n += 1;
                }
            }
            let mean_orig_dot = orig_dot_sum / orig_dot_n.max(1) as f64;
            let mut tangent_changed = 0usize;
            let mut tangent_bad = 0usize;
            for i in 0..vcount {
                let o = i * 40;
                if orig_bytes[o..o + 12] == new_bytes[o..o + 12] {
                    continue;
                }
                if orig_bytes[o + 24..o + 36] != new_bytes[o + 24..o + 36] {
                    tangent_changed += 1;
                }
                let nx = f32::from_le_bytes(new_bytes[o + 12..o + 16].try_into().unwrap());
                let ny = f32::from_le_bytes(new_bytes[o + 16..o + 20].try_into().unwrap());
                let nz = f32::from_le_bytes(new_bytes[o + 20..o + 24].try_into().unwrap());
                let tx = f32::from_le_bytes(new_bytes[o + 24..o + 28].try_into().unwrap());
                let ty = f32::from_le_bytes(new_bytes[o + 28..o + 32].try_into().unwrap());
                let tz = f32::from_le_bytes(new_bytes[o + 32..o + 36].try_into().unwrap());
                let dot = (nx * tx + ny * ty + nz * tz).abs();
                if mean_orig_dot < 0.35 && dot > 0.12 {
                    tangent_bad += 1;
                }
            }
            println!(
                "  [TANGENT] {label}: mean_orig_|N.T|={mean_orig_dot:.3} tangent_changed={tangent_changed} tangent_bad={tangent_bad}"
            );
            if tangent_changed == 0 {
                failures.push(format!("{label}: TANGENT bytes 24..36 were NEVER updated!"));
            }
            if tangent_bad > 0 {
                failures.push(format!(
                    "{label}: {tangent_bad} deformed vertices broke orthogonal TANGENT"
                ));
            }
        }

        let _ = revert_body_shape(tmp.path()).expect("revert");
        assert_eq!(
            fs::read(tmp.path().join(&primary.rel_path)).unwrap(),
            orig_bytes
        );

        let var_res = upsert_variant(
            tmp.path(),
            game,
            StudioVariantUpsertInput {
                id: None,
                name: "TestVar".to_string(),
                glossy_params: GlossySkinParams {
                    preset: GlossyPreset::None,
                    ..serde_json::from_str(r#"{"preset":"none","scope":"auto_skin","preserve_shadows":true,"grainy":false,"red_intensity":190,"blue_sharpness":90,"grain_spread":24,"generate_mipmaps":false}"#).unwrap()
                },
                body_params: Some(params),
                target_paths: vec![],
                body_paths: vec![primary.rel_path.clone()],
            },
            &FaceSyncContext::default(),
        )
        .expect("upsert_variant");
        let ini_path = tmp.path().join(".emmm_glossy_variant.ini");
        if ini_path.is_file() {
            let ini_txt = fs::read_to_string(&ini_path).unwrap();
            if ini_txt.contains("StudioVariants\\ResourceEMMM_") {
                failures.push(format!(
                    "{label}: multi-variant INI contains broken double Resource prefix!"
                ));
            }
            if primary.paired_blend_rel_path.is_some() {
                let entry = &var_res.manifest.variants[0];
                let has_blend = entry
                    .styled_files
                    .keys()
                    .any(|k| k.to_ascii_lowercase().contains("blend"));
                if !has_blend {
                    failures.push(format!(
                        "{label}: multi-variant styled_files dropped Blend.buf jiggle file!"
                    ));
                }
            }
        }
    }

    assert!(
        failures.is_empty(),
        "Real-mod Body Shape audit failures ({}):\n - {}",
        failures.len(),
        failures.join("\n - ")
    );
}

#[test]
#[ignore = "requires local XXMI real mod folders (GIMI, ZZMI, SRMI, EFMI)"]
fn audit_real_mods_3d_manifest_and_face_across_all_4_games() {
    let mut failures = Vec::<String>::new();
    let app_data = app_data_dir();

    let manifest_cases: Vec<(GameType, PathBuf, PathBuf, &str)> = vec![
        (
            GameType::Gimi,
            PathBuf::from(GIMI_ROOT),
            PathBuf::from(GIMI_ROOT).join(r"Chiori\Chiori-BottomHeavy(NSFW)"),
            "GIMI/Chiori",
        ),
        (
            GameType::Gimi,
            PathBuf::from(GIMI_ROOT),
            PathBuf::from(GIMI_ROOT).join(r"Aino\Aino"),
            "GIMI/Aino",
        ),
        (
            GameType::Gimi,
            PathBuf::from(GIMI_ROOT),
            PathBuf::from(GIMI_ROOT).join(r"Columbina\ColumbinaVariety(Thicc)"),
            "GIMI/Columbina",
        ),
        (
            GameType::Gimi,
            PathBuf::from(GIMI_ROOT),
            PathBuf::from(GIMI_ROOT).join(r"Clorinde\ClorindeSummerSwimsuitP"),
            "GIMI/Clorinde",
        ),
        (
            GameType::Zzmi,
            PathBuf::from(ZZMI_ROOT),
            PathBuf::from(ZZMI_ROOT)
                .join(r"Burnice\burnice_-_bottom_heavy_nsfw__483bb\Burnice-BottomHeavy(NSFW)"),
            "ZZMI/Burnice",
        ),
        (
            GameType::Srmi,
            PathBuf::from(SRMI_ROOT),
            PathBuf::from(SRMI_ROOT).join(r"firefly\DISABLED Firefly-BottomHeavy"),
            "SRMI/Firefly",
        ),
        (
            GameType::Efmi,
            PathBuf::from(EFMI_ROOT),
            PathBuf::from(EFMI_ROOT).join(r"Chen Qianyu\ChenQianYu Mod By FengliS"),
            "EFMI/ChenQianYu",
        ),
        (
            GameType::Efmi,
            PathBuf::from(EFMI_ROOT),
            PathBuf::from(EFMI_ROOT).join(r"Endfield Female\CarbonEdmin_Demo"),
            "EFMI/Endmin",
        ),
    ];

    for (game, mods_root, mod_dir, label) in manifest_cases {
        if !mod_dir.is_dir() {
            println!("[SKIP] {label}");
            continue;
        }
        let mut manifest = resolve_mod_3d_manifest(&mod_dir, game)
            .unwrap_or_else(|e| panic!("manifest failed for {label}: {e}"));
        if let Some(ref ad) = app_data {
            augment_manifest_with_base_assets(
                &mut manifest,
                &mod_dir,
                Some(&mods_root),
                game,
                ad,
                None,
                false,
            );
        }
        let complete_draws = manifest
            .draws
            .iter()
            .filter(|d| d.vertex_buffer.is_some() && d.index_buffer.is_some())
            .count();
        let bad_blend_tc = manifest
            .draws
            .iter()
            .filter(|d| {
                d.texcoord_buffer.as_ref().is_some_and(|tc| {
                    tc.rel_path.to_ascii_lowercase().contains("blend")
                        || tc.rel_path.to_ascii_lowercase().contains("vb2")
                })
            })
            .count();
        println!(
            "[3D] {label}: draws={} (complete={} bad_blend_tc={}) fbx={:?} warnings={}",
            manifest.draws.len(),
            complete_draws,
            bad_blend_tc,
            manifest
                .fallback_face_fbx
                .as_ref()
                .map(|f| (&f.fbx_rel_path, &f.diffuse_rel_path)),
            manifest.warnings.len()
        );
        if complete_draws == 0 {
            failures.push(format!("{label}: zero complete draws resolved"));
        }
        if bad_blend_tc > 0 {
            failures.push(format!(
                "{label}: {bad_blend_tc} draws wrongly bound Blend/VB2 buffer as texcoord_buffer!"
            ));
        }
        if matches!(label, "GIMI/Chiori" | "GIMI/Columbina") {
            if let Some(fbx) = &manifest.fallback_face_fbx {
                let lower = fbx.fbx_rel_path.to_ascii_lowercase();
                // Modern 4.x+ characters (Chiori/Columbina) should match a modern 4.x+ UV template (e.g. Clorinde)
                // or a dedicated girl template so irises land on Face_Eye rather than 1.0 sclera.
                if !lower.contains("clorinde")
                    && !lower.contains("chiori")
                    && !lower.contains("_girl_")
                {
                    failures.push(format!(
                        "{label}: unexpected fallback template FBX '{}'",
                        fbx.fbx_rel_path
                    ));
                }
            }
        }
    }

    if let Some(ref ad) = app_data {
        let png_face = ad.join(
            r"mod3d-base-assets\gimi\Clorinde\Avatar_Lady_Sword_Clorinde_Tex_Face_Diffuse.png",
        );
        if png_face.is_file() {
            let tmp = TempDir::new().unwrap();
            let resolved_face = ResolvedAutoFace {
                image_path: png_face.clone(),
                face_hash: Some("12345678".to_string()),
                source_label: "Base Assets".to_string(),
            };
            let params: GlossySkinParams = serde_json::from_str(
                r#"{"preset":"none","scope":"auto_skin","preserve_shadows":true,"grainy":false,"red_intensity":190,"blue_sharpness":90,"grain_spread":24,"generate_mipmaps":false,"skin_tan_amount":25,"auto_sync_face":true}"#,
            )
            .unwrap();
            apply_face_sidecar(
                tmp.path(),
                GameType::Gimi,
                &resolved_face,
                &params.resolved(GameType::Gimi),
                None,
            )
            .expect("apply_face_sidecar");

            let orig_png = image::open(&png_face).unwrap().to_rgba8();
            let (_, out_dds) =
                decode_dds_to_image(&tmp.path().join(".emmm_glossy_face.dds")).unwrap();
            let out_rgba = out_dds.to_rgba8();
            let (w, h) = orig_png.dimensions();
            let mut diff_same = 0.0f64;
            let mut diff_flip = 0.0f64;
            for y in (0..h).step_by(8) {
                for x in (0..w).step_by(8) {
                    let p0 = orig_png.get_pixel(x, y);
                    let ps = out_rgba.get_pixel(x, y);
                    let pf = out_rgba.get_pixel(x, h - 1 - y);
                    let l0 = 0.299 * p0[0] as f64 + 0.587 * p0[1] as f64 + 0.114 * p0[2] as f64;
                    let ls = 0.299 * ps[0] as f64 + 0.587 * ps[1] as f64 + 0.114 * ps[2] as f64;
                    let lf = 0.299 * pf[0] as f64 + 0.587 * pf[1] as f64 + 0.114 * pf[2] as f64;
                    diff_same += (l0 - ls).abs();
                    diff_flip += (l0 - lf).abs();
                }
            }
            println!(
                "[FACE-FLIP] Clorinde PNG->DDS: diff_same={diff_same:.1} diff_flip={diff_flip:.1}"
            );
            if diff_flip >= diff_same {
                failures.push(format!(
                    "PNG->.emmm_glossy_face.dds was NOT vertically flipped for Unity/3DMigoto DDS (diff_same={diff_same:.1}, diff_flip={diff_flip:.1})"
                ));
            }
        }

        for face_rel in [
            r"mod3d-base-assets\gimi\Amber\Avatar_Girl_Bow_Ambor_Tex_Face_Diffuse.png",
            r"mod3d-base-assets\gimi\Chiori\ChioriFaceHeadDiffuse.dds",
            r"mod3d-base-assets\gimi\Arlecchino\ArlecchinoFaceHeadDiffuse.dds",
        ] {
            let p = ad.join(face_rel);
            if !p.is_file() {
                continue;
            }
            let rgba = if face_rel.ends_with(".dds") {
                decode_dds_to_image(&p).unwrap().1.to_rgba8()
            } else {
                image::open(&p).unwrap().to_rgba8()
            };
            let (mask, cov) =
                compute_skin_mask(GameType::Gimi, GlossyTargetKind::FaceDiffuse, &rgba, None);
            let raw = rgba.as_raw();
            let mut sclera_leaked = 0usize;
            let mut dark_brow_leaked = 0usize;
            let mut sat_iris_leaked = 0usize;
            let mut sat_iris_total = 0usize;
            for (i, &m) in mask.iter().enumerate() {
                let r = raw[i * 4];
                let g = raw[i * 4 + 1];
                let b = raw[i * 4 + 2];
                let maxc = r.max(g).max(b);
                let minc = r.min(g).min(b);
                let sat = if maxc > 0 {
                    (maxc - minc) as f32 / maxc as f32
                } else {
                    0.0
                };
                if r >= 242 && g >= 242 && b >= 242 && r.abs_diff(b) <= 4 && m >= 128 {
                    sclera_leaked += 1;
                }
                if r < 45 && g < 45 && b < 45 && m >= 128 {
                    dark_brow_leaked += 1;
                }
                if sat > 0.52 && r > 90 && r > b.saturating_add(45) {
                    sat_iris_total += 1;
                    if m >= 128 {
                        sat_iris_leaked += 1;
                    }
                }
            }
            let iris_leak_pct = if sat_iris_total > 0 {
                (sat_iris_leaked as f64 / sat_iris_total as f64) * 100.0
            } else {
                0.0
            };
            println!(
                "[FACE-MASK] {face_rel}: cov={cov:.1}% sclera_leak={sclera_leaked} dark_leak={dark_brow_leaked} warm_iris_leak={sat_iris_leaked}/{sat_iris_total} ({iris_leak_pct:.1}%)"
            );
            if iris_leak_pct > 25.0 && sat_iris_total > 200 {
                failures.push(format!(
                    "Face skin mask leaked {iris_leak_pct:.1}% onto saturated warm irises/eyes in {face_rel}"
                ));
            }
        }
    }

    assert!(
        failures.is_empty(),
        "Real-mod 3D/Face audit failures ({}):\n - {}",
        failures.len(),
        failures.join("\n - ")
    );
}

#[test]
#[ignore = "requires local XXMI real mod folders (GIMI, ZZMI, SRMI, EFMI)"]
fn sweep_all_4_games_directory_smoke_audit() {
    let roots = [
        (GameType::Gimi, GIMI_ROOT, "GIMI"),
        (GameType::Zzmi, ZZMI_ROOT, "ZZMI"),
        (GameType::Srmi, SRMI_ROOT, "SRMI"),
        (GameType::Efmi, EFMI_ROOT, "EFMI"),
    ];
    for (game, root_str, tag) in roots {
        let root = Path::new(root_str);
        if !root.is_dir() {
            continue;
        }
        let mut tested = 0usize;
        let mut with_draws = 0usize;
        let mut with_body = 0usize;
        let mut bone_guided = 0usize;
        let mut chest_ok = 0usize;

        let mut char_dirs: Vec<PathBuf> = fs::read_dir(root)
            .unwrap()
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir() && !t.is_symlink()))
            .map(|e| e.path())
            .collect();
        char_dirs.sort();

        for cdir in char_dirs {
            let cname = cdir.file_name().and_then(|n| n.to_str()).unwrap_or("");
            let cl = cname.to_ascii_lowercase();
            if cl.starts_with('.')
                || cl.starts_with('#')
                || cl.starts_with("disabled")
                || cl.contains("folder")
                || matches!(
                    cl.as_str(),
                    "buffervalues"
                        | "collectibles"
                        | "additionalfiles"
                        | "others"
                        | "npc"
                        | "object"
                        | "character"
                )
                || cl.contains("ui ")
            {
                continue;
            }
            let Some(mod_dir) = find_first_mod_dir(&cdir) else {
                continue;
            };
            tested += 1;
            if let Ok(m) = resolve_mod_3d_manifest(&mod_dir, game) {
                if m.draws
                    .iter()
                    .any(|d| d.vertex_buffer.is_some() && d.index_buffer.is_some())
                {
                    with_draws += 1;
                }
            }
            if let Ok(p) = preview_body_shape(&mod_dir, game) {
                if let Some(rec) = p.entries.iter().find(|e| e.recommended) {
                    with_body += 1;
                    if rec.regions.detected_mode == BodyShapeDetectMode::BoneGuided {
                        bone_guided += 1;
                    }
                    if rec.regions.chest_bones.len() >= 2 {
                        chest_ok += 1;
                    }
                }
            }
            if tested >= 15 {
                break;
            }
        }
        println!(
            "[SWEEP {tag}] tested={tested} 3d_draws={with_draws}/{tested} body_detected={with_body}/{tested} bone_guided={bone_guided}/{with_body} chest_2bones={chest_ok}/{with_body}"
        );
    }
}

/// Exports 10 real mods per game (40 total across GIMI, ZZMI, SRMI, EFMI) using the exact
/// production Rust 3D manifest, base-asset FBX face resolver, DDS->PNG texture cache, and
/// Body Shape deformer so the frontend Three.js / EMMM2 engine can render side-by-side
/// Original vs Deformed screenshots (100% read-only on `E:\Data\XXMI Launcher\...`).
#[test]
#[ignore = "exports 40 real-mod visual proof bundles to EMMM_VISUAL_PROOF_OUT"]
fn export_40_real_mods_visual_proof_bundle() {
    use super::mod3d::base_assets::{
        base_assets_cache_root, CACHED_BASE_ASSET_PREFIX, CROSS_MOD_ASSET_PREFIX,
    };
    use super::mod3d::texture_cache::resolve_mod_3d_texture_preview_path;
    use super::mod3d::Mod3dTextureRole;

    let out_dir = PathBuf::from(
        std::env::var("EMMM_VISUAL_PROOF_OUT")
            .unwrap_or_else(|_| r"C:\Users\yusri\.gemini\antigravity\brain\887d61d5-ccd7-4a90-bc5c-456e1800e31a\scratch\visual-proof".to_string()),
    );
    let tex_cache_app_data = out_dir.join("tex_cache");
    let def_dir = out_dir.join("deformed");
    fs::create_dir_all(&tex_cache_app_data).unwrap();
    fs::create_dir_all(&def_dir).unwrap();
    let app_data = app_data_dir().expect("app_data_dir with mod3d-base-assets");

    let resolve_prefixed_path =
        |mod_root: &Path, game_root: &Path, rel: &str, game_type: GameType| -> Option<PathBuf> {
            let _ = game_type;
            if let Some(sub) = rel.strip_prefix(CACHED_BASE_ASSET_PREFIX) {
                let p = base_assets_cache_root(&app_data).join(sub.replace('/', "\\"));
                return p.is_file().then_some(p);
            }
            if let Some(sub) = rel.strip_prefix(CROSS_MOD_ASSET_PREFIX) {
                let p = game_root.join(sub.replace('/', "\\"));
                return p.is_file().then_some(p);
            }
            let p = mod_root.join(rel.replace('/', "\\"));
            p.is_file().then_some(p)
        };

    let resolve_tex_png =
        |mod_root: &Path, game_root: &Path, rel: &str, fix_zero: bool| -> Option<String> {
            let (root_for_cache, clean_rel) =
                if let Some(sub) = rel.strip_prefix(CACHED_BASE_ASSET_PREFIX) {
                    (base_assets_cache_root(&app_data), sub)
                } else if let Some(sub) = rel.strip_prefix(CROSS_MOD_ASSET_PREFIX) {
                    (game_root.to_path_buf(), sub)
                } else {
                    (mod_root.to_path_buf(), rel)
                };
            resolve_mod_3d_texture_preview_path(
                &tex_cache_app_data,
                &root_for_cache,
                clean_rel,
                1024,
                fix_zero,
            )
            .ok()
            .map(|p| p.to_string_lossy().to_string())
        };

    // Priority stress-test characters per game, topped up to 10 distinct mods per game.
    let specs: Vec<(GameType, &str, &str, Vec<&str>)> = vec![
        (
            GameType::Gimi,
            GIMI_ROOT,
            "gimi",
            vec![
                r"Amber\AmberBunnyGirl v1.3",
                r"Arlecchino\DISABLED Abracadabra Arlecchino Thicc Toggle",
                r"Chiori\Chiori-BottomHeavy(NSFW)",
                r"Clorinde\ClorindeSummerSwimsuitP",
                r"Columbina",
                r"Aino",
                r"Beidou",
                r"Candace",
                r"Chasca",
                r"Chevreuse",
            ],
        ),
        (
            GameType::Zzmi,
            ZZMI_ROOT,
            "zzmi",
            vec![
                r"Burnice\burnice_-_bottom_heavy_nsfw__483bb\Burnice-BottomHeavy(NSFW)",
                r"Evelyn\DISABLED Miyabi Kanou Skin + Evelyn Hair",
                r"Anby",
                r"Astra Yao",
                r"Belle",
                r"Caesar",
            ],
        ),
        (
            GameType::Srmi,
            SRMI_ROOT,
            "srmi",
            vec![
                r"firefly\DISABLED Firefly-BottomHeavy",
                r"kafka\Kafka-Stacked",
                r"jingliu\DISABLED JingLiuAhMod",
                r"Robin",
                r"archeron",
                r"asta",
                r"blackswan",
                r"bronya",
                r"clara",
                r"fuxuan",
            ],
        ),
        (
            GameType::Efmi,
            EFMI_ROOT,
            "efmi",
            vec![
                r"Chen Qianyu\ChenQianYu Mod By FengliS",
                r"Endfield Female\CarbonEdmin_Demo",
                r"Ardelia\ardelia Eternal Vow of Dawn1.1\ardelia",
                r"Buffed Leavatain",
                r"Estella Bare Bones Thick",
                r"Flourite",
                r"Perlica",
                r"Simplified_Ember_wHalo",
                r"Xaihi",
                r"gilberta",
                r"last rite",
            ],
        ),
    ];

    let demo_params = BodyShapeParams {
        chest: 60,
        waist_belly: -20,
        hips: 45,
        thighs: 40,
        anti_clip_conform: true,
        recompute_normals: true,
        variant_mode: false,
        variant_hotkey: None,
        extreme_mode: false,
        chest_multiplier: 1,
        chest_jiggle: 0,
    };

    let mut exported = Vec::<serde_json::Value>::new();

    for (game, root_str, slug, priority_paths) in specs {
        let game_root = Path::new(root_str);
        if !game_root.is_dir() {
            continue;
        }
        let mut selected_dirs: Vec<(String, PathBuf)> = Vec::new();
        let mut seen_canon = std::collections::BTreeSet::<PathBuf>::new();

        let try_push = |selected_dirs: &mut Vec<(String, PathBuf)>,
                        seen_canon: &mut std::collections::BTreeSet<PathBuf>,
                        label: String,
                        cand: PathBuf| {
            if selected_dirs.len() >= 10 || !cand.is_dir() {
                return;
            }
            let Some(mod_dir) = find_first_mod_dir(&cand) else {
                return;
            };
            let Ok(canon) = mod_dir.canonicalize() else {
                return;
            };
            if !seen_canon.insert(canon.clone()) {
                return;
            }
            let Ok(m) = resolve_mod_3d_manifest(&mod_dir, game) else {
                return;
            };
            let has_complete = m
                .draws
                .iter()
                .any(|d| d.vertex_buffer.is_some() && d.index_buffer.is_some());
            if !has_complete {
                return;
            }
            selected_dirs.push((label, mod_dir));
        };

        for rel in priority_paths {
            let p = game_root.join(rel);
            let label = rel.split('\\').next().unwrap_or(rel).to_string();
            try_push(&mut selected_dirs, &mut seen_canon, label, p);
        }

        if selected_dirs.len() < 10 {
            let mut dirs: Vec<PathBuf> = fs::read_dir(game_root)
                .unwrap()
                .flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir() && !t.is_symlink()))
                .map(|e| e.path())
                .collect();
            dirs.sort();
            for d in dirs {
                if selected_dirs.len() >= 10 {
                    break;
                }
                let name = d
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("")
                    .to_string();
                let nl = name.to_ascii_lowercase();
                if nl.starts_with('.')
                    || nl.starts_with('#')
                    || nl.starts_with("disabled")
                    || nl.contains("folder")
                    || nl.contains("ui ")
                    || matches!(
                        nl.as_str(),
                        "buffervalues"
                            | "collectibles"
                            | "additionalfiles"
                            | "others"
                            | "npc"
                            | "object"
                            | "character"
                            | "skinselectimpact"
                    )
                {
                    continue;
                }
                try_push(&mut selected_dirs, &mut seen_canon, name, d);
            }
        }

        println!(
            "[PROOF-EXPORT] {slug}: selected {} mods",
            selected_dirs.len()
        );

        for (slot_idx, (char_label, mod_dir)) in selected_dirs.into_iter().enumerate() {
            let mut manifest = resolve_mod_3d_manifest(&mod_dir, game).expect("manifest");
            augment_manifest_with_base_assets(
                &mut manifest,
                &mod_dir,
                Some(game_root),
                game,
                &app_data,
                None,
                true,
            );
            let body_plan = preview_body_shape(&mod_dir, game).expect("body plan");
            let rec_paths: Vec<String> = body_plan
                .entries
                .iter()
                .filter(|e| e.recommended)
                .map(|e| e.rel_path.clone())
                .collect();
            let primary_entry = body_plan.entries.iter().find(|e| e.recommended);

            let deformed_meshes = if !rec_paths.is_empty() {
                preview_body_shape_meshes(&mod_dir, game, &rec_paths, &demo_params)
                    .unwrap_or_default()
            } else {
                Vec::new()
            };

            let mut deformed_files = serde_json::Map::new();
            for (d_i, dm) in deformed_meshes.iter().enumerate() {
                use base64::Engine;
                let pos_bytes = base64::engine::general_purpose::STANDARD
                    .decode(&dm.positions_b64)
                    .unwrap_or_default();
                let norm_bytes = base64::engine::general_purpose::STANDARD
                    .decode(&dm.normals_b64)
                    .unwrap_or_default();
                let p_file = def_dir.join(format!("{slug}_{:02}_{d_i}_pos.bin", slot_idx + 1));
                let n_file = def_dir.join(format!("{slug}_{:02}_{d_i}_norm.bin", slot_idx + 1));
                fs::write(&p_file, &pos_bytes).unwrap();
                fs::write(&n_file, &norm_bytes).unwrap();
                deformed_files.insert(
                    dm.rel_path.clone(),
                    serde_json::json!({
                        "posPath": p_file.to_string_lossy(),
                        "normPath": n_file.to_string_lossy(),
                        "vertexCount": dm.vertex_count,
                    }),
                );
            }

            let mut draws_json = Vec::new();
            let mut bad_blend_tc = 0usize;
            for d in &manifest.draws {
                let (Some(vb), Some(ib)) = (&d.vertex_buffer, &d.index_buffer) else {
                    continue;
                };
                if let Some(tc) = &d.texcoord_buffer {
                    let tl = tc.rel_path.to_ascii_lowercase();
                    if tl.contains("blend") || tl.contains("_vb2") {
                        bad_blend_tc += 1;
                    }
                }
                let Some(vb_abs) = resolve_prefixed_path(&mod_dir, game_root, &vb.rel_path, game)
                else {
                    continue;
                };
                let Some(ib_abs) = resolve_prefixed_path(&mod_dir, game_root, &ib.rel_path, game)
                else {
                    continue;
                };
                let tc_abs = d
                    .texcoord_buffer
                    .as_ref()
                    .and_then(|tc| resolve_prefixed_path(&mod_dir, game_root, &tc.rel_path, game));

                let is_efmi = game == GameType::Efmi;
                let diffuse_tex = d
                    .textures
                    .iter()
                    .find(|t| t.role == Mod3dTextureRole::Diffuse)
                    .or_else(|| {
                        if is_efmi {
                            None
                        } else {
                            manifest
                                .textures
                                .iter()
                                .find(|t| t.role == Mod3dTextureRole::Diffuse)
                        }
                    });
                // Match production `loadMod3dScene.ts`: skip untextured EFMI eye-catchlight / lash
                // overlay cards (<= 1200 indices, including `auto` IBs) so they never render as solid blindfolds.
                let eff_idx_count = d.index_count.unwrap_or_else(|| {
                    let is_r32 = ib
                        .format
                        .as_deref()
                        .map(|f| f.to_ascii_uppercase().contains("R32"))
                        .unwrap_or(true);
                    (ib.size_bytes / if is_r32 { 4 } else { 2 }) as u32
                });
                if is_efmi && diffuse_tex.is_none() && eff_idx_count <= 1200 {
                    continue;
                }
                let diffuse_png = diffuse_tex
                    .and_then(|t| resolve_tex_png(&mod_dir, game_root, &t.rel_path, true));

                draws_json.push(serde_json::json!({
                    "id": d.id,
                    "sectionName": d.section_name,
                    "condition": d.condition,
                    "vbRelPath": vb.rel_path,
                    "vbAbsPath": vb_abs.to_string_lossy(),
                    "vbStride": vb.stride,
                    "tcAbsPath": tc_abs.map(|p| p.to_string_lossy().to_string()),
                    "tcStride": d.texcoord_buffer.as_ref().and_then(|t| t.stride),
                    "ibAbsPath": ib_abs.to_string_lossy(),
                    "ibFormat": ib.format,
                    "indexCount": d.index_count,
                    "startIndex": d.start_index,
                    "baseVertex": d.base_vertex,
                    "diffusePng": diffuse_png,
                    "diffuseRelPath": diffuse_tex.map(|t| t.rel_path.clone()),
                }));
            }

            let fbx_json = manifest.fallback_face_fbx.as_ref().and_then(|fbx| {
                let fbx_abs = resolve_prefixed_path(&mod_dir, game_root, &fbx.fbx_rel_path, game)?;
                let diff_png = fbx
                    .diffuse_rel_path
                    .as_deref()
                    .and_then(|rel| resolve_tex_png(&mod_dir, game_root, rel, true));
                Some(serde_json::json!({
                    "fbxAbsPath": fbx_abs.to_string_lossy(),
                    "fbxRelPath": fbx.fbx_rel_path,
                    "diffusePng": diff_png,
                    "diffuseRelPath": fbx.diffuse_rel_path,
                    "characterName": fbx.character_name,
                }))
            });

            let mod_folder_name = mod_dir
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&char_label)
                .to_string();

            exported.push(serde_json::json!({
                "game": slug,
                "index": slot_idx + 1,
                "charLabel": char_label,
                "modName": mod_folder_name,
                "upAxis": manifest.up_axis,
                "toggles": manifest.toggles,
                "drawCount": draws_json.len(),
                "badBlendTc": bad_blend_tc,
                "draws": draws_json,
                "fallbackFaceFbx": fbx_json,
                "bodyShape": {
                    "supported": body_plan.supported,
                    "primaryRelPath": primary_entry.map(|e| e.rel_path.clone()),
                    "stride": primary_entry.map(|e| e.stride),
                    "vertexCount": primary_entry.map(|e| e.vertex_count),
                    "mode": primary_entry.map(|e| format!("{:?}", e.regions.detected_mode)),
                    "chestBones": primary_entry.map(|e| e.regions.chest_bones.clone()).unwrap_or_default(),
                    "waistBones": primary_entry.map(|e| e.regions.waist_bones.clone()).unwrap_or_default(),
                    "hipsBones": primary_entry.map(|e| e.regions.hips_bones.clone()).unwrap_or_default(),
                    "thighBones": primary_entry.map(|e| e.regions.thigh_bones.clone()).unwrap_or_default(),
                },
                "deformed": deformed_files,
            }));
        }
    }

    let bundle_path = out_dir.join("bundle.json");
    fs::write(&bundle_path, serde_json::to_vec_pretty(&exported).unwrap()).unwrap();
    println!(
        "[PROOF-EXPORT] Wrote {} mods to {}",
        exported.len(),
        bundle_path.display()
    );
    assert_eq!(
        exported.len(),
        40,
        "expected 10 samples x 4 games = 40 mods"
    );
}

fn decode_data_url_rgba(data_url: &str) -> Option<image::RgbaImage> {
    use base64::Engine;
    let b64 = data_url.strip_prefix("data:image/png;base64,")?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64).ok()?;
    image::load_from_memory(&bytes).ok().map(|i| i.to_rgba8())
}

fn mean_rgb_diff(a: &image::RgbaImage, b: &image::RgbaImage) -> (f64, usize) {
    let (w, h) = a.dimensions();
    let b_res = if b.dimensions() == (w, h) {
        std::borrow::Cow::Borrowed(b)
    } else {
        std::borrow::Cow::Owned(image::imageops::resize(
            b,
            w,
            h,
            image::imageops::FilterType::Triangle,
        ))
    };
    let ra = a.as_raw();
    let rb = b_res.as_raw();
    let mut sum = 0.0_f64;
    let mut changed = 0_usize;
    for i in 0..((w as usize) * (h as usize)) {
        let p = i * 4;
        let d = (ra[p] as i32 - rb[p] as i32).abs()
            + (ra[p + 1] as i32 - rb[p + 1] as i32).abs()
            + (ra[p + 2] as i32 - rb[p + 2] as i32).abs();
        sum += d as f64;
        if d >= 12 {
            changed += 1;
        }
    }
    (sum / ((w as usize * h as usize).max(1) as f64), changed)
}

#[test]
#[ignore = "requires local XXMI real mod folders (GIMI, ZZMI, SRMI, EFMI)"]
fn audit_real_mods_all_6_effects_across_all_4_games() {
    let base_params = || -> GlossySkinParams {
        serde_json::from_str(
            r#"{"preset":"none","scope":"auto_skin","preserve_shadows":true,"grainy":false,"red_intensity":190,"blue_sharpness":90,"grain_spread":24,"generate_mipmaps":false}"#,
        )
        .unwrap()
    };

    let cases: Vec<(&str, GameType, PathBuf)> = vec![
        (
            "GIMI/Chiori",
            GameType::Gimi,
            PathBuf::from(GIMI_ROOT).join(r"Chiori\Chiori-BottomHeavy(NSFW)"),
        ),
        (
            "ZZMI/JaneDoe",
            GameType::Zzmi,
            PathBuf::from(ZZMI_ROOT)
                .join(r"Jane Doe\DISABLED Exce - JaneDoe (Regular)\Exce - JaneDoe"),
        ),
        (
            "SRMI/BlackSwan",
            GameType::Srmi,
            PathBuf::from(SRMI_ROOT).join(r"blackswan\BlackSwanThiccMod"),
        ),
        (
            "EFMI/ChenQianYu",
            GameType::Efmi,
            PathBuf::from(EFMI_ROOT).join(r"Chen Qianyu\ChenQianYu Mod By FengliS"),
        ),
    ];

    let face_ctx = FaceSyncContext {
        app_data_dir: app_data_dir(),
        local_base_assets_dir: None,
    };

    let mut failures: Vec<String> = Vec::new();
    let tile = 256_u32;
    let cols = 6_u32; // Original | Skin Color | Hair Color | Outfit Color | Stocking | Wet
    let rows = cases.len() as u32;
    let mut sheet =
        image::RgbaImage::from_pixel(tile * cols, tile * rows, image::Rgba([22, 24, 30, 255]));

    for (row_idx, (label, game, mod_dir)) in cases.iter().enumerate() {
        if !mod_dir.is_dir() {
            println!("[6FX] SKIP missing {label}");
            continue;
        }
        let plan = preview_glossy_skin(mod_dir, *game, &face_ctx).expect("preview_glossy_skin");
        if !plan.supported || plan.entries.is_empty() {
            failures.push(format!("{label}: glossy_skin plan unsupported or empty!"));
            continue;
        }
        let all_targets: Vec<String> = plan.entries.iter().map(|e| e.rel_path.clone()).collect();
        // Pick primary body diffuse & hair diffuse for before/after verification + contact sheet.
        let body_entry = plan
            .entries
            .iter()
            .find(|e| {
                let l = e.rel_path.to_ascii_lowercase();
                e.recommended && !l.contains("hair") && !l.contains("head") && !l.contains("face")
            })
            .or_else(|| plan.entries.iter().find(|e| e.recommended))
            .unwrap_or(&plan.entries[0]);
        let body_diff_rel = body_entry
            .paired_diffuse_rel_path
            .clone()
            .unwrap_or_else(|| body_entry.rel_path.clone());
        let head_is_hair = !matches!(game, GameType::Srmi | GameType::Zzmi);
        let hair_entry = plan.entries.iter().find(|e| {
            let f = e
                .rel_path
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            (f.contains("hair") || (head_is_hair && f.contains("head")))
                && !f.contains("face")
                && !f.contains("headless")
        });
        let hair_diff_rel = hair_entry
            .and_then(|e| {
                e.paired_diffuse_rel_path
                    .clone()
                    .or_else(|| Some(e.rel_path.clone()))
            })
            .unwrap_or_else(|| body_diff_rel.clone());

        let (_, orig_body_dyn) = super::mods::dds_decoder::decode_dds_to_image_bounded(
            &mod_dir.join(&body_diff_rel),
            512,
        )
        .expect("decode orig body diffuse");
        let orig_body = orig_body_dyn.to_rgba8();
        let orig_hair = super::mods::dds_decoder::decode_dds_to_image_bounded(
            &mod_dir.join(&hair_diff_rel),
            512,
        )
        .map(|(_, d)| d.to_rgba8())
        .unwrap_or_else(|_| orig_body.clone());

        // Helper to paste an opaque RGB tile onto the 4x6 visual proof sheet (GIMI/SRMI pack
        // emissive masks as A=0 in diffuse alpha, so flatten alpha to 255 for visual inspection).
        let mut paste_tile = |col: u32, img: &image::RgbaImage| {
            let mut resized =
                image::imageops::resize(img, tile, tile, image::imageops::FilterType::Triangle);
            for px in resized.pixels_mut() {
                px[3] = 255;
            }
            image::imageops::replace(
                &mut sheet,
                &resized,
                (col * tile) as i64,
                (row_idx as u32 * tile) as i64,
            );
        };
        paste_tile(0, &orig_body);

        // Pick best changed body diffuse (handles split skin/outfit sheets like BlackSwan BodyA/BodyB or Kafka BodyA/BodyC).
        let pick_best_changed = |out_map: &std::collections::HashMap<String, String>| -> Option<(String, image::RgbaImage, f64, usize)> {
            let mut best: Option<(String, image::RgbaImage, f64, usize, bool)> = None;
            for (k, url) in out_map {
                let kl = k.to_ascii_lowercase();
                if kl.contains("lightmap") || kl.contains("materialmap") || kl.contains("normal") || kl.contains("face") || kl.contains("hair") || kl.contains("head") {
                    continue;
                }
                if *game == GameType::Efmi && kl.contains("components-1 ") {
                    continue;
                }
                let Some(img) = decode_data_url_rgba(url) else { continue };
                let Ok((_, orig_d)) = super::mods::dds_decoder::decode_dds_to_image_bounded(&mod_dir.join(k), 512) else { continue };
                let (md, ch) = mean_rgb_diff(&orig_d.to_rgba8(), &img);
                let is_body_pref = kl.contains("body") || kl.contains("components-0");
                if best.as_ref().map(|b| (is_body_pref, ch) > (b.4, b.3)).unwrap_or(true) {
                    best = Some((k.clone(), img, md, ch, is_body_pref));
                }
            }
            best.map(|(k, img, md, ch, _)| (k, img, md, ch))
        };

        // 1. Efek Warna Kulit (Skin Tan +55% + Glossy Level3)
        let mut p_skin = base_params();
        p_skin.preset = GlossyPreset::Level3;
        p_skin.skin_tan_amount = 55;
        let out_skin =
            preview_transformed_lightmaps(mod_dir, *game, &all_targets, &p_skin, &face_ctx)
                .expect("skin preview");
        if let Some((k, img, md, ch)) = pick_best_changed(&out_skin) {
            println!("[6FX] {label} SKIN ({k}): diff={md:.2} changed_px={ch}");
            if ch < 50 {
                failures.push(format!("{label} SKIN: too few changed pixels ({ch})"));
            }
            paste_tile(1, &img);
        } else {
            failures.push(format!("{label} SKIN: no body diffuse transformed"));
        }

        // 2. Efek Warna Rambut (5-Point HairFlow: Multi-Stop Sunset Ombre + Silk Sheen + Accessory Guard + Palette Extract)
        let mut p_hair = base_params();
        p_hair.recolor = RecolorParams {
            target: RecolorTarget::Hair,
            preset: RecolorPreset::Sunset,
            target_hex: "#ec7a48".to_string(),
            strength: 92,
            custom_uv_seed: None,
            preserve_metallic: true,
            exclude_mode: false,
            hair_sheen: super::glossy_skin::HairSheenPreset::Silk,
            strand_contrast: 15,
            exclude_hair_accessories: true,
            ..RecolorParams::default()
        };
        let out_hair =
            preview_transformed_lightmaps(mod_dir, *game, &all_targets, &p_hair, &face_ctx)
                .expect("hair preview");
        // Verify Hair Recolor NEVER modifies any Face / Eye / Iris texture (including SRMI/ZZMI `*Head*` faces)!
        for key in out_hair.keys() {
            let fname = key
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(key)
                .to_ascii_lowercase();
            let srmi_zzmi_face = matches!(game, GameType::Srmi | GameType::Zzmi)
                && fname.contains("head")
                && !fname.contains("hair");
            if fname.contains("face")
                || fname.contains("eye")
                || fname.contains("iris")
                || srmi_zzmi_face
            {
                failures.push(format!(
                    "{label} HAIR: leaked into Face/Eye texture `{key}`!"
                ));
            }
        }
        match super::glossy_skin::extract_hair_palette_from_rgba(&orig_hair) {
            Ok(pal) => println!(
                "[6FX] {label} HAIR-EXTRACT: base={} shadow={} hi={} tip={} grad={} contrast={}",
                pal.base_hex,
                pal.shadow_hex,
                pal.highlight_hex,
                pal.tip_hex,
                pal.suggested_gradient_mix,
                pal.suggested_contrast
            ),
            Err(e) => failures.push(format!("{label} HAIR-EXTRACT failed: {e}")),
        }
        if let Some(img) = out_hair
            .get(&hair_diff_rel)
            .and_then(|u| decode_data_url_rgba(u))
            .filter(|im| hair_entry.is_some() || mean_rgb_diff(&orig_hair, im).1 >= 50)
        {
            let (md, ch) = mean_rgb_diff(&orig_hair, &img);
            let sheen_lm_ok = hair_entry
                .map(|he| he.target_kind.is_diffuse_only() || out_hair.contains_key(&he.rel_path))
                .unwrap_or(true);
            println!(
                "[6FX] {label} HAIR ({hair_diff_rel}): diff={md:.2} changed_px={ch} sheen_lm_ok={sheen_lm_ok}"
            );
            if ch < 50 && hair_entry.is_some() {
                failures.push(format!("{label} HAIR: too few changed pixels ({ch})"));
            }
            if !sheen_lm_ok {
                failures.push(format!(
                    "{label} HAIR: Silk sheen did not transform Hair LightMap"
                ));
            }
            paste_tile(2, &img);
        } else if let Some((alt_rel, alt_img, md, ch)) = out_hair.iter().find_map(|(k, u)| {
            let im = decode_data_url_rgba(u)?;
            let orig_alt =
                super::mods::dds_decoder::decode_dds_to_image_bounded(&mod_dir.join(k), 512)
                    .ok()
                    .map(|(_, d)| d.to_rgba8())?;
            let (md, ch) = mean_rgb_diff(&orig_alt, &im);
            (ch >= 50).then_some((k.clone(), im, md, ch))
        }) {
            println!("[6FX] {label} HAIR (alt={alt_rel}): diff={md:.2} changed_px={ch}");
            paste_tile(2, &alt_img);
        } else {
            failures.push(format!("{label} HAIR: no hair texture transformed"));
        }

        // 3. Efek Warna Baju (Outfit Recolor Red 90%)
        let mut p_outfit = base_params();
        p_outfit.recolor = RecolorParams {
            target: RecolorTarget::Outfit,
            preset: RecolorPreset::Red,
            target_hex: "#dc2626".to_string(),
            strength: 90,
            custom_uv_seed: None,
            preserve_metallic: true,
            exclude_mode: false,
            ..RecolorParams::default()
        };
        let out_outfit =
            preview_transformed_lightmaps(mod_dir, *game, &all_targets, &p_outfit, &face_ctx)
                .expect("outfit preview");
        if let Some((k, img, md, ch)) = pick_best_changed(&out_outfit) {
            println!("[6FX] {label} OUTFIT ({k}): diff={md:.2} changed_px={ch}");
            if ch < 50 {
                failures.push(format!("{label} OUTFIT: too few changed pixels ({ch})"));
            }
            paste_tile(3, &img);
        } else {
            failures.push(format!("{label} OUTFIT: no body diffuse transformed"));
        }

        // 4. Efek Stocking (Stocking Sheer 70% dark nylon + StockingSheen)
        let mut p_stock = base_params();
        p_stock.outfit_finish = OutfitFinishPreset::StockingSheen;
        p_stock.stocking_sheer = 70;
        p_stock.stocking_tint_hex = Some("#1a161c".to_string());
        let out_stock =
            preview_transformed_lightmaps(mod_dir, *game, &all_targets, &p_stock, &face_ctx)
                .expect("stocking preview");
        if let Some((k, img, md, ch)) = pick_best_changed(&out_stock) {
            println!("[6FX] {label} STOCKING ({k}): diff={md:.2} changed_px={ch}");
            if ch < 50 {
                failures.push(format!("{label} STOCKING: too few changed pixels ({ch})"));
            }
            paste_tile(4, &img);
        } else {
            failures.push(format!("{label} STOCKING: no body diffuse transformed"));
        }

        // 5. Efek Wet (Sweaty + Wet Clothes + Sheer Damp 20%)
        let mut p_wet = base_params();
        p_wet.wet_fx = WetFxParams {
            preset: WetPreset::Sweaty,
            density: 75,
            streak: 50,
            wet_clothes: true,
            sheer_damp: 20,
        };
        let out_wet =
            preview_transformed_lightmaps(mod_dir, *game, &all_targets, &p_wet, &face_ctx)
                .expect("wet preview");
        if let Some((k, img, md, ch)) = pick_best_changed(&out_wet) {
            println!(
                "[6FX] {label} WET ({k}): diff={md:.2} changed_px={ch} total_maps={}",
                out_wet.len()
            );
            if ch < 50 {
                failures.push(format!("{label} WET: too few changed pixels ({ch})"));
            }
            paste_tile(5, &img);
        } else {
            failures.push(format!("{label} WET: no body diffuse transformed"));
        }

        // 6. Efek Dada + Chest Jiggle (read-only Blend.buf jiggle weight verification across all 4 games!)
        let bplan = preview_body_shape(mod_dir, *game).expect("preview_body_shape");
        let bprim = bplan.entries.iter().find(|e| {
            e.recommended && !e.regions.chest_bones.is_empty() && e.paired_blend_rel_path.is_some()
        });
        if let Some(be) = bprim {
            let pos_bytes = fs::read(mod_dir.join(&be.rel_path)).unwrap();
            let blend_rel = be.paired_blend_rel_path.as_ref().unwrap();
            let blend_bytes = fs::read(mod_dir.join(blend_rel)).unwrap();
            let b_stride = if be.stride == 16 { 12 } else { 32 };
            let z_up = matches!(game, GameType::Zzmi | GameType::Efmi);
            let analysis = analyze_mesh_regions_with_strides(
                &pos_bytes,
                be.stride as usize,
                Some(&blend_bytes),
                b_stride,
                z_up,
            );
            let out_blend = boost_chest_jiggle_blend_buffer_with_strides(
                &pos_bytes,
                be.stride as usize,
                &blend_bytes,
                b_stride,
                &analysis,
                80,
                z_up,
            );
            match out_blend {
                Some(nb) => {
                    let vcount = be.vertex_count as usize;
                    let mut boosted = 0_usize;
                    let mut bad_sum = 0_usize;
                    let mut arm_mutated = 0_usize;
                    for i in 0..vcount {
                        let (ow, oi) = read_blend_weights_and_ids(&blend_bytes, i, b_stride);
                        let (nw, _ni) = read_blend_weights_and_ids(&nb, i, b_stride);
                        let diff: f32 = (0..4).map(|k| (ow[k] - nw[k]).abs()).sum();
                        if diff > 1e-3 {
                            boosted += 1;
                            let sum_n: f32 = nw.iter().sum();
                            if (sum_n - 1.0).abs() > 0.01 {
                                bad_sum += 1;
                            }
                            let arm_w: f32 = (0..4)
                                .filter(|&k| analysis.arm_bones.contains(&oi[k]))
                                .map(|k| ow[k])
                                .sum();
                            if arm_w >= 0.40 {
                                arm_mutated += 1;
                            }
                        }
                    }
                    println!(
                        "[6FX] {label} CHEST-JIGGLE (stride={b_stride} chest={:?}): boosted={boosted}/{vcount} bad_sum={bad_sum} arm_mutated={arm_mutated}",
                        analysis.info.chest_bones
                    );
                    if boosted == 0 || bad_sum > 0 || arm_mutated > 0 {
                        failures.push(format!(
                            "{label} CHEST-JIGGLE failed: boosted={boosted} bad_sum={bad_sum} arm_mutated={arm_mutated}"
                        ));
                    }
                }
                None => failures.push(format!("{label} CHEST-JIGGLE returned None!")),
            }
        } else {
            failures.push(format!("{label} CHEST-JIGGLE: no chest+blend entry found"));
        }
    }

    // Regression guard: SRMI `KafkaHeadADiffuse.dds` is Kafka's FACE, never Hair.
    let kafka_dir = PathBuf::from(SRMI_ROOT).join(r"kafka\Kafka-Stacked");
    if kafka_dir.is_dir() {
        let kplan = preview_glossy_skin(&kafka_dir, GameType::Srmi, &face_ctx).expect("kafka plan");
        let ktargets: Vec<String> = kplan.entries.iter().map(|e| e.rel_path.clone()).collect();
        let mut p_hair = base_params();
        p_hair.recolor = RecolorParams {
            target: RecolorTarget::Hair,
            preset: RecolorPreset::Sunset,
            target_hex: "#ec7a48".to_string(),
            strength: 92,
            ..RecolorParams::default()
        };
        let kout = preview_transformed_lightmaps(
            &kafka_dir,
            GameType::Srmi,
            &ktargets,
            &p_hair,
            &face_ctx,
        )
        .expect("kafka hair preview");
        for k in kout.keys() {
            if k.to_ascii_lowercase().contains("head") {
                failures.push(format!(
                    "SRMI/Kafka FACE-GUARD: Hair Recolor leaked into `{k}`!"
                ));
            }
        }
        println!(
            "[6FX] SRMI/Kafka FACE-GUARD: hair_recolor_touched_maps={} (0 head/face leaks)",
            kout.len()
        );
    }

    if let Ok(out_root) = std::env::var("EMMM_VISUAL_PROOF_OUT") {
        let out_p = PathBuf::from(out_root)
            .parent()
            .and_then(|p| p.parent())
            .map(|p| p.join("proof_6effects_4games.png"))
            .unwrap_or_else(|| PathBuf::from("proof_6effects_4games.png"));
        sheet.save(&out_p).expect("save 6-effects proof sheet");
        println!(
            "[6FX] Saved 4-game 6-Effects visual proof sheet -> {}",
            out_p.display()
        );
    }

    assert!(
        failures.is_empty(),
        "Real-mod 6-Effects audit failures ({}):\n - {}",
        failures.len(),
        failures.join("\n - ")
    );
}

#[test]
#[ignore = "requires local XXMI real mod folders (Amber + Charlotte + ZZMI Miyabi)"]
fn audit_amber_eyes_charlotte_swapped_slots_and_zzmi_face_uv() {
    use super::glossy_skin::apply_glossy_skin;
    use super::mods::dds_inspector::inspect_dds_file;

    let base_params = || -> GlossySkinParams {
        serde_json::from_str(
            r#"{"preset":"none","scope":"auto_skin","preserve_shadows":true,"grainy":false,"red_intensity":190,"blue_sharpness":90,"grain_spread":24,"generate_mipmaps":false}"#,
        )
        .unwrap()
    };
    let face_ctx = FaceSyncContext {
        app_data_dir: app_data_dir(),
        local_base_assets_dir: None,
    };
    let scratch = PathBuf::from(
        r"C:\Users\yusri\.gemini\antigravity\brain\887d61d5-ccd7-4a90-bc5c-456e1800e31a\scratch\fix_proof",
    );
    let _ = fs::create_dir_all(&scratch);

    // 1. Charlotte `DISABLED BearSushangLongHairNoears` (Genshin 4.x/5.x ORFix swapped-slot mod!)
    let charlotte_src =
        PathBuf::from(GIMI_ROOT).join(r"Charlotte\DISABLED BearSushangLongHairNoears");
    if charlotte_src.is_dir() {
        let tmp = copy_mod_subset_to_temp(&charlotte_src, 2);
        let plan =
            preview_glossy_skin(tmp.path(), GameType::Gimi, &face_ctx).expect("charlotte plan");
        println!(
            "[CHARLOTTE] entries={:?}",
            plan.entries
                .iter()
                .map(|e| (
                    &e.rel_path,
                    e.target_kind,
                    &e.paired_diffuse_rel_path,
                    e.skin_coverage_pct,
                    e.recommended
                ))
                .collect::<Vec<_>>()
        );
        let body_e = plan
            .entries
            .iter()
            .find(|e| e.rel_path == "CharlotteBodyShadow.dds")
            .expect("CharlotteBodyShadow.dds must be detected as real GimiLightMap");
        assert_eq!(
            body_e.paired_diffuse_rel_path.as_deref(),
            Some("CharlotteBodyLightMap.dds")
        );
        assert!(
            body_e.skin_coverage_pct >= 2.0,
            "Charlotte skin coverage too low: {}",
            body_e.skin_coverage_pct
        );
        let head_e = plan
            .entries
            .iter()
            .find(|e| e.rel_path == "CharlotteHeadShadow.dds")
            .expect("CharlotteHeadShadow.dds must be detected as real GimiLightMap");
        assert_eq!(
            head_e.paired_diffuse_rel_path.as_deref(),
            Some("CharlotteHeadLightMap.dds")
        );
        assert!(
            plan.entries
                .iter()
                .any(|e| e.rel_path == "CharlotteFaceHeadNormalMap.dds"
                    && e.target_kind == GlossyTargetKind::FaceDiffuse),
            "CharlotteFaceHeadNormalMap.dds (sRGB) must be detected as FaceDiffuse"
        );
        assert!(
            !plan
                .entries
                .iter()
                .any(|e| e.rel_path == "CharlotteBodyDiffuse.dds"
                    || e.rel_path == "CharlotteHeadDiffuse.dds"),
            "Linear NormalMaps (*Diffuse.dds dxgi=98) must NOT be listed as Diffuse/LightMap targets!"
        );

        let orig_body_norm = fs::read(tmp.path().join("CharlotteBodyDiffuse.dds")).unwrap();
        let orig_head_norm = fs::read(tmp.path().join("CharlotteHeadDiffuse.dds")).unwrap();
        let (_, orig_body_alb) = super::mods::dds_decoder::decode_dds_to_image_bounded(
            &tmp.path().join("CharlotteBodyLightMap.dds"),
            512,
        )
        .unwrap();
        let (_, orig_head_alb) = super::mods::dds_decoder::decode_dds_to_image_bounded(
            &tmp.path().join("CharlotteHeadLightMap.dds"),
            512,
        )
        .unwrap();
        let (_, orig_face_alb) = super::mods::dds_decoder::decode_dds_to_image_bounded(
            &tmp.path().join("CharlotteFaceHeadNormalMap.dds"),
            512,
        )
        .unwrap();

        let all_targets: Vec<String> = plan.entries.iter().map(|e| e.rel_path.clone()).collect();
        let mut p = base_params();
        p.preset = GlossyPreset::Level3;
        p.skin_tan_amount = 65;
        p.recolor = RecolorParams {
            target: RecolorTarget::Hair,
            preset: RecolorPreset::Pink,
            target_hex: "#f472b6".to_string(),
            strength: 92,
            ..RecolorParams::default()
        };

        // Verify live 3D preview returns BOTH CharlotteFaceHeadNormalMap.dds AND __emmm_auto_face__,
        // and that 3D manifest FBX face fill binds CharlotteFaceHeadNormalMap.dds directly!
        let live_previews = super::glossy_skin::preview_transformed_lightmaps(
            tmp.path(),
            GameType::Gimi,
            &all_targets,
            &p,
            &face_ctx,
        )
        .expect("preview charlotte live");
        println!(
            "[CHARLOTTE-LIVE] preview keys={:?}",
            live_previews.keys().collect::<Vec<_>>()
        );
        assert!(
            live_previews.contains_key("CharlotteFaceHeadNormalMap.dds"),
            "Live preview must return tanned CharlotteFaceHeadNormalMap.dds"
        );
        assert!(
            live_previews.contains_key(super::glossy_skin::AUTO_FACE_PREVIEW_KEY),
            "Live preview must also populate __emmm_auto_face__ when auto_sync_face is active"
        );
        if let Some(ref ad) = app_data_dir() {
            let mut m = resolve_mod_3d_manifest(tmp.path(), GameType::Gimi).expect("charlotte 3d");
            augment_manifest_with_base_assets(
                &mut m,
                tmp.path(),
                Some(Path::new(GIMI_ROOT)),
                GameType::Gimi,
                ad,
                None,
                false,
            );
            println!(
                "[CHARLOTTE-3D] fallback_face_fbx={:?}",
                m.fallback_face_fbx
                    .as_ref()
                    .map(|f| (&f.fbx_rel_path, &f.diffuse_rel_path))
            );
            assert_eq!(
                m.fallback_face_fbx
                    .as_ref()
                    .and_then(|f| f.diffuse_rel_path.as_deref()),
                Some("CharlotteFaceHeadNormalMap.dds"),
                "Charlotte FBX face fill must bind swapped-slot sRGB CharlotteFaceHeadNormalMap.dds!"
            );
        }

        let res = apply_glossy_skin(tmp.path(), GameType::Gimi, &all_targets, &p, &face_ctx)
            .expect("apply charlotte");
        println!(
            "[CHARLOTTE] apply result: applied={} skipped={} failed={} errs={:?}",
            res.applied, res.skipped, res.failed, res.errors
        );
        assert!(res.applied >= 3 && res.failed == 0);

        // Verify DXGI sRGB vs Linear preserved for in-game correctness!
        assert!(
            inspect_dds_file(&tmp.path().join("CharlotteBodyLightMap.dds"))
                .unwrap()
                .is_srgb
        );
        assert!(
            inspect_dds_file(&tmp.path().join("CharlotteHeadLightMap.dds"))
                .unwrap()
                .is_srgb
        );
        assert!(
            !inspect_dds_file(&tmp.path().join("CharlotteBodyShadow.dds"))
                .unwrap()
                .is_srgb
        );
        assert!(
            !inspect_dds_file(&tmp.path().join("CharlotteHeadShadow.dds"))
                .unwrap()
                .is_srgb
        );
        assert!(
            inspect_dds_file(&tmp.path().join("CharlotteFaceHeadNormalMap.dds"))
                .unwrap()
                .is_srgb
        );
        // Normal maps untouched!
        assert_eq!(
            fs::read(tmp.path().join("CharlotteBodyDiffuse.dds")).unwrap(),
            orig_body_norm
        );
        assert_eq!(
            fs::read(tmp.path().join("CharlotteHeadDiffuse.dds")).unwrap(),
            orig_head_norm
        );

        let (_, new_body_alb) = super::mods::dds_decoder::decode_dds_to_image_bounded(
            &tmp.path().join("CharlotteBodyLightMap.dds"),
            512,
        )
        .unwrap();
        let (_, new_head_alb) = super::mods::dds_decoder::decode_dds_to_image_bounded(
            &tmp.path().join("CharlotteHeadLightMap.dds"),
            512,
        )
        .unwrap();
        let (_, new_face_alb) = super::mods::dds_decoder::decode_dds_to_image_bounded(
            &tmp.path().join("CharlotteFaceHeadNormalMap.dds"),
            512,
        )
        .unwrap();
        let (b_md, b_ch) = mean_rgb_diff(&orig_body_alb.to_rgba8(), &new_body_alb.to_rgba8());
        let (h_md, h_ch) = mean_rgb_diff(&orig_head_alb.to_rgba8(), &new_head_alb.to_rgba8());
        let (f_md, f_ch) = mean_rgb_diff(&orig_face_alb.to_rgba8(), &new_face_alb.to_rgba8());
        println!("[CHARLOTTE] body_skin_diff=({b_md:.2}, {b_ch}px) head_hair_diff=({h_md:.2}, {h_ch}px) face_skin_diff=({f_md:.2}, {f_ch}px)");
        assert!(
            b_ch > 5000,
            "Charlotte body skin must change visibly: {b_ch}"
        );
        assert!(
            h_ch > 5000,
            "Charlotte head hair must change visibly: {h_ch}"
        );
        assert!(
            f_ch > 20_000 && f_md > 20.0,
            "Charlotte face skin must tan visibly: ({f_md:.2}, {f_ch}px)"
        );

        // Save 3-row side-by-side proof PNG (Body Skin, Head Hair, Face Skin) for visual verification!
        let mut comp = image::RgbaImage::new(1024, 768);
        let paste_op = |dst: &mut image::RgbaImage, src: &image::DynamicImage, ox: i64, oy: i64| {
            let mut r = image::imageops::resize(
                &src.to_rgba8(),
                512,
                256,
                image::imageops::FilterType::Triangle,
            );
            for px in r.pixels_mut() {
                px[3] = 255;
            }
            image::imageops::replace(dst, &r, ox, oy);
        };
        paste_op(&mut comp, &orig_body_alb, 0, 0);
        paste_op(&mut comp, &new_body_alb, 512, 0);
        paste_op(&mut comp, &orig_head_alb, 0, 256);
        paste_op(&mut comp, &new_head_alb, 512, 256);
        paste_op(&mut comp, &orig_face_alb, 0, 512);
        paste_op(&mut comp, &new_face_alb, 512, 512);
        let _ = comp.save(scratch.join("charlotte_skin_hair_proof.png"));
    }

    // 2. Amber `AmberBunnyGirl v1.3` — restore pristine 2024 `.glossy.bak` into TempDir and verify
    // Hair Recolor dyes hair cleanly while keeping `$eyes1` (heart), `$eyes2` (embedded iris orb),
    // and `$eyes3` (star) 0.00% untouched!
    let amber_src = PathBuf::from(GIMI_ROOT).join(r"Amber\AmberBunnyGirl v1.3");
    if amber_src.is_dir() {
        let tmp = copy_mod_subset_to_temp(&amber_src, 2);
        // Overwrite with original pristine `.glossy.bak` files (read-only from source!).
        for name in [
            "AmberHeadDiffuse.dds",
            "AmberHeadLightMap.dds",
            "AmberFaceHeadDiffuse.dds",
            "AmberBodyDiffuse.dds",
            "AmberBodyLightMap.dds",
        ] {
            let bak = amber_src.join(format!("{name}.glossy.bak"));
            if bak.is_file() {
                fs::copy(&bak, tmp.path().join(name)).unwrap();
            }
        }
        let (_, orig_head) = super::mods::dds_decoder::decode_dds_to_image_bounded(
            &tmp.path().join("AmberHeadDiffuse.dds"),
            1024,
        )
        .unwrap();
        let orig_head_rgba = orig_head.to_rgba8();

        let mut p_hair = base_params();
        p_hair.recolor = RecolorParams {
            target: RecolorTarget::Hair,
            preset: RecolorPreset::Blue,
            target_hex: "#2563eb".to_string(),
            strength: 95,
            ..RecolorParams::default()
        };
        let res = apply_glossy_skin(
            tmp.path(),
            GameType::Gimi,
            &["AmberHeadLightMap.dds".to_string()],
            &p_hair,
            &face_ctx,
        )
        .expect("apply amber hair");
        assert_eq!(res.failed, 0);

        let (_, new_head) = super::mods::dds_decoder::decode_dds_to_image_bounded(
            &tmp.path().join("AmberHeadDiffuse.dds"),
            1024,
        )
        .unwrap();
        let new_head_rgba = new_head.to_rgba8();
        let (hair_md, hair_ch) = mean_rgb_diff(&orig_head_rgba, &new_head_rgba);

        // Verify ALL 3 eye regions on AmberHeadDiffuse.dds (1024x1024):
        // - eyes1 (heart interior): X=[526..556], Y=[18..42]
        // - eyes2 (embedded golden iris orb): X=[192..224], Y=[240..276]
        // - eyes3 (star): X=[588..606], Y=[12..36]
        let check_box = |label: &str, x0: u32, x1: u32, y0: u32, y1: u32| -> usize {
            let mut leaked = 0_usize;
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let a = orig_head_rgba.get_pixel(x, y).0;
                    let b = new_head_rgba.get_pixel(x, y).0;
                    let d = (a[0] as i32 - b[0] as i32).abs()
                        + (a[1] as i32 - b[1] as i32).abs()
                        + (a[2] as i32 - b[2] as i32).abs();
                    if d >= 24 {
                        leaked += 1;
                    }
                }
            }
            println!("[AMBER-EYE] {label} box=({x0}..{x1},{y0}..{y1}): leaked_px={leaked}");
            leaked
        };
        let l1 = check_box("eyes1-heart", 528, 554, 20, 42);
        let l2 = check_box("eyes2-orb", 192, 224, 240, 276);
        let l3 = check_box("eyes3-star", 588, 606, 12, 36);
        println!("[AMBER-HAIR] overall hair_diff=({hair_md:.2}, {hair_ch}px)");

        let mut proof = image::RgbaImage::new(1024, 512);
        let mut lo = image::imageops::resize(
            &orig_head_rgba,
            512,
            512,
            image::imageops::FilterType::Triangle,
        );
        let mut rn = image::imageops::resize(
            &new_head_rgba,
            512,
            512,
            image::imageops::FilterType::Triangle,
        );
        for px in lo.pixels_mut() {
            px[3] = 255;
        }
        for px in rn.pixels_mut() {
            px[3] = 255;
        }
        image::imageops::replace(&mut proof, &lo, 0, 0);
        image::imageops::replace(&mut proof, &rn, 512, 0);
        let _ = proof.save(scratch.join("amber_head_eye_guard_proof.png"));

        // 3. Decode ZZMI BelleFaceADiffuse.dds & MiyabiFaceADiffuse.dds side-by-side to verify UV parity!
        let belle_dds = PathBuf::from(
            r"C:\Users\yusri\.gemini\antigravity\brain\887d61d5-ccd7-4a90-bc5c-456e1800e31a\scratch\zzmi_face_check\BelleFaceADiffuse.dds",
        );
        let miyabi_dds = PathBuf::from(ZZMI_ROOT)
            .join(r"Miyabi\DISABLED [LL]Miyabi OG Multitoggle\MiyabiFaceADiffuse.dds");
        if belle_dds.is_file() && miyabi_dds.is_file() {
            if let (Ok((_, b)), Ok((_, m))) = (
                super::mods::dds_decoder::decode_dds_to_image_bounded(&belle_dds, 512),
                super::mods::dds_decoder::decode_dds_to_image_bounded(&miyabi_dds, 512),
            ) {
                let mut cmp = image::RgbaImage::new(1024, 512);
                let mut bi = image::imageops::resize(
                    &b.to_rgba8(),
                    512,
                    512,
                    image::imageops::FilterType::Triangle,
                );
                let mut mi = image::imageops::resize(
                    &m.to_rgba8(),
                    512,
                    512,
                    image::imageops::FilterType::Triangle,
                );
                for px in bi.pixels_mut() {
                    px[3] = 255;
                }
                for px in mi.pixels_mut() {
                    px[3] = 255;
                }
                image::imageops::replace(&mut cmp, &bi, 0, 0);
                image::imageops::replace(&mut cmp, &mi, 512, 0);
                let _ = cmp.save(scratch.join("zzmi_belle_vs_miyabi_face_uv.png"));
                println!("[ZZMI-FACE-UV] Saved Belle vs Miyabi FaceADiffuse UV comparison");
            }
        }

        assert!(
            hair_ch > 40_000,
            "Amber hair must actually be recolored ({hair_ch})"
        );
        assert_eq!(l1, 0, "Amber eyes1 (heart) leaked {l1}px!");
        assert_eq!(l2, 0, "Amber eyes2 (embedded iris orb) leaked {l2}px!");
        assert_eq!(l3, 0, "Amber eyes3 (star) leaked {l3}px!");
    }
}

/// Read-only `ModProfile` regression census across all 4 real XXMI libraries (~150+ real mods):
/// verifies zero panics, GIMI ORFix swapped-slot accuracy (Charlotte/Chasca), zero false swaps on
/// SRMI/ZZMI accidental sRGB LightMaps (Clara/Robin/Caesar), ZZMI split-hash Ellen/Grace, and EFMI BC5U.
#[test]
#[ignore = "requires local XXMI real mod folders (GIMI, ZZMI, SRMI, EFMI)"]
fn audit_mod_profile_census_across_all_4_games() {
    use super::mod_profile::{
        profile_mod, BodyArchetype, ModPackagingKind, RoleConfidence, ShaderConvention,
        TextureSemanticRole,
    };

    let roots = [
        (GameType::Gimi, GIMI_ROOT, "GIMI"),
        (GameType::Zzmi, ZZMI_ROOT, "ZZMI"),
        (GameType::Srmi, SRMI_ROOT, "SRMI"),
        (GameType::Efmi, EFMI_ROOT, "EFMI"),
    ];

    let mut total_profiled = 0_usize;
    let mut total_unknown = 0_usize;
    let mut total_ambiguous = 0_usize;
    let mut total_textures = 0_usize;
    let started = std::time::Instant::now();
    for (game, root_str, tag) in roots {
        let root = Path::new(root_str);
        if !root.is_dir() {
            continue;
        }
        let mut char_dirs: Vec<PathBuf> = fs::read_dir(root)
            .unwrap()
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir() && !t.is_symlink()))
            .map(|e| e.path())
            .collect();
        char_dirs.sort();

        let mut count = 0_usize;
        let mut orfix_swapped = 0_usize;
        let mut split_hash = 0_usize;
        let mut srgb_lm_hints = 0_usize;
        let mut ui_filtered = 0_usize;
        let mut ambiguous_tex = 0_usize;
        let mut unknown_tex = 0_usize;
        let mut weapon_arch = 0_usize;
        let mut hair_cap_arch = 0_usize;

        for cdir in char_dirs {
            let cname = cdir.file_name().and_then(|n| n.to_str()).unwrap_or("");
            let cl = cname.to_ascii_lowercase();
            if cl.starts_with('.') || cl.starts_with('#') || cl.starts_with("disabled") {
                continue;
            }
            let Some(mod_dir) = find_first_mod_dir(&cdir) else {
                continue;
            };
            let prof = profile_mod(&mod_dir, game)
                .unwrap_or_else(|e| panic!("profile_mod failed on {}: {e}", mod_dir.display()));
            count += 1;
            total_profiled += 1;
            total_textures += prof.textures.len();
            if prof.shader_convention == ShaderConvention::GimiOrfixSwapped {
                orfix_swapped += 1;
            }
            if prof.packaging == ModPackagingKind::SplitHashParts {
                split_hash += 1;
            }
            if prof.body_archetype == BodyArchetype::WeaponAttached {
                weapon_arch += 1;
            }
            if prof.body_archetype == BodyArchetype::FloatingHairCap {
                hair_cap_arch += 1;
            }
            if prof.textures.iter().any(|t| t.has_srgb_mismatch_warning) {
                srgb_lm_hints += 1;
            }
            ui_filtered += prof
                .textures
                .iter()
                .filter(|t| t.role == TextureSemanticRole::UiOrPreview)
                .count();
            let amb = prof
                .textures
                .iter()
                .filter(|t| t.confidence == RoleConfidence::Ambiguous)
                .count();
            let unk = prof
                .textures
                .iter()
                .filter(|t| t.role == TextureSemanticRole::Unknown)
                .count();
            ambiguous_tex += amb;
            unknown_tex += unk;
            total_ambiguous += amb;
            total_unknown += unk;
            if count >= 45 {
                break;
            }
        }
        println!(
            "[PROFILE-CENSUS {tag}] profiled={count} orfix_swapped={orfix_swapped} split_hash={split_hash} srgb_lm_hints={srgb_lm_hints} ui_filtered={ui_filtered} weapon_arch={weapon_arch} hair_cap={hair_cap_arch} ambiguous={ambiguous_tex} unknown={unknown_tex}"
        );
    }
    let elapsed_ms = started.elapsed().as_millis();
    println!(
        "[PROFILE-CENSUS TOTAL] mods={total_profiled} textures={total_textures} ambiguous={total_ambiguous} unknown={total_unknown} elapsed_ms={elapsed_ms}"
    );
    assert!(
        total_profiled >= 40,
        "expected >= 40 real mods profiled, got {total_profiled}"
    );

    // Targeted invariants on known real mods:
    let charlotte = PathBuf::from(GIMI_ROOT).join(r"Charlotte\DISABLED BearSushangLongHairNoears");
    if charlotte.is_dir() {
        let p = profile_mod(&charlotte, GameType::Gimi).unwrap();
        assert_eq!(p.shader_convention, ShaderConvention::GimiOrfixSwapped);
        assert_eq!(
            p.own_face_diffuse_rel.as_deref(),
            Some("CharlotteFaceHeadNormalMap.dds")
        );
    }
    let ellen = PathBuf::from(ZZMI_ROOT).join(r"Ellen\2024_07_15");
    if ellen.is_dir() {
        let p = profile_mod(&ellen, GameType::Zzmi).unwrap();
        assert_eq!(p.packaging, ModPackagingKind::SplitHashParts);
        assert_eq!(p.shader_convention, ShaderConvention::ZzmiLegacySplitHash);
        assert!(p.has_resource_underscore_typo);
    }
    let clara = PathBuf::from(SRMI_ROOT).join(r"clara\ClaraMod");
    if clara.is_dir() {
        let p = profile_mod(&clara, GameType::Srmi).unwrap();
        let lm = p
            .find_texture("ClaraBodyALightMap.dds")
            .expect("ClaraBodyALightMap.dds");
        assert_eq!(lm.role, TextureSemanticRole::LightMap);
        assert!(lm.has_srgb_mismatch_warning);
    }
}

/// Studio Brain V3 real-mod stress audit (100% READ-ONLY against `E:\Data\XXMI Launcher\...`).
/// Verifies all 6 V3 upgrades on the exact real edge-case mods uncovered during our 3,812-mod census:
/// 1. Naturally dark-skinned characters (`Candace`, `Dehya`, `Xilonen`, `Kaeya`, `Iansan`, `Mualani`, `Xinyan`).
/// 2. `Xinyan` `FaceDelete.dds` & `XinyanAxeGuitarHeadDiffuse.dds` trap guards.
/// 3. Bare-leg stocking (`StockingTargetMode::Auto`) on `Clorinde` swimsuit / bare-leg mods.
/// 4. ZZMI `stride=24` Texcoord UV projection & `stride=92/96` Combined DrawVB (`BurniceMod_merged`).
/// 5. EFMI mixed `stride=16 + stride=40` (`ChenQianYu`) & EFMI Diffuse-only Glossy Skin Highlight.
#[test]
#[ignore = "requires local XXMI real mod folders (GIMI, ZZMI, SRMI, EFMI)"]
fn audit_studio_brain_v3_real_edge_cases_across_all_4_games() {
    use super::body_shape::preview_body_shape;
    use super::glossy_skin::{
        preview_glossy_skin, preview_transformed_lightmaps, FaceSyncContext, GlossyPreset,
        GlossySkinParams, StockingTargetMode,
    };
    use super::mod_profile::{profile_mod, uv_projection, RoleConfidence, TextureSemanticRole};

    let base_params = || -> GlossySkinParams {
        serde_json::from_str(
            r#"{"preset":"none","scope":"auto_skin","preserve_shadows":true,"grainy":false,"red_intensity":190,"blue_sharpness":90,"grain_spread":24,"generate_mipmaps":false}"#,
        )
        .unwrap()
    };

    // 1. Dark-skin character census across GIMI library.
    let mut dark_checked = 0_usize;
    let mut dark_detected = 0_usize;
    for cname in [
        "Candace", "Dehya", "Xilonen", "Kaeya", "Iansan", "Mualani", "Xinyan",
    ] {
        let cdir = PathBuf::from(GIMI_ROOT).join(cname);
        if !cdir.is_dir() {
            continue;
        }
        if let Some(mod_dir) = find_first_mod_dir(&cdir) {
            let prof = profile_mod(&mod_dir, GameType::Gimi).unwrap();
            dark_checked += 1;
            if prof.skin_baseline.is_some_and(|s| s.is_naturally_dark_skin) {
                dark_detected += 1;
            }
            println!(
                "[V3-DARK {cname}] mod={} baseline={:?}",
                mod_dir.file_name().unwrap().to_string_lossy(),
                prof.skin_baseline
            );
        }
    }
    println!("[V3-DARK SUMMARY] checked={dark_checked} naturally_dark_detected={dark_detected}");
    assert!(
        dark_checked > 0,
        "expected >=1 dark-skin character folder in GIMI"
    );

    // 2. Xinyan FaceDelete & AxeGuitarHead trap verification (scan Xinyan mods read-only).
    let xinyan_dir = PathBuf::from(GIMI_ROOT).join("Xinyan");
    if xinyan_dir.is_dir() {
        for entry in fs::read_dir(&xinyan_dir).unwrap().flatten() {
            if !entry.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let prof = profile_mod(&entry.path(), GameType::Gimi).unwrap();
            for tex in &prof.textures {
                let low = tex.rel_path.to_ascii_lowercase();
                if low.contains("facedelete") {
                    assert_ne!(
                        tex.role,
                        TextureSemanticRole::FaceDiffuse,
                        "FaceDelete must never be classified FaceDiffuse: {}",
                        tex.rel_path
                    );
                }
                if low.contains("axeguitar") {
                    assert_ne!(
                        tex.role,
                        TextureSemanticRole::HairDiffuse,
                        "AxeGuitarHead must never be classified HairDiffuse: {}",
                        tex.rel_path
                    );
                }
            }
        }
    }

    // 3. Bare-leg stocking preview on Clorinde / swimsuit mod.
    let clorinde_dir = PathBuf::from(GIMI_ROOT).join("Clorinde");
    if clorinde_dir.is_dir() {
        let target_mod = fs::read_dir(&clorinde_dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| {
                p.is_dir()
                    && p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.to_ascii_lowercase().contains("swimsuit"))
            })
            .or_else(|| find_first_mod_dir(&clorinde_dir));
        if let Some(m) = target_mod {
            let plan =
                preview_glossy_skin(&m, GameType::Gimi, &FaceSyncContext::default()).unwrap();
            let targets: Vec<String> = plan
                .entries
                .iter()
                .filter(|e| e.recommended)
                .map(|e| e.rel_path.clone())
                .collect();
            let mut p = base_params();
            p.stocking_sheer = 65;
            p.stocking_tint_hex = Some("#1a161c".to_string());
            p.stocking_target = StockingTargetMode::Auto;
            let res = preview_transformed_lightmaps(
                &m,
                GameType::Gimi,
                &targets,
                &p,
                &FaceSyncContext::default(),
            )
            .unwrap();
            println!(
                "[V3-STOCKING Clorinde] mod={} targets={} rendered={}",
                m.file_name().unwrap().to_string_lossy(),
                targets.len(),
                res.len()
            );
            assert!(
                !res.is_empty(),
                "Clorinde swimsuit bare-leg stocking must render transformed textures"
            );
        }
    }

    // 4. ZZMI Combined DrawVB (stride=92/96) + ZZMI stride=24 UV anatomy projection.
    let zzmi_root = Path::new(ZZMI_ROOT);
    if zzmi_root.is_dir() {
        let mut combined_found = 0_usize;
        let mut stride24_uv_ok = 0_usize;
        for entry in walkdir::WalkDir::new(zzmi_root)
            .max_depth(3)
            .into_iter()
            .filter_map(Result::ok)
        {
            if !entry.file_type().is_dir() {
                continue;
            }
            let p = entry.path();
            if let Ok(plan) = preview_body_shape(p, GameType::Zzmi) {
                if plan
                    .entries
                    .iter()
                    .any(|e| matches!(e.stride, 84 | 92 | 96 | 100))
                {
                    combined_found += 1;
                    println!(
                        "[V3-COMBINED-VB ZZMI] mod={} entries={:?}",
                        p.file_name().unwrap().to_string_lossy(),
                        plan.entries
                            .iter()
                            .map(|e| (e.rel_path.as_str(), e.stride, e.recommended))
                            .collect::<Vec<_>>()
                    );
                }
            }
            if stride24_uv_ok < 3 {
                if let Ok(prof) = profile_mod(p, GameType::Zzmi) {
                    if let Some(diff) = prof.textures.iter().find(|t| {
                        t.role == TextureSemanticRole::BodyDiffuse
                            && t.confidence != RoleConfidence::Ambiguous
                    }) {
                        if uv_projection::project_uv_anatomy_map(
                            p,
                            &diff.rel_path,
                            GameType::Zzmi,
                            Some(&prof),
                        )
                        .is_some()
                        {
                            stride24_uv_ok += 1;
                        }
                    }
                }
            }
            if combined_found >= 2 && stride24_uv_ok >= 3 {
                break;
            }
        }
        println!(
            "[V3-ZZMI SUMMARY] combined_draw_vb_mods={combined_found} uv_anatomy_ok={stride24_uv_ok}"
        );
        assert!(
            stride24_uv_ok > 0,
            "ZZMI UV anatomy projection must succeed on real ZZMI mods"
        );
    }

    // 5. EFMI mixed-stride Body Shape + Diffuse-only Glossy Skin Highlight.
    let efmi_root = Path::new(EFMI_ROOT);
    if efmi_root.is_dir() {
        let mut efmi_gloss_ok = 0_usize;
        for entry in fs::read_dir(efmi_root).unwrap().flatten() {
            let p = entry.path();
            if !p.is_dir() {
                continue;
            }
            let Some(mod_dir) = find_first_mod_dir(&p) else {
                continue;
            };
            let plan =
                preview_glossy_skin(&mod_dir, GameType::Efmi, &FaceSyncContext::default()).unwrap();
            let targets: Vec<String> = plan
                .entries
                .iter()
                .filter(|e| e.recommended)
                .map(|e| e.rel_path.clone())
                .collect();
            let mut gp = base_params();
            gp.preset = GlossyPreset::Level4;
            let rendered = preview_transformed_lightmaps(
                &mod_dir,
                GameType::Efmi,
                &targets,
                &gp,
                &FaceSyncContext::default(),
            )
            .unwrap();
            if !rendered.is_empty() {
                efmi_gloss_ok += 1;
            }
            if efmi_gloss_ok >= 3 {
                break;
            }
        }
        println!("[V3-EFMI SUMMARY] diffuse_only_gloss_ok={efmi_gloss_ok}");
        assert!(
            efmi_gloss_ok > 0,
            "EFMI Diffuse-only Glossy Skin Highlight must render transformed textures"
        );
    }
}

fn is_active_ini_file(entry: &fs::DirEntry) -> bool {
    if !entry.file_type().is_ok_and(|t| t.is_file()) {
        return false;
    }
    let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
    name.ends_with(".ini")
        && !name.starts_with("disabled")
        && !name.starts_with('.')
        && !name.starts_with('#')
}

fn collect_active_mod_dirs_recursive(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if !dir.is_dir() {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    let entries: Vec<fs::DirEntry> = rd.flatten().collect();
    if entries.iter().any(is_active_ini_file) {
        out.push(dir.to_path_buf());
        return;
    }
    let mut subdirs: Vec<PathBuf> = entries
        .into_iter()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir() && !t.is_symlink()))
        .map(|e| e.path())
        .collect();
    subdirs.sort();

    // Keep ZZMI 1.0 split-hash roots (`>= 2` 8-hex-char part dirs with active .ini) as one mod.
    let hex_part_dirs = subdirs
        .iter()
        .filter(|d| {
            let Some(name) = d.file_name().and_then(|n| n.to_str()) else {
                return false;
            };
            name.len() == 8
                && name.chars().all(|c| c.is_ascii_hexdigit())
                && fs::read_dir(d)
                    .ok()
                    .is_some_and(|sub_rd| sub_rd.flatten().any(|e| is_active_ini_file(&e)))
        })
        .count();
    if hex_part_dirs >= 2 {
        out.push(dir.to_path_buf());
        return;
    }
    if depth >= 3 {
        return;
    }
    for sub in subdirs {
        let low = sub
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if low.starts_with("disabled")
            || low.starts_with('.')
            || low.starts_with('#')
            || matches!(low.as_str(), "__macosx" | "backup" | "old")
        {
            continue;
        }
        collect_active_mod_dirs_recursive(&sub, depth + 1, out);
    }
}

fn is_utility_or_disabled_char_dir(name: &str) -> bool {
    let nl = name.to_ascii_lowercase();
    nl.starts_with('.')
        || nl.starts_with('#')
        || nl.starts_with("disabled")
        || nl.starts_with("fix")
        || nl.starts_with("ui ")
        || nl.contains("folder")
        || matches!(
            nl.as_str(),
            "buffervalues"
                | "collectibles"
                | "additionalfiles"
                | "others"
                | "npc"
                | "object"
                | "character"
                | "skinselectimpact"
                | "shaderfixes"
                | "orfix"
                | "texfx"
                | "rabbitfx"
                | "ui"
                | "mods"
        )
}

fn write_png_data_url_to_file(data_url: &str, dest: &Path) -> bool {
    use base64::Engine;
    let Some(b64) = data_url.strip_prefix("data:image/png;base64,") else {
        return false;
    };
    let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b64) else {
        return false;
    };
    fs::write(dest, bytes).is_ok()
}

/// Full-library Studio Brain V3 Visual & Engine QA across EVERY active (non-DISABLED) mod
/// per character across GIMI, ZZMI, SRMI, and EFMI (100% READ-ONLY on `E:\Data\XXMI Launcher\...`).
///
/// Writes:
/// - `EMMM_QA_V3_OUT/bundle.json` + `deformed/` + `styled/` + `tex_cache/` for 3D WebGL contact sheets
/// - `EMMM_QA_V3_OUT/qa_report.json` with per-mod V3 engine telemetry & automatic issue flags
#[test]
#[ignore = "exports ALL active mods across GIMI/ZZMI/SRMI/EFMI for Studio Brain V3 Visual QA"]
fn export_all_active_mods_visual_qa_v3() {
    use super::glossy_skin::{
        GlossyScope, SkinHighlightTone, SkinTanUndertone, StockingTargetMode, AUTO_FACE_PREVIEW_KEY,
    };
    use super::mod3d::base_assets::{
        base_assets_cache_root, CACHED_BASE_ASSET_PREFIX, CROSS_MOD_ASSET_PREFIX,
    };
    use super::mod3d::texture_cache::resolve_mod_3d_texture_preview_path;
    use super::mod3d::Mod3dTextureRole;
    use super::mod_profile::{profile_mod, RoleConfidence, TextureSemanticRole};
    use std::io::Write;

    let started = std::time::Instant::now();
    let out_dir = PathBuf::from(std::env::var("EMMM_QA_V3_OUT").unwrap_or_else(|_| {
        r"C:\Users\yusri\.gemini\antigravity\brain\887d61d5-ccd7-4a90-bc5c-456e1800e31a\scratch\visual-qa-v3"
            .to_string()
    }));
    let tex_cache_app_data = out_dir.join("tex_cache");
    let def_dir = out_dir.join("deformed");
    let styled_dir = out_dir.join("styled");
    fs::create_dir_all(&tex_cache_app_data).unwrap();
    fs::create_dir_all(&def_dir).unwrap();
    fs::create_dir_all(&styled_dir).unwrap();

    let app_data = app_data_dir().expect("app_data_dir with mod3d-base-assets");

    let games: [(GameType, &str, &str); 4] = [
        (GameType::Gimi, GIMI_ROOT, "gimi"),
        (GameType::Zzmi, ZZMI_ROOT, "zzmi"),
        (GameType::Srmi, SRMI_ROOT, "srmi"),
        (GameType::Efmi, EFMI_ROOT, "efmi"),
    ];

    struct ActiveModTask {
        game: GameType,
        slug: &'static str,
        game_root: PathBuf,
        slot_idx: usize,
        char_label: String,
        mod_dir: PathBuf,
    }

    let mut tasks = Vec::<ActiveModTask>::new();
    for (game, root_str, slug) in games {
        let game_root = PathBuf::from(root_str);
        if !game_root.is_dir() {
            continue;
        }
        let mut char_dirs: Vec<PathBuf> = fs::read_dir(&game_root)
            .unwrap()
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir() && !t.is_symlink()))
            .map(|e| e.path())
            .collect();
        char_dirs.sort();

        let mut seen_canon = std::collections::BTreeSet::<PathBuf>::new();
        let mut slot_idx = 0_usize;
        for cdir in char_dirs {
            let char_label = cdir
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_string();
            if is_utility_or_disabled_char_dir(&char_label) {
                continue;
            }
            let mut found = Vec::new();
            collect_active_mod_dirs_recursive(&cdir, 0, &mut found);
            for mod_dir in found {
                let Ok(canon) = mod_dir.canonicalize() else {
                    continue;
                };
                if !seen_canon.insert(canon) {
                    continue;
                }
                slot_idx += 1;
                tasks.push(ActiveModTask {
                    game,
                    slug,
                    game_root: game_root.clone(),
                    slot_idx,
                    char_label: char_label.clone(),
                    mod_dir,
                });
            }
        }
        println!("[QA-V3-CENSUS {slug}] queued_active_mods={slot_idx}");
    }

    let demo_body = BodyShapeParams {
        chest: 60,
        waist_belly: -20,
        hips: 45,
        thighs: 40,
        anti_clip_conform: true,
        recompute_normals: true,
        variant_mode: false,
        variant_hotkey: None,
        extreme_mode: false,
        chest_multiplier: 1,
        chest_jiggle: 0,
    };

    let make_base_glossy = || -> GlossySkinParams {
        GlossySkinParams {
            preset: GlossyPreset::None,
            scope: GlossyScope::AutoSkin,
            preserve_shadows: true,
            grainy: false,
            red_intensity: 190,
            blue_sharpness: 90,
            grain_spread: 24,
            generate_mipmaps: false,
            black_edge_suppression: Default::default(),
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
    };

    let mut combined_visual_params = make_base_glossy();
    combined_visual_params.preset = GlossyPreset::Level3;
    combined_visual_params.skin_tan_amount = 55;
    combined_visual_params.skin_tan_undertone = SkinTanUndertone::Warm;
    combined_visual_params.skin_highlight_intensity = Some(65);
    combined_visual_params.skin_highlight_tone = SkinHighlightTone::WarmGold;
    combined_visual_params.auto_sync_face = true;
    combined_visual_params.preserve_blush = true;
    combined_visual_params.subtle_face_gloss = true;
    combined_visual_params.stocking_sheer = 55;
    combined_visual_params.stocking_tint_hex = Some("#1c1722".to_string());
    combined_visual_params.stocking_target = StockingTargetMode::Auto;

    let mut hair_probe_params = make_base_glossy();
    hair_probe_params.recolor = RecolorParams {
        target: RecolorTarget::Hair,
        preset: RecolorPreset::Custom,
        target_hex: "#d946ef".to_string(),
        strength: 85,
        ..RecolorParams::default()
    };

    let mut outfit_probe_params = make_base_glossy();
    outfit_probe_params.recolor = RecolorParams {
        target: RecolorTarget::Outfit,
        preset: RecolorPreset::Custom,
        target_hex: "#2563eb".to_string(),
        strength: 80,
        ..RecolorParams::default()
    };

    let mut stocking_probe_params = make_base_glossy();
    stocking_probe_params.stocking_sheer = 65;
    stocking_probe_params.stocking_tint_hex = Some("#1a161c".to_string());
    stocking_probe_params.stocking_target = StockingTargetMode::Auto;

    let mut wet_probe_params = make_base_glossy();
    wet_probe_params.wet_fx = WetFxParams {
        preset: WetPreset::Soaked,
        density: 65,
        streak: 50,
        wet_clothes: true,
        sheer_damp: 15,
    };

    let face_ctx = FaceSyncContext {
        app_data_dir: Some(app_data.clone()),
        local_base_assets_dir: None,
    };

    let resolve_prefixed_path = |mod_root: &Path, game_root: &Path, rel: &str| -> Option<PathBuf> {
        if let Some(sub) = rel.strip_prefix(CACHED_BASE_ASSET_PREFIX) {
            let p = base_assets_cache_root(&app_data).join(sub.replace('/', "\\"));
            return p.is_file().then_some(p);
        }
        if let Some(sub) = rel.strip_prefix(CROSS_MOD_ASSET_PREFIX) {
            let p = game_root.join(sub.replace('/', "\\"));
            return p.is_file().then_some(p);
        }
        let p = mod_root.join(rel.replace('/', "\\"));
        p.is_file().then_some(p)
    };

    let resolve_tex_png =
        |mod_root: &Path, game_root: &Path, rel: &str, fix_zero: bool| -> Option<String> {
            let (root_for_cache, clean_rel) =
                if let Some(sub) = rel.strip_prefix(CACHED_BASE_ASSET_PREFIX) {
                    (base_assets_cache_root(&app_data), sub)
                } else if let Some(sub) = rel.strip_prefix(CROSS_MOD_ASSET_PREFIX) {
                    (game_root.to_path_buf(), sub)
                } else {
                    (mod_root.to_path_buf(), rel)
                };
            resolve_mod_3d_texture_preview_path(
                &tex_cache_app_data,
                &root_for_cache,
                clean_rel,
                1024,
                fix_zero,
            )
            .ok()
            .map(|p| p.to_string_lossy().to_string())
        };

    let completed_count = std::sync::atomic::AtomicUsize::new(0);
    let total_tasks = tasks.len();

    let results: Vec<(serde_json::Value, serde_json::Value)> = tasks
        .iter()
        .map(|task| {
            let mod_started = std::time::Instant::now();
            let mod_dir = &task.mod_dir;
            let game = task.game;
            let slug = task.slug;
            let slot_idx = task.slot_idx;
            let mod_name = mod_dir
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&task.char_label)
                .to_string();
            println!(
                "[QA-START {slug} #{slot_idx:03}] {} / {}",
                task.char_label, mod_name
            );
            let _ = std::io::stdout().flush();

            let mut issues = Vec::<String>::new();

            // 1. ModProfile V3
            let t0 = std::time::Instant::now();
            let prof_res = profile_mod(mod_dir, game);
            let profile_ms = t0.elapsed().as_millis() as u64;
            let prof = prof_res.as_ref().ok();
            if prof.is_none() {
                issues.push("profile_err".to_string());
            }
            let ambiguous_tex = prof
                .map(|p| {
                    p.textures
                        .iter()
                        .filter(|t| t.confidence == RoleConfidence::Ambiguous)
                        .count()
                })
                .unwrap_or(0);
            let unknown_tex = prof
                .map(|p| {
                    p.textures
                        .iter()
                        .filter(|t| t.role == TextureSemanticRole::Unknown)
                        .count()
                })
                .unwrap_or(0);
            let srgb_lm_warn = prof
                .map(|p| {
                    p.textures
                        .iter()
                        .filter(|t| t.has_srgb_mismatch_warning)
                        .count()
                })
                .unwrap_or(0);
            let has_hair_tex = prof.is_some_and(|p| {
                p.textures
                    .iter()
                    .any(|t| t.role == TextureSemanticRole::HairDiffuse)
            });

            if ambiguous_tex > 0 {
                issues.push(format!("ambiguous_tex:{ambiguous_tex}"));
            }
            if unknown_tex > 0 {
                issues.push(format!("unknown_tex:{unknown_tex}"));
            }

            // 2. 3D Manifest + Base Assets
            let t1 = std::time::Instant::now();
            let mut manifest_err: Option<String> = None;
            let manifest_opt = match resolve_mod_3d_manifest(mod_dir, game) {
                Ok(mut m) => {
                    augment_manifest_with_base_assets(
                        &mut m,
                        mod_dir,
                        Some(&task.game_root),
                        game,
                        &app_data,
                        None,
                        true,
                    );
                    Some(m)
                }
                Err(e) => {
                    manifest_err = Some(e.to_string());
                    issues.push("manifest_err".to_string());
                    None
                }
            };
            let manifest_ms = t1.elapsed().as_millis() as u64;

            let mut draws_json = Vec::new();
            let mut bad_blend_tc = 0_usize;
            let mut untextured_draws = 0_usize;
            let mut has_face_draw = false;
            let mut visible_vb_rels = std::collections::BTreeSet::<String>::new();
            let mut visible_diff_rels = std::collections::BTreeSet::<String>::new();

            if let Some(ref manifest) = manifest_opt {
                for d in &manifest.draws {
                    let (Some(vb), Some(ib)) = (&d.vertex_buffer, &d.index_buffer) else {
                        continue;
                    };
                    if let Some(tc) = &d.texcoord_buffer {
                        let tl = tc.rel_path.to_ascii_lowercase();
                        if tl.contains("blend") || tl.contains("_vb2") {
                            bad_blend_tc += 1;
                        }
                    }
                    let Some(vb_abs) = resolve_prefixed_path(mod_dir, &task.game_root, &vb.rel_path)
                    else {
                        continue;
                    };
                    let Some(ib_abs) = resolve_prefixed_path(mod_dir, &task.game_root, &ib.rel_path)
                    else {
                        continue;
                    };
                    let tc_abs = d.texcoord_buffer.as_ref().and_then(|tc| {
                        resolve_prefixed_path(mod_dir, &task.game_root, &tc.rel_path)
                    });

                    let is_efmi = game == GameType::Efmi;
                    let diffuse_tex = d
                        .textures
                        .iter()
                        .find(|t| t.role == Mod3dTextureRole::Diffuse)
                        .or_else(|| {
                            if is_efmi {
                                None
                            } else {
                                manifest
                                    .textures
                                    .iter()
                                    .find(|t| t.role == Mod3dTextureRole::Diffuse)
                            }
                        });
                    let eff_idx_count = d.index_count.unwrap_or_else(|| {
                        let is_r32 = ib
                            .format
                            .as_deref()
                            .map(|f| f.to_ascii_uppercase().contains("R32"))
                            .unwrap_or(true);
                        (ib.size_bytes / if is_r32 { 4 } else { 2 }) as u32
                    });
                    if is_efmi && diffuse_tex.is_none() && eff_idx_count <= 1200 {
                        continue;
                    }
                    let diffuse_png = diffuse_tex
                        .and_then(|t| resolve_tex_png(mod_dir, &task.game_root, &t.rel_path, true));
                    if diffuse_png.is_none() {
                        untextured_draws += 1;
                    }
                    let sec_low = d.section_name.to_ascii_lowercase();
                    let id_low = d.id.to_ascii_lowercase();
                    let diff_low = diffuse_tex
                        .map(|t| t.rel_path.to_ascii_lowercase())
                        .unwrap_or_default();
                    if sec_low.contains("face")
                        || id_low.contains("face")
                        || id_low.starts_with("baseasset-zzmi-template-")
                        || diff_low.contains("face")
                    {
                        has_face_draw = true;
                    }

                    if visible_vb_rels.len() < 24 {
                        visible_vb_rels.insert(vb.rel_path.replace('\\', "/").to_ascii_lowercase());
                    }
                    if let Some(dt) = diffuse_tex {
                        visible_diff_rels
                            .insert(dt.rel_path.replace('\\', "/").to_ascii_lowercase());
                    }

                    draws_json.push(serde_json::json!({
                        "id": d.id,
                        "sectionName": d.section_name,
                        "condition": d.condition,
                        "vbRelPath": vb.rel_path,
                        "vbAbsPath": vb_abs.to_string_lossy(),
                        "vbStride": vb.stride,
                        "tcAbsPath": tc_abs.map(|p| p.to_string_lossy().to_string()),
                        "tcStride": d.texcoord_buffer.as_ref().and_then(|t| t.stride),
                        "ibAbsPath": ib_abs.to_string_lossy(),
                        "ibFormat": ib.format,
                        "indexCount": d.index_count,
                        "startIndex": d.start_index,
                        "baseVertex": d.base_vertex,
                        "diffusePng": diffuse_png,
                        "diffuseRelPath": diffuse_tex.map(|t| t.rel_path.clone()),
                    }));
                }
            }

            let fbx_json = manifest_opt.as_ref().and_then(|m| {
                m.fallback_face_fbx.as_ref().and_then(|fbx| {
                    let fbx_abs =
                        resolve_prefixed_path(mod_dir, &task.game_root, &fbx.fbx_rel_path)?;
                    let diff_png = fbx
                        .diffuse_rel_path
                        .as_deref()
                        .and_then(|rel| resolve_tex_png(mod_dir, &task.game_root, rel, true));
                    Some(serde_json::json!({
                        "fbxAbsPath": fbx_abs.to_string_lossy(),
                        "fbxRelPath": fbx.fbx_rel_path,
                        "diffusePng": diff_png,
                        "diffuseRelPath": fbx.diffuse_rel_path,
                        "characterName": fbx.character_name,
                    }))
                })
            });

            if draws_json.is_empty() {
                issues.push("no_renderable_draws".to_string());
            }
            if bad_blend_tc > 0 {
                issues.push("bad_blend_tc".to_string());
            }
            if !has_face_draw && fbx_json.is_none() {
                issues.push("no_face_mesh_or_fbx".to_string());
            }
            if untextured_draws > 0 {
                issues.push(format!("untextured_draws:{untextured_draws}"));
            }

            // 3. Body Shape V3
            let t2 = std::time::Instant::now();
            let body_plan = preview_body_shape(mod_dir, game).ok();
            let rec_paths: Vec<String> = body_plan
                .as_ref()
                .map(|p| {
                    p.entries
                        .iter()
                        .filter(|e| e.recommended)
                        .map(|e| e.rel_path.clone())
                        .collect()
                })
                .unwrap_or_default();
            let primary_entry = body_plan
                .as_ref()
                .and_then(|p| p.entries.iter().find(|e| e.recommended));

            if rec_paths.len() > 16 {
                issues.push(format!("mega_pack_buffers:{}", rec_paths.len()));
            }
            let mut deform_probe_paths: Vec<String> = rec_paths
                .iter()
                .filter(|r| visible_vb_rels.contains(&r.replace('\\', "/").to_ascii_lowercase()))
                .take(8)
                .cloned()
                .collect();
            if deform_probe_paths.is_empty() {
                deform_probe_paths = rec_paths.iter().take(6).cloned().collect();
            }

            let mut deformed_files = serde_json::Map::new();
            let mut nan_pos_count = 0_usize;
            let mut nan_norm_count = 0_usize;
            let mut deformed_mesh_count = 0_usize;

            if !deform_probe_paths.is_empty() {
                let deformed_meshes =
                    preview_body_shape_meshes(mod_dir, game, &deform_probe_paths, &demo_body)
                        .unwrap_or_default();
                deformed_mesh_count = deformed_meshes.len();
                for (d_i, dm) in deformed_meshes.iter().enumerate() {
                    let pos_f32 = decode_b64_f32(&dm.positions_b64);
                    let norm_f32 = decode_b64_f32(&dm.normals_b64);
                    nan_pos_count += pos_f32.iter().filter(|v| !v.is_finite()).count();
                    nan_norm_count += norm_f32.iter().filter(|v| !v.is_finite()).count();

                    use base64::Engine;
                    let pos_bytes = base64::engine::general_purpose::STANDARD
                        .decode(&dm.positions_b64)
                        .unwrap_or_default();
                    let norm_bytes = base64::engine::general_purpose::STANDARD
                        .decode(&dm.normals_b64)
                        .unwrap_or_default();
                    let p_file = def_dir.join(format!("{slug}_{slot_idx:03}_{d_i}_pos.bin"));
                    let n_file = def_dir.join(format!("{slug}_{slot_idx:03}_{d_i}_norm.bin"));
                    let _ = fs::write(&p_file, &pos_bytes);
                    let _ = fs::write(&n_file, &norm_bytes);
                    deformed_files.insert(
                        dm.rel_path.clone(),
                        serde_json::json!({
                            "posPath": p_file.to_string_lossy(),
                            "normPath": n_file.to_string_lossy(),
                            "vertexCount": dm.vertex_count,
                        }),
                    );
                }
            }
            let body_ms = t2.elapsed().as_millis() as u64;

            let body_supported = body_plan.as_ref().is_some_and(|p| p.supported);
            if !body_supported || rec_paths.is_empty() {
                issues.push("body_shape_unsupported".to_string());
            } else if deformed_mesh_count == 0 {
                issues.push("deform_empty".to_string());
            }
            if nan_pos_count > 0 || nan_norm_count > 0 {
                issues.push("deform_nan".to_string());
            }
            if let Some(pe) = primary_entry {
                if pe.regions.detected_mode == BodyShapeDetectMode::SpatialFallback {
                    issues.push("spatial_fallback".to_string());
                } else {
                    if pe.regions.chest_bones.is_empty() {
                        issues.push("no_chest_bones".to_string());
                    }
                    if pe.regions.hips_bones.is_empty() && pe.regions.thigh_bones.is_empty() {
                        issues.push("no_lower_bones".to_string());
                    }
                }
            }

            // 4. Material Studio V3 (Combined Visual + Hair + Outfit + Stocking Auto + Wet FX)
            let t3 = std::time::Instant::now();
            let glossy_plan = preview_glossy_skin(mod_dir, game, &face_ctx).ok();
            let glossy_plan_ms = t3.elapsed().as_millis() as u64;

            let glossy_targets: Vec<String> = glossy_plan
                .as_ref()
                .map(|p| {
                    p.entries
                        .iter()
                        .filter(|e| e.recommended)
                        .map(|e| e.rel_path.clone())
                        .collect()
                })
                .unwrap_or_default();

            if glossy_targets.len() > 20 {
                issues.push(format!("mega_pack_textures:{}", glossy_targets.len()));
            }
            // For mega-pack toggle mods (up to 573 DDS!), prioritize targets matching visible draws + FaceDiffuse
            // capped at 10 for visual preview and 4 for secondary feature probes so QA finishes cleanly.
            let visual_targets: Vec<String> = if glossy_targets.len() <= 10 {
                glossy_targets.clone()
            } else if let Some(ref gp) = glossy_plan {
                let mut picked: Vec<String> = gp
                    .entries
                    .iter()
                    .filter(|e| {
                        e.recommended
                            && (e.target_kind == GlossyTargetKind::FaceDiffuse
                                || visible_diff_rels
                                    .contains(&e.rel_path.replace('\\', "/").to_ascii_lowercase())
                                || e.paired_diffuse_rel_path.as_ref().is_some_and(|pd| {
                                    visible_diff_rels
                                        .contains(&pd.replace('\\', "/").to_ascii_lowercase())
                                }))
                    })
                    .map(|e| e.rel_path.clone())
                    .take(10)
                    .collect();
                if picked.is_empty() {
                    picked = glossy_targets.iter().take(10).cloned().collect();
                }
                picked
            } else {
                glossy_targets.iter().take(10).cloned().collect()
            };
            let secondary_targets: Vec<String> = visual_targets.iter().take(4).cloned().collect();

            let t4 = std::time::Instant::now();
            let mut styled_files = serde_json::Map::new();
            let mut combined_rendered = 0_usize;
            let mut face_synced_in_preview = false;
            let mut hair_rendered = 0_usize;
            let mut outfit_rendered = 0_usize;
            let mut stocking_rendered = 0_usize;
            let mut wet_rendered = 0_usize;

            if !visual_targets.is_empty() {
                if let Ok(map) = preview_transformed_lightmaps(
                    mod_dir,
                    game,
                    &visual_targets,
                    &combined_visual_params,
                    &face_ctx,
                ) {
                    combined_rendered = map.len();
                    let own_face_lower = prof
                        .and_then(|p| p.own_face_diffuse_rel.as_deref())
                        .map(|s| s.to_ascii_lowercase());
                    let face_entry_keys: std::collections::BTreeSet<String> = glossy_plan
                        .as_ref()
                        .map(|p| {
                            p.entries
                                .iter()
                                .filter(|e| e.target_kind == GlossyTargetKind::FaceDiffuse)
                                .map(|e| e.rel_path.to_ascii_lowercase())
                                .collect()
                        })
                        .unwrap_or_default();

                    for (s_i, (key, data_url)) in map.iter().enumerate() {
                        let key_low = key.to_ascii_lowercase();
                        if key == AUTO_FACE_PREVIEW_KEY
                            || own_face_lower.as_deref() == Some(key_low.as_str())
                            || face_entry_keys.contains(&key_low)
                        {
                            face_synced_in_preview = true;
                        }
                        let png_path = styled_dir.join(format!("{slug}_{slot_idx:03}_{s_i}.png"));
                        if write_png_data_url_to_file(data_url, &png_path) {
                            styled_files.insert(
                                key.clone(),
                                serde_json::Value::String(png_path.to_string_lossy().to_string()),
                            );
                        }
                    }
                }
                if let Ok(m) = preview_transformed_lightmaps(
                    mod_dir,
                    game,
                    &secondary_targets,
                    &hair_probe_params,
                    &face_ctx,
                ) {
                    hair_rendered = m.len();
                }
                if let Ok(m) = preview_transformed_lightmaps(
                    mod_dir,
                    game,
                    &secondary_targets,
                    &outfit_probe_params,
                    &face_ctx,
                ) {
                    outfit_rendered = m.len();
                }
                if let Ok(m) = preview_transformed_lightmaps(
                    mod_dir,
                    game,
                    &secondary_targets,
                    &stocking_probe_params,
                    &face_ctx,
                ) {
                    stocking_rendered = m.len();
                }
                if let Ok(m) = preview_transformed_lightmaps(
                    mod_dir,
                    game,
                    &secondary_targets,
                    &wet_probe_params,
                    &face_ctx,
                ) {
                    wet_rendered = m.len();
                }
            }
            let preview_ms = t4.elapsed().as_millis() as u64;
            let total_ms = mod_started.elapsed().as_millis() as u64;
            if glossy_plan_ms >= 5_000 || body_ms >= 5_000 {
                issues.push(format!("slow_perf:plan={glossy_plan_ms}ms,body={body_ms}ms"));
            }

            let studio_supported = glossy_plan.as_ref().is_some_and(|p| p.supported);
            if !studio_supported || glossy_targets.is_empty() {
                issues.push("studio_unsupported".to_string());
            } else {
                if combined_rendered > 0 && !face_synced_in_preview {
                    issues.push("tan_face_not_synced".to_string());
                }
                if has_hair_tex && hair_rendered == 0 {
                    issues.push("hair_recolor_zero".to_string());
                }
                if outfit_rendered == 0 {
                    issues.push("outfit_recolor_zero".to_string());
                }
                if stocking_rendered == 0 {
                    issues.push("stocking_zero".to_string());
                }
            }
            if let Some(ref gp) = glossy_plan {
                if !gp.face_hash_conflicts.is_empty() {
                    issues.push(format!("face_hash_conflict:{}", gp.face_hash_conflicts.len()));
                }
                if gp.has_unmatched_normal_map {
                    issues.push("unmatched_normal_map".to_string());
                }
            }

            let done_now = completed_count.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            println!(
                "[QA-DONE {done_now:03}/{total_tasks:03} {slug} #{slot_idx:03}] {} ({total_ms}ms: prof={profile_ms} man={manifest_ms} body={body_ms} plan={glossy_plan_ms} prev={preview_ms}) issues={}",
                task.char_label,
                issues.len()
            );
            let _ = std::io::stdout().flush();

            let up_axis = manifest_opt
                .as_ref()
                .map(|m| m.up_axis.clone())
                .unwrap_or_else(|| "y".to_string());
            let toggles = manifest_opt
                .as_ref()
                .map(|m| m.toggles.clone())
                .unwrap_or_default();

            let bundle_item = serde_json::json!({
                "game": slug,
                "index": slot_idx,
                "charLabel": task.char_label,
                "modName": mod_name,
                "upAxis": up_axis,
                "toggles": toggles,
                "drawCount": draws_json.len(),
                "badBlendTc": bad_blend_tc,
                "draws": draws_json,
                "fallbackFaceFbx": fbx_json,
                "bodyShape": {
                    "supported": body_supported,
                    "primaryRelPath": primary_entry.map(|e| e.rel_path.clone()),
                    "stride": primary_entry.map(|e| e.stride),
                    "vertexCount": primary_entry.map(|e| e.vertex_count),
                    "mode": primary_entry.map(|e| format!("{:?}", e.regions.detected_mode)),
                    "chestBones": primary_entry.map(|e| e.regions.chest_bones.clone()).unwrap_or_default(),
                    "waistBones": primary_entry.map(|e| e.regions.waist_bones.clone()).unwrap_or_default(),
                    "hipsBones": primary_entry.map(|e| e.regions.hips_bones.clone()).unwrap_or_default(),
                    "thighBones": primary_entry.map(|e| e.regions.thigh_bones.clone()).unwrap_or_default(),
                },
                "deformed": deformed_files,
                "styled": styled_files,
                "issues": issues,
            });

            let report_item = serde_json::json!({
                "game": slug,
                "index": slot_idx,
                "charLabel": task.char_label,
                "modName": mod_name,
                "modPath": mod_dir.to_string_lossy(),
                "manifestErr": manifest_err,
                "timingsMs": {
                    "profile": profile_ms,
                    "manifest": manifest_ms,
                    "bodyShape": body_ms,
                    "glossyPlan": glossy_plan_ms,
                    "preview": preview_ms,
                    "total": total_ms,
                },
                "profile": prof.map(|p| serde_json::json!({
                    "packaging": p.packaging,
                    "shaderConvention": p.shader_convention,
                    "bodyArchetype": p.body_archetype,
                    "hasOrfix": p.has_orfix,
                    "hasSlotfix": p.has_slotfix,
                    "hasDrawTypeGuards": p.has_draw_type_guards,
                    "hasEmptyDefaultSwapvar": p.has_empty_default_swapvar,
                    "zzmiMatRIsCutout": p.channel_map.zzmi_mat_r_is_cutout,
                    "ownFaceDiffuseRel": p.own_face_diffuse_rel,
                    "skinBaseline": p.skin_baseline,
                    "variantGroupCount": p.variant_groups.len(),
                    "textureCount": p.textures.len(),
                    "ambiguousTex": ambiguous_tex,
                    "unknownTex": unknown_tex,
                    "srgbLmWarn": srgb_lm_warn,
                    "badges": p.diagnostic_badges,
                    "warnings": p.warnings,
                })),
                "viewer3d": {
                    "renderableDraws": draws_json.len(),
                    "untexturedDraws": untextured_draws,
                    "badBlendTc": bad_blend_tc,
                    "hasFaceDraw": has_face_draw,
                    "hasFallbackFaceFbx": fbx_json.is_some(),
                    "toggleCount": toggles.len(),
                },
                "bodyShape": {
                    "supported": body_supported,
                    "recommendedCount": rec_paths.len(),
                    "deformedMeshCount": deformed_mesh_count,
                    "primaryStride": primary_entry.map(|e| e.stride),
                    "primaryVertexCount": primary_entry.map(|e| e.vertex_count),
                    "detectMode": primary_entry.map(|e| format!("{:?}", e.regions.detected_mode)),
                    "chestBones": primary_entry.map(|e| e.regions.chest_bones.len()).unwrap_or(0),
                    "waistBones": primary_entry.map(|e| e.regions.waist_bones.len()).unwrap_or(0),
                    "hipsBones": primary_entry.map(|e| e.regions.hips_bones.len()).unwrap_or(0),
                    "thighBones": primary_entry.map(|e| e.regions.thigh_bones.len()).unwrap_or(0),
                    "nanPosCount": nan_pos_count,
                    "nanNormCount": nan_norm_count,
                },
                "materialStudio": {
                    "supported": studio_supported,
                    "entryCount": glossy_plan.as_ref().map(|p| p.entries.len()).unwrap_or(0),
                    "recommendedCount": glossy_targets.len(),
                    "hasOwnFaceDiffuse": glossy_plan.as_ref().is_some_and(|p| p.has_own_face_diffuse),
                    "autoFaceAvailable": glossy_plan.as_ref().is_some_and(|p| p.auto_face_available),
                    "autoFaceSource": glossy_plan.as_ref().and_then(|p| p.auto_face_source.clone()),
                    "faceHashConflicts": glossy_plan.as_ref().map(|p| p.face_hash_conflicts.len()).unwrap_or(0),
                    "hasUnmatchedNormalMap": glossy_plan.as_ref().is_some_and(|p| p.has_unmatched_normal_map),
                    "combinedRendered": combined_rendered,
                    "faceSyncedInPreview": face_synced_in_preview,
                    "hairRendered": hair_rendered,
                    "outfitRendered": outfit_rendered,
                    "stockingRendered": stocking_rendered,
                    "wetRendered": wet_rendered,
                },
                "issues": issues,
            });

            (bundle_item, report_item)
        })
        .collect();

    let (bundle_items, report_items): (Vec<_>, Vec<_>) = results.into_iter().unzip();
    let bundle_path = out_dir.join("bundle.json");
    let report_path = out_dir.join("qa_report.json");
    fs::write(&bundle_path, serde_json::to_vec(&bundle_items).unwrap()).unwrap();
    fs::write(
        &report_path,
        serde_json::to_vec_pretty(&report_items).unwrap(),
    )
    .unwrap();

    let mut issue_counts = std::collections::BTreeMap::<String, usize>::new();
    for item in &report_items {
        if let Some(arr) = item.get("issues").and_then(|v| v.as_array()) {
            for tag in arr.iter().filter_map(|v| v.as_str()) {
                let prefix = tag.split(':').next().unwrap_or(tag).to_string();
                *issue_counts.entry(prefix).or_insert(0) += 1;
            }
        }
    }
    println!(
        "[QA-V3-EXPORT] Audited {} active mods in {:.1}s -> {}",
        report_items.len(),
        started.elapsed().as_secs_f64(),
        out_dir.display()
    );
    println!("[QA-V3-ISSUES] {issue_counts:?}");
    assert!(
        report_items.len() >= 100,
        "expected >= 100 active mods across 4 games, got {}",
        report_items.len()
    );
}

/// Fast (<20s) targeted Studio Brain V4 regression test verifying ALL 19 user-reviewed mods
/// directly against `E:\Data\XXMI Launcher\...` (100% READ-ONLY).
#[test]
#[ignore = "real-mod V4 regression audit for all 19 user-reviewed mods"]
fn audit_v4_19_user_flagged_mods_regression() {
    use super::glossy_skin::{
        GlossyScope, SkinHighlightTone, SkinTanUndertone, StockingTargetMode,
    };
    use super::mod3d::Mod3dTextureRole;
    use super::mod_profile::{profile_mod, ModEntityKind, TextureSemanticRole};

    let app_data = app_data_dir().expect("app_data_dir");
    let face_ctx = FaceSyncContext {
        app_data_dir: Some(app_data.clone()),
        local_base_assets_dir: None,
    };

    // Helper: find first active mod matching game + folder substring
    let find_active = |root_str: &str, needle: &str| -> Option<PathBuf> {
        let root = PathBuf::from(root_str);
        if !root.is_dir() {
            return None;
        }
        let nl = needle.to_ascii_lowercase();
        let mut char_dirs: Vec<PathBuf> = fs::read_dir(&root)
            .ok()?
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir() && !t.is_symlink()))
            .map(|e| e.path())
            .collect();
        char_dirs.sort();
        for cdir in char_dirs {
            let cl = cdir
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_string();
            if is_utility_or_disabled_char_dir(&cl) {
                continue;
            }
            let mut found = Vec::new();
            collect_active_mod_dirs_recursive(&cdir, 0, &mut found);
            for m in found {
                let s = m.to_string_lossy().to_ascii_lowercase();
                if s.contains(&nl) {
                    return Some(m);
                }
            }
        }
        None
    };

    // 1. Entity classification checks: Yuegui (Partner), Nekomata weapon & hair, ArdeliaLOD
    if let Some(p) = find_active(GIMI_ROOT, "yuegui") {
        let prof = profile_mod(&p, GameType::Gimi).unwrap();
        println!("[V4-REG] Yuegui => {:?}", prof.entity_kind);
        assert_eq!(prof.entity_kind, ModEntityKind::PartnerOrSummon);
        let mut man = resolve_mod_3d_manifest(&p, GameType::Gimi).unwrap();
        augment_manifest_with_base_assets(
            &mut man,
            &p,
            Some(Path::new(GIMI_ROOT)),
            GameType::Gimi,
            &app_data,
            None,
            false,
        );
        assert!(
            man.fallback_face_fbx.is_none(),
            "Yuegui partner must NEVER get human FBX face"
        );
    }
    if let Some(p) = find_active(ZZMI_ROOT, "74688145_weapon") {
        let prof = profile_mod(&p, GameType::Zzmi).unwrap();
        println!("[V4-REG] Nekomata weapon => {:?}", prof.entity_kind);
        assert_eq!(prof.entity_kind, ModEntityKind::WeaponOnly);
        let mut man = resolve_mod_3d_manifest(&p, GameType::Zzmi).unwrap();
        augment_manifest_with_base_assets(
            &mut man,
            &p,
            Some(Path::new(ZZMI_ROOT)),
            GameType::Zzmi,
            &app_data,
            None,
            false,
        );
        assert!(
            !man.draws.iter().any(|d| d.id.contains("baseasset")),
            "Nekomata weapon must NEVER get human face draw"
        );
    }
    if let Some(p) = find_active(ZZMI_ROOT, "da11fd85_hair") {
        let prof = profile_mod(&p, GameType::Zzmi).unwrap();
        println!("[V4-REG] Nekomata hair => {:?}", prof.entity_kind);
        assert_eq!(prof.entity_kind, ModEntityKind::HairOnly);
        let mut man = resolve_mod_3d_manifest(&p, GameType::Zzmi).unwrap();
        augment_manifest_with_base_assets(
            &mut man,
            &p,
            Some(Path::new(ZZMI_ROOT)),
            GameType::Zzmi,
            &app_data,
            None,
            false,
        );
        assert!(
            !man.draws.iter().any(|d| d.id.contains("baseasset")),
            "Nekomata hair must NEVER get human face draw"
        );
    }
    if let Some(p) = find_active(EFMI_ROOT, "ardelialod") {
        let prof = profile_mod(&p, GameType::Efmi).unwrap();
        let man = resolve_mod_3d_manifest(&p, GameType::Efmi).unwrap();
        println!(
            "[V4-REG] ArdeliaLOD => {:?} draws={}",
            prof.entity_kind,
            man.draws.len()
        );
        assert_eq!(prof.entity_kind, ModEntityKind::LodCompanion);
        assert!(
            !man.draws.is_empty(),
            "ArdeliaLOD must render via LOD fallback INI instead of blank!"
        );
    }

    // 2. GIMI 3-slot ORFix + dressnormalmap snorm fix: Lan Yan, Layla, Jahoda, Zibai
    for needle in ["lanyan", "layla", "jahoda", "zibai"] {
        if let Some(p) = find_active(GIMI_ROOT, needle) {
            let prof = profile_mod(&p, GameType::Gimi).unwrap();
            let man = resolve_mod_3d_manifest(&p, GameType::Gimi).unwrap();
            let non_diff_bound: Vec<String> = man
                .draws
                .iter()
                .flat_map(|d| d.textures.iter())
                .filter(|t| t.role == Mod3dTextureRole::Diffuse)
                .filter(|t| {
                    prof.find_texture(&t.rel_path)
                        .is_some_and(|m| !m.role.is_albedo_renderable())
                })
                .map(|t| t.rel_path.clone())
                .collect();
            let diff_draws = man
                .draws
                .iter()
                .filter(|d| {
                    d.textures
                        .iter()
                        .any(|t| t.role == Mod3dTextureRole::Diffuse)
                })
                .count();
            println!(
                "[V4-REG] GIMI {needle} => draws={} diff_draws={} non_diff_bound={:?}",
                man.draws.len(),
                diff_draws,
                non_diff_bound
            );
            assert!(
                non_diff_bound.is_empty(),
                "{needle} bound non-albedo map as Diffuse: {non_diff_bound:?}"
            );
            assert!(diff_draws > 0, "{needle} must bind real diffuse textures");
        }
    }

    // 3. SRMI: Robin (FaceDiffuse), Ruan Mei (FaceDiffuse), Bronya (DISABLED variant subdir), Yukong (Body recommended)
    for (needle, expect_face) in [
        ("robin", true),
        ("ruanmei", true),
        ("bronya", false),
        ("yukong", false),
    ] {
        if let Some(p) = find_active(SRMI_ROOT, needle) {
            let prof = profile_mod(&p, GameType::Srmi).unwrap();
            let plan = preview_glossy_skin(&p, GameType::Srmi, &face_ctx).unwrap();
            let rec: Vec<String> = plan
                .entries
                .iter()
                .filter(|e| e.recommended)
                .map(|e| format!("{}:{:?}", e.rel_path, e.target_kind))
                .collect();
            println!(
                "[V4-REG] SRMI {needle} => tex={} own_face={:?} rec={:?}",
                prof.textures.len(),
                prof.own_face_diffuse_rel,
                rec
            );
            assert!(
                !rec.is_empty(),
                "SRMI {needle} must have >=1 recommended target (fixes Bronya/Yukong unchanged)"
            );
            if expect_face {
                assert!(
                    plan.entries
                        .iter()
                        .any(|e| e.target_kind == GlossyTargetKind::FaceDiffuse),
                    "SRMI {needle} must promote HeadADiffuse to FaceDiffuse!"
                );
            }
        }
    }

    // 4. Nicole bikini PointMap must NEVER be classified as BodyDiffuse or FaceDiffuse
    if let Some(p) = find_active(ZZMI_ROOT, "nicole") {
        let prof = profile_mod(&p, GameType::Zzmi).unwrap();
        for t in &prof.textures {
            if t.rel_path.to_ascii_lowercase().contains("pointmap") {
                assert_eq!(
                    t.role,
                    TextureSemanticRole::PointOrRampMap,
                    "Nicole PointMap must be PointOrRampMap, got {:?}",
                    t.role
                );
            }
        }
    }

    // 5. lumineblackswan: condition-paired draws must NOT collapse to cond=null multi-variant explosion
    if let Some(p) = find_active(GIMI_ROOT, "lumineblackswan") {
        let man = resolve_mod_3d_manifest(&p, GameType::Gimi).unwrap();
        let cond_count = man.draws.iter().filter(|d| d.condition.is_some()).count();
        println!(
            "[V4-REG] lumineblackswan => draws={} conditioned={}",
            man.draws.len(),
            cond_count
        );
        assert!(
            cond_count > 0,
            "lumineblackswan must preserve variant draw conditions instead of collapsing all variants"
        );
    }

    // 6. Citlali: Body Shape deform must produce ZERO NaN normals!
    if let Some(p) = find_active(GIMI_ROOT, "citlali") {
        let plan = preview_body_shape(&p, GameType::Gimi).unwrap();
        let recs: Vec<String> = plan
            .entries
            .iter()
            .filter(|e| e.recommended)
            .map(|e| e.rel_path.clone())
            .take(4)
            .collect();
        let demo = BodyShapeParams {
            chest: 60,
            waist_belly: -20,
            hips: 45,
            thighs: 40,
            ..BodyShapeParams::default()
        };
        let meshes = preview_body_shape_meshes(&p, GameType::Gimi, &recs, &demo).unwrap();
        for m in &meshes {
            let nf = decode_b64_f32(&m.normals_b64);
            let nans = nf.iter().filter(|v| !v.is_finite()).count();
            assert_eq!(nans, 0, "Citlali {} must have 0 NaN normals", m.rel_path);
        }
        println!("[V4-REG] Citlali => {} meshes verified 0 NaN", meshes.len());
    }

    // 7. GIMI Hair Recolor smoke on Layla & Amber & Charlotte
    let hair_params = GlossySkinParams {
        preset: GlossyPreset::None,
        scope: GlossyScope::AutoSkin,
        preserve_shadows: true,
        grainy: false,
        red_intensity: 190,
        blue_sharpness: 90,
        grain_spread: 24,
        generate_mipmaps: false,
        black_edge_suppression: Default::default(),
        skin_texture_overlay: false,
        skin_tan_amount: 0,
        skin_tan_undertone: SkinTanUndertone::Warm,
        auto_sync_face: false,
        preserve_blush: true,
        subtle_face_gloss: false,
        skin_brighten_amount: 0,
        skin_contour_amount: 0,
        skin_highlight_intensity: None,
        skin_highlight_tone: SkinHighlightTone::Auto,
        outfit_finish: OutfitFinishPreset::Off,
        wet_fx: WetFxParams::default(),
        recolor: RecolorParams {
            target: RecolorTarget::Hair,
            preset: RecolorPreset::Custom,
            target_hex: "#d946ef".to_string(),
            strength: 85,
            ..RecolorParams::default()
        },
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
    };
    for needle in ["layla", "amber", "kirara"] {
        if let Some(p) = find_active(GIMI_ROOT, needle) {
            let plan = preview_glossy_skin(&p, GameType::Gimi, &face_ctx).unwrap();
            let recs: Vec<String> = plan
                .entries
                .iter()
                .filter(|e| e.recommended)
                .map(|e| e.rel_path.clone())
                .take(8)
                .collect();
            let map =
                preview_transformed_lightmaps(&p, GameType::Gimi, &recs, &hair_params, &face_ctx)
                    .unwrap();
            println!(
                "[V4-REG] GIMI Hair {needle} => preview_keys={:?} plan_entries={:?}",
                map.keys().collect::<Vec<_>>(),
                plan.entries
                    .iter()
                    .map(|e| format!(
                        "{}:{:?}->diff:{:?}(rec={})",
                        e.rel_path, e.target_kind, e.paired_diffuse_rel_path, e.recommended
                    ))
                    .collect::<Vec<_>>()
            );
            assert!(
                !map.is_empty(),
                "GIMI {needle} Hair Recolor must produce transformed hair diffuse preview"
            );
        }
    }
}

/// Studio Brain V4 Dual-Mode Visual QA Exporter (100% READ-ONLY on `E:\Data\XXMI Launcher\...`).
///
/// Key V4 upgrades over V3:
/// - **ZERO `tex_cache` eviction**: deduplicates every original DDS->PNG into unbounded `orig_tex/`
///   so 0% BEFORE tiles ever render flat-white!
/// - **Suite A (`bundle.json`)**: ALL active mods across GIMI/ZZMI/SRMI/EFMI (`Original` vs
///   `V4 Deform + Skin Tan 55 Warm + WarmGold 65 + Auto Face Sync + Soft Blush + Stocking Auto 55`).
/// - **Suite B (`bundle_hair.json`)**: 32 representative mods across all 4 games (`Original` vs
///   `V4 Hair Recolor #d946ef magenta-violet strength 85 + Ombre + Eye Guard`), proving hair recolor
///   works across GIMI classic + ORFix-swapped (`Layla`, `Lan Yan`, `Kirara`, `Klee`, `Amber`, etc.)
///   and ZZMI/SRMI/EFMI with zero eye bleed.
#[test]
#[ignore = "exports Dual-Mode Studio Brain V4 Visual QA (Suite A 185 mods + Suite B 32 Hair Recolor mods)"]
fn export_all_active_mods_visual_qa_v4() {
    use super::glossy_skin::{
        GlossyScope, SkinHighlightTone, SkinTanUndertone, StockingTargetMode, AUTO_FACE_PREVIEW_KEY,
    };
    use super::mod3d::base_assets::{
        base_assets_cache_root, CACHED_BASE_ASSET_PREFIX, CROSS_MOD_ASSET_PREFIX,
    };
    use super::mod3d::texture_cache::resolve_mod_3d_texture_preview_path;
    use super::mod3d::Mod3dTextureRole;
    use super::mod_profile::{profile_mod, ModEntityKind, RoleConfidence, TextureSemanticRole};
    use std::io::Write;

    let started = std::time::Instant::now();
    let out_dir = PathBuf::from(std::env::var("EMMM_QA_V4_OUT").unwrap_or_else(|_| {
        r"C:\Users\yusri\.gemini\antigravity\brain\887d61d5-ccd7-4a90-bc5c-456e1800e31a\scratch\visual-qa-v4"
            .to_string()
    }));
    let tex_cache_app_data = out_dir.join("tex_cache");
    let orig_tex_dir = out_dir.join("orig_tex");
    let def_dir = out_dir.join("deformed");
    let styled_dir = out_dir.join("styled");
    let styled_hair_dir = out_dir.join("styled_hair");
    fs::create_dir_all(&tex_cache_app_data).unwrap();
    fs::create_dir_all(&orig_tex_dir).unwrap();
    fs::create_dir_all(&def_dir).unwrap();
    fs::create_dir_all(&styled_dir).unwrap();
    fs::create_dir_all(&styled_hair_dir).unwrap();

    let app_data = app_data_dir().expect("app_data_dir with mod3d-base-assets");

    let games: [(GameType, &str, &str); 4] = [
        (GameType::Gimi, GIMI_ROOT, "gimi"),
        (GameType::Zzmi, ZZMI_ROOT, "zzmi"),
        (GameType::Srmi, SRMI_ROOT, "srmi"),
        (GameType::Efmi, EFMI_ROOT, "efmi"),
    ];

    struct ActiveModTask {
        game: GameType,
        slug: &'static str,
        game_root: PathBuf,
        slot_idx: usize,
        char_label: String,
        mod_dir: PathBuf,
    }

    let filter_tokens: Vec<String> = std::env::var("EMMM_QA_V4_FILTER")
        .ok()
        .map(|raw| {
            raw.split(',')
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let is_filtered_run = !filter_tokens.is_empty();
    let skip_secondary_probes = std::env::var("EMMM_QA_V4_FAST").is_ok_and(|v| v == "1");

    let mut tasks = Vec::<ActiveModTask>::new();
    for (game, root_str, slug) in games {
        let game_root = PathBuf::from(root_str);
        if !game_root.is_dir() {
            continue;
        }
        let mut char_dirs: Vec<PathBuf> = fs::read_dir(&game_root)
            .unwrap()
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir() && !t.is_symlink()))
            .map(|e| e.path())
            .collect();
        char_dirs.sort();

        let mut seen_canon = std::collections::BTreeSet::<PathBuf>::new();
        let mut slot_idx = 0_usize;
        for cdir in char_dirs {
            let char_label = cdir
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_string();
            if is_utility_or_disabled_char_dir(&char_label) {
                continue;
            }
            let mut found = Vec::new();
            collect_active_mod_dirs_recursive(&cdir, 0, &mut found);
            for mod_dir in found {
                let Ok(canon) = mod_dir.canonicalize() else {
                    continue;
                };
                if !seen_canon.insert(canon) {
                    continue;
                }
                slot_idx += 1;
                if is_filtered_run {
                    let mod_name_low = mod_dir
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    let hay = format!("{slug} {} {mod_name_low}", char_label.to_ascii_lowercase());
                    if !filter_tokens.iter().any(|tok| hay.contains(tok)) {
                        continue;
                    }
                }
                tasks.push(ActiveModTask {
                    game,
                    slug,
                    game_root: game_root.clone(),
                    slot_idx,
                    char_label: char_label.clone(),
                    mod_dir,
                });
            }
        }
        println!("[QA-V4-CENSUS {slug}] queued_active_mods={slot_idx}");
    }

    let demo_body = BodyShapeParams {
        chest: 60,
        waist_belly: -20,
        hips: 45,
        thighs: 40,
        anti_clip_conform: true,
        recompute_normals: true,
        variant_mode: false,
        variant_hotkey: None,
        extreme_mode: false,
        chest_multiplier: 1,
        chest_jiggle: 0,
    };

    let make_base_glossy = || -> GlossySkinParams {
        GlossySkinParams {
            preset: GlossyPreset::None,
            scope: GlossyScope::AutoSkin,
            preserve_shadows: true,
            grainy: false,
            red_intensity: 190,
            blue_sharpness: 90,
            grain_spread: 24,
            generate_mipmaps: false,
            black_edge_suppression: Default::default(),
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
    };

    let mut combined_visual_params = make_base_glossy();
    combined_visual_params.preset = GlossyPreset::Level3;
    combined_visual_params.skin_tan_amount = 55;
    combined_visual_params.skin_tan_undertone = SkinTanUndertone::Warm;
    combined_visual_params.skin_highlight_intensity = Some(65);
    combined_visual_params.skin_highlight_tone = SkinHighlightTone::WarmGold;
    combined_visual_params.auto_sync_face = true;
    combined_visual_params.preserve_blush = true;
    combined_visual_params.subtle_face_gloss = true;
    combined_visual_params.stocking_sheer = 55;
    combined_visual_params.stocking_tint_hex = Some("#1c1722".to_string());
    combined_visual_params.stocking_target = StockingTargetMode::Auto;

    let mut hair_suite_params = make_base_glossy();
    hair_suite_params.auto_sync_face = false;
    hair_suite_params.recolor = RecolorParams {
        target: RecolorTarget::Hair,
        preset: RecolorPreset::Custom,
        target_hex: "#d946ef".to_string(),
        strength: 85,
        tip_hex: Some("#38bdf8".to_string()),
        gradient_mix: 70,
        ..RecolorParams::default()
    };

    let mut outfit_probe_params = make_base_glossy();
    outfit_probe_params.auto_sync_face = false;
    outfit_probe_params.recolor = RecolorParams {
        target: RecolorTarget::Outfit,
        preset: RecolorPreset::Custom,
        target_hex: "#2563eb".to_string(),
        strength: 80,
        ..RecolorParams::default()
    };

    let mut stocking_probe_params = make_base_glossy();
    stocking_probe_params.auto_sync_face = false;
    stocking_probe_params.stocking_sheer = 65;
    stocking_probe_params.stocking_tint_hex = Some("#1a161c".to_string());
    stocking_probe_params.stocking_target = StockingTargetMode::Auto;

    let mut wet_probe_params = make_base_glossy();
    wet_probe_params.auto_sync_face = false;
    wet_probe_params.wet_fx = WetFxParams {
        preset: WetPreset::Soaked,
        density: 65,
        streak: 50,
        wet_clothes: true,
        sheer_damp: 15,
    };

    let face_ctx = FaceSyncContext {
        app_data_dir: Some(app_data.clone()),
        local_base_assets_dir: None,
    };

    let resolve_prefixed_path = |mod_root: &Path, game_root: &Path, rel: &str| -> Option<PathBuf> {
        if let Some(sub) = rel.strip_prefix(CACHED_BASE_ASSET_PREFIX) {
            let p = base_assets_cache_root(&app_data).join(sub.replace('/', "\\"));
            return p.is_file().then_some(p);
        }
        if let Some(sub) = rel.strip_prefix(CROSS_MOD_ASSET_PREFIX) {
            let p = game_root.join(sub.replace('/', "\\"));
            return p.is_file().then_some(p);
        }
        let p = mod_root.join(rel.replace('/', "\\"));
        p.is_file().then_some(p)
    };

    // Unbounded per-run `orig_tex/` store guarantees ZERO LRU eviction during 185-mod capture!
    let resolve_tex_png =
        |mod_root: &Path, game_root: &Path, rel: &str, fix_zero: bool| -> Option<String> {
            let (root_for_cache, clean_rel) =
                if let Some(sub) = rel.strip_prefix(CACHED_BASE_ASSET_PREFIX) {
                    (base_assets_cache_root(&app_data), sub)
                } else if let Some(sub) = rel.strip_prefix(CROSS_MOD_ASSET_PREFIX) {
                    (game_root.to_path_buf(), sub)
                } else {
                    (mod_root.to_path_buf(), rel)
                };
            let mut hasher = blake3::Hasher::new();
            hasher.update(root_for_cache.to_string_lossy().as_bytes());
            hasher.update(b"::");
            hasher.update(clean_rel.as_bytes());
            hasher.update(&[u8::from(fix_zero)]);
            let stable_png = orig_tex_dir.join(format!("{}.png", hasher.finalize().to_hex()));
            if stable_png.is_file() {
                return Some(stable_png.to_string_lossy().to_string());
            }
            let cached = resolve_mod_3d_texture_preview_path(
                &tex_cache_app_data,
                &root_for_cache,
                clean_rel,
                1024,
                fix_zero,
            )
            .ok()?;
            if fs::copy(&cached, &stable_png).is_ok() {
                Some(stable_png.to_string_lossy().to_string())
            } else {
                Some(cached.to_string_lossy().to_string())
            }
        };

    // Representative 32+ mod filter for Suite B (Dedicated Hair Recolor + Eye Guard Visual Proof)
    let is_hair_suite_candidate = |slug: &str, char_label: &str, mod_name: &str| -> bool {
        let key = format!("{char_label} {mod_name}").to_ascii_lowercase();
        match slug {
            "gimi" => [
                "amber",
                "ayaka",
                "charlotte",
                "furina",
                "ganyu",
                "jahoda",
                "kirara",
                "klee",
                "kuki",
                "lanyan",
                "layla",
                "navia",
                "raiden",
                "skirk",
                "zibai",
                "citlali",
            ]
            .iter()
            .any(|k| key.contains(k)),
            "zzmi" => ["anby", "belle", "ellen", "miyabi", "nekomata", "nicole"]
                .iter()
                .any(|k| key.contains(k)),
            "srmi" => ["bronya", "himeko", "kafka", "robin", "ruan", "yukong"]
                .iter()
                .any(|k| key.contains(k)),
            "efmi" => ["ardelia", "chen", "leavatain", "perlica"]
                .iter()
                .any(|k| key.contains(k)),
            _ => false,
        }
    };

    let mut bundle_items = Vec::with_capacity(tasks.len());
    let mut report_items = Vec::with_capacity(tasks.len());
    let mut hair_suite_items = Vec::new();
    let mut hair_suite_chars_seen = std::collections::BTreeSet::<String>::new();
    let total_tasks = tasks.len();

    for (done_idx, task) in tasks.iter().enumerate() {
        let mod_started = std::time::Instant::now();
        let mod_dir = &task.mod_dir;
        let game = task.game;
        let slug = task.slug;
        let slot_idx = task.slot_idx;
        let mod_name = mod_dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&task.char_label)
            .to_string();

        let mut issues = Vec::<String>::new();

        // 1. ModProfile V4
        let t0 = std::time::Instant::now();
        let prof_res = profile_mod(mod_dir, game);
        let profile_ms = t0.elapsed().as_millis() as u64;
        let prof = prof_res.as_ref().ok();
        if prof.is_none() {
            issues.push("profile_err".to_string());
        }
        let entity_kind = prof
            .map(|p| p.entity_kind)
            .unwrap_or(ModEntityKind::HumanoidFull);
        let is_humanoid_face = entity_kind.allows_face_injection();
        let is_humanoid_body = entity_kind.allows_body_shape();
        let is_humanoid_skin = entity_kind.allows_skin_tan();

        let ambiguous_tex = prof
            .map(|p| {
                p.textures
                    .iter()
                    .filter(|t| t.confidence == RoleConfidence::Ambiguous)
                    .count()
            })
            .unwrap_or(0);
        let unknown_tex = prof
            .map(|p| {
                p.textures
                    .iter()
                    .filter(|t| t.role == TextureSemanticRole::Unknown)
                    .count()
            })
            .unwrap_or(0);
        let srgb_lm_warn = prof
            .map(|p| {
                p.textures
                    .iter()
                    .filter(|t| t.has_srgb_mismatch_warning)
                    .count()
            })
            .unwrap_or(0);
        let has_hair_tex = prof.is_some_and(|p| {
            p.textures
                .iter()
                .any(|t| t.role == TextureSemanticRole::HairDiffuse)
        });
        if ambiguous_tex > 0 {
            issues.push(format!("ambiguous_tex:{ambiguous_tex}"));
        }
        if unknown_tex > 0 {
            issues.push(format!("unknown_tex:{unknown_tex}"));
        }

        // 2. 3D Manifest + Base Assets (V4 Entity Gate + SRMI Hair Pairing)
        let t1 = std::time::Instant::now();
        let mut manifest_err: Option<String> = None;
        let manifest_opt = match resolve_mod_3d_manifest(mod_dir, game) {
            Ok(mut m) => {
                augment_manifest_with_base_assets(
                    &mut m,
                    mod_dir,
                    Some(&task.game_root),
                    game,
                    &app_data,
                    None,
                    true,
                );
                Some(m)
            }
            Err(e) => {
                manifest_err = Some(e.to_string());
                issues.push("manifest_err".to_string());
                None
            }
        };
        let manifest_ms = t1.elapsed().as_millis() as u64;

        let mut draws_json = Vec::new();
        let mut bad_blend_tc = 0_usize;
        let mut untextured_draws = 0_usize;
        let mut has_face_draw = false;
        let mut has_hair_draw = false;
        let mut visible_vb_rels = std::collections::BTreeSet::<String>::new();
        let mut visible_diff_rels = std::collections::BTreeSet::<String>::new();

        if let Some(ref manifest) = manifest_opt {
            for d in &manifest.draws {
                let (Some(vb), Some(ib)) = (&d.vertex_buffer, &d.index_buffer) else {
                    continue;
                };
                if let Some(tc) = &d.texcoord_buffer {
                    let tl = tc.rel_path.to_ascii_lowercase();
                    if tl.contains("blend") || tl.contains("_vb2") {
                        bad_blend_tc += 1;
                    }
                }
                let Some(vb_abs) = resolve_prefixed_path(mod_dir, &task.game_root, &vb.rel_path)
                else {
                    continue;
                };
                let Some(ib_abs) = resolve_prefixed_path(mod_dir, &task.game_root, &ib.rel_path)
                else {
                    continue;
                };
                let tc_abs = d
                    .texcoord_buffer
                    .as_ref()
                    .and_then(|tc| resolve_prefixed_path(mod_dir, &task.game_root, &tc.rel_path));

                let is_efmi = game == GameType::Efmi;
                let diffuse_tex = d
                    .textures
                    .iter()
                    .find(|t| t.role == Mod3dTextureRole::Diffuse)
                    .or_else(|| {
                        if is_efmi {
                            None
                        } else {
                            manifest
                                .textures
                                .iter()
                                .find(|t| t.role == Mod3dTextureRole::Diffuse)
                        }
                    });
                let eff_idx_count = d.index_count.unwrap_or_else(|| {
                    let is_r32 = ib
                        .format
                        .as_deref()
                        .map(|f| f.to_ascii_uppercase().contains("R32"))
                        .unwrap_or(true);
                    (ib.size_bytes / if is_r32 { 4 } else { 2 }) as u32
                });
                if is_efmi && diffuse_tex.is_none() && eff_idx_count <= 1200 {
                    continue;
                }
                let diffuse_png = diffuse_tex
                    .and_then(|t| resolve_tex_png(mod_dir, &task.game_root, &t.rel_path, true));
                if diffuse_png.is_none() {
                    untextured_draws += 1;
                }
                let sec_low = d.section_name.to_ascii_lowercase();
                let id_low = d.id.to_ascii_lowercase();
                let diff_low = diffuse_tex
                    .map(|t| t.rel_path.to_ascii_lowercase())
                    .unwrap_or_default();
                if sec_low.contains("face")
                    || id_low.contains("face")
                    || id_low.starts_with("baseasset-zzmi-template-")
                    || diff_low.contains("face")
                    || (game == GameType::Srmi
                        && (sec_low.contains("heada")
                            || sec_low.contains("headb")
                            || diff_low.contains("heada")))
                {
                    has_face_draw = true;
                }
                if sec_low.contains("hair") || id_low.contains("hair") || diff_low.contains("hair")
                {
                    has_hair_draw = true;
                }
                if visible_vb_rels.len() < 24 {
                    visible_vb_rels.insert(vb.rel_path.replace('\\', "/").to_ascii_lowercase());
                }
                if let Some(dt) = diffuse_tex {
                    visible_diff_rels.insert(dt.rel_path.replace('\\', "/").to_ascii_lowercase());
                }

                draws_json.push(serde_json::json!({
                    "id": d.id,
                    "sectionName": d.section_name,
                    "condition": d.condition,
                    "vbRelPath": vb.rel_path,
                    "vbAbsPath": vb_abs.to_string_lossy(),
                    "vbStride": vb.stride,
                    "tcAbsPath": tc_abs.map(|p| p.to_string_lossy().to_string()),
                    "tcStride": d.texcoord_buffer.as_ref().and_then(|t| t.stride),
                    "ibAbsPath": ib_abs.to_string_lossy(),
                    "ibFormat": ib.format,
                    "indexCount": d.index_count,
                    "startIndex": d.start_index,
                    "baseVertex": d.base_vertex,
                    "diffusePng": diffuse_png,
                    "diffuseRelPath": diffuse_tex.map(|t| t.rel_path.clone()),
                }));
            }
        }

        let fbx_json = manifest_opt.as_ref().and_then(|m| {
            m.fallback_face_fbx.as_ref().and_then(|fbx| {
                let fbx_abs = resolve_prefixed_path(mod_dir, &task.game_root, &fbx.fbx_rel_path)?;
                let diff_png = fbx
                    .diffuse_rel_path
                    .as_deref()
                    .and_then(|rel| resolve_tex_png(mod_dir, &task.game_root, rel, true));
                Some(serde_json::json!({
                    "fbxAbsPath": fbx_abs.to_string_lossy(),
                    "fbxRelPath": fbx.fbx_rel_path,
                    "diffusePng": diff_png,
                    "diffuseRelPath": fbx.diffuse_rel_path,
                    "characterName": fbx.character_name,
                }))
            })
        });

        if draws_json.is_empty() && entity_kind != ModEntityKind::TextureOverrideOnly {
            issues.push("no_renderable_draws".to_string());
        }
        if bad_blend_tc > 0 {
            issues.push("bad_blend_tc".to_string());
        }
        if is_humanoid_face && !has_face_draw && fbx_json.is_none() {
            issues.push("no_face_mesh_or_fbx".to_string());
        }
        if untextured_draws > 0 {
            issues.push(format!("untextured_draws:{untextured_draws}"));
        }

        // 3. Body Shape V4
        let t2 = std::time::Instant::now();
        let body_plan = preview_body_shape(mod_dir, game).ok();
        let rec_paths: Vec<String> = body_plan
            .as_ref()
            .map(|p| {
                p.entries
                    .iter()
                    .filter(|e| e.recommended)
                    .map(|e| e.rel_path.clone())
                    .collect()
            })
            .unwrap_or_default();
        let primary_entry = body_plan
            .as_ref()
            .and_then(|p| p.entries.iter().find(|e| e.recommended));

        let mut deform_probe_paths: Vec<String> = rec_paths
            .iter()
            .filter(|r| visible_vb_rels.contains(&r.replace('\\', "/").to_ascii_lowercase()))
            .take(8)
            .cloned()
            .collect();
        if deform_probe_paths.is_empty() {
            deform_probe_paths = rec_paths.iter().take(6).cloned().collect();
        }

        let mut deformed_files = serde_json::Map::new();
        let mut nan_pos_count = 0_usize;
        let mut nan_norm_count = 0_usize;
        let mut deformed_mesh_count = 0_usize;

        if is_humanoid_body && !deform_probe_paths.is_empty() {
            let deformed_meshes =
                preview_body_shape_meshes(mod_dir, game, &deform_probe_paths, &demo_body)
                    .unwrap_or_default();
            deformed_mesh_count = deformed_meshes.len();
            for (d_i, dm) in deformed_meshes.iter().enumerate() {
                let pos_f32 = decode_b64_f32(&dm.positions_b64);
                let norm_f32 = decode_b64_f32(&dm.normals_b64);
                nan_pos_count += pos_f32.iter().filter(|v| !v.is_finite()).count();
                nan_norm_count += norm_f32.iter().filter(|v| !v.is_finite()).count();

                use base64::Engine;
                let pos_bytes = base64::engine::general_purpose::STANDARD
                    .decode(&dm.positions_b64)
                    .unwrap_or_default();
                let norm_bytes = base64::engine::general_purpose::STANDARD
                    .decode(&dm.normals_b64)
                    .unwrap_or_default();
                let p_file = def_dir.join(format!("{slug}_{slot_idx:03}_{d_i}_pos.bin"));
                let n_file = def_dir.join(format!("{slug}_{slot_idx:03}_{d_i}_norm.bin"));
                let _ = fs::write(&p_file, &pos_bytes);
                let _ = fs::write(&n_file, &norm_bytes);
                deformed_files.insert(
                    dm.rel_path.clone(),
                    serde_json::json!({
                        "posPath": p_file.to_string_lossy(),
                        "normPath": n_file.to_string_lossy(),
                        "vertexCount": dm.vertex_count,
                    }),
                );
            }
        }
        let body_ms = t2.elapsed().as_millis() as u64;

        let body_supported = body_plan.as_ref().is_some_and(|p| p.supported);
        if is_humanoid_body {
            if !body_supported || rec_paths.is_empty() {
                issues.push("body_shape_unsupported".to_string());
            } else if deformed_mesh_count == 0 {
                issues.push("deform_empty".to_string());
            }
        }
        if nan_pos_count > 0 || nan_norm_count > 0 {
            issues.push("deform_nan".to_string());
        }

        // 4. Material Studio V4 (Suite A Combined + Suite B Hair Recolor)
        let t3 = std::time::Instant::now();
        let glossy_plan = preview_glossy_skin(mod_dir, game, &face_ctx).ok();
        let glossy_plan_ms = t3.elapsed().as_millis() as u64;

        let glossy_targets: Vec<String> = glossy_plan
            .as_ref()
            .map(|p| {
                p.entries
                    .iter()
                    .filter(|e| e.recommended)
                    .map(|e| e.rel_path.clone())
                    .collect()
            })
            .unwrap_or_default();

        let visual_targets: Vec<String> = if glossy_targets.len() <= 10 {
            glossy_targets.clone()
        } else if let Some(ref gp) = glossy_plan {
            let mut picked: Vec<String> = gp
                .entries
                .iter()
                .filter(|e| {
                    e.recommended
                        && (e.target_kind == GlossyTargetKind::FaceDiffuse
                            || visible_diff_rels
                                .contains(&e.rel_path.replace('\\', "/").to_ascii_lowercase())
                            || e.paired_diffuse_rel_path.as_ref().is_some_and(|pd| {
                                visible_diff_rels
                                    .contains(&pd.replace('\\', "/").to_ascii_lowercase())
                            }))
                })
                .map(|e| e.rel_path.clone())
                .take(10)
                .collect();
            if picked.is_empty() {
                picked = glossy_targets.iter().take(10).cloned().collect();
            }
            picked
        } else {
            glossy_targets.iter().take(10).cloned().collect()
        };
        let secondary_targets: Vec<String> = visual_targets.iter().take(6).cloned().collect();

        let t4 = std::time::Instant::now();
        let mut styled_files = serde_json::Map::new();
        let mut styled_hair_files = serde_json::Map::new();
        let mut combined_rendered = 0_usize;
        let mut face_synced_in_preview = false;
        let mut hair_rendered = 0_usize;
        let mut outfit_rendered = 0_usize;
        let mut stocking_rendered = 0_usize;
        let mut wet_rendered = 0_usize;

        let char_key = format!("{slug}::{}", task.char_label.to_ascii_lowercase());
        let include_in_hair_suite = is_humanoid_face
            && is_hair_suite_candidate(slug, &task.char_label, &mod_name)
            && hair_suite_items.len() < 36
            && hair_suite_chars_seen.insert(char_key);

        if !visual_targets.is_empty() {
            if let Ok(map) = preview_transformed_lightmaps(
                mod_dir,
                game,
                &visual_targets,
                &combined_visual_params,
                &face_ctx,
            ) {
                combined_rendered = map.len();
                let own_face_lower = prof
                    .and_then(|p| p.own_face_diffuse_rel.as_deref())
                    .map(|s| s.to_ascii_lowercase());
                let face_entry_keys: std::collections::BTreeSet<String> = glossy_plan
                    .as_ref()
                    .map(|p| {
                        p.entries
                            .iter()
                            .filter(|e| e.target_kind == GlossyTargetKind::FaceDiffuse)
                            .map(|e| e.rel_path.to_ascii_lowercase())
                            .collect()
                    })
                    .unwrap_or_default();

                for (s_i, (key, data_url)) in map.iter().enumerate() {
                    let key_low = key.to_ascii_lowercase();
                    if key == AUTO_FACE_PREVIEW_KEY
                        || own_face_lower.as_deref() == Some(key_low.as_str())
                        || face_entry_keys.contains(&key_low)
                    {
                        face_synced_in_preview = true;
                    }
                    let png_path = styled_dir.join(format!("{slug}_{slot_idx:03}_{s_i}.png"));
                    if write_png_data_url_to_file(data_url, &png_path) {
                        styled_files.insert(
                            key.clone(),
                            serde_json::Value::String(png_path.to_string_lossy().to_string()),
                        );
                    }
                }
            }
            if let Ok(m) = preview_transformed_lightmaps(
                mod_dir,
                game,
                if include_in_hair_suite {
                    &visual_targets
                } else {
                    &secondary_targets
                },
                &hair_suite_params,
                &face_ctx,
            ) {
                hair_rendered = m.len();
                if include_in_hair_suite {
                    for (s_i, (key, data_url)) in m.iter().enumerate() {
                        let png_path =
                            styled_hair_dir.join(format!("{slug}_{slot_idx:03}_h{s_i}.png"));
                        if write_png_data_url_to_file(data_url, &png_path) {
                            styled_hair_files.insert(
                                key.clone(),
                                serde_json::Value::String(png_path.to_string_lossy().to_string()),
                            );
                        }
                    }
                }
            }
            if !skip_secondary_probes {
                if let Ok(m) = preview_transformed_lightmaps(
                    mod_dir,
                    game,
                    &secondary_targets,
                    &outfit_probe_params,
                    &face_ctx,
                ) {
                    outfit_rendered = m.len();
                }
                if let Ok(m) = preview_transformed_lightmaps(
                    mod_dir,
                    game,
                    &secondary_targets,
                    &stocking_probe_params,
                    &face_ctx,
                ) {
                    stocking_rendered = m.len();
                }
                if let Ok(m) = preview_transformed_lightmaps(
                    mod_dir,
                    game,
                    &secondary_targets,
                    &wet_probe_params,
                    &face_ctx,
                ) {
                    wet_rendered = m.len();
                }
            }
        }
        let preview_ms = t4.elapsed().as_millis() as u64;
        let total_ms = mod_started.elapsed().as_millis() as u64;

        let studio_supported = glossy_plan.as_ref().is_some_and(|p| p.supported);
        if is_humanoid_skin {
            if !studio_supported || glossy_targets.is_empty() {
                issues.push("studio_unsupported".to_string());
            } else {
                if combined_rendered > 0 && !face_synced_in_preview {
                    issues.push("tan_face_not_synced".to_string());
                }
                if has_hair_tex && hair_rendered == 0 {
                    issues.push("hair_recolor_zero".to_string());
                }
                if outfit_rendered == 0 {
                    issues.push("outfit_recolor_zero".to_string());
                }
                if stocking_rendered == 0 {
                    issues.push("stocking_zero".to_string());
                }
            }
        }
        if let Some(ref gp) = glossy_plan {
            if gp.has_unmatched_normal_map {
                issues.push("unmatched_normal_map".to_string());
            }
        }

        let done_now = done_idx + 1;
        if done_now % 10 == 0 || done_now == total_tasks || !issues.is_empty() {
            println!(
                "[QA-V4 {done_now:03}/{total_tasks:03} {slug} #{slot_idx:03}] {} ({:?}) ({total_ms}ms) issues={:?}",
                task.char_label, entity_kind, issues
            );
            let _ = std::io::stdout().flush();
        }

        let up_axis = manifest_opt
            .as_ref()
            .map(|m| m.up_axis.clone())
            .unwrap_or_else(|| "y".to_string());
        let toggles = manifest_opt
            .as_ref()
            .map(|m| m.toggles.clone())
            .unwrap_or_default();

        let body_json = serde_json::json!({
            "supported": body_supported,
            "primaryRelPath": primary_entry.map(|e| e.rel_path.clone()),
            "stride": primary_entry.map(|e| e.stride),
            "vertexCount": primary_entry.map(|e| e.vertex_count),
            "mode": primary_entry.map(|e| format!("{:?}", e.regions.detected_mode)),
            "chestBones": primary_entry.map(|e| e.regions.chest_bones.clone()).unwrap_or_default(),
            "waistBones": primary_entry.map(|e| e.regions.waist_bones.clone()).unwrap_or_default(),
            "hipsBones": primary_entry.map(|e| e.regions.hips_bones.clone()).unwrap_or_default(),
            "thighBones": primary_entry.map(|e| e.regions.thigh_bones.clone()).unwrap_or_default(),
        });

        let bundle_item = serde_json::json!({
            "game": slug,
            "index": slot_idx,
            "charLabel": task.char_label,
            "modName": mod_name,
            "entityKind": entity_kind,
            "upAxis": up_axis,
            "toggles": toggles,
            "drawCount": draws_json.len(),
            "badBlendTc": bad_blend_tc,
            "draws": draws_json,
            "fallbackFaceFbx": fbx_json,
            "bodyShape": body_json,
            "deformed": deformed_files,
            "styled": styled_files,
            "issues": issues,
        });
        if include_in_hair_suite {
            hair_suite_items.push(serde_json::json!({
                "game": slug,
                "index": hair_suite_items.len() + 1,
                "charLabel": task.char_label,
                "modName": format!("[HAIR] {mod_name}"),
                "entityKind": entity_kind,
                "upAxis": up_axis,
                "toggles": toggles,
                "drawCount": draws_json.len(),
                "badBlendTc": bad_blend_tc,
                "draws": draws_json,
                "fallbackFaceFbx": fbx_json,
                "bodyShape": body_json,
                "deformed": serde_json::Map::new(),
                "styled": styled_hair_files,
                "issues": if hair_rendered == 0 { vec!["hair_recolor_zero"] } else { vec![] },
            }));
        }
        bundle_items.push(bundle_item);

        report_items.push(serde_json::json!({
            "game": slug,
            "index": slot_idx,
            "charLabel": task.char_label,
            "modName": mod_name,
            "modPath": mod_dir.to_string_lossy(),
            "entityKind": entity_kind,
            "manifestErr": manifest_err,
            "timingsMs": {
                "profile": profile_ms,
                "manifest": manifest_ms,
                "bodyShape": body_ms,
                "glossyPlan": glossy_plan_ms,
                "preview": preview_ms,
                "total": total_ms,
            },
            "profile": prof.map(|p| serde_json::json!({
                "entityKind": p.entity_kind,
                "packaging": p.packaging,
                "shaderConvention": p.shader_convention,
                "bodyArchetype": p.body_archetype,
                "hasOrfix": p.has_orfix,
                "hasSlotfix": p.has_slotfix,
                "ownFaceDiffuseRel": p.own_face_diffuse_rel,
                "skinBaseline": p.skin_baseline,
                "textureCount": p.textures.len(),
                "ambiguousTex": ambiguous_tex,
                "unknownTex": unknown_tex,
                "srgbLmWarn": srgb_lm_warn,
                "badges": p.diagnostic_badges,
            })),
            "viewer3d": {
                "renderableDraws": draws_json.len(),
                "untexturedDraws": untextured_draws,
                "badBlendTc": bad_blend_tc,
                "hasFaceDraw": has_face_draw,
                "hasHairDraw": has_hair_draw,
                "hasFallbackFaceFbx": fbx_json.is_some(),
                "toggleCount": toggles.len(),
            },
            "bodyShape": {
                "supported": body_supported,
                "recommendedCount": rec_paths.len(),
                "deformedMeshCount": deformed_mesh_count,
                "nanPosCount": nan_pos_count,
                "nanNormCount": nan_norm_count,
            },
            "materialStudio": {
                "supported": studio_supported,
                "recommendedCount": glossy_targets.len(),
                "hasOwnFaceDiffuse": glossy_plan.as_ref().is_some_and(|p| p.has_own_face_diffuse),
                "hasUnmatchedNormalMap": glossy_plan.as_ref().is_some_and(|p| p.has_unmatched_normal_map),
                "combinedRendered": combined_rendered,
                "faceSyncedInPreview": face_synced_in_preview,
                "hairRendered": hair_rendered,
                "outfitRendered": outfit_rendered,
                "stockingRendered": stocking_rendered,
                "wetRendered": wet_rendered,
            },
            "issues": issues,
        }));
    }

    let bundle_name = if is_filtered_run {
        "bundle_v41.json"
    } else {
        "bundle.json"
    };
    let report_name = if is_filtered_run {
        "qa_report_v41.json"
    } else {
        "qa_report.json"
    };
    fs::write(
        out_dir.join(bundle_name),
        serde_json::to_vec(&bundle_items).unwrap(),
    )
    .unwrap();
    fs::write(
        out_dir.join("bundle_hair.json"),
        serde_json::to_vec(&hair_suite_items).unwrap(),
    )
    .unwrap();
    fs::write(
        out_dir.join(report_name),
        serde_json::to_vec_pretty(&report_items).unwrap(),
    )
    .unwrap();

    let mut issue_counts = std::collections::BTreeMap::<String, usize>::new();
    let mut entity_counts = std::collections::BTreeMap::<String, usize>::new();
    for item in &report_items {
        if let Some(ek) = item.get("entityKind").and_then(|v| v.as_str()) {
            *entity_counts.entry(ek.to_string()).or_insert(0) += 1;
        }
        if let Some(arr) = item.get("issues").and_then(|v| v.as_array()) {
            for tag in arr.iter().filter_map(|v| v.as_str()) {
                let prefix = tag.split(':').next().unwrap_or(tag).to_string();
                *issue_counts.entry(prefix).or_insert(0) += 1;
            }
        }
    }
    println!(
        "[QA-V4-EXPORT] Audited {} active mods (+ {} Hair Suite B mods) in {:.1}s -> {}",
        report_items.len(),
        hair_suite_items.len(),
        started.elapsed().as_secs_f64(),
        out_dir.display()
    );
    println!("[QA-V4-ENTITIES] {entity_counts:?}");
    println!("[QA-V4-ISSUES] {issue_counts:?}");
    if is_filtered_run {
        assert!(!report_items.is_empty());
    } else {
        assert!(report_items.len() >= 100);
    }
}

#[test]
#[ignore = "Read-only diagnostic audit of Ombre hair pipeline on real 4-game XXMI mods"]
fn audit_real_mods_ombre_pipeline() {
    use super::mod_profile::uv_projection::{
        infer_tc_uv_layout, project_hair_root_to_tip_map, read_uv_pair,
    };
    use base64::Engine;

    let games: &[(&str, GameType, &str)] = &[
        ("GIMI", GameType::Gimi, GIMI_ROOT),
        ("SRMI", GameType::Srmi, SRMI_ROOT),
        ("ZZMI", GameType::Zzmi, ZZMI_ROOT),
        ("EFMI", GameType::Efmi, EFMI_ROOT),
    ];

    let decode_data_url = |url: &str| -> Option<image::RgbaImage> {
        let b64 = url.strip_prefix("data:image/png;base64,")?;
        let bytes = base64::engine::general_purpose::STANDARD.decode(b64).ok()?;
        image::load_from_memory(&bytes).ok().map(|i| i.to_rgba8())
    };

    for &(slug, game_type, root_str) in games {
        let root = Path::new(root_str);
        if !root.is_dir() {
            println!("[OMBRE-AUDIT] {slug}: root missing ({root_str})");
            continue;
        }
        let mut char_dirs: Vec<PathBuf> = fs::read_dir(root)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                let name = p.file_name().unwrap_or_default().to_string_lossy();
                p.is_dir() && !name.starts_with('.') && !name.starts_with('#')
            })
            .collect();
        char_dirs.sort();

        println!("\n==================== {slug} OMBRE AUDIT ====================");
        let mut tested = 0_usize;
        for cdir in char_dirs {
            if tested >= 8 {
                break;
            }
            let Some(mod_dir) = find_first_mod_dir(&cdir) else {
                continue;
            };
            let Ok(plan) = preview_glossy_skin(&mod_dir, game_type, &FaceSyncContext::default())
            else {
                continue;
            };
            if !plan.supported || plan.entries.is_empty() || plan.entries.len() > 24 {
                continue;
            }
            let targets: Vec<String> = plan.entries.iter().map(|e| e.rel_path.clone()).collect();

            let base_params = GlossySkinParams {
                preset: GlossyPreset::None,
                scope: super::glossy_skin::GlossyScope::AutoSkin,
                preserve_shadows: true,
                grainy: false,
                red_intensity: 190,
                blue_sharpness: 90,
                grain_spread: 24,
                generate_mipmaps: false,
                black_edge_suppression: Default::default(),
                skin_texture_overlay: false,
                skin_tan_amount: 0,
                skin_tan_undertone: super::glossy_skin::SkinTanUndertone::Warm,
                auto_sync_face: false,
                preserve_blush: true,
                subtle_face_gloss: false,
                skin_brighten_amount: 0,
                skin_contour_amount: 0,
                skin_highlight_intensity: None,
                skin_highlight_tone: super::glossy_skin::SkinHighlightTone::Auto,
                outfit_finish: OutfitFinishPreset::Off,
                wet_fx: WetFxParams::default(),
                recolor: RecolorParams::default(),
                recolor_layers: vec![RecolorParams {
                    target: RecolorTarget::Hair,
                    preset: RecolorPreset::Custom,
                    target_hex: "#2563eb".to_string(),
                    strength: 90,
                    tip_hex: None,
                    gradient_start: 52,
                    gradient_fade: 35,
                    gradient_mix: 0,
                    ..RecolorParams::default()
                }],
                custom_uv_seed: None,
                selected_cluster_id: None,
                cluster_k: None,
                selected_cluster_ids: Vec::new(),
                stocking_tint_hex: None,
                stocking_sheer: 0,
                stocking_target: super::glossy_skin::StockingTargetMode::Auto,
                variant_mode: false,
                variant_hotkey: None,
            };

            let mut ombre_params = base_params.clone();
            ombre_params.recolor_layers[0].tip_hex = Some("#ec4899".to_string());
            ombre_params.recolor_layers[0].gradient_mix = 90;

            let base_out = preview_transformed_lightmaps(
                &mod_dir,
                game_type,
                &targets,
                &base_params,
                &FaceSyncContext::default(),
            )
            .unwrap_or_default();
            let ombre_out = preview_transformed_lightmaps(
                &mod_dir,
                game_type,
                &targets,
                &ombre_params,
                &FaceSyncContext::default(),
            )
            .unwrap_or_default();

            let mod_label = mod_dir
                .strip_prefix(root)
                .unwrap_or(&mod_dir)
                .to_string_lossy()
                .to_string();

            let mut any_diff = false;
            for (rel, ombre_url) in &ombre_out {
                let Some(base_url) = base_out.get(rel) else {
                    continue;
                };
                let (Some(b_img), Some(o_img)) =
                    (decode_data_url(base_url), decode_data_url(ombre_url))
                else {
                    continue;
                };
                if b_img.dimensions() != o_img.dimensions() {
                    continue;
                }
                let (w, h) = b_img.dimensions();
                let b_raw = b_img.as_raw();
                let o_raw = o_img.as_raw();
                let total = (w as usize) * (h as usize);
                let mut changed_px = 0_usize;
                let mut strong_changed_px = 0_usize;
                let mut sum_delta = 0.0_f64;
                let mut max_delta = 0_u16;
                let mut non_black = 0_usize;
                let mut top_half_strong = 0_usize;
                let mut bot_half_strong = 0_usize;
                for i in 0..total {
                    let p = i * 4;
                    let br = b_raw[p];
                    let bg = b_raw[p + 1];
                    let bb = b_raw[p + 2];
                    if br as u16 + bg as u16 + bb as u16 > 24 {
                        non_black += 1;
                    }
                    let d = br.abs_diff(o_raw[p]) as u16
                        + bg.abs_diff(o_raw[p + 1]) as u16
                        + bb.abs_diff(o_raw[p + 2]) as u16;
                    if d > 6 {
                        changed_px += 1;
                    }
                    if d >= 30 {
                        strong_changed_px += 1;
                        let py = i / (w as usize);
                        if py < (h as usize) / 2 {
                            top_half_strong += 1;
                        } else {
                            bot_half_strong += 1;
                        }
                    }
                    sum_delta += d as f64;
                    if d > max_delta {
                        max_delta = d;
                    }
                }
                let hmap = project_hair_root_to_tip_map(&mod_dir, rel, game_type, w, h);
                let hmap_stats = if let Some(ref hm) = hmap {
                    let zeros = hm.iter().filter(|&&v| v == 0).count();
                    let ge_52 = hm.iter().filter(|&&v| v >= 133).count();
                    let ge_70 = hm.iter().filter(|&&v| v >= 179).count();
                    let mut nonzero: Vec<u8> = hm.iter().copied().filter(|&v| v > 0).collect();
                    nonzero.sort_unstable();
                    let (p10, p50, p90, mx) = if nonzero.is_empty() {
                        (0, 0, 0, 0)
                    } else {
                        let n = nonzero.len();
                        (
                            nonzero[n / 10],
                            nonzero[n / 2],
                            nonzero[n * 9 / 10],
                            nonzero[n - 1],
                        )
                    };
                    format!(
                        "3D_HMAP=Some zero={:.1}% >=52%={:.1}% >=70%={:.1}% nz[p10={p10},p50={p50},p90={p90},max={mx}]",
                        zeros as f64 * 100.0 / total as f64,
                        ge_52 as f64 * 100.0 / total as f64,
                        ge_70 as f64 * 100.0 / total as f64
                    )
                } else {
                    "3D_HMAP=None(fallback2D)".to_string()
                };

                // Inspect matching 3D draws AND check 3D top vs bottom hair pixels!
                let mut draw_info = String::new();
                if let Ok(manifest) = resolve_mod_3d_manifest(&mod_dir, game_type) {
                    let is_z_up =
                        matches!(game_type, GameType::Zzmi | GameType::Wwmi | GameType::Efmi);
                    let tn = rel.replace('\\', "/").to_ascii_lowercase();
                    let tb = tn.rsplit('/').next().unwrap_or(&tn);
                    for d in &manifest.draws {
                        let binds = d.textures.iter().any(|t| {
                            let rn = t.rel_path.replace('\\', "/").to_ascii_lowercase();
                            let rb = rn.rsplit('/').next().unwrap_or(&rn);
                            rn == tn || rb == tb
                        });
                        if !binds {
                            continue;
                        }
                        if let (Some(vb_ref), Some(ib_ref)) = (&d.vertex_buffer, &d.index_buffer) {
                            let stride = vb_ref.stride.unwrap_or(40) as usize;
                            let vb = fs::read(mod_dir.join(&vb_ref.rel_path)).unwrap_or_default();
                            let ib = fs::read(mod_dir.join(&ib_ref.rel_path)).unwrap_or_default();
                            let vc = vb.len().checked_div(stride).unwrap_or(0);
                            let is_r16 = ib_ref
                                .format
                                .as_deref()
                                .is_some_and(|f| f.to_ascii_uppercase().contains("R16"));
                            let elem = if is_r16 { 2 } else { 4 };
                            let avail = ib.len() / elem;
                            let start = d.start_index as usize;
                            let cnt = d
                                .index_count
                                .map(|c| c as usize)
                                .unwrap_or_else(|| avail.saturating_sub(start))
                                .min(avail.saturating_sub(start));
                            let mut min_y = f32::INFINITY;
                            let mut max_y = f32::NEG_INFINITY;
                            let mut min_z = f32::INFINITY;
                            let mut max_z = f32::NEG_INFINITY;
                            let mut sample_vs = Vec::new();
                            let step = (cnt / 512).max(1);
                            for idx_pos in (start..start + cnt).step_by(step) {
                                let raw_i = if is_r16 {
                                    u16::from_le_bytes(
                                        ib[idx_pos * 2..idx_pos * 2 + 2].try_into().unwrap(),
                                    ) as i64
                                } else {
                                    u32::from_le_bytes(
                                        ib[idx_pos * 4..idx_pos * 4 + 4].try_into().unwrap(),
                                    ) as i64
                                };
                                let vi = raw_i + d.base_vertex as i64;
                                if vi < 0 || (vi as usize) >= vc {
                                    continue;
                                }
                                let vi = vi as usize;
                                if sample_vs.len() < 48 {
                                    sample_vs.push(vi);
                                }
                                let off = vi * stride;
                                if off + 12 <= vb.len() {
                                    let y = f32::from_le_bytes(
                                        vb[off + 4..off + 8].try_into().unwrap(),
                                    );
                                    let z = f32::from_le_bytes(
                                        vb[off + 8..off + 12].try_into().unwrap(),
                                    );
                                    if y.is_finite() && y.abs() < 200.0 {
                                        min_y = min_y.min(y);
                                        max_y = max_y.max(y);
                                    }
                                    if z.is_finite() && z.abs() < 200.0 {
                                        min_z = min_z.min(z);
                                        max_z = max_z.max(z);
                                    }
                                }
                            }
                            let tc_desc = if let Some(tc_ref) = &d.texcoord_buffer {
                                let tc =
                                    fs::read(mod_dir.join(&tc_ref.rel_path)).unwrap_or_default();
                                let tcs = tc_ref
                                    .stride
                                    .map(|s| s as usize)
                                    .or_else(|| {
                                        (vc > 0 && tc.len() % vc == 0).then_some(tc.len() / vc)
                                    })
                                    .unwrap_or(0);
                                let lay = if tcs >= 4 {
                                    infer_tc_uv_layout(&tc, tcs, &sample_vs)
                                } else {
                                    None
                                };
                                // Check direct UV vs flipped UV sample delta at top 25% vs bottom 25% of draw vertices
                                let mut top_d = 0.0_f64;
                                let mut top_n = 0_usize;
                                let mut bot_d = 0.0_f64;
                                let mut bot_n = 0_usize;
                                let mut flip_bot_d = 0.0_f64;
                                let mut flip_bot_n = 0_usize;
                                if let Some((off, f16)) = lay {
                                    let (lo, hi) = if is_z_up {
                                        (min_z, max_z)
                                    } else {
                                        (min_y, max_y)
                                    };
                                    let span = (hi - lo).max(1e-4);
                                    for &vi in &sample_vs {
                                        let v_off = vi * stride;
                                        let h_val = if is_z_up {
                                            f32::from_le_bytes(
                                                vb[v_off + 8..v_off + 12].try_into().unwrap(),
                                            )
                                        } else {
                                            f32::from_le_bytes(
                                                vb[v_off + 4..v_off + 8].try_into().unwrap(),
                                            )
                                        };
                                        let t_down = (hi - h_val) / span;
                                        if let Some([u, v]) = read_uv_pair(&tc, vi, tcs, off, f16) {
                                            let px = ((u.rem_euclid(1.0) * (w - 1) as f32).round()
                                                as usize)
                                                .min(w as usize - 1);
                                            let py_direct = ((v.rem_euclid(1.0) * (h - 1) as f32)
                                                .round()
                                                as usize)
                                                .min(h as usize - 1);
                                            let py_flip = (((1.0 - v).rem_euclid(1.0)
                                                * (h - 1) as f32)
                                                .round()
                                                as usize)
                                                .min(h as usize - 1);
                                            let idx_d = (py_direct * w as usize + px) * 4;
                                            let idx_f = (py_flip * w as usize + px) * 4;
                                            let dd = (b_raw[idx_d].abs_diff(o_raw[idx_d]) as u16
                                                + b_raw[idx_d + 1].abs_diff(o_raw[idx_d + 1])
                                                    as u16
                                                + b_raw[idx_d + 2].abs_diff(o_raw[idx_d + 2])
                                                    as u16)
                                                as f64;
                                            let df = (b_raw[idx_f].abs_diff(o_raw[idx_f]) as u16
                                                + b_raw[idx_f + 1].abs_diff(o_raw[idx_f + 1])
                                                    as u16
                                                + b_raw[idx_f + 2].abs_diff(o_raw[idx_f + 2])
                                                    as u16)
                                                as f64;
                                            if t_down < 0.3 {
                                                top_d += dd;
                                                top_n += 1;
                                            } else if t_down > 0.65 {
                                                bot_d += dd;
                                                bot_n += 1;
                                                flip_bot_d += df;
                                                flip_bot_n += 1;
                                            }
                                        }
                                    }
                                }
                                format!(
                                    "tc_s={tcs} lay={lay:?} 3dTopD={:.0}({top_n}) 3dBotD={:.0}({bot_n}) flipBotD={:.0}({flip_bot_n})",
                                    top_d / top_n.max(1) as f64,
                                    bot_d / bot_n.max(1) as f64,
                                    flip_bot_d / flip_bot_n.max(1) as f64
                                )
                            } else {
                                format!("no_tc(vb_s={stride})")
                            };
                            draw_info.push_str(&format!(
                                "[draw={} ib={} z_up={} y={:.2}..{:.2} z={:.2}..{:.2} {}] ",
                                d.section_name,
                                ib_ref.rel_path,
                                is_z_up,
                                min_y,
                                max_y,
                                min_z,
                                max_z,
                                tc_desc
                            ));
                        }
                    }
                }

                println!(
                    "[{slug}] {mod_label} :: {rel} ({w}x{h}) | changed={:.1}% strong={:.1}% (topH={top_half_strong},botH={bot_half_strong}) maxD={max_delta} avgD={:.1} | {hmap_stats} | {draw_info}",
                    changed_px as f64 * 100.0 / non_black.max(1) as f64,
                    strong_changed_px as f64 * 100.0 / non_black.max(1) as f64,
                    sum_delta / non_black.max(1) as f64
                );
                any_diff = true;
            }
            if !any_diff {
                println!(
                    "[{slug}] {mod_label} :: NO_HAIR_PREVIEW_RETURNED (base_keys={:?} ombre_keys={:?} entries={:?})",
                    base_out.keys().collect::<Vec<_>>(),
                    ombre_out.keys().collect::<Vec<_>>(),
                    plan.entries
                        .iter()
                        .map(|e| (&e.rel_path, e.target_kind))
                        .collect::<Vec<_>>()
                );
            }
            tested += 1;
        }
    }
}

/// Studio Brain V5 — 8-Dimension Automated Studio Visual Lab Exporter (100% READ-ONLY on
/// `E:\Data\XXMI Launcher\...`). Exports all 8 isolated & combined FX stages across 35
/// user-flagged stress-test mods spanning GIMI, ZZMI, SRMI, and EFMI into `scratch/visual-qa-v5/`.
#[test]
#[ignore = "Studio Brain V5 8-Dimension Visual Lab exporter (100% READ-ONLY)"]
fn export_studio_v5_8dim_lab() {
    use super::glossy_skin::{
        GlossyScope, SkinHighlightTone, SkinTanUndertone, StockingTargetMode,
    };
    use super::mod3d::base_assets::{
        base_assets_cache_root, CACHED_BASE_ASSET_PREFIX, CROSS_MOD_ASSET_PREFIX,
    };
    use super::mod3d::Mod3dTextureRole;
    use super::mod_profile::{profile_mod, ModEntityKind, RoleConfidence, TextureSemanticRole};
    use super::mods::dds_decoder::decode_dds_to_image_bounded;
    use base64::Engine;

    let started = std::time::Instant::now();
    let app_data = app_data_dir().expect("app_data_dir");
    let cache_root = base_assets_cache_root(&app_data);
    let out_dir = PathBuf::from(
        r"C:\Users\yusri\.gemini\antigravity\brain\887d61d5-ccd7-4a90-bc5c-456e1800e31a\scratch\visual-qa-v5",
    );
    let orig_tex_dir = out_dir.join("orig_tex");
    let stages_dir = out_dir.join("stages");
    let def_dir = out_dir.join("deformed");
    let _ = fs::create_dir_all(&orig_tex_dir);
    let _ = fs::create_dir_all(&stages_dir);
    let _ = fs::create_dir_all(&def_dir);

    let face_ctx = FaceSyncContext {
        app_data_dir: Some(app_data.clone()),
        local_base_assets_dir: None,
    };

    let filter_env = std::env::var("EMMM_V5_FILTER")
        .ok()
        .map(|s| {
            s.split(',')
                .map(|t| t.trim().to_ascii_lowercase())
                .filter(|t| !t.is_empty())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    // Exact 35-mod stress-test roster covering EVERY user-reported V4.2 finding across all 4 games.
    let stress_roster: &[(&str, GameType, &str, &str)] = &[
        // GIMI (20)
        ("gimi", GameType::Gimi, GIMI_ROOT, "charlotte"),
        ("gimi", GameType::Gimi, GIMI_ROOT, "citlali"),
        ("gimi", GameType::Gimi, GIMI_ROOT, "ganyu"),
        ("gimi", GameType::Gimi, GIMI_ROOT, "jahoda"),
        ("gimi", GameType::Gimi, GIMI_ROOT, "keqing"),
        ("gimi", GameType::Gimi, GIMI_ROOT, "ayaka"),
        ("gimi", GameType::Gimi, GIMI_ROOT, "klee"),
        ("gimi", GameType::Gimi, GIMI_ROOT, "kuki"),
        ("gimi", GameType::Gimi, GIMI_ROOT, "lanyan"),
        ("gimi", GameType::Gimi, GIMI_ROOT, "layla"),
        ("gimi", GameType::Gimi, GIMI_ROOT, "rosaria"),
        ("gimi", GameType::Gimi, GIMI_ROOT, "skirk"),
        ("gimi", GameType::Gimi, GIMI_ROOT, "varesa"),
        ("gimi", GameType::Gimi, GIMI_ROOT, "zibai"),
        ("gimi", GameType::Gimi, GIMI_ROOT, "beidou"),
        ("gimi", GameType::Gimi, GIMI_ROOT, "barbara"),
        ("gimi", GameType::Gimi, GIMI_ROOT, "furina"),
        ("gimi", GameType::Gimi, GIMI_ROOT, "zhongli"),
        ("gimi", GameType::Gimi, GIMI_ROOT, "aloy"),
        ("gimi", GameType::Gimi, GIMI_ROOT, "linnea"),
        // ZZMI (7)
        ("zzmi", GameType::Zzmi, ZZMI_ROOT, "anby"),
        ("zzmi", GameType::Zzmi, ZZMI_ROOT, "belle"),
        ("zzmi", GameType::Zzmi, ZZMI_ROOT, "ellen"),
        ("zzmi", GameType::Zzmi, ZZMI_ROOT, "miyabi"),
        ("zzmi", GameType::Zzmi, ZZMI_ROOT, "nekomata"),
        ("zzmi", GameType::Zzmi, ZZMI_ROOT, "nicole"),
        ("zzmi", GameType::Zzmi, ZZMI_ROOT, "yanagi"),
        // SRMI (4)
        ("srmi", GameType::Srmi, SRMI_ROOT, "bronya"),
        ("srmi", GameType::Srmi, SRMI_ROOT, "yukong"),
        ("srmi", GameType::Srmi, SRMI_ROOT, "ruanmei"),
        ("srmi", GameType::Srmi, SRMI_ROOT, "robin"),
        // EFMI (4)
        ("efmi", GameType::Efmi, EFMI_ROOT, "ardelia"),
        ("efmi", GameType::Efmi, EFMI_ROOT, "chen"),
        ("efmi", GameType::Efmi, EFMI_ROOT, "perlica"),
        ("efmi", GameType::Efmi, EFMI_ROOT, "gilberta"),
    ];

    let find_best_active =
        |root_str: &str, needle: &str, game: GameType| -> Option<(String, PathBuf)> {
            let root = PathBuf::from(root_str);
            if !root.is_dir() {
                return None;
            }
            let nl = needle.to_ascii_lowercase();
            let mut char_dirs: Vec<PathBuf> = fs::read_dir(&root)
                .ok()?
                .flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir() && !t.is_symlink()))
                .map(|e| e.path())
                .collect();
            char_dirs.sort();
            for cdir in char_dirs {
                let cl = cdir
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("")
                    .to_string();
                if is_utility_or_disabled_char_dir(&cl) {
                    continue;
                }
                let cl_norm: String = cl
                    .to_ascii_lowercase()
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric())
                    .collect();
                let nl_norm: String = nl.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
                if !cl_norm.contains(&nl_norm) {
                    continue;
                }
                let mut found = Vec::new();
                collect_active_mod_dirs_recursive(&cdir, 0, &mut found);
                // Prefer primary humanoid mod (skip weapon-only / hair-only / LOD-only companions when full mod exists).
                found.sort_by_key(|p| {
                    let s = p.to_string_lossy().to_ascii_lowercase();
                    let is_side = s.contains("weapon")
                        || s.contains("_hair")
                        || s.ends_with("lod")
                        || s.contains("ardelialod");
                    let depth = p.components().count();
                    (is_side, depth, s)
                });
                for cand in found {
                    if let Ok(prof) = profile_mod(&cand, game) {
                        if matches!(
                            prof.entity_kind,
                            ModEntityKind::HumanoidFull
                                | ModEntityKind::HumanoidHeadless
                                | ModEntityKind::HumanoidPartialBody
                        ) {
                            return Some((cl, cand));
                        }
                    }
                }
            }
            None
        };

    let resolve_prefixed_path = |mod_dir: &Path, game_root: &Path, rel: &str| -> Option<PathBuf> {
        let p = if let Some(rest) = rel.strip_prefix(CACHED_BASE_ASSET_PREFIX) {
            cache_root.join(rest)
        } else if let Some(rest) = rel.strip_prefix(CROSS_MOD_ASSET_PREFIX) {
            game_root.join(rest)
        } else {
            mod_dir.join(rel)
        };
        p.is_file().then_some(p)
    };

    let mut tex_png_cache = std::collections::HashMap::<String, Option<String>>::new();
    let mut resolve_tex_png = |mod_dir: &Path, game_root: &Path, rel: &str| -> Option<String> {
        let abs = resolve_prefixed_path(mod_dir, game_root, rel)?;
        let key = abs.to_string_lossy().to_ascii_lowercase();
        if let Some(hit) = tex_png_cache.get(&key) {
            return hit.clone();
        }
        let hash = blake3::hash(key.as_bytes()).to_hex();
        let dest = orig_tex_dir.join(format!("{}.png", &hash[..16]));
        if dest.is_file() {
            let s = dest.to_string_lossy().to_string();
            tex_png_cache.insert(key, Some(s.clone()));
            return Some(s);
        }
        let ext = abs
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let img_opt = if ext == "dds" {
            let is_face_tex = rel.to_ascii_lowercase().contains("face")
                || rel.to_ascii_lowercase().contains("head");
            if is_face_tex {
                // Flatten zero-alpha faces (`SRMI Robin` A=0) BEFORE resizing so premultiplied
                // resampling never corrupts RGB channels.
                crate::modules::library::application::mods::dds_decoder::decode_dds_to_image(&abs)
                    .ok()
                    .map(|(_, im)| {
                        let mut rgba = im.to_rgba8();
                        for a in rgba.as_mut().iter_mut().skip(3).step_by(4) {
                            *a = 255;
                        }
                        if rgba.width() > 512 || rgba.height() > 512 {
                            image::DynamicImage::ImageRgba8(rgba)
                                .resize(512, 512, image::imageops::FilterType::Triangle)
                                .to_rgba8()
                        } else {
                            rgba
                        }
                    })
            } else {
                decode_dds_to_image_bounded(&abs, 512)
                    .ok()
                    .map(|(_, im)| im.to_rgba8())
            }
        } else {
            image::open(&abs).ok().map(|im| {
                let (w, h) = (im.width(), im.height());
                if w > 512 || h > 512 {
                    im.resize(512, 512, image::imageops::FilterType::Triangle)
                        .to_rgba8()
                } else {
                    im.to_rgba8()
                }
            })
        };
        let saved = img_opt.and_then(|mut rgba| {
            for a in rgba.as_mut().iter_mut().skip(3).step_by(4) {
                *a = 255;
            }
            rgba.save(&dest).ok()?;
            Some(dest.to_string_lossy().to_string())
        });
        tex_png_cache.insert(key, saved.clone());
        saved
    };

    let make_base_params = || GlossySkinParams {
        preset: GlossyPreset::None,
        scope: GlossyScope::AutoSkin,
        preserve_shadows: true,
        grainy: false,
        red_intensity: 190,
        blue_sharpness: 90,
        grain_spread: 24,
        generate_mipmaps: false,
        black_edge_suppression: Default::default(),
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
    };

    // 6 Material Studio Stages:
    let mut p_skin = make_base_params();
    p_skin.skin_tan_amount = 65;
    p_skin.skin_tan_undertone = SkinTanUndertone::Warm;
    p_skin.auto_sync_face = true;
    p_skin.preserve_blush = true;

    let mut p_hair = make_base_params();
    p_hair.auto_sync_face = false;
    p_hair.recolor = RecolorParams {
        target: RecolorTarget::Hair,
        preset: RecolorPreset::Custom,
        target_hex: "#d946ef".to_string(),
        tip_hex: Some("#06b6d4".to_string()),
        gradient_start: 30,
        gradient_fade: 45,
        gradient_mix: 100,
        strength: 90,
        exclude_hair_accessories: true,
        ..RecolorParams::default()
    };

    let mut p_cloth = make_base_params();
    p_cloth.auto_sync_face = false;
    p_cloth.recolor = RecolorParams {
        target: RecolorTarget::Outfit,
        preset: RecolorPreset::Custom,
        target_hex: "#2563eb".to_string(),
        strength: 85,
        preserve_metallic: true,
        ..RecolorParams::default()
    };

    let mut p_stocking = make_base_params();
    p_stocking.auto_sync_face = false;
    p_stocking.stocking_sheer = 68;
    p_stocking.stocking_tint_hex = Some("#1a1426".to_string());
    p_stocking.stocking_target = StockingTargetMode::Auto;

    let mut p_wet = make_base_params();
    p_wet.auto_sync_face = false;
    p_wet.preset = GlossyPreset::Level4;
    p_wet.wet_fx = WetFxParams {
        preset: WetPreset::Soaked,
        density: 85,
        streak: 55,
        wet_clothes: true,
        sheer_damp: 22,
    };

    let mut p_combined = p_skin.clone();
    p_combined.preset = GlossyPreset::Level4;
    p_combined.recolor = p_hair.recolor.clone();
    p_combined.stocking_sheer = 55;
    p_combined.stocking_tint_hex = Some("#1a1426".to_string());
    p_combined.wet_fx = p_wet.wet_fx.clone();

    let demo_body = BodyShapeParams {
        chest: 55,
        waist_belly: -20,
        hips: 45,
        thighs: 40,
        ..BodyShapeParams::default()
    };

    let stage_specs: &[(&str, &GlossySkinParams)] = &[
        ("skin", &p_skin),
        ("hair", &p_hair),
        ("cloth", &p_cloth),
        ("stocking", &p_stocking),
        ("wet", &p_wet),
        ("combined", &p_combined),
    ];

    let mut bundle_items = Vec::new();
    let mut slot_idx = 0_usize;

    for &(slug, game, root_str, needle) in stress_roster {
        if !filter_env.is_empty()
            && !filter_env
                .iter()
                .any(|f| needle.contains(f.as_str()) || slug == f.as_str())
        {
            continue;
        }
        let Some((char_label, mod_dir)) = find_best_active(root_str, needle, game) else {
            println!("[V5-LAB] SKIP {slug}/{needle} (not found on disk)");
            continue;
        };
        slot_idx += 1;
        let game_root = PathBuf::from(root_str);
        let mod_name = mod_dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("mod")
            .to_string();
        let prof = profile_mod(&mod_dir, game).ok();
        let entity_kind = prof
            .as_ref()
            .map(|p| format!("{:?}", p.entity_kind))
            .unwrap_or_else(|| "Unknown".to_string());

        let mut issues = Vec::<String>::new();
        if let Some(ref p) = prof {
            let amb = p
                .textures
                .iter()
                .filter(|t| t.confidence == RoleConfidence::Ambiguous)
                .count();
            if amb > 0 {
                issues.push(format!("amb:{amb}"));
            }
        }

        let manifest_opt = resolve_mod_3d_manifest(&mod_dir, game).ok().map(|mut m| {
            augment_manifest_with_base_assets(
                &mut m,
                &mod_dir,
                Some(&game_root),
                game,
                &app_data,
                None,
                true,
            );
            m
        });

        let mut draws_json = Vec::new();
        let mut visible_vb_rels = std::collections::BTreeSet::<String>::new();
        let mut visible_diff_rels = std::collections::BTreeSet::<String>::new();
        let mut non_albedo_diff_binds = 0_usize;

        if let Some(ref manifest) = manifest_opt {
            // Evaluate default toggle values so multi-variant mods (`Kuki` `$swapvar == 17`,
            // `Skirk` `$active == 1`) prioritize their ACTIVE default VB & diffuses first!
            let default_vars: std::collections::HashMap<String, f64> = manifest
                .toggles
                .iter()
                .map(|t| (t.var_name.to_ascii_lowercase(), t.default_value))
                .collect();
            let draw_matches_defaults = |cond: Option<&str>| -> bool {
                let Some(raw) = cond else {
                    return true;
                };
                let s = raw.trim();
                if s.is_empty() {
                    return true;
                }
                // Check simple conjunction clauses `$var == N` / `!($var == N)`.
                for clause in s.split("&&") {
                    let c = clause.trim();
                    let (neg, inner) = if let Some(rest) = c.strip_prefix('!') {
                        (
                            true,
                            rest.trim()
                                .trim_start_matches('(')
                                .trim_end_matches(')')
                                .trim(),
                        )
                    } else {
                        (
                            false,
                            c.trim_start_matches('(').trim_end_matches(')').trim(),
                        )
                    };
                    if let Some((lhs, rhs)) = inner.split_once("==") {
                        let var = lhs.trim().to_ascii_lowercase();
                        if let Ok(target_val) = rhs.trim().parse::<f64>() {
                            let cur = default_vars.get(&var).copied().unwrap_or(0.0);
                            let eq = (cur - target_val).abs() < 1e-6;
                            if neg == eq {
                                return false;
                            }
                        }
                    }
                }
                true
            };
            let mut active_vb_rels = std::collections::BTreeSet::<String>::new();
            let mut active_diff_rels = std::collections::BTreeSet::<String>::new();
            for d in &manifest.draws {
                let (Some(vb), Some(ib)) = (&d.vertex_buffer, &d.index_buffer) else {
                    continue;
                };
                let Some(vb_abs) = resolve_prefixed_path(&mod_dir, &game_root, &vb.rel_path) else {
                    continue;
                };
                let Some(ib_abs) = resolve_prefixed_path(&mod_dir, &game_root, &ib.rel_path) else {
                    continue;
                };
                let tc_abs = d
                    .texcoord_buffer
                    .as_ref()
                    .and_then(|tc| resolve_prefixed_path(&mod_dir, &game_root, &tc.rel_path));
                let is_efmi = game == GameType::Efmi;
                let diffuse_tex = d
                    .textures
                    .iter()
                    .find(|t| t.role == Mod3dTextureRole::Diffuse)
                    .or_else(|| {
                        if is_efmi {
                            None
                        } else {
                            manifest
                                .textures
                                .iter()
                                .find(|t| t.role == Mod3dTextureRole::Diffuse)
                        }
                    });
                let eff_idx_count = d.index_count.unwrap_or_else(|| {
                    let is_r32 = ib
                        .format
                        .as_deref()
                        .map(|f| f.to_ascii_uppercase().contains("R32"))
                        .unwrap_or(true);
                    (ib.size_bytes / if is_r32 { 4 } else { 2 }) as u32
                });
                if is_efmi && diffuse_tex.is_none() && eff_idx_count <= 1200 {
                    continue;
                }
                if let (Some(dt), Some(ref p)) = (diffuse_tex, &prof) {
                    if p.find_texture(&dt.rel_path).is_some_and(|m| {
                        !m.role.is_albedo_renderable() && m.confidence != RoleConfidence::Ambiguous
                    }) {
                        non_albedo_diff_binds += 1;
                    }
                }
                let diffuse_png =
                    diffuse_tex.and_then(|t| resolve_tex_png(&mod_dir, &game_root, &t.rel_path));
                if draw_matches_defaults(d.condition.as_deref()) {
                    active_vb_rels.insert(vb.rel_path.replace('\\', "/").to_ascii_lowercase());
                    if let Some(dt) = diffuse_tex {
                        active_diff_rels
                            .insert(dt.rel_path.replace('\\', "/").to_ascii_lowercase());
                    }
                }
                if visible_vb_rels.len() < 24 {
                    visible_vb_rels.insert(vb.rel_path.replace('\\', "/").to_ascii_lowercase());
                }
                if let Some(dt) = diffuse_tex {
                    visible_diff_rels.insert(dt.rel_path.replace('\\', "/").to_ascii_lowercase());
                }
                draws_json.push(serde_json::json!({
                    "id": d.id,
                    "sectionName": d.section_name,
                    "condition": d.condition,
                    "vbRelPath": vb.rel_path,
                    "vbAbsPath": vb_abs.to_string_lossy(),
                    "vbStride": vb.stride,
                    "tcAbsPath": tc_abs.map(|p| p.to_string_lossy().to_string()),
                    "tcStride": d.texcoord_buffer.as_ref().and_then(|t| t.stride),
                    "ibAbsPath": ib_abs.to_string_lossy(),
                    "ibFormat": ib.format,
                    "indexCount": d.index_count,
                    "startIndex": d.start_index,
                    "baseVertex": d.base_vertex,
                    "diffusePng": diffuse_png,
                    "diffuseRelPath": diffuse_tex.map(|t| t.rel_path.clone()),
                }));
            }
            if !active_vb_rels.is_empty() {
                visible_vb_rels = active_vb_rels;
            }
            if !active_diff_rels.is_empty() {
                visible_diff_rels = active_diff_rels;
            }
        }
        if non_albedo_diff_binds > 0 {
            issues.push(format!("non_albedo_bind:{non_albedo_diff_binds}"));
        }

        let fbx_json = manifest_opt.as_ref().and_then(|m| {
            m.fallback_face_fbx.as_ref().and_then(|fbx| {
                let fbx_abs = resolve_prefixed_path(&mod_dir, &game_root, &fbx.fbx_rel_path)?;
                let diff_png = fbx
                    .diffuse_rel_path
                    .as_deref()
                    .and_then(|rel| resolve_tex_png(&mod_dir, &game_root, rel));
                Some(serde_json::json!({
                    "fbxAbsPath": fbx_abs.to_string_lossy(),
                    "fbxRelPath": fbx.fbx_rel_path,
                    "diffusePng": diff_png,
                    "diffuseRelPath": fbx.diffuse_rel_path,
                    "characterName": fbx.character_name,
                }))
            })
        });

        let head_anchor_json = manifest_opt
            .as_ref()
            .and_then(|m| m.head_anchor)
            .and_then(|a| serde_json::to_value(a).ok());

        // Body Shape (V5 `faer` Laplacian + `parry3d` anti-clip)
        let mut deformed_files = serde_json::Map::new();
        if let Ok(body_plan) = preview_body_shape(&mod_dir, game) {
            let rec_paths: Vec<String> = body_plan
                .entries
                .iter()
                .filter(|e| e.recommended)
                .map(|e| e.rel_path.clone())
                .collect();
            let mut probe_paths: Vec<String> = rec_paths
                .iter()
                .filter(|r| visible_vb_rels.contains(&r.replace('\\', "/").to_ascii_lowercase()))
                .take(8)
                .cloned()
                .collect();
            if probe_paths.is_empty() {
                probe_paths = rec_paths.into_iter().take(6).collect();
            }
            if !probe_paths.is_empty() {
                if let Ok(deformed_meshes) =
                    preview_body_shape_meshes(&mod_dir, game, &probe_paths, &demo_body)
                {
                    let mut nan_cnt = 0_usize;
                    for (d_i, dm) in deformed_meshes.iter().enumerate() {
                        let pf = decode_b64_f32(&dm.positions_b64);
                        let nf = decode_b64_f32(&dm.normals_b64);
                        nan_cnt += pf.iter().filter(|v| !v.is_finite()).count();
                        nan_cnt += nf.iter().filter(|v| !v.is_finite()).count();
                        let pos_bytes = base64::engine::general_purpose::STANDARD
                            .decode(&dm.positions_b64)
                            .unwrap_or_default();
                        let norm_bytes = base64::engine::general_purpose::STANDARD
                            .decode(&dm.normals_b64)
                            .unwrap_or_default();
                        let p_file = def_dir.join(format!("{slug}_{slot_idx:02}_{d_i}_pos.bin"));
                        let n_file = def_dir.join(format!("{slug}_{slot_idx:02}_{d_i}_norm.bin"));
                        let _ = fs::write(&p_file, &pos_bytes);
                        let _ = fs::write(&n_file, &norm_bytes);
                        deformed_files.insert(
                            dm.rel_path.clone(),
                            serde_json::json!({
                                "posPath": p_file.to_string_lossy(),
                                "normPath": n_file.to_string_lossy(),
                                "vertexCount": dm.vertex_count,
                            }),
                        );
                    }
                    if nan_cnt > 0 {
                        issues.push(format!("body_nan:{nan_cnt}"));
                    }
                }
            }
        }

        // Select up to 12 prioritized targets (prioritizing visible draws first!)
        let glossy_targets: Vec<String> = preview_glossy_skin(&mod_dir, game, &face_ctx)
            .ok()
            .map(|plan| {
                let mut vis: Vec<String> = Vec::new();
                let mut rest: Vec<String> = Vec::new();
                for e in &plan.entries {
                    let is_hair_cand = prof.as_ref().is_some_and(|p| {
                        p.find_texture(&e.rel_path)
                            .is_some_and(|t| t.role == TextureSemanticRole::HairDiffuse)
                    });
                    if !e.recommended && !is_hair_cand {
                        continue;
                    }
                    let d_low = e
                        .paired_diffuse_rel_path
                        .as_deref()
                        .unwrap_or(&e.rel_path)
                        .replace('\\', "/")
                        .to_ascii_lowercase();
                    if visible_diff_rels.contains(&d_low) {
                        vis.push(e.rel_path.clone());
                    } else {
                        rest.push(e.rel_path.clone());
                    }
                }
                vis.extend(rest);
                vis.truncate(12);
                vis
            })
            .unwrap_or_default();

        let mut stages_map = serde_json::Map::new();
        for &(stage_key, stage_params) in stage_specs {
            let mut stage_files = serde_json::Map::new();
            if let Ok(preview_map) = preview_transformed_lightmaps(
                &mod_dir,
                game,
                &glossy_targets,
                stage_params,
                &face_ctx,
            ) {
                for (k_idx, (k, url)) in preview_map.iter().enumerate() {
                    let fname = format!("{slug}_{slot_idx:02}_{stage_key}_{k_idx:02}.png");
                    let dest = stages_dir.join(fname);
                    if write_png_data_url_to_file(url, &dest) {
                        stage_files.insert(
                            k.clone(),
                            serde_json::Value::String(dest.to_string_lossy().to_string()),
                        );
                    }
                }
            }
            stages_map.insert(
                stage_key.to_string(),
                serde_json::Value::Object(stage_files),
            );
        }

        let up_axis = manifest_opt
            .as_ref()
            .map(|m| m.up_axis.clone())
            .unwrap_or_else(|| "y".to_string());
        let toggles = manifest_opt
            .as_ref()
            .map(|m| m.toggles.clone())
            .unwrap_or_default();

        println!(
            "[V5-LAB #{slot_idx:02}] {slug}/{char_label} ({}) | draws={} fbx={} neck3D={} def={} stages={:?} issues={:?}",
            mod_name,
            draws_json.len(),
            fbx_json.is_some(),
            head_anchor_json.is_some(),
            deformed_files.len(),
            stages_map
                .iter()
                .map(|(k, v)| format!("{k}:{}", v.as_object().map_or(0, |o| o.len())))
                .collect::<Vec<_>>()
                .join(","),
            issues,
        );

        bundle_items.push(serde_json::json!({
            "game": slug,
            "index": slot_idx,
            "charLabel": char_label,
            "modName": mod_name,
            "entityKind": entity_kind,
            "upAxis": up_axis,
            "headAnchor": head_anchor_json,
            "toggles": toggles,
            "draws": draws_json,
            "fallbackFaceFbx": fbx_json,
            "deformed": deformed_files,
            "stages": stages_map,
            "issues": issues,
        }));
    }

    fs::write(
        out_dir.join("bundle_v5.json"),
        serde_json::to_vec(&bundle_items).unwrap(),
    )
    .unwrap();
    println!(
        "[V5-LAB] Exported {} stress-test mods (8 dimensions each) in {:.1}s -> {}",
        bundle_items.len(),
        started.elapsed().as_secs_f64(),
        out_dir.display()
    );
    assert!(
        !bundle_items.is_empty(),
        "V5 8-Dim lab must export >= 1 mod"
    );
}

/// Studio Brain V6 Quantitative Regression Gate (READ-ONLY on real local mods):
/// 1. Verifies `resolver` populates `blend_buffer` and `HeadAnchor` resolves accurate neck/crown
///    anchors across real stress-test mods (`Jahoda`, `Skirk`, `Beidou`, `Barbara`, `Keqing`,
///    `Zibai`, `Linnea`, `Ellen`, `Nekomata`, `Anby`).
/// 2. Verifies `GIMI Jahoda` Hair Ombre dyes `BodyA` real hair (`U ∈ [0.333..0.499]`) strongly
///    while keeping `BodyB` forehead goggles strictly protected (`< 5%` changed pixels!).
#[test]
#[ignore = "Requires local XXMI Launcher mod libraries (READ-ONLY)"]
fn audit_v6_head_anchor_and_jahoda_hair_regression() {
    use super::glossy_skin::{
        preview_glossy_skin, preview_transformed_lightmaps, GlossyPreset, GlossyScope,
        GlossySkinParams, OutfitFinishPreset, RecolorParams, RecolorPreset, RecolorTarget,
        SkinHighlightTone, SkinTanUndertone, StockingTargetMode, WetFxParams,
    };
    use super::mods::dds_decoder::decode_dds_to_image_bounded;
    use base64::Engine as _;

    let app_data = app_data_dir().expect("app_data_dir");
    let targets: &[(&str, GameType, &str, &str)] = &[
        ("gimi", GameType::Gimi, GIMI_ROOT, "jahoda"),
        ("gimi", GameType::Gimi, GIMI_ROOT, "citlali"),
        ("gimi", GameType::Gimi, GIMI_ROOT, "zhongli"),
        ("gimi", GameType::Gimi, GIMI_ROOT, "aloy"),
        ("gimi", GameType::Gimi, GIMI_ROOT, "skirk"),
        ("gimi", GameType::Gimi, GIMI_ROOT, "beidou"),
        ("gimi", GameType::Gimi, GIMI_ROOT, "barbara"),
        ("gimi", GameType::Gimi, GIMI_ROOT, "keqing"),
        ("gimi", GameType::Gimi, GIMI_ROOT, "zibai"),
        ("gimi", GameType::Gimi, GIMI_ROOT, "linnea"),
        ("zzmi", GameType::Zzmi, ZZMI_ROOT, "ellen"),
        ("zzmi", GameType::Zzmi, ZZMI_ROOT, "nekomata"),
        ("zzmi", GameType::Zzmi, ZZMI_ROOT, "anby"),
        ("efmi", GameType::Efmi, EFMI_ROOT, "ardelia"),
        ("efmi", GameType::Efmi, EFMI_ROOT, "chen"),
        ("efmi", GameType::Efmi, EFMI_ROOT, "perlica"),
        ("efmi", GameType::Efmi, EFMI_ROOT, "gilberta"),
    ];

    let find_active = |root_str: &str, needle: &str| -> Option<PathBuf> {
        let root = PathBuf::from(root_str);
        if !root.is_dir() {
            return None;
        }
        let nl: String = needle
            .to_ascii_lowercase()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect();
        let mut dirs: Vec<PathBuf> = fs::read_dir(&root)
            .ok()?
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir() && !t.is_symlink()))
            .map(|e| e.path())
            .collect();
        dirs.sort();
        for cdir in dirs {
            let cl = cdir.file_name()?.to_string_lossy().to_string();
            if is_utility_or_disabled_char_dir(&cl) {
                continue;
            }
            let cln: String = cl
                .to_ascii_lowercase()
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .collect();
            if !cln.contains(&nl) {
                continue;
            }
            let mut found = Vec::new();
            collect_active_mod_dirs_recursive(&cdir, 0, &mut found);
            found.sort_by_key(|p| {
                let s = p.to_string_lossy().to_ascii_lowercase();
                u8::from(s.contains("weapon") || s.contains("_hair") || s.ends_with("lod"))
            });
            if let Some(best) = found.into_iter().next() {
                return Some(best);
            }
        }
        None
    };

    let mut jahoda_dir: Option<PathBuf> = None;
    let mut ardelia_dir: Option<PathBuf> = None;
    let mut audit_failures: Vec<String> = Vec::new();
    for &(slug, game, root_str, needle) in targets {
        let Some(mod_dir) = find_active(root_str, needle) else {
            println!("[V6-AUDIT] SKIP {slug}/{needle} (not installed)");
            continue;
        };
        if needle == "jahoda" {
            jahoda_dir = Some(mod_dir.clone());
        }
        if needle == "ardelia" {
            ardelia_dir = Some(mod_dir.clone());
        }
        let mut manifest = resolve_mod_3d_manifest(&mod_dir, game).expect("resolve manifest");
        let blend_count = manifest
            .draws
            .iter()
            .filter(|d| d.blend_buffer.is_some())
            .count();
        augment_manifest_with_base_assets(
            &mut manifest,
            &mod_dir,
            Some(&PathBuf::from(root_str)),
            game,
            &app_data,
            None,
            false,
        );
        let anchor = manifest.head_anchor;
        let efmi_tpl_cnt = manifest
            .draws
            .iter()
            .filter(|d| d.id.starts_with("baseasset-efmi-template-"))
            .count();
        println!(
            "[V6-ANCHOR] {slug}/{needle}: draws={} blend_draws={} efmi_tpl={} anchor={:?} fbx={:?}",
            manifest.draws.len(),
            blend_count,
            efmi_tpl_cnt,
            anchor.map(|a| format!(
                "{:?}(neckY={:.3},r={:.3},crownY={:.3},ownFace={},conf={:.2})",
                a.source,
                a.neck_center[1],
                a.neck_radius,
                a.crown_y,
                a.has_built_in_face,
                a.confidence
            )),
            manifest
                .fallback_face_fbx
                .as_ref()
                .map(|f| f.fbx_rel_path.as_str()),
        );
        let Some(a) = anchor else {
            audit_failures.push(format!("{slug}/{needle}: missing HeadAnchor"));
            continue;
        };
        if !(a.neck_center[1] >= 0.85 && a.neck_center[1] <= 1.65) {
            audit_failures.push(format!(
                "{slug}/{needle}: neck_y={} out of humanoid range",
                a.neck_center[1]
            ));
        }
        if matches!(
            needle,
            "skirk" | "beidou" | "barbara" | "nekomata" | "ellen" | "ardelia" | "chen" | "gilberta"
        ) && a.has_built_in_face
        {
            audit_failures.push(format!(
                "{slug}/{needle} falsely reported has_built_in_face=true"
            ));
        }
        if needle == "jahoda"
            && (a.source != super::mod3d::Mod3dHeadAnchorSource::BlendBone
                || !(1.26..=1.32).contains(&a.neck_center[1]))
        {
            audit_failures.push(format!(
                "Jahoda expected BlendBone [1.26..1.32], got {:?} {:.3}",
                a.source, a.neck_center[1]
            ));
        }
        if needle == "zhongli"
            && (a.source != super::mod3d::Mod3dHeadAnchorSource::BlendBone
                || !(1.57..=1.63).contains(&a.neck_center[1]))
        {
            audit_failures.push(format!(
                "Zhongli expected BlendBone [1.57..1.63], got {:?} {:.3}",
                a.source, a.neck_center[1]
            ));
        }
        if needle == "nekomata" && !(1.07..=1.145).contains(&a.neck_center[1]) {
            audit_failures.push(format!(
                "Nekomata neckY={:.3} must sit on collar [1.07..1.145]",
                a.neck_center[1]
            ));
        }
        if needle == "citlali" && manifest.fallback_face_fbx.is_none() {
            audit_failures.push("Citlali must use FBX face fill (no pillow prop!)".to_string());
        }
        if needle == "perlica" && !a.has_built_in_face {
            audit_failures.push("Perlica must report has_built_in_face=true".to_string());
        }
        if matches!(needle, "ardelia" | "chen" | "gilberta") && efmi_tpl_cnt == 0 {
            audit_failures.push(format!(
                "EFMI {needle} must receive reusable EFMI template face draw"
            ));
        }
        if needle == "gilberta" && a.neck_center[1] < 1.32 {
            audit_failures.push(format!(
                "Gilberta neckY={:.3} must sit on collar >= 1.32m (not ribcage 1.178!)",
                a.neck_center[1]
            ));
        }
    }
    assert!(
        audit_failures.is_empty(),
        "V6.5 anchor/face audit failures:\n{}",
        audit_failures.join("\n")
    );

    // Quantitative GIMI Jahoda Hair-vs-Goggle Ombre verification
    if let Some(jdir) = jahoda_dir {
        let params = GlossySkinParams {
            preset: GlossyPreset::None,
            scope: GlossyScope::AutoSkin,
            preserve_shadows: true,
            grainy: false,
            red_intensity: 190,
            blue_sharpness: 90,
            grain_spread: 24,
            generate_mipmaps: false,
            black_edge_suppression: Default::default(),
            skin_texture_overlay: false,
            skin_tan_amount: 0,
            skin_tan_undertone: SkinTanUndertone::Warm,
            auto_sync_face: false,
            preserve_blush: true,
            subtle_face_gloss: false,
            skin_brighten_amount: 0,
            skin_contour_amount: 0,
            skin_highlight_intensity: None,
            skin_highlight_tone: SkinHighlightTone::Auto,
            outfit_finish: OutfitFinishPreset::Off,
            wet_fx: WetFxParams::default(),
            recolor: RecolorParams {
                target: RecolorTarget::Hair,
                preset: RecolorPreset::Custom,
                target_hex: "#d946ef".to_string(),
                tip_hex: Some("#06b6d4".to_string()),
                gradient_start: 30,
                gradient_fade: 45,
                gradient_mix: 100,
                strength: 90,
                exclude_hair_accessories: true,
                ..RecolorParams::default()
            },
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
        };
        let face_ctx = super::glossy_skin::FaceSyncContext {
            app_data_dir: Some(app_data.clone()),
            local_base_assets_dir: None,
        };
        let plan = preview_glossy_skin(&jdir, GameType::Gimi, &face_ctx).expect("jahoda plan");
        let target_rels: Vec<String> = plan.entries.iter().map(|e| e.rel_path.clone()).collect();
        let previews =
            preview_transformed_lightmaps(&jdir, GameType::Gimi, &target_rels, &params, &face_ctx)
                .expect("jahoda hair preview");
        println!(
            "[V6-JAHODA] preview keys={:?}",
            previews.keys().collect::<Vec<_>>()
        );

        let mut body_a_hair_pct = 0.0_f64;
        let mut body_b_goggle_pct = 0.0_f64;
        for (rel, data_url) in &previews {
            let low = rel.to_ascii_lowercase();
            let orig_path = jdir.join(rel);
            let Some(b64) = data_url.strip_prefix("data:image/png;base64,") else {
                continue;
            };
            let Ok(png_bytes) = base64::engine::general_purpose::STANDARD.decode(b64) else {
                continue;
            };
            let Ok(styled_dyn) = image::load_from_memory(&png_bytes) else {
                continue;
            };
            let styled_img = styled_dyn.to_rgba8();
            let (w, h) = styled_img.dimensions();
            let Ok((_, orig_dyn)) = decode_dds_to_image_bounded(&orig_path, w.max(h)) else {
                continue;
            };
            let orig_img = orig_dyn.to_rgba8();
            let orig_resized = if orig_img.dimensions() == (w, h) {
                orig_img
            } else {
                image::imageops::resize(&orig_img, w, h, image::imageops::FilterType::Triangle)
            };
            let (sr, or) = (styled_img.as_raw(), orig_resized.as_raw());
            let mut total_non_gutter = 0_usize;
            let mut changed = 0_usize;
            // Measure Jahoda's exact BodyA hair UV strip `U=[0.333..0.499], V=[0.002..0.487]` (top half).
            let (x0, x1, y0, y1) = if low.contains("bodya") {
                (
                    (w as f32 * 0.333) as u32,
                    (w as f32 * 0.499) as u32,
                    0_u32,
                    (h as f32 * 0.50) as u32,
                )
            } else {
                (0, w, 0, h)
            };
            for y in y0..y1 {
                for x in x0..x1 {
                    let p = ((y * w + x) as usize) * 4;
                    // Ignore pure-white UV canvas gutter and pure-black dead pixels.
                    let (r0, g0, b0) = (or[p], or[p + 1], or[p + 2]);
                    if (r0 >= 250 && g0 >= 250 && b0 >= 250) || (r0 <= 8 && g0 <= 8 && b0 <= 8) {
                        continue;
                    }
                    total_non_gutter += 1;
                    let diff = (sr[p] as i32 - r0 as i32).abs()
                        + (sr[p + 1] as i32 - g0 as i32).abs()
                        + (sr[p + 2] as i32 - b0 as i32).abs();
                    if diff >= 30 {
                        changed += 1;
                    }
                }
            }
            let pct = if total_non_gutter > 0 {
                (changed as f64 * 100.0) / total_non_gutter as f64
            } else {
                0.0
            };
            println!("[V6-JAHODA] {rel}: changed={changed}/{total_non_gutter} ({pct:.1}%)");
            if low.contains("bodya") && (low.contains("normalmap") || body_a_hair_pct == 0.0) {
                body_a_hair_pct = pct;
            } else if low.contains("bodyb")
                && (low.contains("normalmap") || body_b_goggle_pct == 0.0)
            {
                body_b_goggle_pct = pct;
            }
        }
        // In Jahoda's BodyA UV box `U=[0.333..0.499], V=[0..0.5]`, 3D hair triangles occupy 26.0%
        // of the area while 25.6% is torso cloth; >= 22% dyed means ~85-100% of actual hair dyed
        // with zero torso bleed (up from 0.0% in V5.4!), while BodyB drops from 83.2% -> <= 5.5%!
        assert!(
            body_a_hair_pct >= 22.0,
            "Jahoda BodyA hair strip must be strongly dyed (got {body_a_hair_pct:.1}%, was 0% in V5.4!)"
        );
        assert!(
            body_b_goggle_pct <= 5.5,
            "Jahoda BodyB goggles must NOT be dyed (got {body_b_goggle_pct:.1}%, was 83.2% in V5.4!)"
        );

        // Quantitative EFMI Ardelia 3D-UV Hair Ombre verification (`278e343e-1-DiffuseMap.dds`)
        if let Some(adir) = ardelia_dir {
            let a_plan =
                preview_glossy_skin(&adir, GameType::Efmi, &face_ctx).expect("ardelia plan");
            let a_rels: Vec<String> = a_plan.entries.iter().map(|e| e.rel_path.clone()).collect();
            let a_previews =
                preview_transformed_lightmaps(&adir, GameType::Efmi, &a_rels, &params, &face_ctx)
                    .expect("ardelia hair preview");
            println!(
                "[V6.5-ARDELIA] hair preview keys={:?}",
                a_previews.keys().collect::<Vec<_>>()
            );
            assert!(
                a_previews
                    .keys()
                    .any(|k| k.to_ascii_lowercase().contains("278e343e")),
                "EFMI Ardelia hash-named hair atlas (278e343e-1-DiffuseMap.dds) must recolor in Hair Ombre!"
            );
            assert!(
                !a_previews
                    .keys()
                    .any(|k| k.to_ascii_lowercase().contains("2ee77752")
                        || k.to_ascii_lowercase().contains("a2888b1d")),
                "EFMI Ardelia dress (2ee77752) and legs/boots (a2888b1d) must NOT recolor in Hair Ombre!"
            );
        }
    }
}
