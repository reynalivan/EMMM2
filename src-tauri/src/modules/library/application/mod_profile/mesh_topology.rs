//! Studio Brain V5 — 3D Mesh Topology, Open-Boundary Neck Loops, `parry3d` Raycast Occupancy,
//! and Outer-Cloth Layer Detection.
//!
//! Operates in canonical Y-up meter coordinates (`X` right, `Y` up, `+Z` front).

use parry3d::math::Vector;
use parry3d::query::{PointQueryWithLocation, Ray, RayCast};
use parry3d::shape::TriMesh;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet, VecDeque};

/// Exact millimeter-accurate open neck boundary loop discovered on a headless body mesh.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NeckRing3D {
    pub center: [f32; 3],
    pub radius: f32,
    pub edge_count: usize,
}

/// Raycast measurement of whether the mod's own geometry already occupies the front face cavity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FaceOccupancyReport {
    pub hit_count: usize,
    pub lower_face_hits: usize,
    pub total_rays: usize,
    pub occupancy_ratio: f32,
    pub median_front_z: Option<f32>,
}

impl FaceOccupancyReport {
    /// True only when a coherent front-facing surface occupies BOTH the general face socket
    /// (`>= 52%` of 25 rays) AND the lower cheek/nose/chin band (`>= 5` of 10 lower rays),
    /// ensuring overhanging forehead bangs can never falsely suppress missing-face injection.
    pub fn has_built_in_face(&self) -> bool {
        self.occupancy_ratio >= 0.52 && self.lower_face_hits >= 5
    }
}

/// Converts raw mesh coordinates to canonical Y-up (`X` right, `Y` up, `+Z` front).
#[inline]
pub fn to_canonical_pos(raw: [f32; 3], is_z_up: bool) -> [f32; 3] {
    if is_z_up {
        [raw[0], raw[2], -raw[1]]
    } else {
        raw
    }
}

/// Builds a `parry3d::shape::TriMesh` in canonical Y-up space, filtering non-finite and
/// degenerate triangles so BVH queries are guaranteed safe and finite.
pub fn build_canonical_trimesh(positions: &[[f32; 3]], indices: &[[u32; 3]]) -> Option<TriMesh> {
    if positions.len() < 3 || indices.is_empty() {
        return None;
    }
    let verts: Vec<Vector> = positions
        .iter()
        .map(|&[x, y, z]| {
            if x.is_finite() && y.is_finite() && z.is_finite() {
                Vector::new(x, y, z)
            } else {
                Vector::ZERO
            }
        })
        .collect();
    let vcount = verts.len() as u32;
    let mut clean_tris = Vec::with_capacity(indices.len());
    for &[a, b, c] in indices {
        if a >= vcount || b >= vcount || c >= vcount || a == b || b == c || a == c {
            continue;
        }
        let pa = verts[a as usize];
        let pb = verts[b as usize];
        let pc = verts[c as usize];
        if (pb - pa).cross(pc - pa).length_squared() <= 1e-12 {
            continue;
        }
        clean_tris.push([a, b, c]);
    }
    if clean_tris.is_empty() {
        return None;
    }
    TriMesh::new(verts, clean_tris).ok()
}

/// Quantizes a 3D coordinate to a `0.25mm` spatial grid key so split UV-seam vertices along a
/// closed mesh surface weld cleanly before counting half-edge boundary loops.
#[inline]
fn spatial_weld_key(p: [f32; 3]) -> [i32; 3] {
    [
        (p[0] * 4000.0).round() as i32,
        (p[1] * 4000.0).round() as i32,
        (p[2] * 4000.0).round() as i32,
    ]
}

