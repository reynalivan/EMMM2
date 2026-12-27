//! Smart Skin v2 mask engine for GIMI, SRMI, HIMI, and ZZMI.
//!
//! Combines 4 pure-Rust signals (no heavy ML dependencies, parallelized with `rayon`):
//! 1. **LightMap Alpha Material-ID bucket** (GIMI/SRMI/HIMI) — separates skin from
//!    skin-colored cloth that shares the same RGB tone.
//! 2. **Smoothness / edge-gradient filter** — rejects high-frequency hair/lace patterns.
//! 3. **Adaptive per-character CIELAB (`ΔE`) calibration** — learns the character's
//!    actual skin tone (pale/porcelain, medium/tan, dark/deep, fantasy).
//! 4. **Connected-component / UV-island voting** — drops tiny speckles and fills
//!    minor interior gaps (shadows, moles, tattoos).

use super::GlossyTargetKind;
use crate::modules::games::api::domain::models::GameType;
use image::{imageops::FilterType, RgbaImage};
use palette::color_difference::Ciede2000;
use palette::Lab;
use rayon::prelude::*;
use std::collections::VecDeque;

const MIN_SEED_PIXELS: usize = 16;
const ALPHA_BUCKET_TOLERANCE: i32 = 22;
const SMOOTH_GRADIENT_MAX: u32 = 140;
const ISLAND_GRID_MAX_DIM: u32 = 512;

