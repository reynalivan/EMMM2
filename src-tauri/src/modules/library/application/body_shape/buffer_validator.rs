//! Preflight sanity validator for mutated 3DMigoto/XXMI/EFMI `Position.buf` and `Blend.buf`
//! payloads before any bytes are committed to disk (inspired by HairDeck `vrm/check.py`).

use super::bone_analyzer::read_blend_weights_and_ids;
use super::{read_f32, BLEND_STRIDE, EFMI_BLEND_STRIDE};
use crate::shared::errors::AppError;

const MAX_AABB_MULTIPLIER: f32 = 3.0;
const MIN_AABB_BASE_EXTENT: f32 = 0.25;
const MAX_AABB_SLACK: f32 = 0.5;
const WEIGHT_SUM_TOLERANCE: f32 = 0.02;

#[derive(Debug, Clone, Copy)]
struct Aabb {
    min: [f32; 3],
    max: [f32; 3],
}

impl Aabb {
    fn empty() -> Self {
        Self {
            min: [f32::INFINITY; 3],
            max: [f32::NEG_INFINITY; 3],
        }
    }

    fn expand(&mut self, p: [f32; 3]) {
        for axis in 0..3 {
            self.min[axis] = self.min[axis].min(p[axis]);
            self.max[axis] = self.max[axis].max(p[axis]);
        }
    }

    fn axis_spans(&self) -> [f32; 3] {
        [
            self.max[0] - self.min[0],
            self.max[1] - self.min[1],
            self.max[2] - self.min[2],
        ]
    }

    fn max_extent(&self) -> f32 {
        let s = self.axis_spans();
        s[0].max(s[1]).max(s[2])
    }
}

/// Validates a mutated position buffer against its original source buffer before atomic write:
/// - matching non-empty length aligned to `stride >= 12`
/// - finite XYZ positions on every vertex
/// - finite normals when `stride >= 24` and the source normal attribute looks like float normals
/// - bounded AABB expansion (`mut_span <= orig_extent.max(0.25) * 3.0 + 0.5`)
pub(crate) fn validate_position_buffer(
    orig: &[u8],
    mutated: &[u8],
    stride: usize,
) -> Result<(), AppError> {
    if stride < 12 {
        return Err(AppError::Validation(format!(
            "Invalid position buffer stride {stride} (must be >= 12)"
        )));
    }
    if orig.is_empty() || orig.len() != mutated.len() {
        return Err(AppError::Validation(format!(
            "Position buffer length mismatch (orig={}, mutated={})",
            orig.len(),
            mutated.len()
        )));
    }
    if !orig.len().is_multiple_of(stride) {
        return Err(AppError::Validation(format!(
            "Position buffer length {} is not aligned to stride {stride}",
            orig.len()
        )));
    }

    let vcount = orig.len() / stride;
    if vcount == 0 {
        return Err(AppError::Validation(
            "Position buffer contains zero vertices".to_string(),
        ));
    }

    let check_normals = stride >= 24;
    let mut orig_aabb = Aabb::empty();
    let mut mut_aabb = Aabb::empty();

    for vi in 0..vcount {
        let off = vi * stride;
        let op = [
            read_f32(orig, off),
            read_f32(orig, off + 4),
            read_f32(orig, off + 8),
        ];
        let mp = [
            read_f32(mutated, off),
            read_f32(mutated, off + 4),
            read_f32(mutated, off + 8),
        ];
        if !mp[0].is_finite() || !mp[1].is_finite() || !mp[2].is_finite() {
            return Err(AppError::Validation(format!(
                "Non-finite vertex position at index {vi}"
            )));
        }
        if op[0].is_finite() && op[1].is_finite() && op[2].is_finite() {
            orig_aabb.expand(op);
        }
        mut_aabb.expand(mp);

        if check_normals {
            let on = [
                read_f32(orig, off + 12),
                read_f32(orig, off + 16),
                read_f32(orig, off + 20),
            ];
            let mn = [
                read_f32(mutated, off + 12),
                read_f32(mutated, off + 16),
                read_f32(mutated, off + 20),
            ];
            let orig_looks_like_normal = on.iter().all(|v| v.is_finite() && v.abs() <= 4.0);
            if orig_looks_like_normal && !mn.iter().all(|v| v.is_finite()) {
                return Err(AppError::Validation(format!(
                    "Non-finite vertex normal at index {vi}"
                )));
            }
        }
    }

    let orig_extent = orig_aabb.max_extent();
    let mut_spans = mut_aabb.axis_spans();
    if orig_extent.is_finite() {
        let limit = orig_extent.max(MIN_AABB_BASE_EXTENT) * MAX_AABB_MULTIPLIER + MAX_AABB_SLACK;
        for (axis, &span) in mut_spans.iter().enumerate() {
            if !span.is_finite() || span > limit {
                return Err(AppError::Validation(format!(
                    "Position buffer AABB explosion on axis {axis}: {span:.4} > limit {limit:.4} (orig_extent={orig_extent:.4})"
                )));
            }
        }
    } else if !mut_aabb.max_extent().is_finite() {
        return Err(AppError::Validation(
            "Mutated position buffer AABB is non-finite".to_string(),
        ));
    }

    Ok(())
}

