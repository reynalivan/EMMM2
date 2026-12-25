//! The duplicate-similarity model: how alike two mods are, and why.
//!
//! Pure scoring. The folder walk that produces a `ModSnapshot` lives in
//! `snapshot`, and the content hashing in `hashing`; this module reads their
//! output and turns it into a score plus the signals that explain it.

use crate::modules::duplicates::domain::dup_scan::DupScanSignal;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use super::hashing::HashProfile;
use super::snapshot::ModSnapshot;

/// Every tunable in the duplicate-similarity model, in one place.
///
/// The four `TIER_*` weights sum to 100; the bonuses can push a pair above that
/// before the clamp, which is why a non-exact match tops out at
/// [`MAX_INEXACT_SCORE`] rather than 100 — only a full hash match scores 100.
pub(super) mod weights {
    /// Candidate prefilter: the two cheap bounds that decide which pairs are
    /// worth hashing at all. Widening either one costs scan time quadratically.
    pub const CANDIDATE_FILE_COUNT_WINDOW: usize = 4;
    pub const CANDIDATE_MIN_SIZE_RATIO: f64 = 0.70;

    /// Tier weights (sum to 100).
    pub const TIER_STRUCTURAL_NAME: f64 = 35.0;
    pub const TIER_FILE_IDENTITY: f64 = 30.0;
    pub const TIER_PHYSICAL: f64 = 20.0;
    pub const TIER_SUPPORTING: f64 = 15.0;

    /// Name mix (sums to 1.0), and how much of the shorter name counts as its
    /// "front" — mod names diverge at the tail (" v2", " (blue)"), so the head
    /// is the more honest comparison.
    pub const NAME_FRONT_MIX: f64 = 0.6;
    pub const NAME_LEVENSHTEIN_MIX: f64 = 0.4;
    pub const FRONT_NAME_FRACTION: f64 = 0.6;

    /// Intra-tier mixes (each group sums to 1.0).
    pub const FILE_IDENTITY_HASH: f64 = 0.8;
    pub const FILE_IDENTITY_HEADERS: f64 = 0.2;
    pub const PHYSICAL_EXTENSIONS: f64 = 0.3;
    pub const PHYSICAL_TEXTURES: f64 = 0.4;
    pub const PHYSICAL_MESHES: f64 = 0.3;
    pub const SUPPORTING_KEYBINDINGS: f64 = 0.5;
    pub const SUPPORTING_LOGICAL: f64 = 0.5;

    /// Bonuses applied before clamping.
    pub const RECOLOR_BONUS: f64 = 25.0;
    pub const LOGICAL_OVERLAP_BONUS: f64 = 15.0;
    pub const SHARED_CONTENT_MAX_BONUS: f64 = 55.0;

    /// Thresholds.
    pub const RECOLOR_MIN_SIZE_RATIO: f64 = 0.95;
    pub const LOGICAL_OVERLAP_BONUS_MIN: f64 = 0.8;
    pub const MAX_INEXACT_SCORE: f64 = 99.0;
    /// A same-name/different-version pair is a duplicate regardless of content drift.
    pub const VERSION_UPGRADE_FLOOR: u8 = 85;
    /// Below this a pair is not worth showing the user at all.
    pub const MIN_REPORTED_SCORE: u8 = 45;
    /// At or above this the pair is reported as a name/structure match rather
    /// than as needing manual review.
    pub const HIGH_SIMILARITY_SCORE: u8 = 80;
}