/// Returns `(mask, coverage_pct)` where `mask` has length `width * height`
/// and values in `0..=255` representing skin weight per pixel.
pub fn compute_skin_mask(
    game_type: GameType,
    target_kind: GlossyTargetKind,
    target_img: &RgbaImage,
    diffuse_img: Option<&RgbaImage>,
) -> (Vec<u8>, f32) {
    let (width, height) = target_img.dimensions();
    let total = (width as usize) * (height as usize);
    if total == 0 {
        return (Vec::new(), 0.0);
    }

    let resized_diffuse;
    let is_diffuse_only = target_kind.is_diffuse_only();
    let diffuse_ref = if is_diffuse_only {
        Some(target_img)
    } else {
        match diffuse_img {
            Some(img) if img.dimensions() == (width, height) => Some(img),
            Some(img) => {
                resized_diffuse = image::imageops::resize(img, width, height, FilterType::Triangle);
                Some(&resized_diffuse)
            }
            None => None,
        }
    };

    let target_raw = target_img.as_raw();
    let diffuse_raw = diffuse_ref.map(RgbaImage::as_raw);
    let w_usize = width as usize;
    let h_usize = height as usize;

    let is_hoyo_lm = matches!(
        target_kind,
        GlossyTargetKind::GimiLightMap
            | GlossyTargetKind::SrmiLightMap
            | GlossyTargetKind::HimiLightMap
    );
    let is_material_map = target_kind == GlossyTargetKind::ZzmiMaterialMap;
    // Only treat ZZMI MaterialMap.R > 16 as a transparency cutout mask when it is sparse
    // (< 50% of pixels); many ZZMI MaterialMaps encode roughness/ID in R across the whole body.
    let use_mat_r_cutout = is_material_map && {
        let step = (total / 4096).max(1);
        let mut sampled = 0_usize;
        let mut r_high = 0_usize;
        let mut i = 0_usize;
        while i < total {
            sampled += 1;
            if target_raw[i * 4] > 16 {
                r_high += 1;
            }
            i += step;
        }
        sampled > 0 && r_high * 2 < sampled
    };
    let (g_min, g_max, rb_max) = if target_kind == GlossyTargetKind::GimiLightMap {
        // Natlan/5.x GIMI body LightMaps (`Citlali` G=96) lower AO baseline to ~90 while keeping
        // matte skin R/B <= 48.
        (90_u8, 150_u8, 48_u8)
    } else {
        (90_u8, 165_u8, 64_u8)
    };

    // Pass 1: High-confidence seeds (smooth + color/lightmap match).
    let mut seeds = vec![0_u8; total];
    seeds
        .par_chunks_mut(w_usize)
        .enumerate()
        .for_each(|(y, row)| {
            let base = y * w_usize;
            for (x, out) in row.iter_mut().enumerate() {
                let p = (base + x) * 4;
                let r = target_raw[p];
                let g = target_raw[p + 1];
                let b = target_raw[p + 2];

                if is_hoyo_lm {
                    let lm_skin = if target_kind == GlossyTargetKind::SrmiLightMap {
                        // HSR LightMap: R = Ambient Occlusion (~255 on lit skin), G = Specular/Shadow
                        // Threshold (`90..105` standard, or `20..69` soft-lit nude body `Bronya` A=5
                        // when R >= 180 confirms lit AO), B = Specular/Metallic (<= 76 on matte skin).
                        (20..=155).contains(&g) && b <= 76 && (g >= 70 || r >= 180)
                    } else {
                        (g_min..=g_max).contains(&g) && r <= rb_max && b <= rb_max
                    };
                    if !lm_skin {
                        continue;
                    }
                    let keep = match diffuse_raw {
                        Some(dr) => {
                            let smooth = diffuse_gradient_at(dr, w_usize, h_usize, x, y)
                                <= SMOOTH_GRADIENT_MAX;
                            let skin_ok = if target_kind == GlossyTargetKind::SrmiLightMap {
                                is_porcelain_lm_skin_tone(dr[p], dr[p + 1], dr[p + 2])
                            } else if target_kind == GlossyTargetKind::GimiLightMap {
                                is_diffuse_skin_tone(dr[p], dr[p + 1], dr[p + 2])
                                    || (r <= 36
                                        && b <= 36
                                        && (95..=145).contains(&g)
                                        && is_cool_porcelain_gimi_lm_skin_tone(
                                            dr[p],
                                            dr[p + 1],
                                            dr[p + 2],
                                        ))
                            } else {
                                is_diffuse_skin_tone(dr[p], dr[p + 1], dr[p + 2])
                            };
                            smooth && skin_ok
                        }
                        None => true,
                    };
                    if keep {
                        *out = 1;
                    }
                } else if is_diffuse_only {
                    let smooth = diffuse_gradient_at(target_raw, w_usize, h_usize, x, y)
                        <= SMOOTH_GRADIENT_MAX;
                    let efmi_white_fabric = game_type == GameType::Efmi
                        && ((r < 175 && r.saturating_sub(b) < 22)
                            || (r.saturating_sub(b) < 6 && (r as u16 + g as u16 + b as u16) > 705));
                    let valid_tone = if target_kind == GlossyTargetKind::FaceDiffuse {
                        !is_face_non_skin_feature(r, g, b) && is_face_skin_tone(r, g, b)
                    } else {
                        is_diffuse_skin_tone(r, g, b) && !efmi_white_fabric
                    };
                    if smooth && valid_tone {
                        *out = 1;
                    }
                } else {
                    let keep = match diffuse_raw {
                        Some(dr) => {
                            let skin_tone = is_diffuse_skin_tone(dr[p], dr[p + 1], dr[p + 2]);
                            if use_mat_r_cutout && r > 16 && !skin_tone {
                                false
                            } else {
                                let smooth = diffuse_gradient_at(dr, w_usize, h_usize, x, y)
                                    <= SMOOTH_GRADIENT_MAX;
                                smooth && skin_tone
                            }
                        }
                        None => {
                            if use_mat_r_cutout && r > 16 {
                                false
                            } else {
                                let a = target_raw[p + 3];
                                a > 16 && (r > 8 || g > 8 || b > 8)
                            }
                        }
                    };
                    if keep {
                        *out = 1;
                    }
                }
            }
        });

    // Compute dominant LightMap Alpha Material-ID bucket (GIMI/SRMI/HIMI) so skin-colored
    // cloth with a different Material ID is rejected consistently.
    let mut alpha_hist = [0_usize; 16];
    let mut seed_count = 0_usize;
    for (idx, &is_seed) in seeds.iter().enumerate() {
        if is_seed == 0 {
            continue;
        }
        seed_count += 1;
        let a = target_raw[idx * 4 + 3];
        alpha_hist[(a / 16) as usize] += 1;
    }

    // Native HSR (SRMI) & glossy-baked GIMI LightMaps (`Bronya`, `Citlali`, `Furina`):
    // Modded oiled/glossy nude & swimsuit LightMaps frequently bake elevated specular intensity
    // (`R`/`B` up to ~205 or `G` up to ~205) onto skin while keeping the true Skin Material-ID
    // Alpha bucket. When strict matte Pass 1 finds very few seeds (< 3.5% on paired Diffuse),
    // recover glossy-baked skin seeds gated strictly by smooth diffuse skin tone + Material-ID alpha.
    let mut srmi_native_lm = false;
    let mut glossy_baked_gimi_lm = false;
    let sparse_seed_cap = (total * 35 / 1000).max(MIN_SEED_PIXELS);
    if target_kind == GlossyTargetKind::SrmiLightMap && seed_count < sparse_seed_cap {
        if let Some(dr) = diffuse_raw {
            srmi_native_lm = true;
            seeds
                .par_chunks_mut(w_usize)
                .enumerate()
                .for_each(|(y, row)| {
                    let base = y * w_usize;
                    for (x, out) in row.iter_mut().enumerate() {
                        if *out != 0 {
                            continue;
                        }
                        let p = (base + x) * 4;
                        let g = target_raw[p + 1];
                        let b = target_raw[p + 2];
                        if g >= 55
                            && b <= 205
                            && diffuse_gradient_at(dr, w_usize, h_usize, x, y)
                                <= SMOOTH_GRADIENT_MAX
                            && is_porcelain_lm_skin_tone(dr[p], dr[p + 1], dr[p + 2])
                        {
                            *out = 1;
                        }
                    }
                });
            alpha_hist = [0_usize; 16];
            seed_count = 0;
            for (idx, &is_seed) in seeds.iter().enumerate() {
                if is_seed == 0 {
                    continue;
                }
                seed_count += 1;
                alpha_hist[(target_raw[idx * 4 + 3] / 16) as usize] += 1;
            }
        }
    } else if target_kind == GlossyTargetKind::GimiLightMap && seed_count < MIN_SEED_PIXELS * 4 {
        if let Some(dr) = diffuse_raw {
            let mut extra_seeds = vec![0_u8; total];
            extra_seeds
                .par_chunks_mut(w_usize)
                .enumerate()
                .for_each(|(y, row)| {
                    let base = y * w_usize;
                    for (x, out) in row.iter_mut().enumerate() {
                        let p = (base + x) * 4;
                        let r = target_raw[p];
                        let g = target_raw[p + 1];
                        let b = target_raw[p + 2];
                        if g >= 90
                            && (r > 48 || b > 48 || g > 150)
                            && r <= 210
                            && b <= 210
                            && !(r >= 190 && b >= 190)
                            && diffuse_gradient_at(dr, w_usize, h_usize, x, y)
                                <= SMOOTH_GRADIENT_MAX
                            && is_diffuse_skin_tone(dr[p], dr[p + 1], dr[p + 2])
                        {
                            *out = 1;
                        }
                    }
                });
            let extra_cnt = extra_seeds.iter().filter(|&&v| v > 0).count();
            if extra_cnt > seed_count.saturating_mul(2) && extra_cnt >= MIN_SEED_PIXELS * 4 {
                glossy_baked_gimi_lm = true;
                for (s, e) in seeds.iter_mut().zip(extra_seeds.iter()) {
                    *s |= *e;
                }
                alpha_hist = [0_usize; 16];
                seed_count = 0;
                for (idx, &is_seed) in seeds.iter().enumerate() {
                    if is_seed == 0 {
                        continue;
                    }
                    seed_count += 1;
                    alpha_hist[(target_raw[idx * 4 + 3] / 16) as usize] += 1;
                }
            }
        }
    }

    // V5 Multi-Alpha-Bucket Matte Skin Voting: supports characters/mods whose torso & thighs
    // live on 2 different HoYo shader ramp rows / alpha Material-IDs (`SRMI Bronya`, `Yukong`,
    // `ZZMI Belle`) while still rejecting non-skin cloth buckets whose CIELAB differs (`ΔE > 14`).
    let mut accepted_buckets = [false; 16];
    let mut any_accepted_bucket = false;
    if is_hoyo_lm && seed_count >= MIN_SEED_PIXELS {
        if let Some((mut dom_b, _)) = alpha_hist.iter().enumerate().max_by_key(|(_, &c)| c) {
            let mut sum_lab_opt: Option<[(f64, f64, f64, usize); 16]> = None;
            if matches!(
                target_kind,
                GlossyTargetKind::SrmiLightMap | GlossyTargetKind::GimiLightMap
            ) && seed_count >= 256
            {
                if let Some(dr) = diffuse_raw {
                    let mut sum_lab = [(0.0_f64, 0.0_f64, 0.0_f64, 0_usize); 16];
                    for (idx, &is_seed) in seeds.iter().enumerate() {
                        if is_seed == 0 {
                            continue;
                        }
                        let b = (target_raw[idx * 4 + 3] / 16) as usize;
                        let p = idx * 4;
                        let (l, a_c, b_c) = rgb_to_lab(dr[p], dr[p + 1], dr[p + 2]);
                        sum_lab[b].0 += l as f64;
                        sum_lab[b].1 += a_c as f64;
                        sum_lab[b].2 += b_c as f64;
                        sum_lab[b].3 += 1;
                    }
                    // When the largest LightMap alpha bucket is dark brown cloth/tights
                    // (`mean_L < 62`, e.g. `SRMI Bronya` A=104 `[155, 134, 126]` L=58.7), promote
                    // a substantial bright porcelain skin bucket (`>= 18%` seeds, `L >= 76`,
                    // `a* >= 2.0, b* >= -10.0`, e.g. `Bronya` A=8 nude body `Lab(86.8, 6.2, -5.9)`)
                    // to `dom_b` so porcelain body skin wins and dark cloth stays excluded.
                    let (dl, _, _, dn) = sum_lab[dom_b];
                    if dn >= MIN_SEED_PIXELS && (dl / dn as f64) < 62.0 {
                        let min_porcelain = (seed_count * 18 / 100).max(MIN_SEED_PIXELS);
                        if let Some((best_p, _)) = sum_lab
                            .iter()
                            .enumerate()
                            .filter(|&(_, &(sl, sa, sb, cnt))| {
                                if cnt < min_porcelain {
                                    return false;
                                }
                                let ml = sl / cnt as f64;
                                let ma = sa / cnt as f64;
                                let mb = sb / cnt as f64;
                                ml >= 76.0 && ma >= 2.0 && mb >= -10.0
                            })
                            .max_by_key(|&(_, &(_, _, _, cnt))| cnt)
                        {
                            dom_b = best_p;
                        }
                    }
                    sum_lab_opt = Some(sum_lab);
                }
            }

            accepted_buckets[dom_b] = true;
            if dom_b > 0 {
                accepted_buckets[dom_b - 1] = true;
            }
            if dom_b + 1 < 16 {
                accepted_buckets[dom_b + 1] = true;
            }
            any_accepted_bucket = true;

            if let Some(sum_lab) = sum_lab_opt {
                let (pl, pa, pb, pn) = sum_lab[dom_b];
                if pn >= MIN_SEED_PIXELS {
                    let dom_lab = (
                        (pl / pn as f64) as f32,
                        (pa / pn as f64) as f32,
                        (pb / pn as f64) as f32,
                    );
                    let min_secondary = (seed_count * 8 / 100).max(48);
                    for (b, &(sl, sa, sb, cnt)) in sum_lab.iter().enumerate() {
                        if accepted_buckets[b] || cnt < min_secondary {
                            continue;
                        }
                        // On GIMI LightMaps, Alpha ~128 (buckets 7..=8) is the canonical cloth
                        // shader ramp row — never merge it into an Alpha ~255 skin bucket (`Zhongli`
                        // robe & skin-colored cloth isolation).
                        if target_kind == GlossyTargetKind::GimiLightMap
                            && dom_b >= 14
                            && (7..=8).contains(&b)
                        {
                            continue;
                        }
                        let b_lab = (
                            (sl / cnt as f64) as f32,
                            (sa / cnt as f64) as f32,
                            (sb / cnt as f64) as f32,
                        );
                        // Never merge cool pastel-pink / mauve cape cloth (`b* < 0`, e.g. `Jahoda`)
                        // into a warm skin bucket (`dom_lab.2 >= 3.0`) on GIMI LightMaps.
                        if target_kind == GlossyTargetKind::GimiLightMap
                            && dom_lab.2 >= 3.0
                            && b_lab.2 < 0.0
                        {
                            continue;
                        }
                        let chroma_d = (b_lab.1 - dom_lab.1).hypot(b_lab.2 - dom_lab.2);
                        let lum_d = (b_lab.0 - dom_lab.0).abs();
                        // Allow bright porcelain lower-body buckets (`Bronya` A=5 L=93.4 vs
                        // shaded torso/cloth dom_b L~65 -> lum_d=28.4) when bucket is genuine
                        // bright porcelain skin (`L >= 80, a* >= 2.0`) so white/grey cloth stays out.
                        let warm_porcelain_ok = (lum_d <= 24.0 && b_lab.1 >= 2.0 && b_lab.2 >= 0.5)
                            || (target_kind == GlossyTargetKind::SrmiLightMap
                                && lum_d <= 38.0
                                && b_lab.0 >= 80.0
                                && b_lab.1 >= 2.0
                                && b_lab.2 >= -7.0);
                        let max_chroma =
                            if target_kind == GlossyTargetKind::SrmiLightMap && b_lab.0 >= 80.0 {
                                14.0
                            } else {
                                9.5
                            };
                        if chroma_d <= max_chroma && (lum_d <= 14.0 || warm_porcelain_ok) {
                            accepted_buckets[b] = true;
                        }
                    }
                }
            }
        }
    }

    let alpha_matches = |alpha_val: u8| -> bool {
        if !any_accepted_bucket {
            return true;
        }
        let b = (alpha_val / 16) as usize;
        if accepted_buckets[b] {
            return true;
        }
        let center = (b as i32) * 16 + 8;
        if b > 0
            && accepted_buckets[b - 1]
            && (alpha_val as i32 - (center - 16)).abs() <= ALPHA_BUCKET_TOLERANCE
        {
            return true;
        }
        if b + 1 < 16
            && accepted_buckets[b + 1]
            && (alpha_val as i32 - (center + 16)).abs() <= ALPHA_BUCKET_TOLERANCE
        {
            return true;
        }
        false
    };

    // Compute adaptive per-character CIELAB skin centroid from surviving seeds.
    let mean_lab: Option<(f32, f32, f32)> = if let Some(dr) = diffuse_raw {
        let mut sum_l = 0.0_f64;
        let mut sum_a = 0.0_f64;
        let mut sum_b = 0.0_f64;
        let mut lab_count = 0_usize;
        for (idx, &is_seed) in seeds.iter().enumerate() {
            if is_seed == 0 {
                continue;
            }
            if !alpha_matches(target_raw[idx * 4 + 3]) {
                continue;
            }
            let p = idx * 4;
            let (l, a, b) = rgb_to_lab(dr[p], dr[p + 1], dr[p + 2]);
            sum_l += l as f64;
            sum_a += a as f64;
            sum_b += b as f64;
            lab_count += 1;
        }
        if lab_count >= MIN_SEED_PIXELS {
            Some((
                (sum_l / lab_count as f64) as f32,
                (sum_a / lab_count as f64) as f32,
                (sum_b / lab_count as f64) as f32,
            ))
        } else {
            None
        }
    } else {
        None
    };

    // Pass 2: Candidate expansion gated by dominant Alpha bucket & adaptive CIELAB.
    // On GIMI LightMaps, permanent AO-shadowed skin (neck under chin, collarbone, under-bust)
    // is encoded as G=0..89, R<=24, B<=24 with the exact same skin Material-ID alpha and diffuse tone.
    let (exp_g_min, exp_g_max, exp_rb_max) = if target_kind == GlossyTargetKind::GimiLightMap {
        (84_u8, 158_u8, 60_u8)
    } else {
        (g_min, g_max, rb_max)
    };
    let mut candidates = vec![0_u8; total];
    let mut ao_vote_seeds = vec![0_u8; total];
    candidates
        .par_chunks_mut(w_usize)
        .zip(ao_vote_seeds.par_chunks_mut(w_usize))
        .enumerate()
        .for_each(|(y, (row, ao_seed_row))| {
            let base = y * w_usize;
            for (x, out) in row.iter_mut().enumerate() {
                let p = (base + x) * 4;
                let r = target_raw[p];
                let g = target_raw[p + 1];
                let b = target_raw[p + 2];
                let a = target_raw[p + 3];

                if is_hoyo_lm {
                    if !alpha_matches(a) {
                        continue;
                    }
                    let lm_lit_skin = if target_kind == GlossyTargetKind::SrmiLightMap {
                        if srmi_native_lm {
                            g >= 20 && b <= 210
                        } else {
                            (18..=165).contains(&g) && b <= 84 && (g >= 65 || r >= 165)
                        }
                    } else if glossy_baked_gimi_lm {
                        g >= 88 && r <= 215 && b <= 215 && !(r >= 195 && b >= 195)
                    } else {
                        (exp_g_min..=exp_g_max).contains(&g) && r <= exp_rb_max && b <= exp_rb_max
                    };
                    let lm_ao_skin = target_kind == GlossyTargetKind::GimiLightMap
                        && g < exp_g_min
                        && r <= 24
                        && b <= 24;
                    if !lm_lit_skin && !lm_ao_skin {
                        continue;
                    }
                    let (keep, promote_seed) = match diffuse_raw {
                        Some(dr) => {
                            let d_r = dr[p];
                            let d_g = dr[p + 1];
                            let d_b = dr[p + 2];
                            if target_kind == GlossyTargetKind::SrmiLightMap
                                && is_porcelain_lm_skin_tone(d_r, d_g, d_b)
                            {
                                // Porcelain HSR body skin (`Bronya`, `Yukong`, `base_skin_l = 0.943`)
                                // is already gated by SRMI LightMap G/B/A; never let generic white-cloth
                                // rejection block warm porcelain (`r - b >= 4`).
                                (true, false)
                            } else if target_kind == GlossyTargetKind::GimiLightMap
                                && r <= 36
                                && b <= 36
                                && (95..=145).contains(&g)
                                && is_cool_porcelain_gimi_lm_skin_tone(d_r, d_g, d_b)
                            {
                                // Cool vampire/porcelain GIMI skin (`Rosaria` shoulders/arms/hands)
                                // gated by matte skin LightMap (`R/B<=36, G=95..145`).
                                (true, false)
                            } else if is_obviously_non_skin_cloth(d_r, d_g, d_b) {
                                (false, false)
                            } else if lm_ao_skin {
                                // Strict CIELAB match required for G=0..89 AO skin so dark cloth never leaks.
                                match mean_lab {
                                    Some(ml) => {
                                        let lab = rgb_to_lab(d_r, d_g, d_b);
                                        let chroma_d = (lab.1 - ml.1).hypot(lab.2 - ml.2);
                                        let lum_d = (lab.0 - ml.0).abs();
                                        let strong = is_diffuse_skin_tone(d_r, d_g, d_b)
                                            && chroma_d <= 12.0
                                            && lum_d <= 26.0;
                                        let tight = chroma_d <= 10.0
                                            && lum_d <= 18.0
                                            && diffuse_gradient_at(dr, w_usize, h_usize, x, y)
                                                <= SMOOTH_GRADIENT_MAX;
                                        (strong || tight, tight)
                                    }
                                    None => (false, false),
                                }
                            } else if is_diffuse_skin_tone(d_r, d_g, d_b) {
                                (true, false)
                            } else if let Some(ml) = mean_lab {
                                (is_adaptive_lab_match(rgb_to_lab(d_r, d_g, d_b), ml), false)
                            } else {
                                ((118..=138).contains(&g) && r <= 20 && b <= 20, false)
                            }
                        }
                        None => (lm_lit_skin, false),
                    };
                    if keep {
                        *out = 255;
                        if promote_seed {
                            ao_seed_row[x] = 1;
                        }
                    }
                } else if is_diffuse_only {
                    let keep = if target_kind == GlossyTargetKind::FaceDiffuse {
                        // Dedicated `FaceDiffuse` contains NO white clothing — never apply
                        // `is_obviously_non_skin_cloth` here (fixes Zibai/Zhongli pale chin patch
                        // and Robin/Rosaria porcelain faces; sclera is guarded spatially in Pass 5!).
                        if is_face_non_skin_feature(r, g, b) {
                            false
                        } else if let Some(ml) = mean_lab {
                            is_face_adaptive_lab_match(rgb_to_lab(r, g, b), ml)
                                || is_face_skin_tone(r, g, b)
                        } else {
                            is_face_skin_tone(r, g, b)
                        }
                    } else {
                        let efmi_white_fabric = game_type == GameType::Efmi
                            && ((r < 175 && r.saturating_sub(b) < 22)
                                || (r.saturating_sub(b) < 6
                                    && (r as u16 + g as u16 + b as u16) > 705));
                        !is_obviously_non_skin_cloth(r, g, b)
                            && !efmi_white_fabric
                            && (is_diffuse_skin_tone(r, g, b)
                                || mean_lab
                                    .map(|ml| is_adaptive_lab_match(rgb_to_lab(r, g, b), ml))
                                    .unwrap_or(false))
                    };
                    if keep {
                        *out = 255;
                    }
                } else {
                    let keep = match diffuse_raw {
                        Some(dr) => {
                            let d_r = dr[p];
                            let d_g = dr[p + 1];
                            let d_b = dr[p + 2];
                            let warm_skin = is_diffuse_skin_tone(d_r, d_g, d_b);
                            if (use_mat_r_cutout && r > 16 && !warm_skin)
                                || is_obviously_non_skin_cloth(d_r, d_g, d_b)
                            {
                                false
                            } else if warm_skin {
                                true
                            } else if let Some(ml) = mean_lab {
                                is_adaptive_lab_match(rgb_to_lab(d_r, d_g, d_b), ml)
                            } else {
                                false
                            }
                        }
                        None => {
                            !(use_mat_r_cutout && r > 16) && a > 16 && (r > 8 || g > 8 || b > 8)
                        }
                    };
                    if keep {
                        *out = 255;
                    }
                }
            }
        });

    // Merge verified AO-skin seeds strictly for island voting (never affects alpha_hist or mean_lab).
    if target_kind == GlossyTargetKind::GimiLightMap {
        for (dst, &ao) in seeds.iter_mut().zip(ao_vote_seeds.iter()) {
            if ao > 0 {
                *dst = 1;
            }
        }
    }

    // Pass 3: Connected-component / UV-island voting on bounded grid.
    let mut voted = vote_uv_islands(&candidates, &seeds, w_usize, h_usize);

    // Pass 3.25: Smooth SRMI upper-neck AO/collar continuity (`SRMI Bronya` white upper-neck band
    // directly under chin where `BronyaALightMap` shifts alpha/AO across the vanilla collar seam).
    if target_kind == GlossyTargetKind::SrmiLightMap {
        if let (Some(dr), Some(ml)) = (diffuse_raw, mean_lab) {
            grow_srmi_neck_collar_continuity(&mut voted, target_raw, dr, ml, w_usize, h_usize);
        }
    }

    // Pass 3.5: Fill enclosed bright specular skin-highlight holes (fixes stark-white thigh/arm
    // vitiligo blotches on EFMI Ardelia/Chen Qianyu/Gilberta, SRMI Ruan Mei, GIMI Jahoda/Navia
    // while strictly preventing non-LightMap/ZZMI white swimsuits/blouses (`Belle`, `Yanagi`) from
    // ever being bridged into skin!).
    if target_kind != GlossyTargetKind::FaceDiffuse {
        let color_ref = diffuse_raw.unwrap_or(target_raw);
        let lm_ref = is_hoyo_lm.then_some(target_raw.as_slice());
        fill_enclosed_specular_skin_highlights(
            &mut voted,
            color_ref,
            lm_ref,
            target_kind,
            &alpha_matches,
            w_usize,
            h_usize,
        );
    }

    // Pass 4: 3x3 majority close + 1px box feather for clean anti-aliased boundaries.
    let mut cleaned = smooth_and_feather(&voted, w_usize, h_usize);

    // Pass 5 (V4): Spatial UV-island Eye & Shaded-Sclera protection on FaceDiffuse so Kirara/Klee
    // shaded eye whites never darken into their irises while Zibai's pale cheeks tan evenly.
    if target_kind == GlossyTargetKind::FaceDiffuse {
        super::eye_guard::exclude_face_eye_islands(&mut cleaned, target_img);
    }

    let active_weight: f64 = cleaned.par_iter().map(|&v| v as f64 / 255.0).sum();
    let coverage_pct = ((active_weight / total as f64) * 100.0) as f32;
    (cleaned, coverage_pct)
}

