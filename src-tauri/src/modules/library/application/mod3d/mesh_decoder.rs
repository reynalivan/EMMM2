//! Canonical 3DMigoto / XXMI Mesh Buffer Decoder (Studio Brain V6).
//!
//! Single authoritative reader for `VB0` (positions/normals), `TC` (`f32`/`f16` UVs),
//! `IB` (`R16`/`R32` + `start_index`/`index_count`/`base_vertex`), and `VB2` (`Blend` weights
//! & bone indices — standalone stride-32/stride-12 OR embedded inside Combined DrawVBs).
//!
//! All returned positions and normals are guaranteed finite and normalized to canonical Y-up
//! meters (`X` right, `Y` up, `+Z` front).

use super::base_assets::{BASE_ASSET_PREFIX, CACHED_BASE_ASSET_PREFIX, CROSS_MOD_ASSET_PREFIX};
use super::types::{Mod3dManifest, Mod3dMeshDraw, Mod3dToggleOption};
use crate::modules::library::application::body_shape::{
    bone_analyzer, is_combined_draw_vb_stride, BLEND_STRIDE, EFMI_BLEND_STRIDE,
};
use std::collections::HashMap;
use std::path::Path;

/// Canonical Y-up decoded draw geometry with optional UVs, normals, and 4-bone skinning weights.
#[derive(Debug, Clone)]
pub struct DecodedMeshBuffers {
    /// Canonical Y-up meters (`X` right, `Y` up, `+Z` front).
    pub positions_yup: Vec<[f32; 3]>,
    /// Canonical Y-up unit normals (populated only when `DecodeOptions::want_normals` is true).
    pub normals_yup: Vec<[f32; 3]>,
    /// `[u, v]` coordinates (populated only when `DecodeOptions::want_uvs` is true and TC resolves).
    pub uvs: Vec<[f32; 2]>,
    /// Compact local triangle indices (`0..positions_yup.len()`).
    pub indices: Vec<[u32; 3]>,
    /// 4-bone normalized skinning weights per local vertex (when `want_blend` and blend resolves).
    pub blend_weights: Option<Vec<[f32; 4]>>,
    /// 4-bone IDs per local vertex matching `blend_weights`.
    pub blend_indices: Option<Vec<[u16; 4]>>,
}

/// Controls which optional channels `read_draw_buffers` decodes and bounds triangle budget.
#[derive(Debug, Clone, Copy)]
pub struct DecodeOptions {
    pub want_normals: bool,
    pub want_uvs: bool,
    pub want_blend: bool,
    pub max_triangles: usize,
}

impl Default for DecodeOptions {
    fn default() -> Self {
        Self {
            want_normals: false,
            want_uvs: false,
            want_blend: false,
            max_triangles: 65_000,
        }
    }
}

/// Reusable in-memory file byte cache keyed by draw-relative buffer path so multi-draw meshes
/// sharing one `Position.buf` / `Texcoord.buf` / `Blend.buf` read each disk file at most once.
#[derive(Debug, Default)]
pub struct BufferFileCache {
    files: HashMap<String, Vec<u8>>,
}

impl BufferFileCache {
    pub fn get_or_read(&mut self, mod_root: &Path, rel_path: &str) -> Option<&[u8]> {
        if !self.files.contains_key(rel_path) {
            let bytes = std::fs::read(mod_root.join(rel_path)).ok()?;
            self.files.insert(rel_path.to_string(), bytes);
        }
        self.files.get(rel_path).map(Vec::as_slice)
    }
}

pub use crate::modules::library::application::mod_profile::primitives::to_canonical_yup;

/// Converts IEEE-754 binary16 (`DXGI_FORMAT_R16*_FLOAT`) bits to `f32`.
#[inline]
pub fn f16_to_f32(bits: u16) -> f32 {
    let sign = ((bits >> 15) & 1) as u32;
    let exp = ((bits >> 10) & 0x1f) as u32;
    let mant = (bits & 0x3ff) as u32;
    if exp == 0 {
        if mant == 0 {
            return f32::from_bits(sign << 31);
        }
        let mut m = mant;
        let mut e = -14_i32;
        while (m & 0x400) == 0 {
            m <<= 1;
            e -= 1;
        }
        m &= 0x3ff;
        let f_exp = ((e + 127) as u32) << 23;
        return f32::from_bits((sign << 31) | f_exp | (m << 13));
    }
    if exp == 31 {
        return f32::from_bits((sign << 31) | 0x7f80_0000 | (mant << 13));
    }
    let f_exp = (exp + 112) << 23;
    f32::from_bits((sign << 31) | f_exp | (mant << 13))
}

#[inline]
fn read_f32_le(buf: &[u8], off: usize) -> Option<f32> {
    let b: [u8; 4] = buf.get(off..off + 4)?.try_into().ok()?;
    Some(f32::from_le_bytes(b))
}