/// Validates a mutated blend buffer (`stride = 32` `f32x4 + i32x4` or EFMI `stride = 12`
/// `u16x4 UNORM + u8x4`):
/// - non-empty length aligned to a supported blend stride
/// - finite, non-negative weights
/// - `|sum(weights) - 1.0| <= 0.02` (skipping exact all-zero unskinned padding vertices)
/// - active (`weight > 0`) bone IDs inside `0..=max_bone_id` when specified
pub(crate) fn validate_blend_buffer(
    mutated: &[u8],
    stride: usize,
    max_bone_id: Option<i32>,
) -> Result<(), AppError> {
    if stride != BLEND_STRIDE && stride != EFMI_BLEND_STRIDE {
        return Err(AppError::Validation(format!(
            "Unsupported blend buffer stride {stride} (expected {BLEND_STRIDE} or {EFMI_BLEND_STRIDE})"
        )));
    }
    if mutated.is_empty() || !mutated.len().is_multiple_of(stride) {
        return Err(AppError::Validation(format!(
            "Blend buffer length {} is empty or not aligned to stride {stride}",
            mutated.len()
        )));
    }

    let vcount = mutated.len() / stride;
    for vi in 0..vcount {
        let (weights, bone_ids) = read_blend_weights_and_ids(mutated, vi, stride);
        let mut sum = 0.0_f32;
        let mut all_exact_zero = true;

        for k in 0..4 {
            let w = weights[k];
            if !w.is_finite() || w < 0.0 {
                return Err(AppError::Validation(format!(
                    "Invalid blend weight {w} at vertex {vi} slot {k}"
                )));
            }
            if w != 0.0 {
                all_exact_zero = false;
            }
            sum += w;
            if let Some(max_id) = max_bone_id {
                if w > 0.0 && (bone_ids[k] < 0 || bone_ids[k] > max_id) {
                    return Err(AppError::Validation(format!(
                        "Bone ID {} out of range 0..={max_id} at vertex {vi} slot {k}",
                        bone_ids[k]
                    )));
                }
            }
        }

        if !all_exact_zero && (sum - 1.0).abs() > WEIGHT_SUM_TOLERANCE {
            return Err(AppError::Validation(format!(
                "Blend weight sum {sum:.4} out of bounds at vertex {vi} (expected 1.0 +/- {WEIGHT_SUM_TOLERANCE})"
            )));
        }
    }

    Ok(())
}

/// Computes the highest active bone ID referenced in a source blend buffer (if any).
pub(crate) fn detect_max_bone_id(buf: &[u8], stride: usize) -> Option<i32> {
    if (stride != BLEND_STRIDE && stride != EFMI_BLEND_STRIDE)
        || buf.is_empty()
        || !buf.len().is_multiple_of(stride)
    {
        return None;
    }
    let vcount = buf.len() / stride;
    let mut max_id: Option<i32> = None;
    for vi in 0..vcount {
        let (weights, bone_ids) = read_blend_weights_and_ids(buf, vi, stride);
        for k in 0..4 {
            if weights[k] > 0.0 && bone_ids[k] >= 0 {
                max_id = Some(max_id.map_or(bone_ids[k], |m| m.max(bone_ids[k])));
            }
        }
    }
    max_id
}
