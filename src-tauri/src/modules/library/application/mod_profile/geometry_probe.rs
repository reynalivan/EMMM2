//! Stage 2: Fast 3D VB0 Geometry Probe (`glam` + `kiddo`).
//!
//! Samples up to 256 strided vertices per active `vb0` (< 0.2 ms/draw) in canonical Y-up space
//! to infer real geometric `BodyArchetype` (activating `FloatingHairCap`, `WeaponAttached`,
//! `FullWithHair`, `FullHeadless`, `BodyPartOnly`, `TextureOverrideOnly`) and per-draw
//! `DrawAnatomyKind` without relying on section filenames alone.

use super::ini_ast::IniProfileScan;
use super::types::{BodyArchetype, DrawAnatomyKind};
use crate::modules::games::api::domain::models::GameType;
use glam::Vec3;
use kiddo::{ImmutableKdTree, SquaredEuclidean};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const MAX_SAMPLE_VERTS: usize = 256;

#[derive(Debug, Clone)]
struct VbGeometrySample {
    vcount: usize,
    min: Vec3,
    max: Vec3,
    centroid: Vec3,
    points: Vec<[f32; 3]>,
}

impl VbGeometrySample {
    fn height(&self) -> f32 {
        (self.max.y - self.min.y).max(0.0)
    }

    fn width(&self) -> f32 {
        (self.max.x - self.min.x).max(0.0)
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct GeometryMetrics {
    pub vb_count: usize,
    pub norm_min_y: f32,
    pub norm_max_y: f32,
    pub norm_h: f32,
    pub norm_depth: f32,
    pub has_torso_or_legs: bool,
    pub has_weapon: bool,
}

#[derive(Debug, Clone)]
pub(super) struct GeometryProbeResult {
    pub body_archetype: BodyArchetype,
    pub metrics: GeometryMetrics,
    /// Lowercase texture rel_path -> inferred 3D anatomy kind from its binding draw call(s).
    pub texture_anatomies: BTreeMap<String, DrawAnatomyKind>,
    /// Lowercase vb0 rel_path -> inferred 3D anatomy kind for Body Shape target routing.
    pub vb0_anatomies: BTreeMap<String, DrawAnatomyKind>,
}

fn infer_vb0_stride(declared: Option<usize>, file_len: u64, game_type: GameType) -> usize {
    if let Some(s) = declared {
        if s >= 12 {
            return s;
        }
    }
    if game_type == GameType::Efmi && file_len.is_multiple_of(16) && !file_len.is_multiple_of(40) {
        return 16;
    }
    if file_len.is_multiple_of(40) {
        40
    } else if file_len.is_multiple_of(16) {
        16
    } else if file_len.is_multiple_of(32) {
        32
    } else {
        40
    }
}

/// Samples up to `MAX_SAMPLE_VERTS` vertices via direct strided file seeks (avoids reading
/// multi-MB buffers into RAM during Phase 1 inspection).
fn sample_vb0_geometry(path: &Path, stride: usize, is_z_up: bool) -> Option<VbGeometrySample> {
    let mut file = File::open(path).ok()?;
    let file_len = file.metadata().ok()?.len() as usize;
    if stride < 12 || file_len < stride * 8 {
        return None;
    }
    let vcount = file_len / stride;
    let step = (vcount / MAX_SAMPLE_VERTS).max(1);
    let mut buf12 = [0_u8; 12];
    let mut points = Vec::with_capacity(MAX_SAMPLE_VERTS.min(vcount));
    let mut min_v = Vec3::splat(f32::INFINITY);
    let mut max_v = Vec3::splat(f32::NEG_INFINITY);
    let mut sum = Vec3::ZERO;

    let mut vi = 0_usize;
    while vi < vcount && points.len() < MAX_SAMPLE_VERTS {
        let byte_off = (vi * stride) as u64;
        if file.seek(SeekFrom::Start(byte_off)).is_err() || file.read_exact(&mut buf12).is_err() {
            break;
        }
        let rx = f32::from_le_bytes([buf12[0], buf12[1], buf12[2], buf12[3]]);
        let ry = f32::from_le_bytes([buf12[4], buf12[5], buf12[6], buf12[7]]);
        let rz = f32::from_le_bytes([buf12[8], buf12[9], buf12[10], buf12[11]]);
        let [cx, cy, cz] = super::primitives::to_canonical_yup([rx, ry, rz], is_z_up);
        let p = Vec3::new(cx, cy, cz);
        if p.is_finite() && p.abs().max_element() < 500.0 && p.length_squared() >= 1e-8 {
            min_v = min_v.min(p);
            max_v = max_v.max(p);
            sum += p;
            points.push([p.x, p.y, p.z]);
        }
        vi += step;
    }

    if points.len() < 8 {
        return None;
    }
    let centroid = sum / points.len() as f32;
    Some(VbGeometrySample {
        vcount,
        min: min_v,
        max: max_v,
        centroid,
        points,
    })
}

fn split_word_tokens(raw: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut prev_is_lower = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            if ch.is_ascii_uppercase() && prev_is_lower && !cur.is_empty() {
                tokens.push(cur.to_ascii_lowercase());
                cur.clear();
            }
            cur.push(ch);
            prev_is_lower = ch.is_ascii_lowercase();
        } else {
            if !cur.is_empty() {
                tokens.push(cur.to_ascii_lowercase());
                cur.clear();
            }
            prev_is_lower = false;
        }
    }
    if !cur.is_empty() {
        tokens.push(cur.to_ascii_lowercase());
    }
    tokens
}