#[inline]
fn read_u16_le(buf: &[u8], off: usize) -> Option<u16> {
    let b: [u8; 2] = buf.get(off..off + 2)?.try_into().ok()?;
    Some(u16::from_le_bytes(b))
}

#[inline]
fn read_u32_le(buf: &[u8], off: usize) -> Option<u32> {
    let b: [u8; 4] = buf.get(off..off + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(b))
}

/// Returns true for synthetic external base-asset / cross-mod references that are not local mod files.
#[inline]
pub fn is_external_buffer_path(rel_path: &str) -> bool {
    rel_path.starts_with(BASE_ASSET_PREFIX)
        || rel_path.starts_with(CACHED_BASE_ASSET_PREFIX)
        || rel_path.starts_with(CROSS_MOD_ASSET_PREFIX)
}

/// Reads a single `[u, v]` pair from a Texcoord (or Combined DrawVB) buffer, supporting both
/// `R32G32_FLOAT` (`is_f16 = false`) and `R16G16_FLOAT` (`is_f16 = true`, common in EFMI/ZZMI).
pub fn read_uv_pair(
    tc: &[u8],
    vidx: usize,
    tc_stride: usize,
    uv_off: usize,
    is_f16: bool,
) -> Option<[f32; 2]> {
    let base = vidx.checked_mul(tc_stride)?.checked_add(uv_off)?;
    let (u, v) = if is_f16 {
        (
            f16_to_f32(read_u16_le(tc, base)?),
            f16_to_f32(read_u16_le(tc, base + 2)?),
        )
    } else {
        (read_f32_le(tc, base)?, read_f32_le(tc, base + 4)?)
    };
    if u.is_finite() && v.is_finite() && u.abs() <= 16.0 && v.abs() <= 16.0 {
        Some([u, v])
    } else {
        None
    }
}

/// Infers `(uv_offset, is_f16)` on a Texcoord buffer across all real 4-game strides
/// (`4, 8, 12, 16, 20, 24 [ZZMI], 28 [GIMI], 32, 36`) AND Combined DrawVB inline Texcoords
/// (`stride >= 52` starting at byte 40) by scoring valid `[0..1]` UV hit rates and UV variance.
pub fn infer_tc_uv_layout(
    tc: &[u8],
    tc_stride: usize,
    sample_indices: &[usize],
) -> Option<(usize, bool)> {
    let candidates: &[(usize, bool)] = match tc_stride {
        4 => &[(0, true)],
        8 => &[(0, false), (4, true), (0, true)],
        12 => &[(4, false), (0, false), (4, true), (8, true)],
        16 => &[(8, false), (4, false), (0, false), (4, true), (0, true)],
        20 => &[(4, false), (12, false), (8, false), (4, true), (0, false)],
        // ZZMI 601+ real mods use stride=24 (COLOR4 + f32/f16 UVs at offset 4/8/12/16).
        24 => &[
            (4, false),
            (4, true),
            (8, false),
            (12, false),
            (16, false),
            (8, true),
            (0, false),
            (0, true),
        ],
        // GIMI 393+ real mods use stride=28.
        28 => &[
            (4, false),
            (12, false),
            (20, false),
            (8, false),
            (4, true),
            (0, false),
        ],
        // Combined DrawVB (`84 / 92 / 96 / 100`): Pos+Norm+Tan is bytes 0..40, TC starts at 40.
        s if s >= 52 => &[
            (44, false),
            (40, false),
            (48, false),
            (44, true),
            (40, true),
            (52, false),
        ],
        s if s >= 12 => &[(4, false), (0, false), (8, false), (4, true)],
        s if s >= 4 => &[(0, true)],
        _ => return None,
    };
    let mut best: Option<(usize, usize, bool)> = None;
    for &(off, is_f16) in candidates {
        let elem_bytes = if is_f16 { 4 } else { 8 };
        if off + elem_bytes > tc_stride {
            continue;
        }
        let mut valid = 0_usize;
        let mut non_zero = 0_usize;
        let mut min_u = f32::INFINITY;
        let mut max_u = f32::NEG_INFINITY;
        let mut min_v = f32::INFINITY;
        let mut max_v = f32::NEG_INFINITY;
        for &idx in sample_indices.iter().take(48) {
            if let Some([u, v]) = read_uv_pair(tc, idx, tc_stride, off, is_f16) {
                if (-0.05..=1.05).contains(&u) && (-0.05..=1.05).contains(&v) {
                    valid += 1;
                    min_u = min_u.min(u);
                    max_u = max_u.max(u);
                    min_v = min_v.min(v);
                    max_v = max_v.max(v);
                    if u.abs() > 1e-4 || v.abs() > 1e-4 {
                        non_zero += 1;
                    }
                }
            }
        }
        let u_spread = valid >= 4 && (max_u - min_u) > 0.02;
        let v_spread = valid >= 4 && (max_v - min_v) > 0.02;
        // Real 2D UV channels spread across BOTH U and V. Penalize 1D constant-tail overlaps
        // (e.g. EFMI stride=12 `(u, v, 0.0078125)` or stride=16 `(u, v, 0.0, 1.0)` where offset 4
        // reads `(v, const)` with 1D spread and would otherwise tie `(0, false)`).
        let spread_bonus = match (u_spread, v_spread) {
            (true, true) => 64,
            (true, false) | (false, true) => 16,
            (false, false) => 0,
        };
        let score = valid * 2 + non_zero + spread_bonus;
        if valid > 0 && best.as_ref().is_none_or(|(bs, _, _)| score > *bs) {
            best = Some((score, off, is_f16));
        }
    }
    best.map(|(_, off, is_f16)| (off, is_f16))
}

