//! Name Rescue stages for the FullScoring pipeline.
//!
//! F3: `apply_substring_name_stage` — early stage checking file stems + subfolder names
//!     via substring matching against DB entry names/tags/aliases.
//! F9: `apply_root_folder_rescue` — last resort checking root folder name only.

use std::collections::HashMap;

use crate::modules::matching::application::deep_matcher::analysis::content::FolderSignals;
use crate::modules::matching::application::deep_matcher::analysis::scoring::push_reason_capped;
use crate::modules::matching::application::deep_matcher::state::master_db::MasterDb;
use crate::modules::matching::application::deep_matcher::{
    sort_candidates_deterministic, Candidate, Confidence, EntryKind, MatchStatus, Reason,
    ScoreState, StagedMatchResult,
};
use crate::modules::workspace::api::domain::normalizer;

/// Minimum term length for substring matching (avoids false positives like "ai", "hu").
const MIN_TERM_LEN: usize = 3;

/// Score weights for different match types.
const SCORE_EXACT_NAME: f32 = 16.0;
const SCORE_ALIAS_SUBSTRING: f32 = 11.0;
const SCORE_NAME_SUBSTRING: f32 = 10.0;
const SCORE_TAG_SUBSTRING: f32 = 9.0;
const SCORE_FOLDER_RESCUE: f32 = 8.0;
const SCORE_FUZZY_RESCUE: f32 = 6.0;
const MIN_FUZZY_LEN: usize = 5;
const FUZZY_MIN_SIMILARITY: f64 = 0.80;

const RESCUE_TOP_K: usize = 5;

/// Substring overlap helper shared with mechanical reranking.
/// Bounded bidirectional substring match that avoids short generic token false positives.
pub(crate) fn substring_overlaps(
    entry_norm: &str,
    entry_condensed: &str,
    observed_condensed: &str,
) -> bool {
    if entry_condensed.len() < MIN_TERM_LEN || observed_condensed.len() < MIN_TERM_LEN {
        return false;
    }
    if observed_condensed.contains(entry_condensed) {
        return true;
    }
    if !entry_condensed.contains(observed_condensed) {
        return false;
    }
    observed_condensed.len() >= 5
        || (observed_condensed.len() >= 4
            && observed_condensed.len().saturating_mul(2) >= entry_condensed.len())
        || entry_norm
            .split_whitespace()
            .any(|word| word.len() >= MIN_TERM_LEN && word == observed_condensed)
}

// ==================== F3: EARLY STAGE ====================

/// Apply substring matching Pass A — file stems + subfolder names.
pub fn apply_substring_name_pass_a(
    db: &MasterDb,
    signals: &FolderSignals,
    states: &mut HashMap<usize, ScoreState>,
) {
    apply_substring_name_inner(db, &signals.deep_name_strings, "file", states);
}

/// Apply substring matching Pass B — INI-derived strings (section headers + path stems).
pub fn apply_substring_name_pass_b(
    db: &MasterDb,
    signals: &FolderSignals,
    states: &mut HashMap<usize, ScoreState>,
) {
    apply_substring_name_inner(db, &signals.ini_derived_strings, "ini", states);
}

/// Generic substring matching against a set of normalized strings.
fn apply_substring_name_inner(
    db: &MasterDb,
    source_strings: &[String],
    source_label: &str,
    states: &mut HashMap<usize, ScoreState>,
) {
    if source_strings.is_empty() {
        return;
    }

    // Condensed forms are invariant across the entry loop, so build them once
    // instead of once per (entry × source string) pair.
    let source_condensed: Vec<String> = source_strings
        .iter()
        .map(|deep_str| deep_str.replace(' ', ""))
        .collect();

    for (entry_id, state) in states.iter_mut() {
        let entry = &db.entries[*entry_id];
        let entry_name_norm = normalizer::normalize_for_matching_default(&entry.name);
        // Invariant across the source-string loop below.
        let entry_condensed = entry_name_norm.replace(' ', "");
        let alias_terms: Vec<(String, String)> = entry
            .custom_skins
            .iter()
            .flat_map(|s| &s.aliases)
            .map(|alias| {
                let norm = normalizer::normalize_for_matching_default(alias);
                let condensed = norm.replace(' ', "");
                (norm, condensed)
            })
            .filter(|(_, condensed)| condensed.len() >= MIN_TERM_LEN)
            .collect();
        let tag_terms: Vec<(String, String)> = entry
            .aliases
            .iter()
            .map(|tag| {
                let norm = normalizer::normalize_for_matching_default(tag);
                let condensed = norm.replace(' ', "");
                (norm, condensed)
            })
            .filter(|(_, condensed)| condensed.len() >= MIN_TERM_LEN)
            .collect();

        for (deep_str, deep_condensed) in source_strings.iter().zip(&source_condensed) {
            // Exact name match (highest score)
            if !entry_name_norm.is_empty()
                && entry_name_norm.len() >= MIN_TERM_LEN
                && *deep_str == entry_name_norm
            {
                state.score = (state.score + SCORE_EXACT_NAME).min(100.0);
                state.max_confidence = std::cmp::max(state.max_confidence, Confidence::Excellent);
                push_reason_capped(
                    state,
                    Reason::SubstringName {
                        matched_term: entry.name.clone(),
                        source: source_label.to_string(),
                    },
                );
                continue;
            }

            // Name substring: entry_name ⊂ deep_str OR bounded deep_str ⊂ entry_name
            // Condense spaces for cross-word-boundary matching
            if substring_overlaps(&entry_name_norm, &entry_condensed, deep_condensed) {
                state.score = (state.score + SCORE_NAME_SUBSTRING).min(100.0);
                state.max_confidence = std::cmp::max(state.max_confidence, Confidence::High);
                push_reason_capped(
                    state,
                    Reason::SubstringName {
                        matched_term: entry.name.clone(),
                        source: source_label.to_string(),
                    },
                );
                continue;
            }

            // Alias substring check (condensed)
            let alias_matched = alias_terms
                .iter()
                .any(|(norm, condensed)| substring_overlaps(norm, condensed, deep_condensed));
            if alias_matched {
                state.score = (state.score + SCORE_ALIAS_SUBSTRING).min(100.0);
                state.max_confidence = std::cmp::max(state.max_confidence, Confidence::High);
                push_reason_capped(
                    state,
                    Reason::SubstringName {
                        matched_term: entry.name.clone(),
                        source: format!("{source_label}_alias"),
                    },
                );
                continue;
            }

            // Tag substring check (condensed)
            let tag_matched = tag_terms
                .iter()
                .any(|(norm, condensed)| substring_overlaps(norm, condensed, deep_condensed));
            if tag_matched {
                state.score = (state.score + SCORE_TAG_SUBSTRING).min(100.0);
                state.max_confidence = std::cmp::max(state.max_confidence, Confidence::High);
                push_reason_capped(
                    state,
                    Reason::SubstringName {
                        matched_term: entry.name.clone(),
                        source: format!("{source_label}_tag"),
                    },
                );
            }
        }
    }
}