/// Fast 4-neighbor RGB gradient magnitude to reject high-frequency hair/lace textures.
#[inline]
pub(crate) fn diffuse_gradient_at(
    raw: &[u8],
    width: usize,
    height: usize,
    x: usize,
    y: usize,
) -> u32 {
    if width < 3 || height < 3 {
        return 0;
    }
    let lx = x.saturating_sub(1);
    let rx = (x + 1).min(width - 1);
    let uy = y.saturating_sub(1);
    let dy = (y + 1).min(height - 1);

    let lp = (y * width + lx) * 4;
    let rp = (y * width + rx) * 4;
    let up = (uy * width + x) * 4;
    let dp = (dy * width + x) * 4;

    let gx = (raw[rp] as i32 - raw[lp] as i32).unsigned_abs()
        + (raw[rp + 1] as i32 - raw[lp + 1] as i32).unsigned_abs()
        + (raw[rp + 2] as i32 - raw[lp + 2] as i32).unsigned_abs();
    let gy = (raw[dp] as i32 - raw[up] as i32).unsigned_abs()
        + (raw[dp + 1] as i32 - raw[up + 1] as i32).unsigned_abs()
        + (raw[dp + 2] as i32 - raw[up + 2] as i32).unsigned_abs();
    gx + gy
}