fn section_weapon_hint(section_name: &str) -> bool {
    split_word_tokens(section_name).iter().any(|t| {
        matches!(
            t.as_str(),
            "weapon"
                | "sword"
                | "claymore"
                | "polearm"
                | "lance"
                | "spear"
                | "bow"
                | "catalyst"
                | "gun"
                | "saw"
                | "blade"
                | "scythe"
                | "staff"
                | "shield"
                | "axe"
                | "guitar"
        )
    })
}

fn section_face_hint(section_name: &str) -> bool {
    split_word_tokens(section_name)
        .iter()
        .any(|t| matches!(t.as_str(), "face" | "facehead" | "eye" | "eyes" | "brow"))
}

fn section_hair_hint(section_name: &str, game_type: GameType) -> bool {
    split_word_tokens(section_name).iter().any(|t| {
        matches!(t.as_str(), "hair" | "bang" | "bangs" | "ponytail" | "ahoge")
            || (game_type == GameType::Gimi && t == "head")
    })
}

fn anatomy_priority(kind: DrawAnatomyKind) -> u8 {
    match kind {
        DrawAnatomyKind::Face => 6,
        DrawAnatomyKind::HeadHair => 5,
        DrawAnatomyKind::Weapon => 4,
        DrawAnatomyKind::Legs => 3,
        DrawAnatomyKind::TorsoBody => 2,
        DrawAnatomyKind::Accessory => 1,
        DrawAnatomyKind::Unknown => 0,
    }
}

