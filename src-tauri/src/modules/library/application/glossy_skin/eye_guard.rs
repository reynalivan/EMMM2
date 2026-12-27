//! Universal Eye & Iris Protection for Hair Recolor across GIMI, SRMI, HIMI, ZZMI, and EFMI.
//!
//! Three-layer defense:
//! 1. **Exact Mesh-UV Eye Exclusion**: Reads the mod's 3D manifest, finds any draw slice bound to
//!    the target diffuse whose section or toggle condition names an eye part (`$eyes1`, `EyeStar`,
//!    `Iris`, `Pupil`, etc.), skips degenerate 3D triangles, and rasterizes the exact UV triangles
//!    with a safety halo into a zero-mask.
//! 2. **HoYo LightMap Eye-Bucket Guard**: Protects minority flat/unshaded eye material buckets
//!    across all LightMap alpha bands.
//! 3. **Diffuse UV-Island & Embedded-Orb Detector**: Protects both isolated eye islands (sclera +
//!    pupil/iris) and embedded iris orbs inside full-bleed hair quadrants (bright catchlight +
//!    dark rim/pupil).

use super::processor::is_hair_texture_name;
use super::GlossyTargetKind;
use crate::modules::games::api::domain::models::GameType;
use crate::modules::library::application::mod3d::{
    resolve_mod_3d_manifest, Mod3dMeshDraw, Mod3dTextureRole,
};
use crate::modules::library::application::mod_profile::uv_projection::{
    infer_tc_uv_layout, read_uv_pair,
};
use image::RgbaImage;
use std::collections::VecDeque;
use std::path::Path;

const EYE_DRAW_TOKENS: &[&str] = &["eye", "iris", "pupil", "cornea", "sclera", "lash", "brow"];

fn has_eye_draw_token(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    EYE_DRAW_TOKENS.iter().any(|tok| lower.contains(tok))
}

fn normalize_rel_cmp(rel: &str) -> String {
    rel.trim()
        .replace('\\', "/")
        .trim_start_matches("./")
        .to_ascii_lowercase()
}

fn draw_matches_diffuse(draw: &Mod3dMeshDraw, target_diffuse_rel: &str) -> bool {
    let target_norm = normalize_rel_cmp(target_diffuse_rel);
    let target_base = target_norm.rsplit('/').next().unwrap_or(&target_norm);
    draw.textures.iter().any(|t| {
        if t.role != Mod3dTextureRole::Diffuse {
            return false;
        }
        let tn = normalize_rel_cmp(&t.rel_path);
        let tb = tn.rsplit('/').next().unwrap_or(&tn);
        tn == target_norm || tb == target_base
    })
}

fn read_f32_le(buf: &[u8], off: usize) -> Option<f32> {
    let bytes: [u8; 4] = buf.get(off..off + 4)?.try_into().ok()?;
    Some(f32::from_le_bytes(bytes))
}

fn read_u16_le(buf: &[u8], off: usize) -> Option<u16> {
    let bytes: [u8; 2] = buf.get(off..off + 2)?.try_into().ok()?;
    Some(u16::from_le_bytes(bytes))
}