// ---------------------------------------------------------------------------
// 3DMigoto Default Toggle Condition Evaluator (parity with frontend conditionEval.ts)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum CondTok {
    Or,
    And,
    Not,
    LParen,
    RParen,
    Eq,
    Neq,
    Lt,
    Lte,
    Gt,
    Gte,
    Var(String),
    Num(f64),
}

fn tokenize_condition(input: &str) -> Option<Vec<CondTok>> {
    let bytes = input.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    while i < bytes.len() {
        let ch = bytes[i];
        if ch.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if i + 1 < bytes.len() {
            match &bytes[i..i + 2] {
                b"&&" => {
                    out.push(CondTok::And);
                    i += 2;
                    continue;
                }
                b"||" => {
                    out.push(CondTok::Or);
                    i += 2;
                    continue;
                }
                b"==" => {
                    out.push(CondTok::Eq);
                    i += 2;
                    continue;
                }
                b"!=" => {
                    out.push(CondTok::Neq);
                    i += 2;
                    continue;
                }
                b"<=" => {
                    out.push(CondTok::Lte);
                    i += 2;
                    continue;
                }
                b">=" => {
                    out.push(CondTok::Gte);
                    i += 2;
                    continue;
                }
                _ => {}
            }
        }
        match ch {
            b'!' => {
                out.push(CondTok::Not);
                i += 1;
            }
            b'(' => {
                out.push(CondTok::LParen);
                i += 1;
            }
            b')' => {
                out.push(CondTok::RParen);
                i += 1;
            }
            b'<' => {
                out.push(CondTok::Lt);
                i += 1;
            }
            b'>' => {
                out.push(CondTok::Gt);
                i += 1;
            }
            b'$' => {
                let start = i;
                i += 1;
                while i < bytes.len()
                    && (bytes[i].is_ascii_alphanumeric()
                        || bytes[i] == b'_'
                        || bytes[i] == b'\\'
                        || bytes[i] == b'.'
                        || bytes[i] == b'-'
                        || bytes[i] == b':')
                {
                    i += 1;
                }
                if i == start + 1 {
                    return None;
                }
                out.push(CondTok::Var(input[start..i].to_ascii_lowercase()));
            }
            b'0'..=b'9' | b'-' => {
                let start = i;
                if ch == b'-' {
                    i += 1;
                }
                let mut seen_digit = false;
                while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                    if bytes[i].is_ascii_digit() {
                        seen_digit = true;
                    }
                    i += 1;
                }
                if !seen_digit {
                    return None;
                }
                let val: f64 = input[start..i].parse().ok()?;
                out.push(CondTok::Num(val));
            }
            _ => return None,
        }
    }
    Some(out)
}

struct CondParser<'a> {
    toks: &'a [CondTok],
    pos: usize,
    vars: &'a HashMap<String, f64>,
}

impl<'a> CondParser<'a> {
    fn peek(&self) -> Option<&CondTok> {
        self.toks.get(self.pos)
    }

    fn parse_or(&mut self) -> Option<bool> {
        let mut left = self.parse_and()?;
        while matches!(self.peek(), Some(CondTok::Or)) {
            self.pos += 1;
            let right = self.parse_and()?;
            left = left || right;
        }
        Some(left)
    }

    fn parse_and(&mut self) -> Option<bool> {
        let mut left = self.parse_unary()?;
        while matches!(self.peek(), Some(CondTok::And)) {
            self.pos += 1;
            let right = self.parse_unary()?;
            left = left && right;
        }
        Some(left)
    }

    fn parse_unary(&mut self) -> Option<bool> {
        if matches!(self.peek(), Some(CondTok::Not)) {
            self.pos += 1;
            return Some(!self.parse_unary()?);
        }
        self.parse_comparison()
    }