/// Detects the exact open neck boundary loop on a headless humanoid mesh (canonical Y-up) by
/// counting spatially-welded undirected edges used by exactly 1 triangle and extracting the
/// highest centered compact ring (`radius ∈ [2.2cm..9.5cm]`, `|cx| <= 5cm`).
pub fn find_open_boundary_neck_loop(
    positions: &[[f32; 3]],
    indices: &[[u32; 3]],
) -> Option<NeckRing3D> {
    if positions.len() < 12 || indices.len() < 8 {
        return None;
    }
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for &[x, y, z] in positions {
        if x.is_finite() && y.is_finite() && z.is_finite() && x.abs() < 0.35 && y >= -0.15 {
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
    }
    let height = max_y - min_y;
    if !height.is_finite() || height < 0.55 {
        return None;
    }

    // Weld vertices sharing the same 3D coordinate across UV seams.
    let mut key_to_weld: HashMap<[i32; 3], u32> = HashMap::with_capacity(positions.len());
    let mut weld_pos: Vec<[f32; 3]> = Vec::with_capacity(positions.len());
    let mut remap: Vec<u32> = Vec::with_capacity(positions.len());
    for &p in positions {
        if !p[0].is_finite() || !p[1].is_finite() || !p[2].is_finite() {
            remap.push(u32::MAX);
            continue;
        }
        let k = spatial_weld_key(p);
        let id = *key_to_weld.entry(k).or_insert_with(|| {
            let next = weld_pos.len() as u32;
            weld_pos.push(p);
            next
        });
        remap.push(id);
    }

    let mut edge_counts: HashMap<(u32, u32), u32> = HashMap::with_capacity(indices.len() * 2);
    for &[ia, ib, ic] in indices {
        let Some(&wa) = remap.get(ia as usize) else {
            continue;
        };
        let Some(&wb) = remap.get(ib as usize) else {
            continue;
        };
        let Some(&wc) = remap.get(ic as usize) else {
            continue;
        };
        if wa == u32::MAX || wb == u32::MAX || wc == u32::MAX || wa == wb || wb == wc || wa == wc {
            continue;
        }
        for (u, v) in [(wa, wb), (wb, wc), (wc, wa)] {
            let edge = if u < v { (u, v) } else { (v, u) };
            *edge_counts.entry(edge).or_insert(0) += 1;
        }
    }

    // Estimate stature scale factor (`1.0` at ~1.60m, clamped for chibi ~1.05m and tall ~1.95m).
    let w_est_initial = (height / 1.60).clamp(0.62, 1.25);

    // Estimate anatomical shoulder height (`max y <= 94% H` where torso spans `|x| ∈ [13.5..34cm]`,
    // strictly wider than a head/hood radius <= 11cm) so open boundary rings at the top of
    // hats/hair/hoods (`Charlotte`, `Keqing`, `Zhongli`, `Belle`) are rejected while true headless
    // neck openings (`Nekomata`, `Klee`, synthetic torso cylinders) pass cleanly.
    let mut shoulder_y = min_y + height * 0.78;
    let mut found_shoulder = false;
    let shoulder_cap_y = min_y + height * 0.94;
    for &[x, y, z] in positions {
        if x.is_finite()
            && y.is_finite()
            && z.is_finite()
            && y >= min_y + height * 0.55
            && y <= shoulder_cap_y
            && (0.135..=0.34).contains(&x.abs())
            && (!found_shoulder || y > shoulder_y)
        {
            shoulder_y = y;
            found_shoulder = true;
        }
    }
    let has_head_above_shoulders = (max_y - shoulder_y) >= 0.24 * w_est_initial;
    // Headless torsos are missing ~0.24m of head height; adjust stature factor so neck bands scale cleanly.
    let w_est = if has_head_above_shoulders {
        w_est_initial
    } else {
        ((height + 0.24) / 1.60).clamp(0.62, 1.25)
    };

    // Keep open boundary edges (`count == 1`) inside the anatomical shoulder-to-neck zone.
    // When full head/hair geometry rises above the shoulders (`Ellen`), cap `neck_y_hi` strictly
    // below the lower jaw (`max_y - 21.5cm * w_est` & `shoulder_y + 10.5cm * w_est`) so bangs/hood rims are rejected.
    let neck_y_lo = (shoulder_y - 0.03 * w_est).max(min_y + height * 0.62);
    let neck_y_hi = if has_head_above_shoulders {
        (shoulder_y + 0.105 * w_est).min(max_y - 0.215 * w_est)
    } else {
        shoulder_y + 0.18 * w_est
    };
    if neck_y_hi < neck_y_lo {
        return None;
    }
    let max_edge_x = 0.14 * w_est;
    let mut adj: HashMap<u32, Vec<u32>> = HashMap::new();
    for ((u, v), cnt) in edge_counts {
        if cnt != 1 {
            continue;
        }
        let pu = weld_pos[u as usize];
        let pv = weld_pos[v as usize];
        if pu[0].abs() > max_edge_x
            || pv[0].abs() > max_edge_x
            || pu[1] < neck_y_lo
            || pv[1] < neck_y_lo
            || pu[1] > neck_y_hi
            || pv[1] > neck_y_hi
        {
            continue;
        }
        adj.entry(u).or_default().push(v);
        adj.entry(v).or_default().push(u);
    }
    if adj.len() < 8 {
        return None;
    }

    // Extract connected boundary loops and score compact circular neck openings near X = 0.
    let mut visited: HashSet<u32> = HashSet::with_capacity(adj.len());
    let mut best: Option<(f32, NeckRing3D)> = None;
    let mut queue = VecDeque::new();

    for &start in adj.keys() {
        if !visited.insert(start) {
            continue;
        }
        queue.clear();
        queue.push_back(start);
        let mut comp = Vec::new();
        while let Some(cur) = queue.pop_front() {
            comp.push(cur);
            if let Some(nbs) = adj.get(&cur) {
                for &nb in nbs {
                    if visited.insert(nb) {
                        queue.push_back(nb);
                    }
                }
            }
        }
        if comp.len() < 8 || comp.len() > 260 {
            continue;
        }
        let mut sx = 0.0_f64;
        let mut sy = 0.0_f64;
        let mut sz = 0.0_f64;
        let mut lo_y = f32::INFINITY;
        let mut hi_y = f32::NEG_INFINITY;
        for &vid in &comp {
            let p = weld_pos[vid as usize];
            sx += p[0] as f64;
            sy += p[1] as f64;
            sz += p[2] as f64;
            lo_y = lo_y.min(p[1]);
            hi_y = hi_y.max(p[1]);
        }
        let n = comp.len() as f64;
        let cx = (sx / n) as f32;
        let cy = (sy / n) as f32;
        let cz = (sz / n) as f32;
        if cx.abs() > 0.05 * w_est || (hi_y - lo_y) > 0.075 * w_est {
            continue;
        }
        let mut r_sum = 0.0_f64;
        let mut r_max = 0.0_f32;
        for &vid in &comp {
            let p = weld_pos[vid as usize];
            let r = (p[0] - cx).hypot(p[2] - cz);
            r_sum += r as f64;
            r_max = r_max.max(r);
        }
        let mean_r = (r_sum / n) as f32;
        let mean_r_lo = 0.022 * w_est;
        let mean_r_hi = 0.095 * w_est;
        if !(mean_r_lo..=mean_r_hi).contains(&mean_r) || r_max > mean_r * 2.1 {
            continue;
        }
        if cy < neck_y_lo || cy > neck_y_hi {
            continue;
        }
        // Prefer the compact neck ring closest to the anatomical collarbone-to-neck base
        // (`shoulder_y + 5.5cm * w_est` on haired bodies, `+7.5cm * w_est` on headless torsos) centered on `X = 0`.
        let target_neck_y = if has_head_above_shoulders {
            shoulder_y + 0.055 * w_est
        } else {
            shoulder_y + 0.075 * w_est
        };
        let score =
            -(cy - target_neck_y).abs() * 3.0 - cx.abs() * 2.5 - (mean_r - 0.046 * w_est).abs();
        let ring = NeckRing3D {
            center: [cx, cy, cz],
            radius: mean_r,
            edge_count: comp.len(),
        };
        if best.as_ref().is_none_or(|(bs, _)| score > *bs) {
            best = Some((score, ring));
        }
    }
    best.map(|(_, ring)| ring)
}

/// Probes a 5×5 front raycast grid (`+Z → -Z`) across the anatomical face socket to detect
/// whether the mod's own mesh ALREADY includes a built-in face (`Varesa`, `Aloy`) so duplicate
/// fallback FBX heads are never injected.
pub fn probe_own_face_occupancy(
    trimesh: &TriMesh,
    head_center_x: f32,
    neck_y: f32,
    crown_y: f32,
    head_mid_z: f32,
) -> FaceOccupancyReport {
    let cavity_h = (crown_y - neck_y).clamp(0.14, 0.28);
    let y_lo = neck_y + cavity_h * 0.20;
    let y_hi = neck_y + cavity_h * 0.78;
    let x_half = 0.044_f32;
    let z_origin = head_mid_z + 0.35;
    let z_min_valid = head_mid_z + 0.018;
    let z_max_valid = head_mid_z + 0.165;
    let dir = Vector::new(0.0, 0.0, -1.0);

    let mut hit_zs = Vec::with_capacity(25);
    let mut lower_face_hits = 0_usize;
    let total_rays = 25_usize;
    for iy in 0..5 {
        let ty = iy as f32 / 4.0;
        let ry = y_lo + (y_hi - y_lo) * ty;
        for ix in 0..5 {
            let tx = ix as f32 / 4.0;
            let rx = head_center_x - x_half + (2.0 * x_half) * tx;
            let ray = Ray::new(Vector::new(rx, ry, z_origin), dir);
            if let Some(hit) = trimesh.cast_local_ray_and_get_normal(&ray, 0.60, true) {
                let hit_z = z_origin - hit.time_of_impact;
                // Require front-facing surface (`normal.z > 0.35`) in the face plane (not inner back skull!).
                if hit.normal.z > 0.35 && (z_min_valid..=z_max_valid).contains(&hit_z) {
                    hit_zs.push(hit_z);
                    if iy <= 1 {
                        lower_face_hits += 1;
                    }
                }
            }
        }
    }

    let hit_count = hit_zs.len();
    let median_front_z = if !hit_zs.is_empty() {
        hit_zs.sort_by(|a, b| a.total_cmp(b));
        Some(hit_zs[hit_zs.len() / 2])
    } else {
        None
    };
    FaceOccupancyReport {
        hit_count,
        lower_face_hits,
        total_rays,
        occupancy_ratio: hit_count as f32 / total_rays as f32,
        median_front_z,
    }
}

/// Identifies vertices belonging to an outer cloth / sock / swimsuit shell floating `2.5mm..22mm`
/// outside an underlying skin surface by casting short inward rays along `-normal`.
pub fn probe_outer_cloth_vertices(
    trimesh: &TriMesh,
    positions: &[[f32; 3]],
    normals: &[[f32; 3]],
) -> Vec<bool> {
    if positions.len() != normals.len() || positions.is_empty() {
        return vec![false; positions.len()];
    }
    const MIN_LAYER_GAP: f32 = 0.0025;
    const MAX_LAYER_GAP: f32 = 0.022;
    const RAY_BIAS: f32 = 0.0012;

    positions
        .par_iter()
        .zip(normals.par_iter())
        .map(|(&p, &n)| {
            let nv = Vector::new(n[0], n[1], n[2]);
            let len = nv.length();
            if !len.is_finite() || len < 0.25 {
                return false;
            }
            let unit_n = nv / len;
            let origin = Vector::new(p[0], p[1], p[2]) - unit_n * RAY_BIAS;
            let ray = Ray::new(origin, -unit_n);
            let Some(hit) = trimesh.cast_local_ray_and_get_normal(&ray, MAX_LAYER_GAP, false)
            else {
                return false;
            };
            let dist = hit.time_of_impact + RAY_BIAS;
            // Inner skin layer underneath faces the SAME outward normal (`dot > 0.45`).
            (MIN_LAYER_GAP..=MAX_LAYER_GAP).contains(&dist) && hit.normal.dot(unit_n) > 0.45
        })
        .collect()
}

/// Exact closest-point projection onto a `parry3d::TriMesh`, returning `(closest_pt, normal, dist)`.
pub fn project_point_to_surface(
    trimesh: &TriMesh,
    point: [f32; 3],
) -> Option<([f32; 3], [f32; 3], f32)> {
    let q = Vector::new(point[0], point[1], point[2]);
    let (proj, (feat_tri, _bary)) = trimesh.project_local_point_and_get_location(q, true);
    let cp = proj.point;
    let dist = (cp - q).length();
    if !dist.is_finite() {
        return None;
    }
    let tri_n = trimesh
        .triangle(feat_tri)
        .normal()
        .map(|n| [n.x, n.y, n.z])
        .unwrap_or_else(|| {
            let d = q - cp;
            let dl = d.length();
            if dl > 1e-6 {
                [d.x / dl, d.y / dl, d.z / dl]
            } else {
                [0.0, 0.0, 1.0]
            }
        });
    Some(([cp.x, cp.y, cp.z], tri_n, dist))
}

#[cfg(test)]
mod tests {
    use super::*;

    type CylinderMesh = (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<[u32; 3]>);

    fn build_open_cylinder(
        y_lo: f32,
        y_hi: f32,
        radius_at_y: impl Fn(f32) -> f32,
        rings: usize,
        segs: usize,
        split_uv_seam: bool,
    ) -> CylinderMesh {
        let cols = if split_uv_seam { segs + 1 } else { segs };
        let mut pos = Vec::new();
        let mut nrm = Vec::new();
        for r in 0..=rings {
            let ty = r as f32 / rings as f32;
            let y = y_lo + (y_hi - y_lo) * ty;
            let rad = radius_at_y(y);
            for s in 0..cols {
                let ang = (s % segs) as f32 * std::f32::consts::TAU / segs as f32;
                let (sn, cs) = ang.sin_cos();
                pos.push([cs * rad, y, sn * rad]);
                nrm.push([cs, 0.0, sn]);
            }
        }
        let mut tris = Vec::new();
        for r in 0..rings {
            for s in 0..segs {
                let s_next = if split_uv_seam { s + 1 } else { (s + 1) % segs };
                let a = (r * cols + s) as u32;
                let b = (r * cols + s_next) as u32;
                let c = ((r + 1) * cols + s) as u32;
                let d = ((r + 1) * cols + s_next) as u32;
                tris.push([a, c, b]);
                tris.push([b, c, d]);
            }
        }
        (pos, nrm, tris)
    }

    #[test]
    fn open_boundary_neck_loop_welds_uv_seams_and_locates_exact_neck_ring() {
        // Headless torso cylinder from Y=0.0..1.16m narrowing to r=0.042m at the neck rim,
        // with a split UV seam along angle=0 (which must NOT produce fake vertical boundary edges!).
        let (pos, _, tris) = build_open_cylinder(
            0.0,
            1.16,
            |y| if y > 1.08 { 0.042 } else { 0.14 },
            16,
            24,
            true,
        );
        let ring = find_open_boundary_neck_loop(&pos, &tris).expect("neck loop must be detected");
        assert!(
            (ring.center[1] - 1.16).abs() < 0.005,
            "neck Y={}",
            ring.center[1]
        );
        assert!(ring.center[0].abs() < 0.005);
        assert!(
            (ring.radius - 0.042).abs() < 0.004,
            "radius={}",
            ring.radius
        );
        assert_eq!(ring.edge_count, 24);
    }

    #[test]
    fn open_boundary_neck_loop_scales_band_for_chibi_and_tall_statures() {
        // Chibi headless torso (~0.84m tall, ~1.05m with head) with narrow neck r=0.019m
        // (< unscaled 0.022m floor, accepted when scaled by w_est ~= 0.675).
        let (chibi_pos, _, chibi_tris) = build_open_cylinder(
            0.0,
            0.84,
            |y| if y > 0.77 { 0.019 } else { 0.14 },
            14,
            24,
            true,
        );
        let chibi_ring = find_open_boundary_neck_loop(&chibi_pos, &chibi_tris)
            .expect("chibi narrow neck loop must be detected with W_est scaling");
        assert!((chibi_ring.center[1] - 0.84).abs() < 0.005);
        assert!((chibi_ring.radius - 0.019).abs() < 0.003);

        // Tall headless torso (~1.72m tall, ~1.96m with head) with wider neck r=0.104m
        // (> unscaled 0.095m ceiling, accepted when scaled by w_est ~= 1.225).
        let (tall_pos, _, tall_tris) = build_open_cylinder(
            0.0,
            1.72,
            |y| if y > 1.60 { 0.104 } else { 0.18 },
            20,
            24,
            true,
        );
        let tall_ring = find_open_boundary_neck_loop(&tall_pos, &tall_tris)
            .expect("tall wider neck loop must be detected with W_est scaling");
        assert!((tall_ring.center[1] - 1.72).abs() < 0.005);
        assert!((tall_ring.radius - 0.104).abs() < 0.004);
    }

    #[test]
    fn own_face_occupancy_distinguishes_hollow_hair_shell_from_built_in_face() {
        // 1. Hollow back-of-head hair shell (`z = -0.06` only, empty front socket).
        let back_verts = vec![
            [-0.10, 1.25, -0.06],
            [0.10, 1.25, -0.06],
            [0.10, 1.50, -0.06],
            [-0.10, 1.50, -0.06],
        ];
        let back_tris = vec![[0, 1, 2], [0, 2, 3]];
        let hollow_mesh = build_canonical_trimesh(&back_verts, &back_tris).unwrap();
        let hollow_rep = probe_own_face_occupancy(&hollow_mesh, 0.0, 1.25, 1.50, 0.0);
        assert!(
            hollow_rep.occupancy_ratio < 0.10,
            "hollow hair shell must not trigger own-face occupancy: {hollow_rep:?}"
        );

        // 2. Forehead bangs ONLY (`y = 1.40..1.50`) must NOT trigger `has_built_in_face()`.
        let bangs_verts = vec![
            [-0.08, 1.40, 0.080],
            [0.08, 1.40, 0.080],
            [0.08, 1.50, 0.080],
            [-0.08, 1.50, 0.080],
        ];
        let bangs_mesh = build_canonical_trimesh(&bangs_verts, &back_tris).unwrap();
        let bangs_rep = probe_own_face_occupancy(&bangs_mesh, 0.0, 1.25, 1.50, 0.0);
        assert!(
            !bangs_rep.has_built_in_face(),
            "forehead bangs alone must not suppress face injection: {bangs_rep:?}"
        );

        // 3. Built-in front face surface at `z = +0.075` facing `+Z`.
        let face_verts = vec![
            [-0.08, 1.26, 0.075],
            [0.08, 1.26, 0.075],
            [0.08, 1.48, 0.075],
            [-0.08, 1.48, 0.075],
        ];
        let face_tris = vec![[0, 1, 2], [0, 2, 3]];
        let solid_mesh = build_canonical_trimesh(&face_verts, &face_tris).unwrap();
        let solid_rep = probe_own_face_occupancy(&solid_mesh, 0.0, 1.25, 1.50, 0.0);
        assert!(
            solid_rep.has_built_in_face() && solid_rep.occupancy_ratio >= 0.80,
            "built-in face must report high occupancy: {solid_rep:?}"
        );
    }

    #[test]
    fn outer_cloth_probe_detects_sock_layer_over_inner_skin() {
        let (mut pos, mut nrm, mut tris) = build_open_cylinder(0.0, 0.6, |_| 0.060, 8, 24, false);
        let inner_count = pos.len();
        let (outer_pos, outer_nrm, outer_tris) =
            build_open_cylinder(0.1, 0.4, |_| 0.068, 6, 24, false);
        let offset = pos.len() as u32;
        pos.extend(outer_pos);
        nrm.extend(outer_nrm);
        tris.extend(
            outer_tris
                .into_iter()
                .map(|[a, b, c]| [a + offset, b + offset, c + offset]),
        );

        let trimesh = build_canonical_trimesh(&pos, &tris).unwrap();
        let flags = probe_outer_cloth_vertices(&trimesh, &pos, &nrm);
        let inner_hits = flags[..inner_count].iter().filter(|&&f| f).count();
        let outer_hits = flags[inner_count..].iter().filter(|&&f| f).count();
        assert_eq!(
            inner_hits, 0,
            "inner skin layer must never be flagged outer cloth"
        );
        assert!(
            outer_hits * 100 >= (flags.len() - inner_count) * 80,
            "outer sock layer 8mm outside skin must be detected: {outer_hits}/{}",
            flags.len() - inner_count
        );
    }

    #[test]
    fn faer_sparse_cholesky_diffuses_laplacian_weights_smoothly() {
        use faer::linalg::solvers::Solve;
        use faer::sparse::{SparseColMat, Triplet};
        use faer::Mat;

        // 1D chain of 5 vertices with step weight [0, 0, 1, 1, 1]; solve `(I + 2*L) x = b`.
        let n = 5_usize;
        let lambda = 2.0_f64;
        let mut triplets = Vec::new();
        for i in 0..n {
            let mut deg = 0.0_f64;
            if i > 0 {
                deg += 1.0;
                triplets.push(Triplet::new(i, i - 1, -lambda));
            }
            if i + 1 < n {
                deg += 1.0;
                triplets.push(Triplet::new(i, i + 1, -lambda));
            }
            triplets.push(Triplet::new(i, i, 1.0 + lambda * deg));
        }
        let a = SparseColMat::try_new_from_triplets(n, n, &triplets).unwrap();
        let llt = a.sp_cholesky(faer::Side::Lower).unwrap();
        let rhs = Mat::from_fn(n, 1, |i, _| if i >= 2 { 1.0_f64 } else { 0.0_f64 });
        let sol = llt.solve(&rhs);
        // Smoothed weights must be strictly monotonically increasing with zero oscillation.
        for i in 0..(n - 1) {
            assert!(
                sol[(i, 0)] < sol[(i + 1, 0)],
                "expected smooth monotonic diffusion: {} vs {}",
                sol[(i, 0)],
                sol[(i + 1, 0)]
            );
        }
    }
}
