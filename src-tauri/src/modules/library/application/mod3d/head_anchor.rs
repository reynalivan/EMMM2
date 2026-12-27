//! Authoritative 3D Head & Neck Anchor Deep Module (Studio Brain V6).
//!
//! Replaces 6 fragmented Rust/TS neck-anchor heuristics with a single 3-tier solver operating
//! strictly over active default draws in canonical Y-up meter space:
//!
//! 1. **Tier 1 (`BlendBone`)**: Dominant skinning bone clusters from `Blend.buf` / embedded VB0,
//!    anchored strictly against the continuous-torso shoulder line (immune to hats, ears, tails).
//! 2. **Tier 2 (`BodyNeckLoop`)**: Spatially-welded open boundary neck loop strictly on `Body`
//!    draws (zero hair/hat/tail triangle soup contamination), validated against shoulder bounds.
//! 3. **Tier 3 (`CavitySilhouette`)**: Horizontal X-width neck pinch fallback above shoulders.
//!
//! Also runs the `parry3d` 5x5 own-face occupancy probe anchored to the validated `HeadAnchor`
//! and checks GIMI's unbound `*Face*Diffuse*.dds` override rule so `base_assets` has one single
//! source of truth.

use super::mesh_decoder::{
    active_default_draws, is_external_buffer_path, read_draw_buffers, to_canonical_yup,
    BufferFileCache, DecodeOptions,
};
use super::types::{Mod3dHeadAnchor, Mod3dHeadAnchorSource, Mod3dManifest, Mod3dMeshDraw};
use crate::modules::games::api::domain::models::GameType;
use crate::modules::library::application::body_shape::{
    bone_analyzer, is_combined_draw_vb_stride, BLEND_STRIDE, EFMI_BLEND_STRIDE,
};
use crate::modules::library::application::mod_profile::{mesh_topology, ModProfile};
use std::collections::{HashMap, HashSet};
use std::path::Path;

const MAX_ANCHOR_TRIS: usize = 65_000;

/// Per-bone 3D bounding & centroid summary in canonical Y-up meter space.
#[derive(Debug, Clone)]
pub struct BoneClusterStats {
    pub bone_id: u16,
    pub vertex_count: usize,
    pub center: [f32; 3],
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub p80_y: f32,
}

impl BoneClusterStats {
    #[inline]
    pub fn span_x(&self) -> f32 {
        self.max[0] - self.min[0]
    }

    #[inline]
    pub fn span_y(&self) -> f32 {
        self.max[1] - self.min[1]
    }

    #[inline]
    pub fn span_z(&self) -> f32 {
        self.max[2] - self.min[2]
    }
}