pub(super) fn probe_mod_geometry(
    canonical_root: &Path,
    game_type: GameType,
    ini_scan: &IniProfileScan,
) -> GeometryProbeResult {
    let is_z_up = matches!(game_type, GameType::Zzmi | GameType::Wwmi | GameType::Efmi);

    // Collect all unique vb0 paths from draw_calls + buffer_graph.
    let mut vb_samples: BTreeMap<String, VbGeometrySample> = BTreeMap::new();
    for vb_rel in ini_scan.buffer_graph.vb0_rels.iter().chain(
        ini_scan
            .draw_calls
            .iter()
            .filter_map(|d| d.vb0_rel.as_ref()),
    ) {
        if vb_samples.contains_key(vb_rel) {
            continue;
        }
        let abs = canonical_root.join(vb_rel);
        let Ok(meta) = abs.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let stride = infer_vb0_stride(
            ini_scan.buffer_graph.strides.get(vb_rel).copied(),
            meta.len(),
            game_type,
        );
        if let Some(sample) = sample_vb0_geometry(&abs, stride, is_z_up) {
            vb_samples.insert(vb_rel.clone(), sample);
        }
    }

    if vb_samples.is_empty() {
        let archetype =
            if ini_scan.draw_section_count == 0 && ini_scan.buffer_graph.vb0_rels.is_empty() {
                BodyArchetype::TextureOverrideOnly
            } else if ini_scan.has_weapon_draw && ini_scan.has_body_draw {
                BodyArchetype::WeaponAttached
            } else if ini_scan.has_body_draw && (ini_scan.has_hair_draw || ini_scan.has_face_draw) {
                BodyArchetype::FullWithHair
            } else if ini_scan.has_body_draw {
                BodyArchetype::FullHeadless
            } else {
                BodyArchetype::BodyPartOnly
            };
        return GeometryProbeResult {
            body_archetype: archetype,
            metrics: GeometryMetrics::default(),
            texture_anatomies: BTreeMap::new(),
            vb0_anatomies: BTreeMap::new(),
        };
    }

    // Identify the primary torso/character VB (tallest non-weapon VB) to establish the
    // character frame and KD-tree for lateral weapon outlier detection.
    let primary_vb_key = vb_samples
        .iter()
        .max_by(|(ka, a), (kb, b)| {
            let score = |k: &str, s: &VbGeometrySample| -> f32 {
                let pen = if section_weapon_hint(k) { 0.35 } else { 1.0 };
                s.height() * pen + (s.vcount as f32).sqrt() * 0.002
            };
            score(ka, a)
                .partial_cmp(&score(kb, b))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|(k, _)| k.clone());

    let mut char_min_y = f32::INFINITY;
    let mut char_max_y = f32::NEG_INFINITY;
    let mut char_min_z = f32::INFINITY;
    let mut char_max_z = f32::NEG_INFINITY;
    for s in vb_samples.values() {
        char_min_y = char_min_y.min(s.min.y);
        char_max_y = char_max_y.max(s.max.y);
        char_min_z = char_min_z.min(s.min.z);
        char_max_z = char_max_z.max(s.max.z);
    }
    let char_height = (char_max_y - char_min_y).max(0.01);
    let char_depth = (char_max_z - char_min_z).max(0.0);

    let (torso_mid_x, primary_tree): (f32, Option<ImmutableKdTree<f32, 3>>) = primary_vb_key
        .as_deref()
        .and_then(|k| vb_samples.get(k))
        .map(|p| {
            let tree = (p.points.len() >= 16)
                .then(|| ImmutableKdTree::<f32, 3>::new_from_slice(&p.points));
            (p.centroid.x, tree)
        })
        .unwrap_or((0.0, None));

    // Classify each VB sample geometrically.
    let mut vb_anatomy: BTreeMap<String, DrawAnatomyKind> = BTreeMap::new();
    for (vb_key, s) in &vb_samples {
        let is_primary = primary_vb_key.as_deref() == Some(vb_key.as_str());
        let h_frac = s.height() / char_height;
        let min_y_norm = (s.min.y - char_min_y) / char_height;
        let max_y_norm = (s.max.y - char_min_y) / char_height;
        let x_offset = (s.centroid.x - torso_mid_x).abs();
        let is_asymmetric_lateral =
            x_offset > char_height * 0.34 && s.width() < char_height * 0.65 && !is_primary;

        // Spatial KD-tree outlier check against primary body cloud (catches Corin saw / polearms).
        let is_spatial_outlier = if !is_primary {
            if let Some(ref tree) = primary_tree {
                let mut dists: Vec<f32> = s
                    .points
                    .iter()
                    .map(|pt| tree.nearest_one::<SquaredEuclidean>(pt).distance.sqrt())
                    .collect();
                dists.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                let median_d = dists.get(dists.len() / 2).copied().unwrap_or(0.0);
                median_d > char_height * 0.28 && x_offset > char_height * 0.22
            } else {
                false
            }
        } else {
            false
        };

        let centroid_y_norm = (s.centroid.y - char_min_y) / char_height;
        let is_efmi_long_hair = matches!(game_type, GameType::Efmi | GameType::Wwmi)
            && max_y_norm >= 0.90
            && min_y_norm >= 0.48
            && centroid_y_norm >= 0.72
            && h_frac <= 0.52;
        let kind = if section_weapon_hint(vb_key) || is_asymmetric_lateral || is_spatial_outlier {
            DrawAnatomyKind::Weapon
        } else if min_y_norm >= 0.78 && h_frac <= 0.06 {
            // Ultra-thin eye-level bands (e.g. EFMI Perlica Component5 irises at Y=1.49..1.52)
            // must NEVER be treated as HeadHair!
            DrawAnatomyKind::Accessory
        } else if (min_y_norm >= 0.68 && h_frac <= 0.36) || is_efmi_long_hair {
            if section_face_hint(vb_key) {
                DrawAnatomyKind::Face
            } else {
                DrawAnatomyKind::HeadHair
            }
        } else if max_y_norm <= 0.58 && min_y_norm <= 0.22 && h_frac >= 0.20 {
            DrawAnatomyKind::Legs
        } else if h_frac < 0.14 && s.width() < char_height * 0.16 && s.vcount < 1_500 {
            DrawAnatomyKind::Accessory
        } else {
            DrawAnatomyKind::TorsoBody
        };
        vb_anatomy.insert(vb_key.clone(), kind);
    }

    // Refine draw anatomy with section hints and map to bound textures.
    // Track textures that also bind TorsoBody/Legs so shared body+ear atlases (e.g. EFMI Ardelia
    // `2ee77752` dress+ears, ZZMI `MiyabiBodyA` legs+ears) stay `TorsoBody`, never `HeadHair`!
    let mut texture_anatomies: BTreeMap<String, DrawAnatomyKind> = BTreeMap::new();
    let mut shared_body_textures: std::collections::BTreeSet<String> =
        std::collections::BTreeSet::new();
    let mut has_torso_or_legs = false;
    let mut has_head_hair = false;
    let mut has_face = false;
    let mut has_weapon = false;

    for draw in &ini_scan.draw_calls {
        let mut kind = draw
            .vb0_rel
            .as_deref()
            .and_then(|v| vb_anatomy.get(v).copied())
            .unwrap_or(DrawAnatomyKind::Unknown);

        // Combine strong section hints when VB is shared or absent.
        if section_weapon_hint(&draw.section_name) {
            kind = DrawAnatomyKind::Weapon;
        } else if section_face_hint(&draw.section_name) {
            kind = DrawAnatomyKind::Face;
        } else if section_hair_hint(&draw.section_name, game_type)
            && matches!(kind, DrawAnatomyKind::Unknown | DrawAnatomyKind::Accessory)
        {
            kind = DrawAnatomyKind::HeadHair;
        }

        match kind {
            DrawAnatomyKind::TorsoBody | DrawAnatomyKind::Legs => has_torso_or_legs = true,
            DrawAnatomyKind::HeadHair => has_head_hair = true,
            DrawAnatomyKind::Face => has_face = true,
            DrawAnatomyKind::Weapon => has_weapon = true,
            DrawAnatomyKind::Accessory | DrawAnatomyKind::Unknown => {}
        }

        if kind != DrawAnatomyKind::Unknown {
            for tex_rel in draw.slot_textures.values() {
                if matches!(kind, DrawAnatomyKind::TorsoBody | DrawAnatomyKind::Legs) {
                    shared_body_textures.insert(tex_rel.clone());
                }
                texture_anatomies
                    .entry(tex_rel.clone())
                    .and_modify(|existing| {
                        if anatomy_priority(kind) > anatomy_priority(*existing) {
                            *existing = kind;
                        }
                    })
                    .or_insert(kind);
            }
        }
    }
    // EFMI / WWMI component-indexed textures (`Textures/Components-1 t=....dds`) often bind via
    // `CheckTextureOverride = ps-t0..t20` rather than explicit per-draw `ps-t0 = Resource_*`.
    // Propagate `ComponentN_VB0` 3D anatomy onto matching `Components-<ids>` textures while still
    // tracking `shared_body_textures` so body+hair shared sheets remain protected from hair bleed.
    if matches!(game_type, GameType::Efmi | GameType::Wwmi) {
        let mut comp_anatomy: BTreeMap<String, DrawAnatomyKind> = BTreeMap::new();
        for (vb_key, &kind) in &vb_anatomy {
            if kind == DrawAnatomyKind::Unknown {
                continue;
            }
            let base = vb_key
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(vb_key)
                .to_ascii_lowercase();
            let comp_id = base
                .split("component")
                .nth(1)
                .map(|rest| {
                    rest.trim_start_matches(['_', '-'])
                        .chars()
                        .take_while(|c| c.is_ascii_digit())
                        .collect::<String>()
                })
                .filter(|s| !s.is_empty());
            if let Some(cid) = comp_id {
                comp_anatomy
                    .entry(cid)
                    .and_modify(|existing| {
                        if anatomy_priority(kind) > anatomy_priority(*existing) {
                            *existing = kind;
                        }
                    })
                    .or_insert(kind);
            }
        }
        if !comp_anatomy.is_empty() {
            for tex_rel in &ini_scan.ini_referenced_textures {
                let fname = tex_rel
                    .rsplit(['/', '\\'])
                    .next()
                    .unwrap_or(tex_rel)
                    .to_ascii_lowercase();
                let Some(after) = fname.strip_prefix("components-") else {
                    continue;
                };
                let nums = after.split_whitespace().next().unwrap_or(after);
                for cid in nums.split('-').filter(|s| !s.is_empty()) {
                    let Some(&kind) = comp_anatomy.get(cid) else {
                        continue;
                    };
                    if matches!(kind, DrawAnatomyKind::TorsoBody | DrawAnatomyKind::Legs) {
                        shared_body_textures.insert(tex_rel.clone());
                    }
                    texture_anatomies
                        .entry(tex_rel.clone())
                        .and_modify(|existing| {
                            if anatomy_priority(kind) > anatomy_priority(*existing) {
                                *existing = kind;
                            }
                        })
                        .or_insert(kind);
                }
            }
        }
    }

    for tex_rel in &shared_body_textures {
        let low = tex_rel.to_ascii_lowercase();
        let explicitly_hair = low.contains("hair")
            || (matches!(game_type, GameType::Gimi | GameType::Himi)
                && low.contains("head")
                && !low.contains("face")
                && !low.contains("body"));
        if !explicitly_hair {
            if let Some(kind) = texture_anatomies.get_mut(tex_rel) {
                if *kind == DrawAnatomyKind::HeadHair {
                    *kind = DrawAnatomyKind::TorsoBody;
                }
            }
        }
    }

    // EFMI component-numbered texture anatomy propagation (`Textures/Components-1 t=<hash>.dds`
    // -> inherits `DrawAnatomyKind` from `Component1_VB0.buf` / `CommandList_Draw_Component1`
    // even when textures bind via `[TextureOverride_TextureN]` `this = ...` instead of `ps-t*`).
    if game_type == GameType::Efmi {
        let extract_comp_num = |raw: &str| -> Option<String> {
            let low = raw.to_ascii_lowercase();
            let after = low.split("component").nth(1)?;
            let digits: String = after
                .trim_start_matches(['_', '-'])
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            (!digits.is_empty()).then_some(digits)
        };
        let mut comp_anatomy: BTreeMap<String, DrawAnatomyKind> = BTreeMap::new();
        for (vb_rel, &kind) in &vb_anatomy {
            if kind != DrawAnatomyKind::Unknown {
                if let Some(cid) = extract_comp_num(vb_rel) {
                    comp_anatomy
                        .entry(cid)
                        .and_modify(|e| {
                            if anatomy_priority(kind) > anatomy_priority(*e) {
                                *e = kind;
                            }
                        })
                        .or_insert(kind);
                }
            }
        }
        if !comp_anatomy.is_empty() {
            for tex_rel in ini_scan.texture_slots.keys() {
                if texture_anatomies.contains_key(tex_rel) {
                    continue;
                }
                let fname = tex_rel.rsplit('/').next().unwrap_or(tex_rel);
                let Some(after) = fname.strip_prefix("components-") else {
                    continue;
                };
                let nums_tok = after.split_whitespace().next().unwrap_or(after);
                let mut kinds: Vec<DrawAnatomyKind> = Vec::new();
                for cid in nums_tok.split('-') {
                    if let Some(&k) = comp_anatomy.get(cid) {
                        kinds.push(k);
                    }
                }
                if kinds.is_empty() {
                    continue;
                }
                let resolved = if kinds
                    .iter()
                    .any(|k| matches!(k, DrawAnatomyKind::TorsoBody | DrawAnatomyKind::Legs))
                {
                    DrawAnatomyKind::TorsoBody
                } else if kinds.iter().all(|k| *k == DrawAnatomyKind::HeadHair) {
                    DrawAnatomyKind::HeadHair
                } else {
                    *kinds
                        .iter()
                        .max_by_key(|&&k| anatomy_priority(k))
                        .unwrap_or(&DrawAnatomyKind::Unknown)
                };
                if resolved != DrawAnatomyKind::Unknown {
                    texture_anatomies.insert(tex_rel.clone(), resolved);
                }
            }
        }
    }

    // Also inspect unattached VBs in case draw_calls only had texture overrides without vb0.
    for &k in vb_anatomy.values() {
        match k {
            DrawAnatomyKind::TorsoBody | DrawAnatomyKind::Legs => has_torso_or_legs = true,
            DrawAnatomyKind::HeadHair => has_head_hair = true,
            DrawAnatomyKind::Face => has_face = true,
            DrawAnatomyKind::Weapon => has_weapon = true,
            DrawAnatomyKind::Accessory | DrawAnatomyKind::Unknown => {}
        }
    }

    // Detect standalone floating hair-cap mods (single elevated VB spanning only the head region,
    // e.g. height < 0.55m and bottom > 0.85m above floor, or height < 55cm and bottom > 85cm).
    let unit_scale = if char_max_y > 20.0 { 100.0 } else { 1.0 };
    let norm_h = char_height / unit_scale;
    let norm_min_y = char_min_y / unit_scale;
    let norm_max_y = char_max_y / unit_scale;
    let norm_depth = char_depth / unit_scale;
    let single_elevated_cap =
        norm_h < 0.62 && norm_min_y >= 0.80 && (1.10..=2.30).contains(&norm_max_y);

    let body_archetype = if single_elevated_cap || (has_head_hair && !has_torso_or_legs) {
        BodyArchetype::FloatingHairCap
    } else if has_torso_or_legs && has_weapon {
        BodyArchetype::WeaponAttached
    } else if has_torso_or_legs && (has_head_hair || has_face || norm_h >= 1.38) {
        BodyArchetype::FullWithHair
    } else if has_torso_or_legs {
        BodyArchetype::FullHeadless
    } else if !vb_samples.is_empty() {
        BodyArchetype::BodyPartOnly
    } else {
        BodyArchetype::TextureOverrideOnly
    };

    GeometryProbeResult {
        body_archetype,
        metrics: GeometryMetrics {
            vb_count: vb_samples.len(),
            norm_min_y,
            norm_max_y,
            norm_h,
            norm_depth,
            has_torso_or_legs,
            has_weapon,
        },
        texture_anatomies,
        vb0_anatomies: vb_anatomy,
    }
}