fn read_u32_le(buf: &[u8], off: usize) -> Option<u32> {
    let bytes: [u8; 4] = buf.get(off..off + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

fn read_pos3(vb: &[u8], vidx: usize, vb_stride: usize) -> Option<[f32; 3]> {
    let base = vidx.checked_mul(vb_stride)?;
    let x = read_f32_le(vb, base)?;
    let y = read_f32_le(vb, base + 4)?;
    let z = read_f32_le(vb, base + 8)?;
    if x.is_finite() && y.is_finite() && z.is_finite() {
        Some([x, y, z])
    } else {
        None
    }
}

fn rasterize_uv_triangle(
    out: &mut [u8],
    w: usize,
    h: usize,
    uv0: [f32; 2],
    uv1: [f32; 2],
    uv2: [f32; 2],
) {
    let to_px = |uv: [f32; 2]| -> (f32, f32) {
        let u = uv[0].rem_euclid(1.0);
        let v = uv[1].rem_euclid(1.0);
        (
            u * (w.saturating_sub(1)) as f32,
            v * (h.saturating_sub(1)) as f32,
        )
    };
    let (x0, y0) = to_px(uv0);
    let (x1, y1) = to_px(uv1);
    let (x2, y2) = to_px(uv2);

    // Reject UV seam wrap-around triangles spanning > 45% of the atlas.
    if (x0.max(x1).max(x2) - x0.min(x1).min(x2)) > w as f32 * 0.45
        || (y0.max(y1).max(y2) - y0.min(y1).min(y2)) > h as f32 * 0.45
    {
        return;
    }

    let min_x = (x0.min(x1).min(x2).floor() as isize - 1).clamp(0, w as isize - 1) as usize;
    let max_x = (x0.max(x1).max(x2).ceil() as isize + 1).clamp(0, w as isize - 1) as usize;
    let min_y = (y0.min(y1).min(y2).floor() as isize - 1).clamp(0, h as isize - 1) as usize;
    let max_y = (y0.max(y1).max(y2).ceil() as isize + 1).clamp(0, h as isize - 1) as usize;

    let area = (x1 - x0) * (y2 - y0) - (x2 - x0) * (y1 - y0);
    if area.abs() < 1e-4 {
        for y in min_y..=max_y {
            let row = y * w;
            for x in min_x..=max_x {
                out[row + x] = 255;
            }
        }
        return;
    }
    let inv_area = 1.0 / area;
    for y in min_y..=max_y {
        let py = y as f32 + 0.5;
        let row = y * w;
        for x in min_x..=max_x {
            let px = x as f32 + 0.5;
            let w0 = ((x1 - px) * (y2 - py) - (x2 - px) * (y1 - py)) * inv_area;
            let w1 = ((x2 - px) * (y0 - py) - (x0 - px) * (y2 - py)) * inv_area;
            let w2 = 1.0 - w0 - w1;
            if w0 >= -0.02 && w1 >= -0.02 && w2 >= -0.02 {
                out[row + x] = 255;
            }
        }
    }
}

fn dilate_binary_mask(src: &[u8], w: usize, h: usize, radius: usize) -> Vec<u8> {
    if radius == 0 || w == 0 || h == 0 {
        return src.to_vec();
    }
    crate::modules::library::application::mod_profile::uv_projection::dilate_mask_euclidean(
        src,
        w as u32,
        h as u32,
        radius as f32,
    )
}

fn is_compact_bilateral_eye_pair(
    vb: &[u8],
    vb_stride: usize,
    tris: &[[usize; 3]],
    z_up: bool,
) -> bool {
    if tris.is_empty() || tris.len() > 600 {
        return false;
    }
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut min_z = f32::INFINITY;
    let mut max_z = f32::NEG_INFINITY;
    let mut left_n = 0_usize;
    let mut right_n = 0_usize;
    for &[i0, i1, i2] in tris {
        for idx in [i0, i1, i2] {
            let Some([rx, ry, rz]) = read_pos3(vb, idx, vb_stride) else {
                continue;
            };
            let (x, y, z) = if z_up { (rx, rz, -ry) } else { (rx, ry, rz) };
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
            min_z = min_z.min(z);
            max_z = max_z.max(z);
            if x < -0.015 {
                left_n += 1;
            } else if x > 0.015 {
                right_n += 1;
            }
        }
    }
    if left_n < 6 || right_n < 6 {
        return false;
    }
    let x_span = max_x - min_x;
    let y_span = max_y - min_y;
    let z_span = max_z - min_z;
    // Bilateral anime eye-iris/cornea mesh sitting inside face sockets (width 5..16cm, height <= 8cm, depth <= 8cm).
    (0.05..=0.16).contains(&x_span) && y_span <= 0.085 && z_span <= 0.085 && min_y >= 0.80
}

/// Splits a monolithic GIMI/SRMI `Head` draw into 3D connected triangle islands via Union-Find
/// and extracts compact bilateral eye/iris sub-meshes (either paired across `X = 0` on the front
/// face plane OR a single symmetric bilateral eye pair) while leaving all hair strands untouched.
fn extract_bilateral_eye_islands_from_head_draw(
    vb: &[u8],
    vb_stride: usize,
    tris: &[[usize; 3]],
    z_up: bool,
) -> Vec<[usize; 3]> {
    if tris.len() < 12 || tris.len() > 90_000 {
        return Vec::new();
    }
    let mut head_max_y = f32::NEG_INFINITY;
    let mut vert_to_local: std::collections::HashMap<usize, usize> =
        std::collections::HashMap::with_capacity(tris.len().min(32_768));
    let mut next_local = 0_usize;
    let mut local_tris = Vec::with_capacity(tris.len());
    for &[i0, i1, i2] in tris {
        let l0 = *vert_to_local.entry(i0).or_insert_with(|| {
            let id = next_local;
            next_local += 1;
            id
        });
        let l1 = *vert_to_local.entry(i1).or_insert_with(|| {
            let id = next_local;
            next_local += 1;
            id
        });
        let l2 = *vert_to_local.entry(i2).or_insert_with(|| {
            let id = next_local;
            next_local += 1;
            id
        });
        local_tris.push([l0, l1, l2]);
    }

    let mut parent: Vec<usize> = (0..next_local).collect();
    fn uf_find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    for &[l0, l1, l2] in &local_tris {
        let r0 = uf_find(&mut parent, l0);
        let r1 = uf_find(&mut parent, l1);
        if r0 != r1 {
            parent[r1] = r0;
        }
        let r2 = uf_find(&mut parent, l2);
        let r0b = uf_find(&mut parent, l0);
        if r0b != r2 {
            parent[r2] = r0b;
        }
    }

    struct CompStats {
        tris: Vec<[usize; 3]>,
        min_x: f32,
        max_x: f32,
        min_y: f32,
        max_y: f32,
        min_z: f32,
        max_z: f32,
        cx: f32,
        cy: f32,
        cz: f32,
        v_cnt: usize,
    }
    let mut comps: std::collections::HashMap<usize, CompStats> = std::collections::HashMap::new();
    for (ti, &[l0, _, _]) in local_tris.iter().enumerate() {
        let root = uf_find(&mut parent, l0);
        let tri = tris[ti];
        let entry = comps.entry(root).or_insert_with(|| CompStats {
            tris: Vec::new(),
            min_x: f32::INFINITY,
            max_x: f32::NEG_INFINITY,
            min_y: f32::INFINITY,
            max_y: f32::NEG_INFINITY,
            min_z: f32::INFINITY,
            max_z: f32::NEG_INFINITY,
            cx: 0.0,
            cy: 0.0,
            cz: 0.0,
            v_cnt: 0,
        });
        entry.tris.push(tri);
        for idx in tri {
            if let Some([rx, ry, rz]) = read_pos3(vb, idx, vb_stride) {
                let (x, y, z) = if z_up { (rx, rz, -ry) } else { (rx, ry, rz) };
                head_max_y = head_max_y.max(y);
                entry.min_x = entry.min_x.min(x);
                entry.max_x = entry.max_x.max(x);
                entry.min_y = entry.min_y.min(y);
                entry.max_y = entry.max_y.max(y);
                entry.min_z = entry.min_z.min(z);
                entry.max_z = entry.max_z.max(z);
                entry.cx += x;
                entry.cy += y;
                entry.cz += z;
                entry.v_cnt += 1;
            }
        }
    }
    if !head_max_y.is_finite() || head_max_y < 0.85 {
        return Vec::new();
    }

    // Collect compact single-eye candidate islands sitting in the anime eye-socket band
    // (`0.04..0.32m` below head crown, `0.012 <= |cx| <= 0.072m`, small `<= 6.8cm` orb).
    let mut out = Vec::new();
    let mut single_candidates: Vec<CompStats> = Vec::new();
    for mut c in comps.into_values() {
        if c.tris.len() < 4 || c.tris.len() > 600 || c.v_cnt == 0 {
            continue;
        }
        c.cx /= c.v_cnt as f32;
        c.cy /= c.v_cnt as f32;
        c.cz /= c.v_cnt as f32;
        let x_span = c.max_x - c.min_x;
        let y_span = c.max_y - c.min_y;
        let z_span = c.max_z - c.min_z;
        let in_eye_y = c.cy >= head_max_y - 0.34 && c.cy <= head_max_y - 0.04;
        if !in_eye_y {
            continue;
        }
        if is_compact_bilateral_eye_pair(vb, vb_stride, &c.tris, z_up) {
            out.extend_from_slice(&c.tris);
            continue;
        }
        if (0.012..=0.072).contains(&c.cx.abs())
            && x_span <= 0.068
            && y_span <= 0.068
            && z_span <= 0.068
        {
            single_candidates.push(c);
        }
    }

    // Match symmetric left/right eye-orb pairs across `X = 0` at identical height & depth.
    let mut paired = vec![false; single_candidates.len()];
    for i in 0..single_candidates.len() {
        if paired[i] {
            continue;
        }
        let a = &single_candidates[i];
        for j in (i + 1)..single_candidates.len() {
            if paired[j] {
                continue;
            }
            let b = &single_candidates[j];
            if a.cx * b.cx >= 0.0 {
                continue;
            }
            let sym_x = (a.cx + b.cx).abs() <= 0.022;
            let sym_y = (a.cy - b.cy).abs() <= 0.020;
            let sym_z = (a.cz - b.cz).abs() <= 0.024;
            let similar_size = a.tris.len().min(b.tris.len()) * 2 >= a.tris.len().max(b.tris.len());
            if sym_x && sym_y && sym_z && similar_size {
                paired[i] = true;
                paired[j] = true;
                out.extend_from_slice(&a.tris);
                out.extend_from_slice(&b.tris);
                break;
            }
        }
    }
    out
}

/// Builds an exact UV-space eye exclusion mask (`255` = eye pixel to protect) by reading any
/// eye-labeled draw slices (`$eyes1`, `EyeStar`, `Iris`, etc.) OR compact bilateral eye-socket
/// sub-draws (`<= 1,800` indices inside a Head/Hair draw) bound to `target_diffuse_rel`.
pub(super) fn build_mesh_uv_eye_exclusion_mask(
    mod_root: &Path,
    game_type: GameType,
    target_diffuse_rel: &str,
    width: u32,
    height: u32,
) -> Option<Vec<u8>> {
    let w = width as usize;
    let h = height as usize;
    if w < 16 || h < 16 {
        return None;
    }
    let manifest = resolve_mod_3d_manifest(mod_root, game_type).ok()?;
    let z_up = matches!(game_type, GameType::Zzmi | GameType::Wwmi | GameType::Efmi);
    let candidate_draws: Vec<(&Mod3dMeshDraw, bool)> = manifest
        .draws
        .iter()
        .filter(|d| draw_matches_diffuse(d, target_diffuse_rel))
        .filter_map(|d| {
            let explicit_eye = has_eye_draw_token(&d.section_name)
                || d.condition.as_deref().is_some_and(has_eye_draw_token);
            if explicit_eye {
                return Some((d, true));
            }
            let sec_low = d.section_name.to_ascii_lowercase();
            let is_compact = d.index_count.is_some_and(|c| (12..=1800).contains(&c));
            let is_head_hair_draw = sec_low.contains("head") || sec_low.contains("hair");
            (is_compact || is_head_hair_draw).then_some((d, false))
        })
        .collect();
    if candidate_draws.is_empty() {
        return None;
    }

    let mut combined = vec![0_u8; w * h];
    let mut any_pixels = false;

    for (draw, explicit_eye) in candidate_draws {
        let (Some(vb_ref), Some(ib_ref)) = (&draw.vertex_buffer, &draw.index_buffer) else {
            continue;
        };
        let Ok(vb_bytes) = std::fs::read(mod_root.join(&vb_ref.rel_path)) else {
            continue;
        };
        let Ok(ib_bytes) = std::fs::read(mod_root.join(&ib_ref.rel_path)) else {
            continue;
        };
        let vb_stride = vb_ref.stride.unwrap_or(40) as usize;
        if vb_stride < 12 || vb_bytes.len() < vb_stride {
            continue;
        }
        let vcount = vb_bytes.len() / vb_stride;
        let is_r32 = ib_ref
            .format
            .as_deref()
            .map(|f| f.to_ascii_uppercase().contains("R32"))
            .unwrap_or_else(|| vcount > 65_535);
        let idx_bytes = if is_r32 { 4 } else { 2 };
        let total_indices = ib_bytes.len() / idx_bytes;
        let start = draw.start_index as usize;
        if start >= total_indices {
            continue;
        }
        let count = draw
            .index_count
            .map(|c| (c as usize).min(total_indices - start))
            .unwrap_or(total_indices - start);
        if count < 3 {
            continue;
        }

        let (tc_bytes, tc_stride) = if let Some(tc_ref) = &draw.texcoord_buffer {
            let Ok(bytes) = std::fs::read(mod_root.join(&tc_ref.rel_path)) else {
                continue;
            };
            let inferred = tc_ref
                .stride
                .map(|s| s as usize)
                .filter(|&s| s >= 4)
                .or_else(|| (vcount > 0 && bytes.len() % vcount == 0).then(|| bytes.len() / vcount))
                .unwrap_or(0);
            if inferred < 4 {
                continue;
            }
            (bytes, inferred)
        } else {
            continue;
        };

        // Collect valid non-degenerate 3D triangles first.
        let mut tris: Vec<[usize; 3]> = Vec::new();
        let mut sample_verts: Vec<usize> = Vec::new();
        for t in (0..count / 3).map(|k| start + k * 3) {
            let read_idx = |pos: usize| -> Option<usize> {
                let raw = if is_r32 {
                    read_u32_le(&ib_bytes, pos * 4)? as i64
                } else {
                    read_u16_le(&ib_bytes, pos * 2)? as i64
                };
                let shifted = raw + draw.base_vertex as i64;
                (shifted >= 0 && (shifted as usize) < vcount).then_some(shifted as usize)
            };
            let (Some(i0), Some(i1), Some(i2)) = (read_idx(t), read_idx(t + 1), read_idx(t + 2))
            else {
                continue;
            };
            if i0 == i1 || i1 == i2 || i0 == i2 {
                continue;
            }
            let (Some(p0), Some(p1), Some(p2)) = (
                read_pos3(&vb_bytes, i0, vb_stride),
                read_pos3(&vb_bytes, i1, vb_stride),
                read_pos3(&vb_bytes, i2, vb_stride),
            ) else {
                continue;
            };
            let e1 = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
            let e2 = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
            let cx = e1[1] * e2[2] - e1[2] * e2[1];
            let cy = e1[2] * e2[0] - e1[0] * e2[2];
            let cz = e1[0] * e2[1] - e1[1] * e2[0];
            let area2 = (cx * cx + cy * cy + cz * cz).sqrt();
            if area2 < 1e-7 {
                continue;
            }
            tris.push([i0, i1, i2]);
            if sample_verts.len() < 48 {
                sample_verts.push(i0);
            }
        }
        if tris.is_empty() {
            continue;
        }
        let eye_tris: Vec<[usize; 3]> =
            if explicit_eye || is_compact_bilateral_eye_pair(&vb_bytes, vb_stride, &tris, z_up) {
                tris
            } else {
                // Monolithic Head/Hair draw (e.g. GIMI Furina/Charlotte/Ganyu/Ayaka/Kirara where
                // 3D eye irises are packed as tiny disconnected bilateral sub-meshes inside Head):
                // split by 3D vertex connectivity (Union-Find) and isolate symmetric front eye pairs!
                extract_bilateral_eye_islands_from_head_draw(&vb_bytes, vb_stride, &tris, z_up)
            };
        if eye_tris.is_empty() {
            continue;
        }
        let Some((uv_off, is_f16)) = infer_tc_uv_layout(&tc_bytes, tc_stride, &sample_verts) else {
            continue;
        };

        let mut draw_mask = vec![0_u8; w * h];
        for [i0, i1, i2] in eye_tris {
            let (Some(uv0), Some(uv1), Some(uv2)) = (
                read_uv_pair(&tc_bytes, i0, tc_stride, uv_off, is_f16),
                read_uv_pair(&tc_bytes, i1, tc_stride, uv_off, is_f16),
                read_uv_pair(&tc_bytes, i2, tc_stride, uv_off, is_f16),
            ) else {
                continue;
            };
            rasterize_uv_triangle(&mut draw_mask, w, h, uv0, uv1, uv2);
        }

        // Safety guard: never wipe > 30% of the atlas if a mod mislabels a giant mesh with `eye`.
        let hits = draw_mask.iter().filter(|&&v| v > 0).count();
        if hits > 0 && hits * 100 <= w * h * 30 {
            let radius = (w.max(h) / 128).clamp(3, 8);
            let dilated = dilate_binary_mask(&draw_mask, w, h, radius);
            for (dst, &src) in combined.iter_mut().zip(dilated.iter()) {
                if src > 0 {
                    *dst = 255;
                }
            }
            any_pixels = true;
        }
    }

    any_pixels.then_some(combined)
}

/// Protects eye irises, pupils, catchlights, and sclera inside `Head` / `Hair` / `BodyDiffuse`
/// sheets across ALL 4 games (GIMI, SRMI, HIMI, ZZMI, EFMI) so Hair Recolor NEVER tints eyes:
/// 1. Exact Mesh-UV Eye Exclusion (when `mod_root` + `diff_rel` match eye draw slices).
/// 2. HoYo LightMap flat-mat / unshaded minority eye alpha-buckets (all alpha bands `0..8`).
/// 3. Universal diffuse UV-island eye detector (sclera + pupil/iris OR compact iris disk) AND
///    embedded iris-orb detector for eyes sitting inside full-bleed hair backgrounds.
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_eye_material_guard(
    mask: &mut [u8],
    diff_img: &RgbaImage,
    lm_ref: &RgbaImage,
    rel_lower: &str,
    game_type: GameType,
    target_kind: GlossyTargetKind,
    mod_root: Option<&Path>,
    target_diffuse_rel: Option<&str>,
) {
    let (dw, dh) = diff_img.dimensions();
    let w_usize = dw as usize;
    let h_usize = dh as usize;
    let total = w_usize * h_usize;
    if total == 0 || mask.len() != total {
        return;
    }

    // Pass 0: Exact Mesh-UV Eye Exclusion Mask (catches `$eyes1/$eyes2/$eyes3`, `EyeStar`, etc.
    // even when embedded inside a full-bleed hair background with zero black UV gutter).
    if let (Some(root), Some(diff_rel)) = (mod_root, target_diffuse_rel) {
        if let Some(uv_eye_mask) =
            build_mesh_uv_eye_exclusion_mask(root, game_type, diff_rel, dw, dh)
        {
            for (m, &ex) in mask.iter_mut().zip(uv_eye_mask.iter()) {
                if ex > 0 {
                    *m = 0;
                }
            }
        }
    }

    // Pass 1: HoYo LightMap eye/flat-mat bucket guard (GIMI, SRMI, HIMI — all alpha buckets!).
    if is_hair_texture_name(rel_lower, game_type)
        && matches!(
            target_kind,
            GlossyTargetKind::GimiLightMap
                | GlossyTargetKind::SrmiLightMap
                | GlossyTargetKind::HimiLightMap
        )
    {
        let (lw, lh) = lm_ref.dimensions();
        let lm_raw = lm_ref.as_raw();
        let total_lm = (lw as usize) * (lh as usize);
        if total_lm > 0 {
            let mut alpha_counts = [0_usize; 8];
            let mut flat_counts = [0_usize; 8];
            let mut neutral_eye_counts = [0_usize; 8];
            for i in 0..total_lm {
                let p = i * 4;
                let r = lm_raw[p];
                let g = lm_raw[p + 1];
                let b = lm_raw[p + 2];
                let a_bucket = (lm_raw[p + 3] / 32) as usize;
                alpha_counts[a_bucket] += 1;
                if r <= 32 && g <= 24 && b <= 32 {
                    flat_counts[a_bucket] += 1;
                } else if r <= 16 && b <= 16 && (122..=134).contains(&g) {
                    neutral_eye_counts[a_bucket] += 1;
                }
            }
            let dom_alpha = alpha_counts
                .iter()
                .enumerate()
                .max_by_key(|(_, &c)| c)
                .map(|(b, _)| b)
                .unwrap_or(7);
            let mut protect_flat_bucket = [false; 8];
            let mut protect_neutral_bucket = [false; 8];
            let mut any_lm_eye = false;
            for b in 0..8 {
                if flat_counts[b] > 0 && flat_counts[b] * 100 <= total_lm * 12 {
                    protect_flat_bucket[b] = true;
                    any_lm_eye = true;
                }
                if b != dom_alpha
                    && neutral_eye_counts[b] > 0
                    && neutral_eye_counts[b] * 100 <= total_lm * 10
                {
                    protect_neutral_bucket[b] = true;
                    any_lm_eye = true;
                }
            }
            if any_lm_eye {
                for y in 0..h_usize {
                    let ly = (y * lh as usize) / h_usize;
                    let row_off = y * w_usize;
                    for x in 0..w_usize {
                        let idx = row_off + x;
                        if mask[idx] == 0 {
                            continue;
                        }
                        let lx = (x * lw as usize) / w_usize;
                        let p = (ly * lw as usize + lx) * 4;
                        let r = lm_raw[p];
                        let g = lm_raw[p + 1];
                        let b = lm_raw[p + 2];
                        let ab = (lm_raw[p + 3] / 32) as usize;
                        if (protect_flat_bucket[ab] && r <= 32 && g <= 24 && b <= 32)
                            || (protect_neutral_bucket[ab]
                                && r <= 16
                                && b <= 16
                                && (122..=134).contains(&g))
                        {
                            mask[idx] = 0;
                        }
                    }
                }
            }
        }
    }

    // Pass 2 & Pass 3: Universal Diffuse UV-island eye/iris & embedded iris-orb detectors.
    // Skip strictly on pure non-face `*Body*` atlases (`JahodaBodyADiffuse.dds`) where eyes never
    // live — otherwise pure-white `(255,255,255)` UV canvas gutters touching dark-brown hair +
    // pink streaks false-trigger `is_sclera_eye` and wipe real hair cells (`80/142` cells).
    let file_name = rel_lower.rsplit(['/', '\\']).next().unwrap_or(rel_lower);
    let is_non_face_body_atlas = file_name.contains("body")
        && !file_name.contains("face")
        && !file_name.contains("eye")
        && !file_name.contains("head")
        && !file_name.contains("hair");
    if is_non_face_body_atlas || w_usize < 16 || h_usize < 16 {
        return;
    }
    let max_dim = w_usize.max(h_usize);
    let step = if max_dim > 128 {
        max_dim.div_ceil(128)
    } else {
        1
    };
    let gw = w_usize.div_ceil(step);
    let gh = h_usize.div_ceil(step);
    let gtotal = gw * gh;
    if gtotal < 64 {
        return;
    }
    let diff_raw = diff_img.as_raw();
    let mut active = vec![false; gtotal];
    for gy in 0..gh {
        let sy = (gy * step).min(h_usize - 1);
        for gx in 0..gw {
            let sx = (gx * step).min(w_usize - 1);
            let idx = sy * w_usize + sx;
            if mask[idx] == 0 {
                continue;
            }
            let p = idx * 4;
            let sum = diff_raw[p] as u16 + diff_raw[p + 1] as u16 + diff_raw[p + 2] as u16;
            if sum > 12 {
                active[gy * gw + gx] = true;
            }
        }
    }

    let mut visited = vec![false; gtotal];
    let mut eye_grid = vec![false; gtotal];
    let mut queue = VecDeque::new();
    let mut comp = Vec::new();
    let min_eye_cells = (gtotal / 900).max(4);
    let max_eye_cells = (gtotal * 14) / 100;
    let mut any_eye_island = false;

    for start in 0..gtotal {
        if !active[start] || visited[start] {
            continue;
        }
        visited[start] = true;
        queue.clear();
        comp.clear();
        queue.push_back(start);

        let mut min_x = usize::MAX;
        let mut max_x = 0_usize;
        let mut min_y = usize::MAX;
        let mut max_y = 0_usize;
        let mut sclera_px = 0_usize;
        let mut pupil_px = 0_usize;
        let mut catchlight_px = 0_usize;
        let mut iris_px = 0_usize;

        while let Some(cur) = queue.pop_front() {
            comp.push(cur);
            let gx = cur % gw;
            let gy = cur / gw;
            min_x = min_x.min(gx);
            max_x = max_x.max(gx);
            min_y = min_y.min(gy);
            max_y = max_y.max(gy);

            let sy = (gy * step).min(h_usize - 1);
            let sx = (gx * step).min(w_usize - 1);
            let p = (sy * w_usize + sx) * 4;
            let r = diff_raw[p];
            let g = diff_raw[p + 1];
            let b = diff_raw[p + 2];
            let max_c = r.max(g).max(b);
            let min_c = r.min(g).min(b);
            let chroma = max_c.saturating_sub(min_c);
            let luma = 0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32;

            let is_white_border_gutter =
                min_c >= 250 && chroma <= 4 && (gx == 0 || gx + 1 == gw || gy == 0 || gy + 1 == gh);
            if min_c >= 210 && chroma <= 22 && !is_white_border_gutter {
                sclera_px += 1;
            }
            if min_c >= 238 && chroma <= 14 {
                catchlight_px += 1;
            }
            if luma < 60.0 {
                pupil_px += 1;
            } else if chroma >= 28 && !(min_c >= 210 && chroma <= 22) {
                iris_px += 1;
            }

            let neighbors = [
                (gx > 0).then(|| cur - 1),
                (gx + 1 < gw).then(|| cur + 1),
                (gy > 0).then(|| cur - gw),
                (gy + 1 < gh).then(|| cur + gw),
            ];
            for n in neighbors.into_iter().flatten() {
                if active[n] && !visited[n] {
                    visited[n] = true;
                    queue.push_back(n);
                }
            }
        }

        let area = comp.len();
        if area < min_eye_cells || area > max_eye_cells {
            continue;
        }
        let bw = (max_x - min_x + 1) as f32;
        let bh = (max_y - min_y + 1) as f32;
        let aspect = (bw / bh.max(1.0)).max(bh / bw.max(1.0));
        if aspect > 2.8 {
            continue;
        }
        let area_f = area as f32;
        let sclera_ratio = sclera_px as f32 / area_f;
        let pupil_ratio = pupil_px as f32 / area_f;
        let iris_ratio = iris_px as f32 / area_f;
        let area_pct = (area_f / gtotal as f32) * 100.0;

        let is_sclera_eye = (sclera_ratio >= 0.04 && pupil_ratio >= 0.04)
            || (sclera_ratio >= 0.06 && iris_ratio >= 0.12);
        let is_iris_disk =
            area_pct <= 6.5 && pupil_ratio >= 0.06 && catchlight_px >= 1 && iris_ratio >= 0.14;

        if is_sclera_eye || is_iris_disk {
            any_eye_island = true;
            for &cell in &comp {
                let cx = (cell % gw) as isize;
                let cy = (cell / gw) as isize;
                for dy in -2_isize..=2 {
                    let ny = cy + dy;
                    if ny < 0 || ny >= gh as isize {
                        continue;
                    }
                    for dx in -2_isize..=2 {
                        let nx = cx + dx;
                        if nx < 0 || nx >= gw as isize {
                            continue;
                        }
                        eye_grid[ny as usize * gw + nx as usize] = true;
                    }
                }
            }
        }
    }

    // Pass 3: Embedded Iris-Orb guard for full-bleed hair sheets (no black UV gutter around eye).
    // Finds compact dark-rimmed pupil/iris clusters directly touching a bright white catchlight.
    let mut dark_rim = vec![false; gtotal];
    let mut bright_catch = vec![false; gtotal];
    for gy in 0..gh {
        let sy = (gy * step).min(h_usize - 1);
        for gx in 0..gw {
            let sx = (gx * step).min(w_usize - 1);
            let idx = sy * w_usize + sx;
            if mask[idx] == 0 {
                continue;
            }
            let p = idx * 4;
            let r = diff_raw[p];
            let g = diff_raw[p + 1];
            let b = diff_raw[p + 2];
            let min_c = r.min(g).min(b);
            let max_c = r.max(g).max(b);
            let chroma = max_c.saturating_sub(min_c);
            let luma = 0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32;
            if luma < 45.0 {
                dark_rim[gy * gw + gx] = true;
            }
            // Match both pure-white eye catchlights AND warm glowing specular iris domes
            // (e.g. Amber's golden iris core above a dark lower U-cup rim).
            if (min_c >= 235 && chroma <= 18) || (luma >= 212.0 && max_c >= 242) {
                bright_catch[gy * gw + gx] = true;
            }
        }
    }
    let mut visited_orb = vec![false; gtotal];
    for start in 0..gtotal {
        if !dark_rim[start] || visited_orb[start] {
            continue;
        }
        visited_orb[start] = true;
        queue.clear();
        comp.clear();
        queue.push_back(start);
        let mut min_x = usize::MAX;
        let mut max_x = 0_usize;
        let mut min_y = usize::MAX;
        let mut max_y = 0_usize;
        while let Some(cur) = queue.pop_front() {
            comp.push(cur);
            let gx = cur % gw;
            let gy = cur / gw;
            min_x = min_x.min(gx);
            max_x = max_x.max(gx);
            min_y = min_y.min(gy);
            max_y = max_y.max(gy);
            for dy in -1_isize..=1 {
                let ny = gy as isize + dy;
                if ny < 0 || ny >= gh as isize {
                    continue;
                }
                for dx in -1_isize..=1 {
                    let nx = gx as isize + dx;
                    if nx < 0 || nx >= gw as isize {
                        continue;
                    }
                    let n = ny as usize * gw + nx as usize;
                    if dark_rim[n] && !visited_orb[n] {
                        visited_orb[n] = true;
                        queue.push_back(n);
                    }
                }
            }
        }
        let bw = max_x - min_x + 1;
        let bh = max_y - min_y + 1;
        // Compact circular/oval dark iris rim (3..16 cells on 128px grid, aspect <= 2.2) with
        // an interior or adjacent bright catchlight dot.
        if bw < 3 || bh < 3 || bw > 16 || bh > 16 {
            continue;
        }
        let aspect = (bw as f32 / bh as f32).max(bh as f32 / bw as f32);
        if aspect > 2.2 {
            continue;
        }
        let x0 = min_x.saturating_sub(2);
        let x1 = (max_x + 2).min(gw - 1);
        let y0 = min_y.saturating_sub(6);
        let y1 = (max_y + 2).min(gh - 1);
        let mut catch_hits = 0_usize;
        for gy in y0..=y1 {
            for gx in x0..=x1 {
                if bright_catch[gy * gw + gx] {
                    catch_hits += 1;
                }
            }
        }
        if (1..=64).contains(&catch_hits) {
            any_eye_island = true;
            for gy in y0..=y1 {
                for gx in x0..=x1 {
                    eye_grid[gy * gw + gx] = true;
                }
            }
        }
    }

    if !any_eye_island {
        return;
    }
    for y in 0..h_usize {
        let gy = (y / step).min(gh - 1);
        let row_off = y * w_usize;
        for x in 0..w_usize {
            let idx = row_off + x;
            if mask[idx] == 0 {
                continue;
            }
            let gx = (x / step).min(gw - 1);
            if eye_grid[gy * gw + gx] {
                mask[idx] = 0;
            }
        }
    }
}

/// Spatial UV-island Eye & Shaded-Sclera protector specifically for `FaceDiffuse` (and baked-face
/// `Head` / EFMI atlases).
///
/// Replaces naive per-pixel white/saturation cutoffs (which falsely carved white patches out of
/// pale porcelain cheeks/noses like `Zibai` while letting shaded upper sclera around `Kirara` and
/// `Klee`'s irises turn dark brown and visually bloat their eyes):
/// 1. Seeds dark lashes/pupils (`luma < 66`) and colored iris cores (cool hues or vivid gold/red).
/// 2. Flood-fills ONLY **connected bright + shaded eye sclera** (`min_c >= 175, chroma <= 26,
///    luma >= 186`) touching a detected dark lash/iris seed within a bounded eye-socket radius.
/// 3. Applies a soft Euclidean feather (`imageproc`) so irises & eye whites remain crisp and
///    original size while pale cheeks/noses stay 100% smoothly tanned.
pub(super) fn exclude_face_eye_islands(mask: &mut [u8], face_img: &RgbaImage) {
    let (w, h) = face_img.dimensions();
    let w_usize = w as usize;
    let h_usize = h as usize;
    let total = w_usize * h_usize;
    if total < 256 || mask.len() != total {
        return;
    }

    let max_dim = w_usize.max(h_usize);
    let step = if max_dim > 256 {
        max_dim.div_ceil(256)
    } else {
        1
    };
    let gw = w_usize.div_ceil(step);
    let gh = h_usize.div_ceil(step);
    let gtotal = gw * gh;
    let raw = face_img.as_raw();

    // 1 = dark lash/pupil/iris core, 2 = bright or shaded eye sclera candidate.
    let mut kind = vec![0_u8; gtotal];
    for gy in 0..gh {
        let sy = (gy * step).min(h_usize - 1);
        for gx in 0..gw {
            let sx = (gx * step).min(w_usize - 1);
            let p = (sy * w_usize + sx) * 4;
            let r = raw[p];
            let g = raw[p + 1];
            let b = raw[p + 2];
            let max_c = r.max(g).max(b);
            let min_c = r.min(g).min(b);
            let chroma = max_c.saturating_sub(min_c);
            let luma = 0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32;
            let is_cool_iris = b > r.saturating_add(5) || g > r.saturating_add(9);
            let sat = if max_c > 0 {
                chroma as f32 / max_c as f32
            } else {
                0.0
            };
            let is_vivid_gold_or_crimson = (r.saturating_sub(b) > 76 && g.saturating_sub(b) > 44)
                || (sat > 0.66 && r.saturating_sub(g) > 68)
                || (sat > 0.48 && r.saturating_sub(g) > 46 && luma < 145.0);
            if luma < 66.0 || is_cool_iris || is_vivid_gold_or_crimson {
                kind[gy * gw + gx] = 1;
            } else if (min_c >= 175 && chroma <= 26 && luma >= 186.0)
                || (min_c >= 122 && chroma <= 28 && luma >= 132.0 && (r as i32 - b as i32) <= 14)
            {
                // Covers both pure-white sclera AND shaded cool/neutral upper sclera under thick
                // eyelashes (`Klee`, `Kirara`), without matching warm peach cheek skin (`r - b > 14`).
                kind[gy * gw + gx] = 2;
            }
        }
    }

    // Flood-fill sclera candidates ONLY from pixels directly touching a dark lash/iris seed,
    // bounded to a compact eye-socket radius (`<= 14%` of texture span) so pale foreheads/cheeks
    // touching an eyebrow never leak into the sclera mask (`Zibai` guard!).
    let max_eye_radius = ((gw.max(gh) as f32) * 0.14).round().max(10.0) as isize;
    let max_sclera_area = (gtotal * 9) / 100;
    let mut visited = vec![false; gtotal];
    let mut eye_exclude = vec![0_u8; gtotal];
    let mut queue = VecDeque::new();
    let mut comp = Vec::new();

    for start in 0..gtotal {
        if kind[start] != 2 || visited[start] {
            continue;
        }
        // Only start a sclera component if it touches a dark lash/pupil/iris pixel.
        let sx = start % gw;
        let sy = start / gw;
        let mut touches_dark_seed = false;
        'touch: for dy in -1_isize..=1 {
            let ny = sy as isize + dy;
            if ny < 0 || ny >= gh as isize {
                continue;
            }
            for dx in -1_isize..=1 {
                let nx = sx as isize + dx;
                if nx < 0 || nx >= gw as isize {
                    continue;
                }
                if kind[ny as usize * gw + nx as usize] == 1 {
                    touches_dark_seed = true;
                    break 'touch;
                }
            }
        }
        if !touches_dark_seed {
            continue;
        }

        visited[start] = true;
        queue.clear();
        comp.clear();
        queue.push_back(start);
        let mut min_x = sx;
        let mut max_x = sx;
        let mut min_y = sy;
        let mut max_y = sy;
        let mut dark_border_hits = 0_usize;
        let mut other_border_hits = 0_usize;

        while let Some(cur) = queue.pop_front() {
            comp.push(cur);
            let cx = cur % gw;
            let cy = cur / gw;
            min_x = min_x.min(cx);
            max_x = max_x.max(cx);
            min_y = min_y.min(cy);
            max_y = max_y.max(cy);
            if comp.len() > max_sclera_area {
                break;
            }
            for (nx_opt, ny_opt) in [
                (cx.checked_sub(1), Some(cy)),
                ((cx + 1 < gw).then_some(cx + 1), Some(cy)),
                (Some(cx), cy.checked_sub(1)),
                (Some(cx), (cy + 1 < gh).then_some(cy + 1)),
            ] {
                let (Some(nx), Some(ny)) = (nx_opt, ny_opt) else {
                    continue;
                };
                let n = ny * gw + nx;
                if kind[n] == 1 {
                    dark_border_hits += 1;
                } else if kind[n] == 2 {
                    if !visited[n] {
                        visited[n] = true;
                        queue.push_back(n);
                    }
                } else {
                    other_border_hits += 1;
                }
            }
        }

        let bw = (max_x - min_x + 1) as isize;
        let bh = (max_y - min_y + 1) as isize;
        let total_border = dark_border_hits + other_border_hits;
        // Scale-invariant perimeter ratio (`dark_border_hits >= 22%` of total border) protects
        // large Loli anime eyes (`Klee`, `Nahida`) where area grows as r^2 while perimeter grows as r.
        let is_compact_eye_sclera = comp.len() >= 4
            && comp.len() <= max_sclera_area
            && bw <= max_eye_radius * 2
            && bh <= max_eye_radius * 2
            && dark_border_hits >= 4
            && total_border > 0
            && dark_border_hits * 100 >= total_border * 22;
        if is_compact_eye_sclera {
            for &cell in &comp {
                eye_exclude[cell] = 255;
            }
        }
    }

    if !eye_exclude.iter().any(|&v| v > 0) {
        return;
    }

    // Soft circular Euclidean halo (`imageproc`): full exclusion 1.0 cell around iris/sclera,
    // smoothly feathering out to 2.8 cells so zero dark brown seam rings appear at the sclera rim.
    let feathered =
        crate::modules::library::application::mod_profile::uv_projection::feather_mask_euclidean(
            &eye_exclude,
            gw as u32,
            gh as u32,
            1.0,
            2.8,
        );

    for y in 0..h_usize {
        let gy = (y / step).min(gh - 1);
        let row_off = y * w_usize;
        for x in 0..w_usize {
            let idx = row_off + x;
            if mask[idx] == 0 {
                continue;
            }
            let gx = (x / step).min(gw - 1);
            let ex = feathered[gy * gw + gx];
            if ex > 0 {
                let keep = 255_u16.saturating_sub(ex as u16);
                mask[idx] = ((mask[idx] as u16 * keep) / 255) as u8;
            }
        }
    }
}