pub(crate) fn aggregate_signals(
    left: &ModSnapshot,
    right: &ModSnapshot,
    left_hash: &HashProfile,
    right_hash: &HashProfile,
) -> (u8, Vec<DupScanSignal>, String) {
    use weights as w;

    let (name_score, structure_score) = phase2_name_and_structure(left, right);
    let structural_name = ((name_score + structure_score) / 2.0).clamp(0.0, 1.0);

    let (hash_score, exact_hash_match) =
        hash_similarity(&left_hash.file_hashes, &right_hash.file_hashes);
    let header_score = set_overlap_score(&left.ini_headers, &right.ini_headers);
    let file_identity = ((hash_score * w::FILE_IDENTITY_HASH)
        + (header_score * w::FILE_IDENTITY_HEADERS))
        .clamp(0.0, 1.0);

    let extension_score = extension_distribution_score(&left.extensions, &right.extensions);
    let (texture_score, _) =
        hash_similarity(&left_hash.texture_samples, &right_hash.texture_samples);
    let (mesh_score, exact_mesh_match) =
        hash_similarity(&left_hash.mesh_hashes, &right_hash.mesh_hashes);

    let physical = ((extension_score * w::PHYSICAL_EXTENSIONS)
        + (texture_score * w::PHYSICAL_TEXTURES)
        + (mesh_score * w::PHYSICAL_MESHES))
        .clamp(0.0, 1.0);

    let keybinding_score = set_overlap_score(&left.keybindings, &right.keybindings);
    let logical_overlap = set_overlap_score(&left.target_hashes, &right.target_hashes);

    let supporting = ((keybinding_score * w::SUPPORTING_KEYBINDINGS)
        + (logical_overlap * w::SUPPORTING_LOGICAL))
        .clamp(0.0, 1.0);

    let is_version_upgrade = left.version_stripped_name == right.version_stripped_name
        && !left.version_stripped_name.is_empty()
        && left.candidate.display_name != right.candidate.display_name;

    let size_diff = super::size_ratio(left.total_size_bytes, right.total_size_bytes);
    let is_potential_recolor = exact_mesh_match
        && !left_hash.mesh_hashes.is_empty()
        && size_diff > w::RECOLOR_MIN_SIZE_RATIO
        && texture_score < 1.0;

    if exact_hash_match {
        let signals = vec![DupScanSignal {
            key: "content_hash".to_string(),
            detail: "All regular-file BLAKE3 hashes match exactly".to_string(),
            score: 100,
        }];
        return (100, signals, "Exact hash match".to_string());
    }

    let mut weighted = (structural_name * w::TIER_STRUCTURAL_NAME)
        + (file_identity * w::TIER_FILE_IDENTITY)
        + (physical * w::TIER_PHYSICAL)
        + (supporting * w::TIER_SUPPORTING);

    let shared_content_bytes = compute_shared_content_bytes(left, right, left_hash, right_hash);
    let min_size = left.total_size_bytes.min(right.total_size_bytes);
    let shared_content_ratio = if min_size == 0 {
        0.0
    } else {
        (shared_content_bytes as f64 / min_size as f64).clamp(0.0, 1.0)
    };
    let has_shared_reorganized_content = shared_content_bytes > 0
        && (shared_content_bytes >= super::hashing::PARTIAL_HASH_THRESHOLD_BYTES
            || shared_content_ratio >= 0.5)
        && hash_score < 1.0;

    if is_potential_recolor {
        weighted += w::RECOLOR_BONUS;
    }

    if logical_overlap > w::LOGICAL_OVERLAP_BONUS_MIN {
        weighted += w::LOGICAL_OVERLAP_BONUS;
    }

    if has_shared_reorganized_content {
        weighted = weighted.max((shared_content_ratio * 85.0).max(
            if shared_content_bytes >= super::hashing::PARTIAL_HASH_THRESHOLD_BYTES {
                w::MIN_REPORTED_SCORE as f64
            } else {
                0.0
            },
        )) + (shared_content_ratio * w::SHARED_CONTENT_MAX_BONUS * 0.25);
    }

    let mut score = weighted.round().clamp(0.0, w::MAX_INEXACT_SCORE) as u8;

    if is_version_upgrade {
        score = score.max(w::VERSION_UPGRADE_FLOOR);
    }

    let mut signals = vec![
        build_signal(
            "name_structure",
            "Front-name and tree similarity",
            structural_name,
        ),
        build_signal(
            "file_identity",
            "BLAKE3 regular-file and INI header signal",
            file_identity,
        ),
        build_signal(
            "physical",
            "Extension distribution, texture, and mesh signal",
            physical,
        ),
        build_signal(
            "supporting",
            "Keybinding and Logical INI Hash overlap",
            supporting,
        ),
    ];

    if has_shared_reorganized_content {
        signals.push(build_signal(
            "shared_content",
            &format!(
                "Shared {:.1} MB of identical asset contents",
                shared_content_bytes as f64 / (1024.0 * 1024.0)
            ),
            shared_content_ratio.max(0.5),
        ));
    }

    if logical_overlap > 0.0 {
        signals.push(build_signal(
            "logical_overlap",
            "INI target hashes overlap (3DMigoto)",
            logical_overlap,
        ));
    }

    let reason = if is_potential_recolor {
        "Potential Recolor / Retexture Variant".to_string()
    } else if is_version_upgrade {
        "Version Upgrade Detected".to_string()
    } else if has_shared_reorganized_content {
        "Shared identical assets (different layout)".to_string()
    } else if logical_overlap > w::LOGICAL_OVERLAP_BONUS_MIN {
        "Logical INI Hash Override Conflict".to_string()
    } else if score >= w::HIGH_SIMILARITY_SCORE {
        "High name + structure similarity".to_string()
    } else {
        "Low confidence - manual review required".to_string()
    };

    (score, signals, reason)
}