/// Pure-Rust sRGB -> CIELAB (D65) conversion.
#[inline]
fn srgb_to_linear(c: u8) -> f32 {
    let s = c as f32 / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
fn lab_f(t: f32) -> f32 {
    if t > 0.008856 {
        t.cbrt()
    } else {
        7.787 * t + 16.0 / 116.0
    }
}

#[inline]
#[allow(clippy::excessive_precision)]
pub(crate) fn rgb_to_lab(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let lr = srgb_to_linear(r);
    let lg = srgb_to_linear(g);
    let lb = srgb_to_linear(b);

    let x = (0.4124564 * lr + 0.3575761 * lg + 0.1804375 * lb) / 0.95047;
    let y = 0.2126729 * lr + 0.7151522 * lg + 0.0721750 * lb;
    let z = (0.0193339 * lr + 0.1191920 * lg + 0.9503041 * lb) / 1.08883;

    let fx = lab_f(x);
    let fy = lab_f(y);
    let fz = lab_f(z);

    let l = 116.0 * fy - 16.0;
    let a = 500.0 * (fx - fy);
    let b = 200.0 * (fy - fz);
    (l, a, b)
}

#[inline]
fn is_adaptive_lab_match(lab: (f32, f32, f32), mean_lab: (f32, f32, f32)) -> bool {
    let chroma_dist = (lab.1 - mean_lab.1).hypot(lab.2 - mean_lab.2);
    let lum_diff = (lab.0 - mean_lab.0).abs();
    if chroma_dist > 20.0 || lum_diff > 42.0 {
        return false;
    }
    if chroma_dist <= 10.0 && lum_diff <= 26.0 {
        return true;
    }
    // Perceptual CIEDE2000 refinement on the boundary rejects brown leather/wood/boots cleanly.
    let de = Lab::<palette::white_point::D65, f32>::new(lab.0, lab.1, lab.2).difference(Lab::<
        palette::white_point::D65,
        f32,
    >::new(
        mean_lab.0, mean_lab.1, mean_lab.2,
    ));
    de <= 17.5
}

#[inline]
fn is_face_adaptive_lab_match(lab: (f32, f32, f32), mean_lab: (f32, f32, f32)) -> bool {
    let chroma_dist = (lab.1 - mean_lab.1).hypot(lab.2 - mean_lab.2);
    let lum_diff = (lab.0 - mean_lab.0).abs();
    if chroma_dist > 15.0 || lum_diff > 26.0 {
        return false;
    }
    if chroma_dist <= 8.5 && lum_diff <= 18.0 {
        return true;
    }
    let de = Lab::<palette::white_point::D65, f32>::new(lab.0, lab.1, lab.2).difference(Lab::<
        palette::white_point::D65,
        f32,
    >::new(
        mean_lab.0, mean_lab.1, mean_lab.2,
    ));
    de <= 13.0
}

/// Rejects unmistakable non-skin features on `FaceDiffuse` (dark eyebrows/lashes/pupils,
/// cool blue/green/violet irises, vivid yellow/gold/crimson irises) WITHOUT hard-excluding
/// pale porcelain cheeks (`Zibai`) or rosy cheek blush (`Kuki`, `Ayaka2`) — sclera is handled
/// spatially via `eye_guard::exclude_face_eye_islands`, and blush blends smoothly in `processor.rs`.
#[inline]
fn is_face_non_skin_feature(r: u8, g: u8, b: u8) -> bool {
    let max_c = r.max(g).max(b);
    let min_c = r.min(g).min(b);
    let chroma = max_c.saturating_sub(min_c);

    // 1. Dark eyebrows, lashes, pupils, and eyeliner.
    let luma = 0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32;
    if luma < 68.0 {
        return true;
    }
    // 2. Cool / non-warm hues (blue/cyan/green/violet irises or face paint).
    if b > r.saturating_add(5) || g > r.saturating_add(9) {
        return true;
    }
    // 3. Saturated crimson/ruby/orange irises (`Klee` warm red iris rim stays above soft cheek blush!).
    let sat = if max_c > 0 {
        chroma as f32 / max_c as f32
    } else {
        0.0
    };
    if (sat > 0.66 && r.saturating_sub(g) > 68)
        || (sat > 0.50 && r.saturating_sub(g) > 48 && luma < 145.0)
    {
        return true;
    }
    // 4. Saturated yellow/gold/ochre irises where G is high and B drops steeply.
    if r.saturating_sub(b) > 76 && g.saturating_sub(b) > 44 {
        return true;
    }
    false
}

/// Permissive skin detector strictly for dedicated `FaceDiffuse` sheets (no clothing present;
/// eyes/sclera are spatially isolated in Pass 5 by `eye_guard::exclude_face_eye_islands`).
/// Accepts pale porcelain/cool-lit anime cheeks & chins (`Robin`, `Zibai`, `Zhongli`, `Rosaria`).
#[inline]
fn is_face_skin_tone(r: u8, g: u8, b: u8) -> bool {
    if is_diffuse_skin_tone(r, g, b) {
        return true;
    }
    let min_c = r.min(g).min(b);
    let max_c = r.max(g).max(b);
    let chroma = max_c.saturating_sub(min_c);
    // Reject pure dead-white background gutters (`253..=255` with zero warmth) and pitch-black.
    if r < 75 || (min_c >= 252 && chroma <= 2) {
        return false;
    }
    // Porcelain / ivory / cool-lit anime face skin (`Qiqi`, `Rosaria`, `Robin`, `Zibai`, `Anby`);
    // cool blue/green/violet irises are already rejected by `is_face_non_skin_feature` (`b > r + 5`).
    r.saturating_add(3) >= g && r.saturating_add(2) >= b && (r as i32 - b as i32) <= 72
}

/// Cool vampire / porcelain skin detector gated by matte Genshin LightMap pixels
/// (`R <= 36, B <= 36, G in 95..=145`) so cool-toned pale shoulders/arms/hands (`Rosaria`)
/// tan cleanly while rejecting neutral white cloth (`min_c >= 234 && chroma <= 6`) and warm
/// off-white leotards (`Jahoda` `[202, 198, 193]`, where `r > g > b`).
#[inline]
fn is_cool_porcelain_gimi_lm_skin_tone(r: u8, g: u8, b: u8) -> bool {
    let min_c = r.min(g).min(b);
    let max_c = r.max(g).max(b);
    let chroma = max_c.saturating_sub(min_c);
    if min_c >= 234 && chroma <= 6 {
        return false;
    }
    r >= 148
        && g >= 118
        && b >= 132
        && b > g
        && b.saturating_add(8) >= r
        && b <= r.saturating_add(24)
        && (r as i32 - g as i32).abs() <= 54
        && (b as i32 - g as i32) <= 44
}

/// Porcelain-aware skin detector for LightMap-gated SRMI body textures (`Bronya`, `Yukong`, `Robin`)
/// where LightMap G/B/A already isolates matte skin from cloth, allowing pale `r - b >= 4` skin
/// while still rejecting pure neutral white cloth (`min_c >= 238 && chroma <= 4`).
#[inline]
fn is_porcelain_lm_skin_tone(r: u8, g: u8, b: u8) -> bool {
    if is_diffuse_skin_tone(r, g, b) {
        return true;
    }
    let min_c = r.min(g).min(b);
    let max_c = r.max(g).max(b);
    let chroma = max_c.saturating_sub(min_c);
    if min_c >= 238 && chroma <= 4 {
        return false;
    }
    // 1. Warm porcelain HSR skin (`r >= g`, `g + 3 >= b`, `r - b >= 4`)
    let warm_porcelain = r >= 185
        && g >= 168
        && b >= 158
        && r >= g
        && g.saturating_add(3) >= b
        && r.saturating_sub(b) >= 4;
    // 2. Cool rosy porcelain HSR skin (`SRMI Bronya` nude body `meanLab=(86.8, +6.2, -5.9)`):
    // bright pink-tinted porcelain gated strictly by SRMI LightMap matte-skin G/B/A so blue/violet
    // cloth (`b > r + 12`), saturated pink (`r - g > 42`), and neutral white (`r - g < 4`) stay out.
    let cool_rosy_porcelain = r >= 200
        && g >= 175
        && b >= 180
        && r >= g.saturating_add(4)
        && b <= r.saturating_add(12)
        && b.saturating_sub(g) <= 26
        && r.saturating_sub(g) <= 42;
    warm_porcelain || cool_rosy_porcelain
}

/// Multi-tone skin detector covering medium/tan, dark/deep, and very pale/porcelain
/// anime skin while strictly rejecting white/cream outfits (`Belle`, `Ellen`, `Yun Jin`,
/// `Zhongli`, `Yanagi`) and pastel-pink/lavender cloth/hair (`Asta`, `March 7`, `Hook`).
pub(crate) fn is_diffuse_skin_tone(r: u8, g: u8, b: u8) -> bool {
    let rf = r as f32;
    let gf = g as f32;
    let bf = b as f32;

    // Reject pastel pink / lavender / magenta cloth & hair where B clearly exceeds G.
    if b > g.saturating_add(3) && r > g.saturating_add(14) {
        return false;
    }
    // Reject crisp/cream white & off-white clothing (`Belle` white swimsuit `[245,236,229]`,
    // `Yanagi` white blouse `[227,225,229]`, `Zhongli` white robe) while preserving warm bare skin.
    let min_c = r.min(g).min(b);
    let max_c = r.max(g).max(b);
    let chroma = max_c.saturating_sub(min_c);
    if min_c >= 220 && chroma <= 16 {
        return false;
    }

    let y = 0.299 * rf + 0.587 * gf + 0.114 * bf;
    let cb = 128.0 - 0.168736 * rf - 0.331264 * gf + 0.5 * bf;
    let cr = 128.0 + 0.5 * rf - 0.418688 * gf - 0.081312 * bf;

    // 1. Medium / tan / warm skin (classical YCbCr, requiring warm R > B separation)
    if (60.0..=250.0).contains(&y)
        && (74.0..=134.0).contains(&cb)
        && (129.0..=180.0).contains(&cr)
        && r >= g
        && g.saturating_add(4) >= b
        && r.saturating_sub(b) >= 10
    {
        return true;
    }

    // 2. Dark / deep skin (lower luminance with warm R >= G / R >= B balance)
    if (28.0..=115.0).contains(&y)
        && (72.0..=132.0).contains(&cb)
        && (128.0..=178.0).contains(&cr)
        && r >= g
        && r >= b
        && r.saturating_sub(b) >= 8
    {
        return true;
    }

    // 3. Very pale / porcelain anime skin (rejects white/cream cloth via warm chroma >= 12)
    if r >= 195
        && g >= 172
        && b >= 158
        && r >= g
        && g.saturating_add(3) >= b
        && (r as i32 - b as i32) >= 12
        && (r as i32 - g as i32) <= 40
        && (g as i32 - b as i32).abs() <= 24
    {
        return true;
    }

    // Warm anime fallback
    r >= g && g >= b && r.saturating_sub(b) >= 14 && r >= 120
}

/// Filters out pitch-black, crisp white/off-white cloth, pastel pink/lavender cloth,
/// dark/mid achromatic grey cloth, and saturated green/blue cloth.
pub(crate) fn is_obviously_non_skin_cloth(r: u8, g: u8, b: u8) -> bool {
    if r < 22 && g < 22 && b < 22 {
        return true;
    }
    let min_c = r.min(g).min(b);
    let max_c = r.max(g).max(b);
    let chroma = max_c.saturating_sub(min_c);
    // Reject crisp pure/off-white/cream swimsuits, blouses, robes, and white thigh-high stockings
    // (`Belle` `[245,236,229]`, `Yanagi` `[227,225,229]`, `Zhongli` white robe) while keeping warm
    // skin and HoYo LightMap-verified porcelain skin intact (`SrmiLightMap` bypasses this guard).
    if (min_c >= 220 && chroma <= 16)
        || (min_c >= 180 && chroma <= 9)
        || (b > r.saturating_add(1) && chroma <= 16)
    {
        return true;
    }
    // Reject pastel pink / lavender / mauve fabrics & pink hair (`B > G + 3 && R > G + 16`).
    if b > g.saturating_add(3) && r > g.saturating_add(16) {
        return true;
    }
    // Reject dark/mid neutral grey fabric (e.g. ZZMI Jane Doe / EFMI Chen Qianyu grey jackets)
    // without touching pale porcelain skin (r >= 205) or warm tan skin (chroma > 11).
    if chroma <= 11 && r < 212 {
        return true;
    }
    let strong_green = g > r.saturating_add(22) && g > b.saturating_add(18);
    let strong_blue = b > r.saturating_add(22) && b > g.saturating_add(14);
    let cool_blue_grey = b > r.saturating_add(6) && b > g.saturating_add(4);
    strong_green || strong_blue || cool_blue_grey
}

/// 4-connected BFS island voting on a bounded grid (<= 512px) to reject isolated
/// speckles and preserve coherent UV islands.
fn vote_uv_islands(candidates: &[u8], seeds: &[u8], width: usize, height: usize) -> Vec<u8> {
    let total = width * height;
    if total < 16 {
        return candidates.to_vec();
    }

    let max_dim = width.max(height) as u32;
    let step = if max_dim > ISLAND_GRID_MAX_DIM {
        max_dim.div_ceil(ISLAND_GRID_MAX_DIM) as usize
    } else {
        1
    };
    let gw = width.div_ceil(step);
    let gh = height.div_ceil(step);
    let gtotal = gw * gh;

    let mut g_cand = vec![0_u8; gtotal];
    let mut g_seed = vec![0_u8; gtotal];
    for gy in 0..gh {
        let sy = (gy * step).min(height - 1);
        for gx in 0..gw {
            let sx = (gx * step).min(width - 1);
            let idx = sy * width + sx;
            g_cand[gy * gw + gx] = u8::from(candidates[idx] >= 128);
            g_seed[gy * gw + gx] = u8::from(seeds[idx] > 0);
        }
    }

    let min_area = (gtotal / 4_500).max(4);
    let mut visited = vec![false; gtotal];
    let mut g_keep = vec![false; gtotal];
    let mut queue = VecDeque::new();
    let mut component = Vec::new();

    for start in 0..gtotal {
        if g_cand[start] == 0 || visited[start] {
            continue;
        }
        visited[start] = true;
        queue.clear();
        component.clear();
        queue.push_back(start);

        let mut seed_hits = 0_usize;
        while let Some(cur) = queue.pop_front() {
            component.push(cur);
            if g_seed[cur] > 0 {
                seed_hits += 1;
            }
            let cx = cur % gw;
            let cy = cur / gw;
            let neighbors = [
                (cx > 0).then(|| cur - 1),
                (cx + 1 < gw).then(|| cur + 1),
                (cy > 0).then(|| cur - gw),
                (cy + 1 < gh).then(|| cur + gw),
            ];
            for n in neighbors.into_iter().flatten() {
                if g_cand[n] > 0 && !visited[n] {
                    visited[n] = true;
                    queue.push_back(n);
                }
            }
        }

        let area = component.len();
        let ratio = seed_hits as f32 / area as f32;
        let keep_regular =
            area >= min_area && (ratio >= 0.35 || (area >= min_area * 4 && ratio >= 0.25));
        let keep_small_neck_strip = area >= 10 && ratio >= 0.50;
        if keep_regular || keep_small_neck_strip {
            for idx in &component {
                g_keep[*idx] = true;
            }
        }
    }

    let mut out = vec![0_u8; total];
    out.par_chunks_mut(width).enumerate().for_each(|(y, row)| {
        let gy = (y / step).min(gh - 1);
        let base = y * width;
        for (x, dst) in row.iter_mut().enumerate() {
            if candidates[base + x] < 128 {
                continue;
            }
            let gx = (x / step).min(gw - 1);
            if g_keep[gy * gw + gx] {
                *dst = 255;
            }
        }
    });
    out
}

/// Fills compact bright specular skin-highlight holes (`<= 4.5%` area) that are mostly enclosed
/// (`>= 60%` of outer boundary touches `voted == 255` skin). When a HoYo LightMap confirms the
/// specular bar carries the exact Skin Material-ID (`Jahoda` thigh bar `y=272`), bridges cleanly
/// across UV seams; on ZZMI / non-LightMap diffuse sheets (`Belle` white swimsuit, `Yanagi` white
/// blouse/cape), requires tight warm-peach enclosure so white clothing is never swallowed into skin.
/// Bounded 4-connected region-growing strictly for `SrmiLightMap` bridging smooth porcelain
/// skin across upper-neck AO / alpha collar transitions (`SRMI Bronya` white upper-neck band)
/// while stopping dead at metallic/specular seams (`LM.B > 96`), cloth edges (`gradient > 48`),
/// or divergent hues (`CIEDE2000 > 12.5`).
fn grow_srmi_neck_collar_continuity(
    voted: &mut [u8],
    lm_raw: &[u8],
    diff_raw: &[u8],
    mean_lab: (f32, f32, f32),
    width: usize,
    height: usize,
) {
    let total = width * height;
    if total < 64 || voted.len() != total || lm_raw.len() < total * 4 || diff_raw.len() < total * 4
    {
        return;
    }
    let max_dim = width.max(height) as u32;
    let step = if max_dim > ISLAND_GRID_MAX_DIM {
        max_dim.div_ceil(ISLAND_GRID_MAX_DIM) as usize
    } else {
        1
    };
    let gw = width.div_ceil(step);
    let gh = height.div_ceil(step);
    let gtotal = gw * gh;

    let mut g_skin = vec![false; gtotal];
    let mut g_elig = vec![false; gtotal];
    let mean_ref = Lab::<palette::white_point::D65, f32>::new(mean_lab.0, mean_lab.1, mean_lab.2);

    for gy in 0..gh {
        let sy = (gy * step).min(height - 1);
        for gx in 0..gw {
            let sx = (gx * step).min(width - 1);
            let idx = sy * width + sx;
            let gi = gy * gw + gx;
            if voted[idx] >= 128 {
                g_skin[gi] = true;
            } else {
                let p = idx * 4;
                let lb = lm_raw[p + 2];
                if lb > 96 {
                    continue;
                }
                let dr = diff_raw[p];
                let dg = diff_raw[p + 1];
                let db = diff_raw[p + 2];
                if !is_porcelain_lm_skin_tone(dr, dg, db) {
                    continue;
                }
                if diffuse_gradient_at(diff_raw, width, height, sx, sy) > 48 {
                    continue;
                }
                let (l, a, b) = rgb_to_lab(dr, dg, db);
                let de = Lab::<palette::white_point::D65, f32>::new(l, a, b).difference(mean_ref);
                if de <= 12.5 {
                    g_elig[gi] = true;
                }
            }
        }
    }

    let max_added_cells = (gtotal * 35) / 1000;
    const MAX_BFS_DIST: u8 = 48;
    let mut dist = vec![u8::MAX; gtotal];
    let mut queue = VecDeque::new();
    for gi in 0..gtotal {
        if !g_elig[gi] {
            continue;
        }
        let cx = gi % gw;
        let cy = gi / gw;
        let touches_skin = (cx > 0 && g_skin[gi - 1])
            || (cx + 1 < gw && g_skin[gi + 1])
            || (cy > 0 && g_skin[gi - gw])
            || (cy + 1 < gh && g_skin[gi + gw]);
        if touches_skin {
            dist[gi] = 1;
            queue.push_back(gi);
        }
    }

    let mut added = Vec::new();
    while let Some(cur) = queue.pop_front() {
        added.push(cur);
        if added.len() > max_added_cells {
            return;
        }
        let d = dist[cur];
        if d >= MAX_BFS_DIST {
            continue;
        }
        let cx = cur % gw;
        let cy = cur / gw;
        let neighbors = [
            (cx > 0).then(|| cur - 1),
            (cx + 1 < gw).then(|| cur + 1),
            (cy > 0).then(|| cur - gw),
            (cy + 1 < gh).then(|| cur + gw),
        ];
        for n in neighbors.into_iter().flatten() {
            if g_elig[n] && dist[n] == u8::MAX {
                dist[n] = d + 1;
                queue.push_back(n);
            }
        }
    }
    if added.is_empty() {
        return;
    }
    let mut g_grow = vec![false; gtotal];
    for gi in added {
        g_grow[gi] = true;
    }
    voted
        .par_chunks_mut(width)
        .enumerate()
        .for_each(|(y, row)| {
            let gy = (y / step).min(gh - 1);
            let base = y * width;
            for (x, dst) in row.iter_mut().enumerate() {
                if *dst >= 128 {
                    continue;
                }
                let gx = (x / step).min(gw - 1);
                if g_grow[gy * gw + gx] {
                    let p = (base + x) * 4;
                    if lm_raw[p + 2] <= 96
                        && is_porcelain_lm_skin_tone(diff_raw[p], diff_raw[p + 1], diff_raw[p + 2])
                    {
                        *dst = 255;
                    }
                }
            }
        });
}

fn fill_enclosed_specular_skin_highlights(
    voted: &mut [u8],
    color_raw: &[u8],
    lm_raw: Option<&[u8]>,
    target_kind: GlossyTargetKind,
    alpha_matches: &(dyn Fn(u8) -> bool + Sync),
    width: usize,
    height: usize,
) {
    let total = width * height;
    if total < 64 || voted.len() != total || color_raw.len() < total * 4 {
        return;
    }
    let has_hoyo_lm = lm_raw.is_some_and(|lm| lm.len() >= total * 4);
    let max_dim = width.max(height) as u32;
    let step = if max_dim > ISLAND_GRID_MAX_DIM {
        max_dim.div_ceil(ISLAND_GRID_MAX_DIM) as usize
    } else {
        1
    };
    let gw = width.div_ceil(step);
    let gh = height.div_ceil(step);
    let gtotal = gw * gh;

    let mut g_skin = vec![false; gtotal];
    let mut g_bright = vec![false; gtotal];
    let mut g_bright_lm_ok = vec![false; gtotal];
    let mut g_gutter = vec![false; gtotal];
    for gy in 0..gh {
        let sy = (gy * step).min(height - 1);
        for gx in 0..gw {
            let sx = (gx * step).min(width - 1);
            let idx = sy * width + sx;
            if voted[idx] >= 128 {
                g_skin[gy * gw + gx] = true;
            } else {
                let p = idx * 4;
                let r = color_raw[p];
                let g = color_raw[p + 1];
                let b = color_raw[p + 2];
                let lm_skin_verified = lm_raw.filter(|_| has_hoyo_lm).is_some_and(|lm| {
                    let lr = lm[p];
                    let lg = lm[p + 1];
                    let lb = lm[p + 2];
                    let la = lm[p + 3];
                    if target_kind == GlossyTargetKind::SrmiLightMap {
                        // SRMI stores Ambient Occlusion (~255 on lit skin) in R and specular in B.
                        alpha_matches(la) && lg >= 50 && lb <= 90
                    } else {
                        alpha_matches(la) && lg >= 80 && lr <= 32 && lb <= 32
                    }
                });
                let is_dead_white_canvas = !lm_skin_verified
                    && r >= 252
                    && g >= 252
                    && b >= 252
                    && diffuse_gradient_at(color_raw, width, height, sx, sy) <= 3;
                if (r <= 8 && g <= 8 && b <= 8) || is_dead_white_canvas {
                    g_gutter[gy * gw + gx] = true;
                } else {
                    let warm_highlight =
                        r >= 200 && g >= 190 && b >= 182 && r >= g && r.saturating_sub(b) >= 6;
                    // Strictly pure specular highlight bars (`[245..255]`, e.g. `Jahoda` thigh bar)
                    // so matte off-white leotards/cloth (`[202, 198, 193]`) stay crisp white!
                    let lm_neutral_highlight = lm_skin_verified
                        && r >= 236
                        && g >= 228
                        && b >= 224
                        && r.saturating_add(6) >= b
                        && g.saturating_add(7) >= b;
                    if warm_highlight || lm_neutral_highlight {
                        g_bright[gy * gw + gx] = true;
                        if lm_skin_verified {
                            g_bright_lm_ok[gy * gw + gx] = true;
                        }
                    }
                }
            }
        }
    }

    let max_hole_cells = (gtotal * 45) / 1000;
    let max_lm_seam_cells = (gtotal * 110) / 1000;
    let max_non_lm_seam_cells = (gtotal * 35) / 1000;
    let mut visited = vec![false; gtotal];
    let mut g_fill = vec![false; gtotal];
    let mut queue = VecDeque::new();
    let mut comp = Vec::new();

    for start in 0..gtotal {
        if !g_bright[start] || visited[start] {
            continue;
        }
        visited[start] = true;
        queue.clear();
        comp.clear();
        queue.push_back(start);

        let mut border_skin = 0_usize;
        let mut border_cloth = 0_usize;
        let mut border_gutter = 0_usize;
        let mut lm_verified_cells = 0_usize;
        let mut touches_edge = false;

        while let Some(cur) = queue.pop_front() {
            comp.push(cur);
            if g_bright_lm_ok[cur] {
                lm_verified_cells += 1;
            }
            let cx = cur % gw;
            let cy = cur / gw;
            if cx == 0 || cy == 0 || cx + 1 == gw || cy + 1 == gh {
                touches_edge = true;
            }
            let neighbors = [
                (cx > 0).then(|| cur - 1),
                (cx + 1 < gw).then(|| cur + 1),
                (cy > 0).then(|| cur - gw),
                (cy + 1 < gh).then(|| cur + gw),
            ];
            for n in neighbors.into_iter().flatten() {
                if g_bright[n] {
                    if !visited[n] {
                        visited[n] = true;
                        queue.push_back(n);
                    }
                } else if g_skin[n] {
                    border_skin += 1;
                } else if g_gutter[n] {
                    border_gutter += 1;
                } else {
                    border_cloth += 1;
                }
            }
        }

        let border_total = border_skin + border_cloth + border_gutter;
        let non_gutter_border = border_skin + border_cloth;
        let comp_lm_verified = has_hoyo_lm && lm_verified_cells * 100 >= comp.len() * 65;
        let enclosed_fill = !touches_edge
            && border_total >= 4
            && border_skin * 100 >= border_total * if comp_lm_verified { 52 } else { 68 };
        // HoYo LightMap-verified skin highlights (`Jahoda` thigh bar `y=272`) bridge cleanly across
        // UV seams when bordered by >= 55% skin; non-LightMap/ZZMI sheets (`Belle`, `Yanagi`) only
        // bridge tiny warm-peach bands (`<= 3.5%` area, `>= 88%` skin border) so white outfits stay safe.
        let seam_bracket_fill = if comp_lm_verified {
            non_gutter_border >= 4
                && border_skin * 100 >= non_gutter_border * 55
                && border_skin >= 4
                && comp.len() <= max_lm_seam_cells
        } else {
            non_gutter_border >= 6
                && border_skin * 100 >= non_gutter_border * 88
                && border_skin >= 6
                && comp.len() <= max_non_lm_seam_cells
        };
        if (comp.len() <= max_hole_cells && enclosed_fill) || seam_bracket_fill {
            for &idx in &comp {
                g_fill[idx] = true;
            }
        }
    }

    if !g_fill.iter().any(|&v| v) {
        return;
    }
    voted
        .par_chunks_mut(width)
        .enumerate()
        .for_each(|(y, row)| {
            let gy = (y / step).min(gh - 1);
            let base = y * width;
            for (x, dst) in row.iter_mut().enumerate() {
                if *dst >= 128 {
                    continue;
                }
                let gx = (x / step).min(gw - 1);
                if g_fill[gy * gw + gx] {
                    let p = (base + x) * 4;
                    let r = color_raw[p];
                    let g = color_raw[p + 1];
                    let b = color_raw[p + 2];
                    let lm_ok = lm_raw.filter(|_| has_hoyo_lm).is_some_and(|lm| {
                        if target_kind == GlossyTargetKind::SrmiLightMap {
                            alpha_matches(lm[p + 3]) && lm[p + 1] >= 50 && lm[p + 2] <= 90
                        } else {
                            alpha_matches(lm[p + 3])
                                && lm[p + 1] >= 80
                                && lm[p] <= 32
                                && lm[p + 2] <= 32
                        }
                    });
                    let warm_ok =
                        r >= 195 && g >= 185 && b >= 178 && r >= g && r.saturating_sub(b) >= 5;
                    if (lm_ok && r >= 232 && g >= 224 && b >= 220) || warm_ok {
                        *dst = 255;
                    }
                }
            }
        });
}

/// Parallel 3x3 majority close followed by a 1px box feather to prevent jagged edges.
fn smooth_and_feather(binary: &[u8], width: usize, height: usize) -> Vec<u8> {
    if width < 3 || height < 3 {
        return binary.to_vec();
    }

    let mut closed = binary.to_vec();
    closed
        .par_chunks_mut(width)
        .enumerate()
        .for_each(|(y, row)| {
            if y == 0 || y == height - 1 {
                return;
            }
            for (x, out) in row.iter_mut().enumerate().take(width - 1).skip(1) {
                let mut hits = 0_u8;
                for dy in -1_isize..=1 {
                    let nr = ((y as isize + dy) as usize) * width;
                    for dx in -1_isize..=1 {
                        let nx = (x as isize + dx) as usize;
                        if binary[nr + nx] >= 128 {
                            hits += 1;
                        }
                    }
                }
                *out = if hits >= 5 { 255 } else { 0 };
            }
        });

    let mut feathered = closed.clone();
    feathered
        .par_chunks_mut(width)
        .enumerate()
        .for_each(|(y, row)| {
            if y == 0 || y == height - 1 {
                return;
            }
            for (x, out) in row.iter_mut().enumerate().take(width - 1).skip(1) {
                let mut sum = 0_u16;
                for dy in -1_isize..=1 {
                    let nr = ((y as isize + dy) as usize) * width;
                    for dx in -1_isize..=1 {
                        let nx = (x as isize + dx) as usize;
                        sum += closed[nr + nx] as u16;
                    }
                }
                *out = (sum / 9) as u8;
            }
        });

    feathered
}