/// Computes per-bone 3D cluster statistics from decoded Y-up positions and 4-bone skinning data
/// by assigning each vertex to its dominant bone (`weight >= min_weight`).
pub fn compute_bone_clusters(
    positions_yup: &[[f32; 3]],
    blend_weights: &[[f32; 4]],
    blend_indices: &[[u16; 4]],
    min_weight: f32,
    min_verts: usize,
) -> Vec<BoneClusterStats> {
    if positions_yup.len() != blend_weights.len() || positions_yup.len() != blend_indices.len() {
        return Vec::new();
    }
    struct Acc {
        count: usize,
        sum: [f64; 3],
        min: [f32; 3],
        max: [f32; 3],
        ys: Vec<f32>,
    }
    let mut map: HashMap<u16, Acc> = HashMap::new();
    for i in 0..positions_yup.len() {
        let p = positions_yup[i];
        let ws = blend_weights[i];
        let bs = blend_indices[i];
        let mut best_w = 0.0_f32;
        let mut best_b = 0_u16;
        for slot in 0..4 {
            if ws[slot] > best_w {
                best_w = ws[slot];
                best_b = bs[slot];
            }
        }
        if best_w < min_weight {
            continue;
        }
        let entry = map.entry(best_b).or_insert_with(|| Acc {
            count: 0,
            sum: [0.0; 3],
            min: [f32::INFINITY; 3],
            max: [f32::NEG_INFINITY; 3],
            ys: Vec::new(),
        });
        entry.count += 1;
        entry.sum[0] += p[0] as f64;
        entry.sum[1] += p[1] as f64;
        entry.sum[2] += p[2] as f64;
        for axis in 0..3 {
            entry.min[axis] = entry.min[axis].min(p[axis]);
            entry.max[axis] = entry.max[axis].max(p[axis]);
        }
        entry.ys.push(p[1]);
    }

    let mut out = Vec::with_capacity(map.len());
    for (bone_id, mut acc) in map {
        if acc.count < min_verts {
            continue;
        }
        acc.ys.sort_by(|a, b| a.total_cmp(b));
        let p80_idx = ((acc.ys.len() as f32 * 0.80) as usize).min(acc.ys.len() - 1);
        let inv = 1.0 / acc.count as f64;
        out.push(BoneClusterStats {
            bone_id,
            vertex_count: acc.count,
            center: [
                (acc.sum[0] * inv) as f32,
                (acc.sum[1] * inv) as f32,
                (acc.sum[2] * inv) as f32,
            ],
            min: acc.min,
            max: acc.max,
            p80_y: acc.ys[p80_idx],
        });
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DrawRole {
    Body,
    HeadHair,
    MixedOrGeneric,
    SkipWeaponProp,
}

fn classify_draw_role(draw: &Mod3dMeshDraw) -> DrawRole {
    let mut hay = String::with_capacity(96);
    hay.push_str(&draw.section_name.to_ascii_lowercase());
    hay.push(' ');
    if let Some(ref vb) = draw.vertex_buffer {
        hay.push_str(&vb.rel_path.to_ascii_lowercase());
        hay.push(' ');
    }
    if let Some(ref ib) = draw.index_buffer {
        hay.push_str(&ib.rel_path.to_ascii_lowercase());
    }

    const SKIP_TOKENS: &[&str] = &[
        "weapon",
        "sword",
        "claymore",
        "pole",
        "bow",
        "catalyst",
        "gun",
        "blade",
        "chainsaw",
        "staff",
        "prop",
        "bangboo",
        "effect",
        "shadow",
        "glider",
        "wing",
        "halo",
        "summon",
        "partner",
        "pet",
        "skill",
        "projectile",
    ];
    if SKIP_TOKENS.iter().any(|t| hay.contains(t)) {
        return DrawRole::SkipWeaponProp;
    }

    const HEAD_TOKENS: &[&str] = &[
        "hair", "head", "bang", "braid", "ponytail", "hat", "hood", "cap", "horn", "glasses",
        "goggle", "face", "eye", "brow", "mask", "helmet", "crown",
    ];
    const BODY_TOKENS: &[&str] = &[
        "body",
        "dress",
        "torso",
        "suit",
        "cloth",
        "legs",
        "skirt",
        "bikini",
        "swimsuit",
        "component0",
        "component_0",
        "armor",
        "coat",
        "jacket",
        "shirt",
        "shorts",
        "pants",
    ];

    let has_head = HEAD_TOKENS.iter().any(|t| hay.contains(t));
    let has_body = BODY_TOKENS.iter().any(|t| hay.contains(t));
    match (has_body, has_head) {
        (true, false) => DrawRole::Body,
        (false, true) => DrawRole::HeadHair,
        _ => DrawRole::MixedOrGeneric,
    }
}

/// Finds the anatomical shoulder height (`shoulder_y`) immune to wide-brim hats, halos, and
/// rear tails by requiring continuous solid torso width (`>= 0.135m`) underneath the shoulder line.
fn detect_shoulder_line_y(core_pts: &[[f32; 3]], foot_y: f32, raw_top_y: f32) -> f32 {
    const BIN_H: f32 = 0.04;
    let span = (raw_top_y - foot_y).max(0.5);
    let y_start = foot_y + (span * 0.40).max(0.42);
    let n_bins = (((raw_top_y - y_start) / BIN_H).ceil() as usize).clamp(4, 64);
    let mut bin_xs: Vec<Vec<f32>> = vec![Vec::new(); n_bins];
    for &[x, y, _] in core_pts {
        if y < y_start || y > raw_top_y || x.abs() > 0.30 {
            continue;
        }
        let idx = (((y - y_start) / BIN_H) as usize).min(n_bins - 1);
        bin_xs[idx].push(x);
    }

    let mut widths: Vec<Option<f32>> = vec![None; n_bins];
    for (i, xs) in bin_xs.iter_mut().enumerate() {
        if xs.len() >= 4 {
            xs.sort_by(|a, b| a.total_cmp(b));
            let lo = xs[(xs.len() * 5) / 100];
            let hi = xs[((xs.len() * 95) / 100).min(xs.len() - 1)];
            widths[i] = Some(hi - lo);
        }
    }

    // Scan top-down for the highest shoulder shelf (>= 0.19m wide) backed by solid torso
    // slices beneath it within 24cm (handles both dense meshes and coarse edge-loop spacing,
    // while rejecting wide-brim hats floating above a narrow neck or empty gap!).
    for i in (2..n_bins).rev() {
        let Some(w) = widths[i] else {
            continue;
        };
        if w < 0.19 {
            continue;
        }
        let mut solid_below = 0_usize;
        let mut narrow_neck_gap = false;
        let lookback = i.min(6);
        for step in 1..=lookback {
            if let Some(wb) = widths[i - step] {
                if step <= 3 && wb < 0.125 {
                    narrow_neck_gap = true;
                }
                if wb >= 0.135 {
                    solid_below += 1;
                }
            }
        }
        if !narrow_neck_gap && solid_below >= 2 {
            return y_start + (i as f32 + 0.5) * BIN_H;
        }
    }

    foot_y + span.min(1.68) * 0.75
}

fn detect_silhouette_neck(
    pts: &[[f32; 3]],
    shoulder_y: f32,
    raw_top_y: f32,
    is_headless: bool,
) -> Option<([f32; 3], f32)> {
    const BIN_H: f32 = 0.015;
    let y_lo = shoulder_y + 0.015;
    let y_hi = if is_headless {
        raw_top_y
    } else {
        (shoulder_y + 0.165).min(raw_top_y - 0.12)
    };
    if y_hi <= y_lo + 0.01 {
        return None;
    }
    let n_bins = (((y_hi - y_lo) / BIN_H).ceil() as usize).clamp(2, 24);
    let mut bins: Vec<Vec<[f32; 3]>> = vec![Vec::new(); n_bins];
    for &p in pts {
        if p[1] >= y_lo && p[1] <= y_hi && p[0].abs() <= 0.18 {
            let idx = (((p[1] - y_lo) / BIN_H) as usize).min(n_bins - 1);
            bins[idx].push(p);
        }
    }

    let mut best: Option<(f32, [f32; 3], f32)> = None;
    for (i, slice) in bins.iter().enumerate() {
        if slice.len() < 4 {
            continue;
        }
        let mut xs: Vec<f32> = slice.iter().map(|p| p[0]).collect();
        let mut zs: Vec<f32> = slice.iter().map(|p| p[2]).collect();
        xs.sort_by(|a, b| a.total_cmp(b));
        zs.sort_by(|a, b| a.total_cmp(b));
        let lo_x = xs[(xs.len() * 5) / 100];
        let hi_x = xs[((xs.len() * 95) / 100).min(xs.len() - 1)];
        let width_x = hi_x - lo_x;
        if !(0.042..=0.165).contains(&width_x) {
            continue;
        }
        let cx = (lo_x + hi_x) * 0.5;
        if cx.abs() > 0.05 {
            continue;
        }
        let cz = zs[zs.len() / 2];
        let y = y_lo + (i as f32 + 0.5) * BIN_H;
        // On headless bodies prefer the highest valid narrow neck bin; on haired bodies prefer narrowest pinch.
        let score = if is_headless {
            width_x - (y - y_lo) * 0.35
        } else {
            width_x + ((y - (shoulder_y + 0.07)).abs() * 0.25)
        };
        if best.as_ref().is_none_or(|(bs, _, _)| score < *bs) {
            let radius = (width_x * 0.5).clamp(0.032, 0.068);
            best = Some((score, [cx, y, cz], radius));
        }
    }
    best.map(|(_, c, r)| (c, r))
}

fn has_unbound_own_face_diffuse(
    manifest: &Mod3dManifest,
    game_type: GameType,
    profile: Option<&ModProfile>,
) -> bool {
    if game_type != GameType::Gimi {
        return false;
    }
    profile
        .and_then(|p| p.own_face_diffuse_rel.as_deref())
        .is_some_and(|face_rel| {
            !manifest.draws.iter().any(|d| {
                d.textures
                    .iter()
                    .any(|t| t.rel_path.eq_ignore_ascii_case(face_rel))
            })
        })
}

/// Solves the authoritative canonical Y-up `Mod3dHeadAnchor` for a mod strictly from its active
/// default draws (`Blend.buf` Neck/Head bones -> `Body`-only open neck loop -> silhouette) and
/// runs `parry3d` own-face occupancy anchored to that exact socket.
pub fn solve_head_anchor(
    manifest: &Mod3dManifest,
    mod_root: &Path,
    game_type: GameType,
    profile: Option<&ModProfile>,
) -> Option<Mod3dHeadAnchor> {
    let is_z_up = matches!(game_type, GameType::Zzmi | GameType::Wwmi | GameType::Efmi);
    let active_draws = active_default_draws(manifest);
    if active_draws.is_empty() {
        return None;
    }

    let mut cache = BufferFileCache::default();
    let mut all_positions: Vec<[f32; 3]> = Vec::new();
    let mut all_indices: Vec<[u32; 3]> = Vec::new();
    let mut body_positions: Vec<[f32; 3]> = Vec::new();
    let mut body_indices: Vec<[u32; 3]> = Vec::new();
    let mut head_positions: Vec<[f32; 3]> = Vec::new();
    type BoneGroupSamples = (Vec<[f32; 3]>, Vec<[f32; 4]>, Vec<[u16; 4]>);
    let mut bone_groups: HashMap<String, BoneGroupSamples> = HashMap::new();
    let mut sampled_vb_keys: HashSet<String> = HashSet::new();

    // Filter out weapon/prop draws first and prioritize HeadHair before Body draws while
    // sharing the triangle budget fairly so 400-draw mega-mods (`Skirk`) never truncate the head!
    let mut char_draws: Vec<(&Mod3dMeshDraw, DrawRole)> = active_draws
        .into_iter()
        .filter_map(|d| {
            let r = classify_draw_role(d);
            (r != DrawRole::SkipWeaponProp).then_some((d, r))
        })
        .collect();
    char_draws.sort_by_key(|(_, role)| match role {
        DrawRole::HeadHair => 0_u8,
        DrawRole::Body => 1_u8,
        DrawRole::MixedOrGeneric => 2_u8,
        DrawRole::SkipWeaponProp => 3_u8,
    });
    let per_draw_tri_cap = if char_draws.len() > 24 {
        (MAX_ANCHOR_TRIS / char_draws.len().max(1)).clamp(800, 3_000)
    } else {
        (MAX_ANCHOR_TRIS / char_draws.len().max(1)).clamp(3_000, MAX_ANCHOR_TRIS)
    };

    // Pass 1: Sample unique active `(VB0, Blend)` buffers directly at stride <= 16k verts each
    // so Tier 1 `BlendBone` ALWAYS sees 100% of Chest, Neck, and Head bones even on 250k-tri mods.
    for &(draw, _) in &char_draws {
        let Some(ref vb_ref) = draw.vertex_buffer else {
            continue;
        };
        if is_external_buffer_path(&vb_ref.rel_path) {
            continue;
        }
        let blend_rel = draw
            .blend_buffer
            .as_ref()
            .filter(|b| !is_external_buffer_path(&b.rel_path))
            .map(|b| b.rel_path.clone());
        let vb_stride = vb_ref.stride.unwrap_or(40) as usize;
        if vb_stride < 12 {
            continue;
        }
        let sample_key = format!(
            "{}|{}",
            vb_ref.rel_path,
            blend_rel.as_deref().unwrap_or("embedded")
        );
        if !sampled_vb_keys.insert(sample_key) {
            continue;
        }
        let Some(vb_bytes) = cache
            .get_or_read(mod_root, &vb_ref.rel_path)
            .map(|s| s.to_vec())
        else {
            continue;
        };
        let vcount = vb_bytes.len() / vb_stride;
        if vcount < 16 {
            continue;
        }
        let (blend_opt, embedded_off): (Option<(Vec<u8>, usize)>, Option<usize>) =
            if let Some(ref brel) = blend_rel {
                let loaded = cache.get_or_read(mod_root, brel).and_then(|bytes| {
                    let stride = draw
                        .blend_buffer
                        .as_ref()
                        .and_then(|b| b.stride)
                        .map(|s| s as usize)
                        .filter(|&s| s == BLEND_STRIDE || s == EFMI_BLEND_STRIDE)
                        .or_else(|| {
                            let exact = bytes.len() / vcount;
                            if bytes.len().is_multiple_of(vcount)
                                && (exact == BLEND_STRIDE || exact == EFMI_BLEND_STRIDE)
                            {
                                Some(exact)
                            } else if bytes.len() >= vcount * BLEND_STRIDE {
                                Some(BLEND_STRIDE)
                            } else if bytes.len() >= vcount * EFMI_BLEND_STRIDE {
                                Some(EFMI_BLEND_STRIDE)
                            } else {
                                None
                            }
                        })?;
                    (bytes.len() >= vcount * stride).then(|| (bytes.to_vec(), stride))
                });
                (loaded, None)
            } else if is_combined_draw_vb_stride(vb_stride) {
                (
                    None,
                    bone_analyzer::detect_embedded_blend_offset(&vb_bytes, vb_stride),
                )
            } else {
                (None, None)
            };

        if blend_opt.is_none() && embedded_off.is_none() {
            continue;
        }
        let step = (vcount / 16_000).max(1);
        let group_key = blend_rel.unwrap_or_else(|| vb_ref.rel_path.clone());
        let entry = bone_groups.entry(group_key).or_default();
        for vi in (0..vcount).step_by(step) {
            let off = vi * vb_stride;
            let (Some(bx), Some(by), Some(bz)) = (
                vb_bytes.get(off..off + 4).and_then(|s| s.try_into().ok()),
                vb_bytes
                    .get(off + 4..off + 8)
                    .and_then(|s| s.try_into().ok()),
                vb_bytes
                    .get(off + 8..off + 12)
                    .and_then(|s| s.try_into().ok()),
            ) else {
                continue;
            };
            let raw = [
                f32::from_le_bytes(bx),
                f32::from_le_bytes(by),
                f32::from_le_bytes(bz),
            ];
            if !raw[0].is_finite() || !raw[1].is_finite() || !raw[2].is_finite() {
                continue;
            }
            let pos = to_canonical_yup(raw, is_z_up);
            let (ws, bs) = if let Some((ref bb, b_stride)) = blend_opt {
                bone_analyzer::read_blend_weights_and_ids(bb, vi, b_stride)
            } else if let Some(boff) = embedded_off {
                let start_b = off + boff;
                if start_b + BLEND_STRIDE > vb_bytes.len() {
                    continue;
                }
                bone_analyzer::read_blend_weights_and_ids(
                    &vb_bytes[start_b..start_b + BLEND_STRIDE],
                    0,
                    BLEND_STRIDE,
                )
            } else {
                continue;
            };
            let ids = [
                bs[0].clamp(0, u16::MAX as i32) as u16,
                bs[1].clamp(0, u16::MAX as i32) as u16,
                bs[2].clamp(0, u16::MAX as i32) as u16,
                bs[3].clamp(0, u16::MAX as i32) as u16,
            ];
            entry.0.push(pos);
            entry.1.push(ws);
            entry.2.push(ids);
        }
    }

    // Pass 2: Decode indexed draw triangles (HeadHair prioritized first, fair per-draw cap)
    // for BodyNeckLoop, silhouette fallback, crown_y, and parry3d own-face occupancy.
    for (draw, role) in char_draws {
        if all_indices.len() >= MAX_ANCHOR_TRIS {
            break;
        }
        let remaining = MAX_ANCHOR_TRIS
            .saturating_sub(all_indices.len())
            .min(per_draw_tri_cap);
        let Some(decoded) = read_draw_buffers(
            mod_root,
            draw,
            is_z_up,
            DecodeOptions {
                want_normals: false,
                want_uvs: false,
                want_blend: false,
                max_triangles: remaining,
            },
            &mut cache,
        ) else {
            continue;
        };

        // Determine effective role for generic/component draws based on vertical coverage.
        let mut d_min_y = f32::INFINITY;
        let mut d_max_y = f32::NEG_INFINITY;
        for &p in &decoded.positions_yup {
            d_min_y = d_min_y.min(p[1]);
            d_max_y = d_max_y.max(p[1]);
        }
        let effective_role = match role {
            DrawRole::MixedOrGeneric => {
                if d_min_y < 0.72 {
                    DrawRole::Body
                } else {
                    DrawRole::HeadHair
                }
            }
            other => other,
        };

        let base_all = all_positions.len() as u32;
        all_positions.extend_from_slice(&decoded.positions_yup);
        for &[a, b, c] in &decoded.indices {
            all_indices.push([a + base_all, b + base_all, c + base_all]);
        }

        match effective_role {
            DrawRole::Body => {
                let base_body = body_positions.len() as u32;
                body_positions.extend_from_slice(&decoded.positions_yup);
                for &[a, b, c] in &decoded.indices {
                    body_indices.push([a + base_body, b + base_body, c + base_body]);
                }
            }
            DrawRole::HeadHair => {
                head_positions.extend_from_slice(&decoded.positions_yup);
            }
            _ => {}
        }
    }

    if all_positions.len() < 24 || all_indices.len() < 12 {
        return None;
    }

    // Core stature filtering using BOTH Pass 1 (full VB0 bone samples across all active files)
    // and Pass 2 (indexed draws) so mega-mods (`Skirk` 400 draws) never truncate `raw_top_y`!
    let mut prelim_zs: Vec<f32> = Vec::new();
    for &[x, y, z] in &all_positions {
        if x.abs() < 0.26 && y >= -0.15 {
            prelim_zs.push(z);
        }
    }
    for (pts, _, _) in bone_groups.values() {
        for &[x, y, z] in pts {
            if x.abs() < 0.26 && y >= -0.15 {
                prelim_zs.push(z);
            }
        }
    }
    if prelim_zs.len() < 24 {
        return None;
    }
    prelim_zs.sort_by(|a, b| a.total_cmp(b));
    let med_z = prelim_zs[(prelim_zs.len() * 60) / 100];

    let mut core_all: Vec<[f32; 3]> = all_positions
        .iter()
        .copied()
        .filter(|&[x, y, z]| x.abs() < 0.28 && y >= -0.15 && z >= med_z - 0.22)
        .collect();
    for (pts, _, _) in bone_groups.values() {
        for &p in pts {
            if p[0].abs() < 0.28 && p[1] >= -0.15 && p[2] >= med_z - 0.22 {
                core_all.push(p);
            }
        }
    }
    if core_all.len() < 24 {
        return None;
    }
    let foot_y = core_all.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min);
    let raw_top_y = core_all
        .iter()
        .map(|p| p[1])
        .fold(f32::NEG_INFINITY, f32::max);
    if raw_top_y - foot_y < 0.65 {
        return None;
    }

    let core_body: Vec<[f32; 3]> = body_positions
        .iter()
        .copied()
        .filter(|&[x, y, z]| x.abs() < 0.28 && y >= -0.15 && z >= med_z - 0.22)
        .collect();
    let shoulder_source = if core_body.len() >= 64 {
        &core_body
    } else {
        &core_all
    };
    let shoulder_y = detect_shoulder_line_y(shoulder_source, foot_y, raw_top_y);

    // -----------------------------------------------------------------------
    // Tier 1: Blend.buf 3-Bone Anatomical Chain (`HeadBone -> ChestBone -> NeckBone`)
    // Runs UNCONDITIONALLY before geometric `is_headless` so thick hair draping over shoulders
    // (`Jahoda`) can never fool `shoulder_y` into falsely marking a haired character headless!
    // -----------------------------------------------------------------------
    let mut tier1_neck: Option<([f32; 3], f32, f32)> = None; // (center, radius, score)
    let mut tier1_head: Option<BoneClusterStats> = None;
    let mut tier1_chest: Option<BoneClusterStats> = None;
    let mut all_clusters: Vec<BoneClusterStats> = Vec::new();
    for (pts, ws, bs) in bone_groups.values() {
        all_clusters.extend(compute_bone_clusters(pts, ws, bs, 0.45, 10));
    }

    let capped_h = (raw_top_y - foot_y).min(1.85);

    // Step 1A: Identify primary volumetric Head/Hair bone (`Jahoda b=7`, `Beidou b=0`,
    // `Barbara b=54`, `Ellen b=0`, `Nekomata b=0`, `SkirkHair b=15`).
    // Strictly requires `cy >= foot_y + 0.76 * capped_h` & `max_y >= raw_top_y - 0.36` so Chest
    // bones (`Skirk b=62` at `cy=1.222`) can NEVER be mistaken for HeadBone!
    {
        let mut best_head_score = f32::NEG_INFINITY;
        for cl in &all_clusters {
            let sx = cl.span_x();
            let sy = cl.span_y();
            let sz = cl.span_z();
            if cl.vertex_count < 140 || cl.center[0].abs() > 0.055 {
                continue;
            }
            if sx < 0.14 || sy < 0.14 || sz < 0.13 || sy > 0.58 {
                continue;
            }
            if cl.center[1] < foot_y + capped_h * 0.81 || cl.max[1] < raw_top_y - 0.38 {
                continue;
            }
            // Reject rear tails / capes sitting far behind the spine.
            if cl.center[2] < med_z - 0.12 {
                continue;
            }
            // Prefer compact normal-height head bones (`span_y <= 0.36`, e.g. `SkirkHair b=15`)
            // over tiara/ornament-inflated head bones (`span_y > 0.42`, e.g. `SkirkWhiteBody b=48`).
            let tiara_pen = if sy > 0.38 { (sy - 0.38) * 6.0 } else { 0.0 };
            let score = (cl.vertex_count.min(3000) as f32) * 0.0006 + cl.center[1] * 2.5
                - cl.center[0].abs() * 12.0
                - tiara_pen;
            if score > best_head_score {
                best_head_score = score;
                tier1_head = Some(cl.clone());
            }
        }
    }

    // Determine whether a head/hair dome exists above the neck socket:
    // if `tier1_head` was detected in Blend.buf, the character definitively has head/hair geometry
    // (unless Step 1D later proves `tier1_head` sits BELOW the physical neck rim on a headless torso).
    let mut is_headless = if tier1_head.is_some() {
        false
    } else {
        let above_neck_ys: Vec<f32> = core_all
            .iter()
            .filter(|&&[x, y, z]| {
                x.abs() < 0.16 && (z - med_z).abs() < 0.20 && y >= shoulder_y + 0.14
            })
            .map(|&[_, y, _]| y)
            .collect();
        let above_span = if above_neck_ys.len() >= 20 {
            let lo = above_neck_ys.iter().copied().fold(f32::INFINITY, f32::min);
            let hi = above_neck_ys
                .iter()
                .copied()
                .fold(f32::NEG_INFINITY, f32::max);
            hi - lo
        } else {
            0.0
        };
        above_neck_ys.len() < 40 || above_span < 0.095
    };

    // Step 1B: Identify Upper-Torso / Chest bone directly below HeadBone (`Jahoda b=57`,
    // `Beidou b=17`, `Barbara b=102`, `Ellen b=5`).
    {
        let mut best_chest_score = f32::NEG_INFINITY;
        for cl in &all_clusters {
            let sx = cl.span_x();
            let sy = cl.span_y();
            let sz = cl.span_z();
            if cl.vertex_count < 140 || cl.center[0].abs() > 0.055 {
                continue;
            }
            if sx < 0.135 || sy < 0.12 || sz < 0.12 {
                continue;
            }
            if cl.center[2] < med_z - 0.12 {
                continue;
            }
            let y_ok = if let Some(ref head) = tier1_head {
                let dy = head.center[1] - cl.center[1];
                (0.16..=0.40).contains(&dy) && cl.max[1] <= head.center[1] - 0.06
            } else {
                let min_chest_top = if is_headless {
                    foot_y + capped_h * 0.66
                } else {
                    foot_y + capped_h * 0.58
                };
                cl.max[1] >= min_chest_top && cl.max[1] <= raw_top_y - 0.05
            };
            if !y_ok {
                continue;
            }
            let top_weight = if is_headless { 6.0 } else { 2.5 };
            let score = cl.max[1] * top_weight + (cl.vertex_count.min(2000) as f32) * 0.0005
                - cl.center[0].abs() * 8.0;
            if score > best_chest_score {
                best_chest_score = score;
                tier1_chest = Some(cl.clone());
            }
        }
    }

    // Derive bone-verified spine Z and anatomical neck vertical window.
    // When a trailing cape or hood drags `ChestBone.center[2]` backwards (`Zhongli` `-0.082` vs
    // `HeadBone` `+0.023`), blend toward `HeadBone.center[2]` so the real cylindrical NeckBone
    // (`-0.010`) is never rejected by the spine-Z filter.
    let spine_z = match (&tier1_chest, &tier1_head) {
        (Some(chest), Some(head)) if chest.center[2] < head.center[2] - 0.045 => {
            (chest.center[2] + head.center[2]) * 0.5
        }
        (Some(chest), _) => chest.center[2],
        (None, Some(head)) => head.center[2],
        (None, None) => med_z,
    };

    let (neck_y_lo, neck_y_hi, ideal_neck_y) = match (&tier1_chest, &tier1_head) {
        (Some(chest), Some(head)) => {
            let lo = (chest.max[1] - 0.07).min(head.center[1] - 0.14);
            let hi = (head.center[1] - 0.075).max(chest.max[1] + 0.06);
            let ideal = chest.max[1].clamp(lo, hi.max(lo));
            (lo, hi.max(lo + 0.02), ideal)
        }
        (None, Some(head)) => {
            let lo = head.center[1] - 0.24;
            let hi = head.center[1] - 0.075;
            let ideal = head.min[1].clamp(lo, hi);
            (lo, hi, ideal)
        }
        (Some(chest), None) => {
            let lo = chest.max[1] - 0.04;
            let hi = (chest.max[1] + 0.16).min(raw_top_y + 0.02);
            (lo, hi.max(lo + 0.02), chest.max[1] + 0.05)
        }
        (None, None) => (shoulder_y + 0.015, shoulder_y + 0.185, shoulder_y + 0.075),
    };

    // Step 1C: Find cylindrical spine-aligned NeckBone (`Jahoda b=31`, `Beidou b=14`,
    // `Barbara b=77`, `Ellen b=6`) strictly inside `[neck_y_lo .. neck_y_hi]`.
    for cl in &all_clusters {
        let sx = cl.span_x();
        let sy = cl.span_y();
        let sz = cl.span_z();
        if cl.center[0].abs() > 0.042 {
            continue;
        }
        if !(0.042..=0.135).contains(&sx)
            || !(0.018..=0.125).contains(&sy)
            || !(0.040..=0.135).contains(&sz)
        {
            continue;
        }
        // Reject flat anterior necklaces/bangs or flat posterior hair ribbons.
        if (sx - sz).abs() > 0.055 || (cl.center[2] - spine_z).abs() > 0.105 {
            continue;
        }
        if cl.center[1] < neck_y_lo || cl.center[1] > neck_y_hi {
            continue;
        }
        if !is_headless && cl.max[1] > neck_y_hi + 0.06 {
            continue;
        }
        // `cl.center[1]` sits right at the anatomical neck-to-face collar rim (`Face.minY`):
        // verified within +/-1cm on Jahoda (1.294), Beidou (1.468), Barbara (1.269), Ellen (1.305).
        // On headless bodies whose NeckBone also skins a tall raised rear hood (`Nekomata`, `sy > 0.075`),
        // seat down onto the dense lower neck collar (`center[1] - 0.042`) instead of climbing the hood!
        let neck_y = if is_headless {
            if sy > 0.075 {
                (cl.center[1] - 0.042).max(cl.min[1] + 0.005)
            } else {
                cl.center[1]
            }
        } else {
            cl.center[1]
        };
        let dy_pen = (neck_y - ideal_neck_y).abs() * 3.5;
        let cx_pen = cl.center[0].abs() * 5.0;
        let cz_pen = (cl.center[2] - spine_z).abs() * 3.0;
        let round_pen = (sx - sz).abs() * 2.0;
        let count_bonus = (cl.vertex_count.min(360) as f32) / 1400.0;
        let score = dy_pen + cx_pen + cz_pen + round_pen - count_bonus;
        let radius = (sx * 0.5).clamp(0.032, 0.068);
        if tier1_neck.as_ref().is_none_or(|(_, _, bs)| score < *bs) {
            tier1_neck = Some(([cl.center[0], neck_y, cl.center[2]], radius, score));
        }
    }

    // Step 1D: If `HeadBone` exists with no dedicated NeckBone, first verify that `tier1_head`
    // is NOT actually an upper-chest/torso bone on a headless body-only mod (`EFMI Gilberta`,
    // where torso bone `e4919f42` spans `1.178..1.398` and real neck bone `c6ea4a5e` sits directly
    // on top at `1.398..1.492`, ABOVE `head.center[1]`). If a cylindrical neck bone, open neck
    // loop, or silhouette neck pinch sits above `head.center[1] + 0.04`, reclassify as headless!
    let mut derived_from_head_only = false;
    let mut headless_torso_reclassified = false;
    if tier1_neck.is_none() {
        if let Some(ref head) = tier1_head {
            let upper_neck_bone = all_clusters
                .iter()
                .filter(|cl| {
                    let sx = cl.span_x();
                    let sy = cl.span_y();
                    let sz = cl.span_z();
                    cl.center[0].abs() <= 0.045
                        && (0.042..=0.135).contains(&sx)
                        && (0.018..=0.130).contains(&sy)
                        && (0.040..=0.135).contains(&sz)
                        && (sx - sz).abs() <= 0.055
                        && cl.center[1] >= head.center[1] + 0.04
                        && cl.min[1] <= head.max[1] + 0.04
                })
                .max_by_key(|cl| cl.vertex_count);
            if let Some(neck_cl) = upper_neck_bone {
                let sy = neck_cl.span_y();
                let neck_y = if sy > 0.075 {
                    (neck_cl.center[1] - 0.022).max(neck_cl.min[1] + 0.015)
                } else {
                    neck_cl.center[1]
                };
                let radius = (neck_cl.span_x() * 0.5).clamp(0.032, 0.068);
                tier1_head = None;
                is_headless = true;
                headless_torso_reclassified = true;
                tier1_neck = Some(([neck_cl.center[0], neck_y, neck_cl.center[2]], radius, 0.0));
            } else {
                let probe_loop = if body_positions.len() >= 24 && body_indices.len() >= 12 {
                    mesh_topology::find_open_boundary_neck_loop(&body_positions, &body_indices)
                        .filter(|ring| {
                            ring.center[0].abs() <= 0.048
                                && (0.024..=0.062).contains(&ring.radius)
                                && ring.center[1] >= head.center[1] + 0.04
                        })
                } else {
                    None
                };
                let probe_sil =
                    detect_silhouette_neck(shoulder_source, shoulder_y, raw_top_y, true).filter(
                        |(sc, _)| sc[1] >= head.center[1] + 0.04 && sc[1] <= raw_top_y + 0.01,
                    );
                if probe_loop.is_some() || probe_sil.is_some() {
                    tier1_head = None;
                    is_headless = true;
                    headless_torso_reclassified = true;
                }
            }
        }
    }
    if tier1_neck.is_none() {
        if let Some(ref head) = tier1_head {
            let head_base_y = head.min[1].clamp(head.center[1] - 0.165, head.center[1] - 0.095);
            let derived_y = match &tier1_chest {
                Some(chest) if head_base_y > chest.max[1] + 0.025 => {
                    chest.max[1].clamp(head.center[1] - 0.22, head_base_y)
                }
                _ => head_base_y,
            };
            tier1_neck = Some(([head.center[0], derived_y, head.center[2]], 0.044, 0.0));
            derived_from_head_only = true;
        }
    }

    let tier1_head_center: Option<[f32; 3]> = tier1_head.as_ref().map(|h| h.center);

    // -----------------------------------------------------------------------
    // Tier 2: Body-Draw-Only Open Boundary Neck Loop (zero hair/hat/tail soup)
    // Cap radius <= 0.062m and height <= 0.865 H so wide raised-hood openings (`Zhongli` r=0.067
    // at 0.91 H) can never masquerade as the anatomical neck cylinder!
    // -----------------------------------------------------------------------
    let max_body_loop_y = foot_y + (raw_top_y - foot_y) * 0.865;
    let tier2_loop = if body_positions.len() >= 24 && body_indices.len() >= 12 {
        mesh_topology::find_open_boundary_neck_loop(&body_positions, &body_indices).filter(|ring| {
            let in_y_window = if headless_torso_reclassified {
                ring.center[1] >= foot_y + (raw_top_y - foot_y) * 0.78
                    && ring.center[1] <= raw_top_y + 0.02
            } else {
                ring.center[1] >= neck_y_lo - 0.04 && ring.center[1] <= neck_y_hi + 0.05
            };
            ring.center[0].abs() <= 0.048
                && (0.024..=0.062).contains(&ring.radius)
                && in_y_window
                && (is_headless
                    || (ring.center[1] <= raw_top_y - 0.15 && ring.center[1] <= max_body_loop_y))
        })
    } else {
        None
    };

    // -----------------------------------------------------------------------
    // Tier 3: Core-Torso Neck Constriction Silhouette Fallback
    // -----------------------------------------------------------------------
    let tier3_sil = detect_silhouette_neck(shoulder_source, shoulder_y, raw_top_y, is_headless);

    // Fuse tiers with deterministic priority.
    let (neck_center, neck_radius, source, confidence) = match (tier1_neck, tier2_loop) {
        (Some((b_center, b_rad, _)), Some(loop_ring)) => {
            if (loop_ring.center[1] - b_center[1]).abs() <= 0.045 {
                (
                    loop_ring.center,
                    loop_ring.radius.clamp(0.032, 0.068),
                    Mod3dHeadAnchorSource::BlendBone,
                    0.96,
                )
            } else if derived_from_head_only || is_headless {
                // Physical welded Body neck rim always beats a rough HeadBone-min estimate.
                (
                    loop_ring.center,
                    loop_ring.radius.clamp(0.032, 0.068),
                    Mod3dHeadAnchorSource::BodyNeckLoop,
                    0.86,
                )
            } else {
                (b_center, b_rad, Mod3dHeadAnchorSource::BlendBone, 0.92)
            }
        }
        (Some((b_center, b_rad, _)), None) => (
            b_center,
            b_rad,
            Mod3dHeadAnchorSource::BlendBone,
            if derived_from_head_only { 0.86 } else { 0.90 },
        ),
        (None, Some(loop_ring)) => (
            loop_ring.center,
            loop_ring.radius.clamp(0.032, 0.068),
            Mod3dHeadAnchorSource::BodyNeckLoop,
            0.82,
        ),
        (None, None) => {
            if let Some((s_center, s_rad)) = tier3_sil {
                (
                    s_center,
                    s_rad,
                    Mod3dHeadAnchorSource::CavitySilhouette,
                    0.58,
                )
            } else {
                let fallback_y = shoulder_y + 0.075;
                (
                    [0.0, fallback_y, med_z],
                    0.048,
                    Mod3dHeadAnchorSource::CavitySilhouette,
                    0.42,
                )
            }
        }
    };

    // Validated crown_y (strictly clamped against tall hats/ears/halos).
    let crown_y = if is_headless {
        neck_center[1] + 0.225
    } else if let Some(ref head) = tier1_head {
        head.max[1].clamp(neck_center[1] + 0.175, neck_center[1] + 0.285)
    } else {
        let crown_src = if head_positions.len() >= 32 {
            &head_positions
        } else {
            &core_all
        };
        let mut crown_ys: Vec<f32> = crown_src
            .iter()
            .filter(|&&[x, y, z]| {
                (x - neck_center[0]).abs() <= 0.115
                    && (z - neck_center[2]).abs() <= 0.15
                    && y >= neck_center[1] + 0.10
                    && y <= neck_center[1] + 0.34
            })
            .map(|&[_, y, _]| y)
            .collect();
        if crown_ys.len() >= 16 {
            crown_ys.sort_by(|a, b| a.total_cmp(b));
            let p94 = crown_ys[((crown_ys.len() * 94) / 100).min(crown_ys.len() - 1)];
            p94.clamp(neck_center[1] + 0.175, neck_center[1] + 0.285)
        } else {
            (neck_center[1] + 0.23).min(raw_top_y.max(neck_center[1] + 0.19))
        }
    };

    let head_center = tier1_head_center
        .filter(|hc| hc[1] >= neck_center[1] + 0.04 && hc[1] <= crown_y - 0.04)
        .unwrap_or([
            neck_center[0],
            neck_center[1] + (crown_y - neck_center[1]) * 0.48,
            neck_center[2] + 0.012,
        ]);

    let face_width_w = (neck_radius * 3.1).clamp(0.145, 0.235);

    // Run `parry3d` 5x5 own-face occupancy strictly anchored to this validated HeadAnchor
    // across GIMI, ZZMI, and EFMI (detects built-in Endfield faces like `Perlica` Component1
    // while flagging face-less EFMI mods like `Ardelia`, `Chen Qianyu`, `Gilberta`).
    let mut has_built_in_face = false;
    if !is_headless && matches!(game_type, GameType::Gimi | GameType::Zzmi | GameType::Efmi) {
        if let Some(trimesh) = mesh_topology::build_canonical_trimesh(&all_positions, &all_indices)
        {
            let rep = mesh_topology::probe_own_face_occupancy(
                &trimesh,
                neck_center[0],
                neck_center[1],
                crown_y,
                neck_center[2],
            );
            has_built_in_face = rep.has_built_in_face();
        }
    }
    if has_unbound_own_face_diffuse(manifest, game_type, profile) {
        has_built_in_face = false;
    }

    Some(Mod3dHeadAnchor {
        neck_center,
        neck_radius,
        head_center,
        crown_y,
        face_width_w,
        has_built_in_face,
        source,
        confidence,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::library::application::mod3d::types::{Mod3dBufferRef, Mod3dProfileId};

    /// Builds a synthetic humanoid Body mesh (legs + torso + shoulders + open neck cylinder)
    /// plus an optional tall floating hat draw and `Blend.buf` to verify hat-immunity & Tier 1/2.
    fn write_synthetic_humanoid(
        dir: &Path,
        include_blend: bool,
        include_tall_hat: bool,
    ) -> Mod3dManifest {
        let mut vb = Vec::<u8>::new();
        let mut blend = Vec::<u8>::new();
        let mut ib = Vec::<u8>::new();

        let push_vert = |vb: &mut Vec<u8>, blend: &mut Vec<u8>, p: [f32; 3], bone: i32| -> u32 {
            let idx = (vb.len() / 40) as u32;
            let mut rec = [0_u8; 40];
            rec[0..4].copy_from_slice(&p[0].to_le_bytes());
            rec[4..8].copy_from_slice(&p[1].to_le_bytes());
            rec[8..12].copy_from_slice(&p[2].to_le_bytes());
            vb.extend_from_slice(&rec);

            let mut brec = [0_u8; 32];
            brec[0..4].copy_from_slice(&1.0_f32.to_le_bytes());
            brec[16..20].copy_from_slice(&bone.to_le_bytes());
            blend.extend_from_slice(&brec);
            idx
        };

        let push_ring_cyl = |vb: &mut Vec<u8>,
                             blend: &mut Vec<u8>,
                             ib: &mut Vec<u8>,
                             y0: f32,
                             y1: f32,
                             rx: f32,
                             rz: f32,
                             rings: usize,
                             segs: usize,
                             bone: i32| {
            let base = (vb.len() / 40) as u32;
            for r in 0..=rings {
                let y = y0 + (y1 - y0) * (r as f32 / rings as f32);
                for s in 0..segs {
                    let a = (s as f32 / segs as f32) * std::f32::consts::TAU;
                    push_vert(vb, blend, [rx * a.cos(), y, rz * a.sin()], bone);
                }
            }
            for r in 0..rings {
                for s in 0..segs {
                    let next = (s + 1) % segs;
                    let i0 = base + (r * segs + s) as u32;
                    let i1 = base + (r * segs + next) as u32;
                    let i2 = base + ((r + 1) * segs + s) as u32;
                    let i3 = base + ((r + 1) * segs + next) as u32;
                    for idx in [i0, i1, i2, i1, i3, i2] {
                        ib.extend_from_slice(&idx.to_le_bytes());
                    }
                }
            }
        };

        // Torso & legs: Y = 0.0..1.18, wide shoulders rx=0.14 (width=0.28m)
        push_ring_cyl(
            &mut vb, &mut blend, &mut ib, 0.0, 1.18, 0.14, 0.09, 14, 16, 10,
        );
        // Open neck cylinder: Y = 1.19..1.28, radius = 0.045m, bone = 31
        push_ring_cyl(
            &mut vb, &mut blend, &mut ib, 1.19, 1.28, 0.045, 0.045, 3, 16, 31,
        );

        std::fs::write(dir.join("BodyPosition.buf"), &vb).unwrap();
        std::fs::write(dir.join("Body.ib"), &ib).unwrap();
        if include_blend {
            std::fs::write(dir.join("BodyBlend.buf"), &blend).unwrap();
        }

        let mut draws = vec![Mod3dMeshDraw {
            id: "mod.ini::Body::0".into(),
            ini_rel_path: "mod.ini".into(),
            section_name: "TextureOverrideBody".into(),
            vertex_buffer: Some(Mod3dBufferRef {
                resource_name: "ResourceBodyPosition".into(),
                rel_path: "BodyPosition.buf".into(),
                size_bytes: vb.len() as u64,
                stride: Some(40),
                format: None,
            }),
            texcoord_buffer: None,
            blend_buffer: include_blend.then(|| Mod3dBufferRef {
                resource_name: "ResourceBodyBlend".into(),
                rel_path: "BodyBlend.buf".into(),
                size_bytes: blend.len() as u64,
                stride: Some(32),
                format: None,
            }),
            index_buffer: Some(Mod3dBufferRef {
                resource_name: "ResourceBodyIB".into(),
                rel_path: "Body.ib".into(),
                size_bytes: ib.len() as u64,
                stride: None,
                format: Some("DXGI_FORMAT_R32_UINT".into()),
            }),
            index_count: Some((ib.len() / 4) as u32),
            start_index: 0,
            base_vertex: 0,
            is_auto_draw: false,
            textures: vec![],
            condition: None,
        }];

        if include_tall_hat {
            // Wide tricorn hat & tall spire at Y = 1.52..1.92 (like Clorinde/Furina) — MUST NOT fool neck or shoulder!
            let mut hvb = Vec::<u8>::new();
            let mut hblend = Vec::<u8>::new();
            let mut hib = Vec::<u8>::new();
            push_ring_cyl(
                &mut hvb,
                &mut hblend,
                &mut hib,
                1.52,
                1.92,
                0.18,
                0.16,
                4,
                16,
                55,
            );
            std::fs::write(dir.join("HatPosition.buf"), &hvb).unwrap();
            std::fs::write(dir.join("Hat.ib"), &hib).unwrap();
            draws.push(Mod3dMeshDraw {
                id: "mod.ini::Hat::1".into(),
                ini_rel_path: "mod.ini".into(),
                section_name: "TextureOverrideHeadHat".into(),
                vertex_buffer: Some(Mod3dBufferRef {
                    resource_name: "ResourceHatPosition".into(),
                    rel_path: "HatPosition.buf".into(),
                    size_bytes: hvb.len() as u64,
                    stride: Some(40),
                    format: None,
                }),
                texcoord_buffer: None,
                blend_buffer: None,
                index_buffer: Some(Mod3dBufferRef {
                    resource_name: "ResourceHatIB".into(),
                    rel_path: "Hat.ib".into(),
                    size_bytes: hib.len() as u64,
                    stride: None,
                    format: Some("DXGI_FORMAT_R32_UINT".into()),
                }),
                index_count: Some((hib.len() / 4) as u32),
                start_index: 0,
                base_vertex: 0,
                is_auto_draw: false,
                textures: vec![],
                condition: None,
            });
        }

        Mod3dManifest {
            folder_path: dir.to_string_lossy().to_string(),
            profile_id: Mod3dProfileId::GimiToon,
            fingerprint: "test".into(),
            draws,
            textures: vec![],
            has_emission_map: false,
            warnings: vec![],
            up_axis: "y".into(),
            reconstruct_normal_z: false,
            toggles: vec![],
            fallback_face_fbx: None,
            head_anchor: None,
            mod_profile: None,
        }
    }

    #[test]
    fn solve_head_anchor_uses_blend_bone_and_ignores_tall_hat() {
        let dir =
            std::env::temp_dir().join(format!("emmm2_head_anchor_blend_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let manifest = write_synthetic_humanoid(&dir, true, true);
        let anchor = solve_head_anchor(&manifest, &dir, GameType::Gimi, None).expect("head anchor");

        assert_eq!(anchor.source, Mod3dHeadAnchorSource::BlendBone);
        assert!(anchor.confidence >= 0.90, "conf={}", anchor.confidence);
        assert!(
            (anchor.neck_center[1] - 1.28).abs() <= 0.03,
            "neck_y={} expected ~1.28 (immune to 1.92m hat!)",
            anchor.neck_center[1]
        );
        assert!(
            anchor.crown_y <= anchor.neck_center[1] + 0.29,
            "crown_y={} must be clamped against tall hat",
            anchor.crown_y
        );
        assert!(!anchor.has_built_in_face);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn solve_head_anchor_falls_back_to_body_only_neck_loop_without_blend() {
        let dir =
            std::env::temp_dir().join(format!("emmm2_head_anchor_loop_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let manifest = write_synthetic_humanoid(&dir, false, true);
        let anchor = solve_head_anchor(&manifest, &dir, GameType::Gimi, None).expect("head anchor");

        assert_eq!(anchor.source, Mod3dHeadAnchorSource::BodyNeckLoop);
        assert!((anchor.neck_center[1] - 1.28).abs() <= 0.02);
        assert!((anchor.neck_radius - 0.045).abs() <= 0.01);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn solve_head_anchor_keeps_neck_bone_when_cape_shifts_chest_back() {
        // Reproduces `GIMI Zhongli`: rear hood/cape drags `ChestBone.z` back to `-0.082`
        // while real cylindrical `NeckBone` (`bone=3`) sits at `Y=1.604, Z=-0.010` and `HeadBone`
        // (`bone=4`) sits at `Y=1.711, Z=+0.023`. Must NOT drop `NeckBone` by 2mm!
        let dir =
            std::env::temp_dir().join(format!("emmm2_head_anchor_zhongli_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let mut vb = Vec::<u8>::new();
        let mut blend = Vec::<u8>::new();
        let mut ib = Vec::<u8>::new();

        let push_v = |vb: &mut Vec<u8>, blend: &mut Vec<u8>, p: [f32; 3], bone: i32| -> u32 {
            let idx = (vb.len() / 40) as u32;
            let mut rec = [0_u8; 40];
            rec[0..4].copy_from_slice(&p[0].to_le_bytes());
            rec[4..8].copy_from_slice(&p[1].to_le_bytes());
            rec[8..12].copy_from_slice(&p[2].to_le_bytes());
            vb.extend_from_slice(&rec);
            let mut brec = [0_u8; 32];
            brec[0..4].copy_from_slice(&1.0_f32.to_le_bytes());
            brec[16..20].copy_from_slice(&bone.to_le_bytes());
            blend.extend_from_slice(&brec);
            idx
        };

        let push_cyl = |vb: &mut Vec<u8>,
                        blend: &mut Vec<u8>,
                        ib: &mut Vec<u8>,
                        y0: f32,
                        y1: f32,
                        rx: f32,
                        rz: f32,
                        cz: f32,
                        rings: usize,
                        segs: usize,
                        bone: i32| {
            let base = (vb.len() / 40) as u32;
            for r in 0..=rings {
                let y = y0 + (y1 - y0) * (r as f32 / rings as f32);
                for s in 0..segs {
                    let a = (s as f32 / segs as f32) * std::f32::consts::TAU;
                    push_v(vb, blend, [a.cos() * rx, y, cz + a.sin() * rz], bone);
                }
            }
            for r in 0..rings {
                for s in 0..segs {
                    let a = base + (r * segs + s) as u32;
                    let b = base + (r * segs + (s + 1) % segs) as u32;
                    let c = base + ((r + 1) * segs + s) as u32;
                    let d = base + ((r + 1) * segs + (s + 1) % segs) as u32;
                    for &tri in &[a, b, c, b, d, c] {
                        ib.extend_from_slice(&tri.to_le_bytes());
                    }
                }
            }
        };

        // Legs + cape-shifted ChestBone (z=-0.082) + NeckBone (y=1.58..1.63, z=-0.010) + HeadBone (y=1.64..1.86, z=+0.023)
        push_cyl(
            &mut vb, &mut blend, &mut ib, 0.0, 1.38, 0.12, 0.10, -0.02, 10, 16, 1,
        );
        push_cyl(
            &mut vb, &mut blend, &mut ib, 1.38, 1.59, 0.18, 0.14, -0.082, 10, 20, 2,
        );
        push_cyl(
            &mut vb, &mut blend, &mut ib, 1.58, 1.63, 0.047, 0.046, -0.010, 6, 16, 3,
        );
        push_cyl(
            &mut vb, &mut blend, &mut ib, 1.64, 1.86, 0.105, 0.105, 0.023, 10, 20, 4,
        );

        std::fs::write(dir.join("Body.vb"), &vb).unwrap();
        std::fs::write(dir.join("Body.blend"), &blend).unwrap();
        std::fs::write(dir.join("Body.ib"), &ib).unwrap();

        let manifest = Mod3dManifest {
            folder_path: dir.to_string_lossy().to_string(),
            profile_id: Mod3dProfileId::GimiToon,
            fingerprint: "zhongli_test".into(),
            draws: vec![Mod3dMeshDraw {
                id: "draw-body".into(),
                ini_rel_path: "Body.ini".into(),
                section_name: "TextureOverrideZhongliBody".into(),
                vertex_buffer: Some(Mod3dBufferRef {
                    resource_name: "VB".into(),
                    rel_path: "Body.vb".into(),
                    size_bytes: vb.len() as u64,
                    stride: Some(40),
                    format: None,
                }),
                texcoord_buffer: None,
                blend_buffer: Some(Mod3dBufferRef {
                    resource_name: "BL".into(),
                    rel_path: "Body.blend".into(),
                    size_bytes: blend.len() as u64,
                    stride: Some(32),
                    format: None,
                }),
                index_buffer: Some(Mod3dBufferRef {
                    resource_name: "IB".into(),
                    rel_path: "Body.ib".into(),
                    size_bytes: ib.len() as u64,
                    stride: None,
                    format: Some("DXGI_FORMAT_R32_UINT".into()),
                }),
                index_count: Some((ib.len() / 4) as u32),
                start_index: 0,
                base_vertex: 0,
                is_auto_draw: false,
                textures: vec![],
                condition: None,
            }],
            textures: vec![],
            has_emission_map: false,
            warnings: vec![],
            up_axis: "y".into(),
            reconstruct_normal_z: false,
            toggles: vec![],
            fallback_face_fbx: None,
            head_anchor: None,
            mod_profile: None,
        };

        let anchor = solve_head_anchor(&manifest, &dir, GameType::Gimi, None).expect("anchor");
        assert_eq!(anchor.source, Mod3dHeadAnchorSource::BlendBone);
        assert!(
            (1.57..=1.63).contains(&anchor.neck_center[1]),
            "Zhongli neck_y={} expected in [1.57..1.63]",
            anchor.neck_center[1]
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