fn compute_shared_content_bytes(
    left: &ModSnapshot,
    right: &ModSnapshot,
    left_hash: &HashProfile,
    right_hash: &HashProfile,
) -> u64 {
    let mut left_buckets: HashMap<(&str, u64), usize> = HashMap::new();
    for file in &left.files {
        if file.size_bytes == 0 {
            continue;
        }
        if let Some(hash) = left_hash.file_hashes.get(&file.rel_path) {
            *left_buckets
                .entry((hash.as_str(), file.size_bytes))
                .or_insert(0) += 1;
        }
    }

    let mut shared_bytes = 0_u64;
    for file in &right.files {
        if file.size_bytes == 0 {
            continue;
        }
        if let Some(hash) = right_hash.file_hashes.get(&file.rel_path) {
            if let Some(remaining) = left_buckets.get_mut(&(hash.as_str(), file.size_bytes)) {
                if *remaining > 0 {
                    *remaining -= 1;
                    shared_bytes = shared_bytes.saturating_add(file.size_bytes);
                }
            }
        }
    }
    shared_bytes
}

fn phase2_name_and_structure(left: &ModSnapshot, right: &ModSnapshot) -> (f64, f64) {
    use weights as w;

    let first = &left.normalized_name;
    let second = &right.normalized_name;
    let front_score = front_name_similarity(first, second);
    let levenshtein = strsim::normalized_levenshtein(first, second);
    let name_score = (front_score * w::NAME_FRONT_MIX) + (levenshtein * w::NAME_LEVENSHTEIN_MIX);

    let overlap = left.file_set.intersection(&right.file_set).count() as f64;
    let max_len = left.file_set.len().max(right.file_set.len()) as f64;
    let structure_score = if max_len == 0.0 {
        0.0
    } else {
        overlap / max_len
    };

    (name_score, structure_score)
}

fn front_name_similarity(left: &str, right: &str) -> f64 {
    let base = left.len().min(right.len());
    if base == 0 {
        return 0.0;
    }
    let front_len = ((base as f64) * weights::FRONT_NAME_FRACTION)
        .round()
        .max(1.0) as usize;
    strsim::normalized_levenshtein(
        &left[..front_len.min(left.len())],
        &right[..front_len.min(right.len())],
    )
}

fn hash_similarity(
    left: &BTreeMap<String, String>,
    right: &BTreeMap<String, String>,
) -> (f64, bool) {
    if left.is_empty() || right.is_empty() {
        return (0.0, false);
    }
    let shared: Vec<_> = left
        .keys()
        .filter(|path| right.contains_key(*path))
        .collect();
    if shared.is_empty() {
        return (0.0, false);
    }
    let same = shared
        .iter()
        .filter(|path| left.get(**path) == right.get(**path))
        .count();
    let score = same as f64 / shared.len() as f64;
    (score, left == right)
}

fn set_overlap_score(left: &BTreeSet<String>, right: &BTreeSet<String>) -> f64 {
    if left.is_empty() || right.is_empty() {
        return 0.0;
    }
    let intersection = left.intersection(right).count() as f64;
    let max_len = left.len().max(right.len()) as f64;
    intersection / max_len
}

fn extension_distribution_score(left: &HashMap<String, u64>, right: &HashMap<String, u64>) -> f64 {
    let keys: HashSet<_> = left.keys().chain(right.keys()).collect();
    if keys.is_empty() {
        return 0.0;
    }
    let total: f64 = keys
        .iter()
        .map(|key| {
            let l = *left.get(*key).unwrap_or(&0) as f64;
            let r = *right.get(*key).unwrap_or(&0) as f64;
            if l.max(r) == 0.0 {
                0.0
            } else {
                l.min(r) / l.max(r)
            }
        })
        .sum();
    total / keys.len() as f64
}

fn build_signal(key: &str, detail: &str, score: f64) -> DupScanSignal {
    DupScanSignal {
        key: key.to_string(),
        detail: detail.to_string(),
        score: (score * 100.0).round().clamp(0.0, 100.0) as u8,
    }
}

#[cfg(test)]
#[path = "tests/dedup_signals_tests.rs"]
mod tests;