    fn parse_comparison(&mut self) -> Option<bool> {
        if matches!(self.peek(), Some(CondTok::LParen)) {
            self.pos += 1;
            let inner = self.parse_or()?;
            if matches!(self.peek(), Some(CondTok::RParen)) {
                self.pos += 1;
            }
            return Some(inner);
        }
        let lhs = self.parse_atom()?;
        let op = match self.peek() {
            Some(
                op @ (CondTok::Eq
                | CondTok::Neq
                | CondTok::Lt
                | CondTok::Lte
                | CondTok::Gt
                | CondTok::Gte),
            ) => {
                let c = op.clone();
                self.pos += 1;
                c
            }
            _ => return Some(lhs.abs() >= 1e-6),
        };
        let rhs = self.parse_atom()?;
        Some(match op {
            CondTok::Eq => (lhs - rhs).abs() < 1e-6,
            CondTok::Neq => (lhs - rhs).abs() >= 1e-6,
            CondTok::Lt => lhs < rhs - 1e-6,
            CondTok::Lte => lhs <= rhs + 1e-6,
            CondTok::Gt => lhs > rhs + 1e-6,
            CondTok::Gte => lhs >= rhs - 1e-6,
            _ => false,
        })
    }

    fn parse_atom(&mut self) -> Option<f64> {
        match self.peek()? {
            CondTok::Var(name) => {
                let name = name.clone();
                self.pos += 1;
                if let Some(&v) = self.vars.get(&name) {
                    return Some(v);
                }
                if let Some(tail) = name.rsplit('\\').next() {
                    let short_key = format!("${tail}");
                    if let Some(&v) = self.vars.get(&short_key) {
                        return Some(v);
                    }
                }
                Some(0.0)
            }
            CondTok::Num(v) => {
                let val = *v;
                self.pos += 1;
                Some(val)
            }
            _ => None,
        }
    }
}

/// Evaluates a normalized 3DMigoto boolean condition against `$var` values.
/// Unconditional (`None`/empty) or unparseable expressions default to `true`.
pub fn evaluate_draw_condition(condition: Option<&str>, vars: &HashMap<String, f64>) -> bool {
    let Some(raw) = condition.map(str::trim).filter(|s| !s.is_empty()) else {
        return true;
    };
    let Some(toks) = tokenize_condition(raw) else {
        return true;
    };
    if toks.is_empty() {
        return true;
    }
    let mut parser = CondParser {
        toks: &toks,
        pos: 0,
        vars,
    };
    match parser.parse_or() {
        Some(value) if parser.pos == parser.toks.len() => value,
        _ => true,
    }
}

fn build_default_toggle_vars(toggles: &[Mod3dToggleOption]) -> HashMap<String, f64> {
    let mut vars = HashMap::with_capacity(toggles.len());
    for t in toggles {
        let key = if t.var_name.starts_with('$') {
            t.var_name.to_ascii_lowercase()
        } else {
            format!("${}", t.var_name.to_ascii_lowercase())
        };
        vars.insert(key, t.default_value);
    }
    vars
}

/// Selects active local mod draws under default toggle values, mirroring the frontend's
/// `resolveActiveDrawsWithFallback` (when default toggle values activate zero local mod draws,
/// automatically switches the first toggle to the first value that activates at least one draw).
pub fn active_default_draws(manifest: &Mod3dManifest) -> Vec<&Mod3dMeshDraw> {
    let mut vars = build_default_toggle_vars(&manifest.toggles);
    let mod_draws: Vec<&Mod3dMeshDraw> = manifest
        .draws
        .iter()
        .filter(|d| !d.id.starts_with("baseasset-"))
        .collect();

    let mut active_count = mod_draws
        .iter()
        .filter(|d| evaluate_draw_condition(d.condition.as_deref(), &vars))
        .count();

    let mut forced_cond: Option<&str> = None;
    if !mod_draws.is_empty() && active_count == 0 {
        'outer: for toggle in &manifest.toggles {
            let key = if toggle.var_name.starts_with('$') {
                toggle.var_name.to_ascii_lowercase()
            } else {
                format!("${}", toggle.var_name.to_ascii_lowercase())
            };
            for &cand in &toggle.values {
                if (cand - toggle.default_value).abs() < 1e-6 {
                    continue;
                }
                let mut next = vars.clone();
                next.insert(key.clone(), cand);
                let count = mod_draws
                    .iter()
                    .filter(|d| evaluate_draw_condition(d.condition.as_deref(), &next))
                    .count();
                if count > 0 {
                    vars = next;
                    active_count = count;
                    break 'outer;
                }
            }
        }
        if active_count == 0 {
            forced_cond = mod_draws.iter().find_map(|d| d.condition.as_deref());
        }
    }

    manifest
        .draws
        .iter()
        .filter(|d| {
            if d.id.starts_with("baseasset-") {
                return evaluate_draw_condition(d.condition.as_deref(), &vars);
            }
            if let Some(fc) = forced_cond {
                return d.condition.is_none() || d.condition.as_deref() == Some(fc);
            }
            evaluate_draw_condition(d.condition.as_deref(), &vars)
        })
        .collect()
}

