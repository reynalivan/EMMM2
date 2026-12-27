//! Dependency-free low-level primitives shared by `mod_profile`, `glossy_skin`,
//! `body_shape`, and `mod3d` so `mod_profile` stays at the base of the DAG.

pub const GLOSSY_BACKUP_SUFFIX: &str = ".glossy.bak";

const EXCLUDED_DIFFUSE_TOKENS: &[&str] = &[
    "weapon",
    "glider",
    "wing",
    "shadow",
    "ramp",
    "icon",
    "ui",
    "effect",
    "fx",
    "metal",
    "eye",
    "eyes",
    "iris",
    "pupil",
    "lash",
    "brow",
    "effectmap",
    "highlight",
    "glare",
    "cornea",
    "tear",
    "tongue",
    "teeth",
    "glow",
    "emissive",
];

const EXPRESSION_FACE_TOKENS: &[&str] = &[
    "blush", "bukkake", "ahegao", "sad", "angry", "happy", "crying", "wink", "sweat",
];

/// Returns `true` for non-skin Diffuse textures (weapons, UI, eyes, pupils, iris, brows, etc.)
/// that must never be tanned or glossed. Checks filename tokens safely (even if path has `head`).
pub(crate) fn is_excluded_non_skin_diffuse(rel_or_name_lower: &str) -> bool {
    let file_name = rel_or_name_lower
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(rel_or_name_lower);
    EXCLUDED_DIFFUSE_TOKENS
        .iter()
        .any(|tok| file_name.contains(tok))
}

/// Scores a face diffuse path so neutral base faces (`0`) rank ahead of expression/overlay
/// variants (`1`) or subfolder variants (`2`).
pub(crate) fn expression_face_penalty(rel_or_name_lower: &str) -> u8 {
    if EXPRESSION_FACE_TOKENS
        .iter()
        .any(|tok| rel_or_name_lower.contains(tok))
    {
        return 2;
    }
    if rel_or_name_lower.contains('/') || rel_or_name_lower.contains('\\') {
        return 1;
    }
    0
}

/// Converts raw game-space coordinates to canonical Y-up meters (`X` right, `Y` up, `+Z` front).
#[inline]
pub fn to_canonical_yup(raw: [f32; 3], is_z_up: bool) -> [f32; 3] {
    if is_z_up {
        [raw[0], raw[2], -raw[1]]
    } else {
        raw
    }
}

/// Inverse of `to_canonical_yup`: maps canonical Y-up coordinates back to native game axes.
#[inline]
pub fn from_canonical_yup(canonical: [f32; 3], is_z_up: bool) -> [f32; 3] {
    if is_z_up {
        [canonical[0], -canonical[2], canonical[1]]
    } else {
        canonical
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_yup_rotates_z_up_and_preserves_y_up() {
        assert_eq!(to_canonical_yup([1.0, 2.0, 3.0], false), [1.0, 2.0, 3.0]);
        assert_eq!(to_canonical_yup([1.0, 2.0, 3.0], true), [1.0, 3.0, -2.0]);
    }

    #[test]
    fn diffuse_exclusion_and_expression_penalties_match_rules() {
        assert!(is_excluded_non_skin_diffuse(
            "head/character_eye_diffuse.dds"
        ));
        assert!(!is_excluded_non_skin_diffuse(
            "head/character_body_diffuse.dds"
        ));
        assert_eq!(expression_face_penalty("face_diffuse.dds"), 0);
        assert_eq!(expression_face_penalty("sub/face_diffuse.dds"), 1);
        assert_eq!(expression_face_penalty("face_blush_diffuse.dds"), 2);
    }
}