// ==================== F9: LAST RESORT ====================

/// Last-resort match using root folder name ONLY.
///
/// Called when finalize_review returns NoMatch. Checks if the normalized root folder
/// name matches any DB entry via substring. Returns NeedsReview with Medium confidence.
pub fn apply_root_folder_rescue(db: &MasterDb, signals: &FolderSignals) -> StagedMatchResult {
    let folder_norm = &signals.folder_name_normalized;
    if folder_norm.is_empty() || folder_norm.len() < MIN_TERM_LEN {
        return StagedMatchResult::no_match();
    }

    let folder_condensed = folder_norm.replace(' ', "");
    let mut candidates: Vec<Candidate> = Vec::new();

    for (entry_id, entry) in db.entries.iter().enumerate() {
        if entry.entry_kind == EntryKind::Taxonomy {
            continue;
        }
        let entry_name_norm = normalizer::normalize_for_matching_default(&entry.name);
        let mut matched = false;
        let mut score = 0.0_f32;

        // Name substring check
        let entry_condensed = entry_name_norm.replace(' ', "");
        if substring_overlaps(&entry_name_norm, &entry_condensed, &folder_condensed) {
            matched = true;
            score += SCORE_FOLDER_RESCUE;
        }

        // Alias substring check
        if !matched {
            for skin in &entry.custom_skins {
                if skin.aliases.iter().any(|alias| {
                    let alias_norm = normalizer::normalize_for_matching_default(alias);
                    let alias_condensed = alias_norm.replace(' ', "");
                    substring_overlaps(&alias_norm, &alias_condensed, &folder_condensed)
                }) {
                    matched = true;
                    score += SCORE_FOLDER_RESCUE;
                    break;
                }
            }
        }

        // Tag substring check
        if !matched
            && entry.aliases.iter().any(|tag| {
                let tag_norm = normalizer::normalize_for_matching_default(tag);
                let tag_condensed = tag_norm.replace(' ', "");
                substring_overlaps(&tag_norm, &tag_condensed, &folder_condensed)
            })
        {
            matched = true;
            score += SCORE_FOLDER_RESCUE;
        }

        if matched {
            candidates.push(Candidate {
                entry_id,
                name: entry.name.clone(),
                object_type: entry.object_type.clone(),
                score,
                confidence: Confidence::Medium,
                reasons: vec![Reason::FolderNameRescue {
                    matched_term: folder_norm.clone(),
                }],
            });
            continue;
        }

        let similarity = best_windowed_similarity(&folder_condensed, &entry_condensed);
        if similarity >= FUZZY_MIN_SIMILARITY {
            candidates.push(Candidate {
                entry_id,
                name: entry.name.clone(),
                object_type: entry.object_type.clone(),
                score: SCORE_FUZZY_RESCUE,
                confidence: Confidence::Low,
                reasons: vec![Reason::FuzzyName {
                    matched_term: folder_norm.clone(),
                    similarity: similarity as f32,
                }],
            });
        }
    }

    if candidates.is_empty() {
        return StagedMatchResult::no_match();
    }

    sort_candidates_deterministic(&mut candidates);

    let candidates_all = candidates.clone();
    candidates.truncate(RESCUE_TOP_K);

    let best = candidates.first().cloned();
    StagedMatchResult {
        status: MatchStatus::NeedsReview,
        best,
        candidates_topk: candidates,
        candidates_all,
        evidence:
            crate::modules::matching::application::deep_matcher::pipeline::quick_pipeline_result::empty_evidence(
                signals,
            ),
    }
}

fn best_windowed_similarity(source: &str, entry: &str) -> f64 {
    let source_chars: Vec<char> = source.chars().collect();
    let entry_char_len = entry.chars().count();
    if source_chars.len() < MIN_FUZZY_LEN || entry_char_len < MIN_FUZZY_LEN {
        return 0.0;
    }
    if source_chars.len() <= entry_char_len {
        return strsim::normalized_levenshtein(source, entry);
    }

    source_chars
        .windows(entry_char_len)
        .map(|window| {
            let candidate: String = window.iter().collect();
            strsim::normalized_levenshtein(&candidate, entry)
        })
        .fold(0.0, f64::max)
}

#[cfg(test)]
#[path = "../tests/pipeline/name_rescue_tests.rs"]
mod name_rescue_tests;