/// Decodes a single local mod `Mod3dMeshDraw` into canonical Y-up positions, triangle indices,
/// and optional normals / UVs / 4-bone skinning weights.
pub fn read_draw_buffers(
    mod_root: &Path,
    draw: &Mod3dMeshDraw,
    is_z_up: bool,
    opts: DecodeOptions,
    cache: &mut BufferFileCache,
) -> Option<DecodedMeshBuffers> {
    let (Some(vb_ref), Some(ib_ref)) = (&draw.vertex_buffer, &draw.index_buffer) else {
        return None;
    };
    if is_external_buffer_path(&vb_ref.rel_path) || is_external_buffer_path(&ib_ref.rel_path) {
        return None;
    }

    let vb_stride = vb_ref.stride.unwrap_or(40) as usize;
    if vb_stride < 12 {
        return None;
    }

    // Clone handles via scoped reads so `cache` stays reusable across buffers.
    let vb_len = cache.get_or_read(mod_root, &vb_ref.rel_path)?.len();
    let vcount = vb_len / vb_stride;
    if vcount < 3 {
        return None;
    }
    let ib_len = cache.get_or_read(mod_root, &ib_ref.rel_path)?.len();

    let is_r16 = ib_ref
        .format
        .as_deref()
        .is_some_and(|f| f.to_ascii_uppercase().contains("R16"));
    let elem = if is_r16 { 2 } else { 4 };
    let total_avail = ib_len / elem;
    let start = draw.start_index as usize;
    if start >= total_avail {
        return None;
    }
    let count = draw
        .index_count
        .map(|c| c as usize)
        .unwrap_or_else(|| total_avail.saturating_sub(start))
        .min(total_avail.saturating_sub(start));
    let tri_count = (count / 3).min(opts.max_triangles);
    if tri_count == 0 {
        return None;
    }

    // Preload optional TC & Blend into cache before borrowing slices.
    let tc_rel: Option<String> = if opts.want_uvs {
        if let Some(ref tc_ref) = draw.texcoord_buffer {
            if !is_external_buffer_path(&tc_ref.rel_path)
                && cache.get_or_read(mod_root, &tc_ref.rel_path).is_some()
            {
                Some(tc_ref.rel_path.clone())
            } else {
                None
            }
        } else if vb_stride >= 52 {
            Some(vb_ref.rel_path.clone())
        } else {
            None
        }
    } else {
        None
    };

    let blend_rel: Option<String> = if opts.want_blend {
        draw.blend_buffer
            .as_ref()
            .filter(|b| !is_external_buffer_path(&b.rel_path))
            .and_then(|b| {
                cache
                    .get_or_read(mod_root, &b.rel_path)
                    .map(|_| b.rel_path.clone())
            })
    } else {
        None
    };

    let vb = cache.files.get(&vb_ref.rel_path)?.as_slice();
    let ib = cache.files.get(&ib_ref.rel_path)?.as_slice();

    let read_idx = |pos: usize| -> Option<usize> {
        let raw_i = if is_r16 {
            read_u16_le(ib, pos * 2)? as i64
        } else {
            read_u32_le(ib, pos * 4)? as i64
        };
        let shifted = raw_i + draw.base_vertex as i64;
        (shifted >= 0 && (shifted as usize) < vcount).then_some(shifted as usize)
    };

    // Infer UV layout if requested.
    let tc_info: Option<(&[u8], usize, usize, bool)> = tc_rel.as_deref().and_then(|rel| {
        let tc_bytes = cache.files.get(rel)?.as_slice();
        let tc_stride = if rel == vb_ref.rel_path {
            vb_stride
        } else if let Some(s) = draw
            .texcoord_buffer
            .as_ref()
            .and_then(|t| t.stride)
            .filter(|&s| s >= 4)
        {
            s as usize
        } else {
            let inferred = tc_bytes.len() / vcount;
            if inferred >= 4 && tc_bytes.len() % vcount == 0 {
                inferred
            } else {
                return None;
            }
        };
        let mut sample_indices = Vec::with_capacity(48);
        let step = (tri_count / 48).max(1);
        for t in (0..tri_count).step_by(step).take(48) {
            if let Some(vi) = read_idx(start + t * 3) {
                sample_indices.push(vi);
            }
        }
        let (uv_off, is_f16) = infer_tc_uv_layout(tc_bytes, tc_stride, &sample_indices)?;
        Some((tc_bytes, tc_stride, uv_off, is_f16))
    });

    // Resolve blend source: standalone Blend.buf (stride 32 or EFMI 12) OR embedded Combined DrawVB.
    enum BlendSource<'a> {
        Standalone { bytes: &'a [u8], stride: usize },
        Embedded { offset: usize },
    }
    let blend_src: Option<BlendSource<'_>> = if opts.want_blend {
        if let Some(rel) = blend_rel.as_deref() {
            let b_bytes = cache.files.get(rel)?.as_slice();
            let b_stride = draw
                .blend_buffer
                .as_ref()
                .and_then(|b| b.stride)
                .map(|s| s as usize)
                .filter(|&s| s == BLEND_STRIDE || s == EFMI_BLEND_STRIDE)
                .or_else(|| {
                    let exact = b_bytes.len() / vcount;
                    if b_bytes.len() % vcount == 0
                        && (exact == BLEND_STRIDE || exact == EFMI_BLEND_STRIDE)
                    {
                        Some(exact)
                    } else if b_bytes.len() >= vcount * BLEND_STRIDE {
                        Some(BLEND_STRIDE)
                    } else if b_bytes.len() >= vcount * EFMI_BLEND_STRIDE {
                        Some(EFMI_BLEND_STRIDE)
                    } else {
                        None
                    }
                });
            b_stride.and_then(|stride| {
                (b_bytes.len() >= vcount * stride).then_some(BlendSource::Standalone {
                    bytes: b_bytes,
                    stride,
                })
            })
        } else if is_combined_draw_vb_stride(vb_stride) {
            bone_analyzer::detect_embedded_blend_offset(vb, vb_stride)
                .map(|offset| BlendSource::Embedded { offset })
        } else {
            None
        }
    } else {
        None
    };

    let want_normals = opts.want_normals && vb_stride >= 24;
    let mut positions_yup: Vec<[f32; 3]> = Vec::new();
    let mut normals_yup: Vec<[f32; 3]> = Vec::new();
    let mut uvs: Vec<[f32; 2]> = Vec::new();
    let mut blend_weights: Option<Vec<[f32; 4]>> = blend_src.as_ref().map(|_| Vec::new());
    let mut blend_indices: Option<Vec<[u16; 4]>> = blend_src.as_ref().map(|_| Vec::new());
    let mut indices: Vec<[u32; 3]> = Vec::with_capacity(tri_count);
    let mut remap: HashMap<usize, u32> = HashMap::new();

    for t in 0..tri_count {
        let base = start + t * 3;
        let (Some(i0), Some(i1), Some(i2)) =
            (read_idx(base), read_idx(base + 1), read_idx(base + 2))
        else {
            continue;
        };
        if i0 == i1 || i1 == i2 || i0 == i2 {
            continue;
        }
        let mut tri = [0_u32; 3];
        let mut ok = true;
        for (slot, vi) in [i0, i1, i2].into_iter().enumerate() {
            if let Some(&mapped) = remap.get(&vi) {
                tri[slot] = mapped;
                continue;
            }
            let off = vi * vb_stride;
            let (Some(px), Some(py), Some(pz)) = (
                read_f32_le(vb, off),
                read_f32_le(vb, off + 4),
                read_f32_le(vb, off + 8),
            ) else {
                ok = false;
                break;
            };
            if !px.is_finite() || !py.is_finite() || !pz.is_finite() {
                ok = false;
                break;
            }
            let pos = to_canonical_yup([px, py, pz], is_z_up);

            let uv_opt = if let Some((tc_bytes, tc_stride, uv_off, is_f16)) = tc_info {
                match read_uv_pair(tc_bytes, vi, tc_stride, uv_off, is_f16) {
                    Some(uv) => Some(uv),
                    None => {
                        ok = false;
                        break;
                    }
                }
            } else {
                None
            };

            let norm_opt = if want_normals {
                let nx = read_f32_le(vb, off + 12).unwrap_or(0.0);
                let ny = read_f32_le(vb, off + 16).unwrap_or(1.0);
                let nz = read_f32_le(vb, off + 20).unwrap_or(0.0);
                if nx.is_finite() && ny.is_finite() && nz.is_finite() {
                    Some(to_canonical_yup([nx, ny, nz], is_z_up))
                } else {
                    Some([0.0, 1.0, 0.0])
                }
            } else {
                None
            };

            let blend_opt = match blend_src {
                Some(BlendSource::Standalone { bytes, stride }) => {
                    if (vi + 1) * stride <= bytes.len() {
                        let (ws, bs) = bone_analyzer::read_blend_weights_and_ids(bytes, vi, stride);
                        let ids = [
                            bs[0].clamp(0, u16::MAX as i32) as u16,
                            bs[1].clamp(0, u16::MAX as i32) as u16,
                            bs[2].clamp(0, u16::MAX as i32) as u16,
                            bs[3].clamp(0, u16::MAX as i32) as u16,
                        ];
                        Some((ws, ids))
                    } else {
                        Some(([0.0; 4], [0; 4]))
                    }
                }
                Some(BlendSource::Embedded { offset }) => {
                    let boff = off + offset;
                    if boff + BLEND_STRIDE <= vb.len() {
                        let (ws, bs) = bone_analyzer::read_blend_weights_and_ids(
                            &vb[boff..boff + BLEND_STRIDE],
                            0,
                            BLEND_STRIDE,
                        );
                        let ids = [
                            bs[0].clamp(0, u16::MAX as i32) as u16,
                            bs[1].clamp(0, u16::MAX as i32) as u16,
                            bs[2].clamp(0, u16::MAX as i32) as u16,
                            bs[3].clamp(0, u16::MAX as i32) as u16,
                        ];
                        Some((ws, ids))
                    } else {
                        Some(([0.0; 4], [0; 4]))
                    }
                }
                None => None,
            };

            let mapped = positions_yup.len() as u32;
            positions_yup.push(pos);
            if let Some(n) = norm_opt {
                normals_yup.push(n);
            }
            if let Some(uv) = uv_opt {
                uvs.push(uv);
            }
            if let Some((ws, ids)) = blend_opt {
                if let Some(ref mut wv) = blend_weights {
                    wv.push(ws);
                }
                if let Some(ref mut iv) = blend_indices {
                    iv.push(ids);
                }
            }
            remap.insert(vi, mapped);
            tri[slot] = mapped;
        }
        if ok {
            indices.push(tri);
        }
    }

    if positions_yup.len() < 3 || indices.is_empty() {
        return None;
    }

    Some(DecodedMeshBuffers {
        positions_yup,
        normals_yup,
        uvs,
        indices,
        blend_weights,
        blend_indices,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::library::application::mod3d::types::{
        Mod3dBufferRef, Mod3dManifest, Mod3dProfileId,
    };

    #[test]
    fn canonical_yup_maps_z_up_with_negated_y_to_front_z() {
        assert_eq!(to_canonical_yup([1.0, 2.0, 3.0], false), [1.0, 2.0, 3.0]);
        assert_eq!(to_canonical_yup([1.0, 2.0, 3.0], true), [1.0, 3.0, -2.0]);
    }

    #[test]
    fn f16_to_f32_decodes_zero_half_one_and_negatives() {
        assert_eq!(f16_to_f32(0x0000), 0.0);
        assert!((f16_to_f32(0x3800) - 0.5).abs() < 1e-6);
        assert!((f16_to_f32(0x3C00) - 1.0).abs() < 1e-6);
        assert!((f16_to_f32(0xBC00) + 1.0).abs() < 1e-6);
    }

    #[test]
    fn read_draw_buffers_decodes_r16_base_vertex_z_up_and_stride32_blend() {
        let dir =
            std::env::temp_dir().join(format!("emmm2_mesh_decoder_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);

        // 4 vertices (stride 40): vertex 0 unused, vertices 1..=3 form 1 triangle via base_vertex=1
        let mut vb = vec![0_u8; 4 * 40];
        let raw_pts: [[f32; 3]; 4] = [
            [0.0, 0.0, 0.0],
            [0.1, -0.2, 1.3],
            [0.2, -0.1, 1.4],
            [-0.1, -0.15, 1.35],
        ];
        for (i, p) in raw_pts.iter().enumerate() {
            let off = i * 40;
            vb[off..off + 4].copy_from_slice(&p[0].to_le_bytes());
            vb[off + 4..off + 8].copy_from_slice(&p[1].to_le_bytes());
            vb[off + 8..off + 12].copy_from_slice(&p[2].to_le_bytes());
        }
        std::fs::write(dir.join("BodyPosition.buf"), &vb).unwrap();

        let mut ib = Vec::new();
        for idx in [0_u16, 1, 2] {
            ib.extend_from_slice(&idx.to_le_bytes());
        }
        std::fs::write(dir.join("Body.ib"), &ib).unwrap();

        // Stride-32 Blend: bone 31 weight 1.0 on vertices 1..=3
        let mut blend = vec![0_u8; 4 * 32];
        for i in 1..4 {
            let off = i * 32;
            blend[off..off + 4].copy_from_slice(&1.0_f32.to_le_bytes());
            blend[off + 16..off + 20].copy_from_slice(&31_i32.to_le_bytes());
        }
        std::fs::write(dir.join("BodyBlend.buf"), &blend).unwrap();

        let draw = Mod3dMeshDraw {
            id: "test::Body::0".into(),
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
            blend_buffer: Some(Mod3dBufferRef {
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
                format: Some("DXGI_FORMAT_R16_UINT".into()),
            }),
            index_count: Some(3),
            start_index: 0,
            base_vertex: 1,
            is_auto_draw: false,
            textures: vec![],
            condition: None,
        };

        let mut cache = BufferFileCache::default();
        let decoded = read_draw_buffers(
            &dir,
            &draw,
            true,
            DecodeOptions {
                want_normals: false,
                want_uvs: false,
                want_blend: true,
                max_triangles: 100,
            },
            &mut cache,
        )
        .expect("decoded buffers");

        assert_eq!(decoded.indices.len(), 1);
        assert_eq!(decoded.positions_yup.len(), 3);
        // Z-up [0.1, -0.2, 1.3] -> Y-up [0.1, 1.3, +0.2]
        assert!((decoded.positions_yup[0][1] - 1.3).abs() < 1e-5);
        assert!((decoded.positions_yup[0][2] - 0.2).abs() < 1e-5);
        let ids = decoded.blend_indices.expect("blend indices");
        assert_eq!(ids[0][0], 31);
        let ws = decoded.blend_weights.expect("blend weights");
        assert!((ws[0][0] - 1.0).abs() < 1e-5);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn active_default_draws_respects_toggle_defaults_and_empty_swap_fallback() {
        let mk_draw = |id: &str, cond: Option<&str>| Mod3dMeshDraw {
            id: id.into(),
            ini_rel_path: "mod.ini".into(),
            section_name: id.into(),
            vertex_buffer: None,
            texcoord_buffer: None,
            blend_buffer: None,
            index_buffer: None,
            index_count: None,
            start_index: 0,
            base_vertex: 0,
            is_auto_draw: true,
            textures: vec![],
            condition: cond.map(str::to_string),
        };
        let manifest = Mod3dManifest {
            folder_path: ".".into(),
            profile_id: Mod3dProfileId::GimiToon,
            fingerprint: "fp".into(),
            draws: vec![
                mk_draw("outfit-a", Some("$swapvar == 1")),
                mk_draw("outfit-b", Some("$swapvar == 2")),
                mk_draw("baseasset-face", None),
            ],
            textures: vec![],
            has_emission_map: false,
            warnings: vec![],
            up_axis: "y".into(),
            reconstruct_normal_z: false,
            toggles: vec![Mod3dToggleOption {
                var_name: "$swapvar".into(),
                label: "Swap".into(),
                key: None,
                values: vec![0.0, 1.0, 2.0],
                default_value: 0.0,
            }],
            fallback_face_fbx: None,
            head_anchor: None,
            mod_profile: None,
        };
        let active = active_default_draws(&manifest);
        let ids: Vec<&str> = active.iter().map(|d| d.id.as_str()).collect();
        // Default 0 activates 0 mod draws -> falls back cleanly to 1 (NOT both 1 and 2!)
        assert_eq!(ids, vec!["outfit-a", "baseasset-face"]);
    }

    #[test]
    fn infer_tc_uv_layout_prefers_2d_uv_at_offset_0_for_efmi_stride_12_and_16() {
        // EFMI stride=12 layout: (u: f32, v: f32, const_tail: 0.0078125)
        let mut efmi12 = Vec::with_capacity(48 * 12);
        for i in 0..48 {
            let u = 0.12 + (i % 8) as f32 * 0.10;
            let v = 0.15 + (i / 8) as f32 * 0.12;
            efmi12.extend_from_slice(&u.to_le_bytes());
            efmi12.extend_from_slice(&v.to_le_bytes());
            efmi12.extend_from_slice(&0.0078125_f32.to_le_bytes());
        }
        let samples: Vec<usize> = (0..48).collect();
        assert_eq!(infer_tc_uv_layout(&efmi12, 12, &samples), Some((0, false)));

        // EFMI stride=16 layout: (u: f32, v: f32, 0.0, 1.0)
        let mut efmi16 = Vec::with_capacity(48 * 16);
        for i in 0..48 {
            let u = 0.12 + (i % 8) as f32 * 0.10;
            let v = 0.15 + (i / 8) as f32 * 0.12;
            efmi16.extend_from_slice(&u.to_le_bytes());
            efmi16.extend_from_slice(&v.to_le_bytes());
            efmi16.extend_from_slice(&0.0_f32.to_le_bytes());
            efmi16.extend_from_slice(&1.0_f32.to_le_bytes());
        }
        assert_eq!(infer_tc_uv_layout(&efmi16, 16, &samples), Some((0, false)));

        // GIMI/SRMI stride=12 layout: (COLOR4, u: f32, v: f32) must still pick offset 4!
        let mut gimi12 = Vec::with_capacity(48 * 12);
        for i in 0..48 {
            let u = 0.12 + (i % 8) as f32 * 0.10;
            let v = 0.15 + (i / 8) as f32 * 0.12;
            gimi12.extend_from_slice(&[0xff, 0x80, 0x80, 0x27]);
            gimi12.extend_from_slice(&u.to_le_bytes());
            gimi12.extend_from_slice(&v.to_le_bytes());
        }
        assert_eq!(infer_tc_uv_layout(&gimi12, 12, &samples), Some((4, false)));
    }
}
