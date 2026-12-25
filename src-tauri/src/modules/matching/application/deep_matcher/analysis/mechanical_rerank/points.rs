//! Points-based scoring for each candidate, plus penalty helpers.

use crate::modules::matching::application::deep_matcher::analysis::content::FolderSignals;
use crate::modules::matching::application::deep_matcher::state::master_db::MasterDb;
use crate::modules::matching::application::deep_matcher::{Candidate, Reason};
use crate::modules::workspace::api::domain::normalizer;

use super::config::MechanicalRerankConfig;
use super::penalties::{count_foreign_strong_hits, is_rescue_only};
use crate::modules::matching::application::deep_matcher::pipeline::name_rescue::substring_overlaps;

// ── Point Constants ──────────────────────────────────────────────────

const PT_EXACT_NAME: f32 = 20.0;
const PT_EXACT_ALIAS: f32 = 18.0;
const PT_UNIQUE_HASH: f32 = 18.0;
const PT_NAME_SUBSTR_SPACED: f32 = 14.0;
const PT_NAME_SUBSTR_COMPACT: f32 = 10.0;
const PT_ALIAS_SUBSTR: f32 = 15.0;
const PT_ALIAS_COMPACT: f32 = 11.0;
const PT_NAME_WORD: f32 = 8.0;
const PT_NAME_WORD_COMPACT: f32 = 6.0;
const PT_TAG_SUBSTR: f32 = 6.0;
const PT_GB_EXACT_NAME: f32 = 6.0;
const PT_GB_SUBSTR_NAME: f32 = 4.0;
const PT_GB_SUBSTR_ALIAS: f32 = 5.0;
const PT_GB_SUBSTR_TAG: f32 = 2.0;
const GB_CAP: f32 = 8.0;
const PT_GB_EXACT_MOD_NAME: f32 = 25.0; // Huge bonus for exact mod name match
const PT_GB_SUBSTR_MOD_NAME: f32 = 16.0;
const PT_GB_WORD_MOD_NAME: f32 = 6.0;
const MAX_GB_WORD_HITS: usize = 2;
const PT_GB_DESC_KEYWORD: f32 = 2.0;
const GB_DESC_CAP: f32 = 6.0;

const PT_DEEP_RATIO_HIGH: f32 = 10.0;
const PT_DEEP_RATIO_MED: f32 = 7.0;
const PT_DEEP_RATIO_LOW: f32 = 4.0;
const PT_INI_HITS_2: f32 = 6.0;
const PT_INI_HITS_1: f32 = 3.0;
const PENALTY_FOREIGN: f32 = -3.0;
const PENALTY_FOREIGN_CAP: f32 = -12.0;
const PENALTY_RESCUE_ONLY: f32 = -8.0;
const PENALTY_GB_CATEGORY_MISMATCH: f32 = -15.0; // Heavy penalty for wrong object category

const MAX_NAME_WORD_HITS: usize = 2;
const MAX_TAG_HITS: usize = 2;

// ── Scoring ──────────────────────────────────────────────────────────

pub(super) fn compute_points(
    candidate: &Candidate,
    signals: &FolderSignals,
    db: &MasterDb,
    config: &MechanicalRerankConfig,
) -> f32 {
    let entry = &db.entries[candidate.entry_id];
    let name_norm = normalizer::normalize_for_matching_default(&entry.name);
    let name_condensed = name_norm.replace(' ', "");

    let mut pts = 0.0_f32;

    // ── Exact hits ───────────────────────────────────────────────
    let all_strings: Vec<&String> = signals
        .deep_name_strings
        .iter()
        .chain(signals.ini_derived_strings.iter())
        .collect();

    let has_exact_name = all_strings.iter().any(|s| {
        let s_norm = normalizer::normalize_for_matching_default(s);
        !s_norm.is_empty() && s_norm == name_norm
    });
    if has_exact_name {
        pts += PT_EXACT_NAME;
    }

    let has_exact_alias = entry.custom_skins.iter().any(|skin| {
        skin.aliases.iter().any(|alias| {
            let a_norm = normalizer::normalize_for_matching_default(alias);
            !a_norm.is_empty()
                && all_strings
                    .iter()
                    .any(|s| normalizer::normalize_for_matching_default(s) == a_norm)
        })
    });
    if has_exact_alias {
        pts += PT_EXACT_ALIAS;
    }

    // Hash match — detected from candidate's existing reasons
    let has_hash = candidate
        .reasons
        .iter()
        .any(|r| matches!(r, Reason::HashOverlap { unique_overlap, .. } if *unique_overlap > 0));
    if has_hash {
        pts += PT_UNIQUE_HASH;
    }

    // ── Substring hits ───────────────────────────────────────────
    if !has_exact_name && !name_norm.is_empty() {
        let has_spaced = all_strings
            .iter()
            .any(|s| substring_overlaps(&name_norm, &name_norm, s));
        if has_spaced {
            pts += PT_NAME_SUBSTR_SPACED;
        } else {
            let has_compact = all_strings.iter().any(|s| {
                let sc = s.replace(' ', "");
                substring_overlaps(&name_norm, &name_condensed, &sc)
            });
            if has_compact {
                pts += PT_NAME_SUBSTR_COMPACT;
            }
        }
    }

    // Alias substring
    if !has_exact_alias {
        let alias_sub = entry.custom_skins.iter().any(|skin| {
            skin.aliases.iter().any(|alias| {
                let a_norm = normalizer::normalize_for_matching_default(alias);
                all_strings
                    .iter()
                    .any(|s| substring_overlaps(&a_norm, &a_norm, s))
            })
        });
        if alias_sub {
            pts += PT_ALIAS_SUBSTR;
        } else {
            let alias_compact = entry.custom_skins.iter().any(|skin| {
                skin.aliases.iter().any(|alias| {
                    let a_norm = normalizer::normalize_for_matching_default(alias);
                    let a_c = a_norm.replace(' ', "");
                    all_strings.iter().any(|s| {
                        let sc = s.replace(' ', "");
                        substring_overlaps(&a_norm, &a_c, &sc)
                    })
                })
            });
            if alias_compact {
                pts += PT_ALIAS_COMPACT;
            }
        }
    }

    // Name word hits (max 2)
    let name_words: std::collections::HashSet<String> = normalizer::preprocess_text(&entry.name);
    let word_hits: usize = name_words
        .iter()
        .filter(|w| w.len() >= 3 && signals.deep_name_tokens.iter().any(|t| t == *w))
        .take(MAX_NAME_WORD_HITS)
        .count();
    if word_hits > 0 {
        pts += PT_NAME_WORD * word_hits as f32;
    } else {
        let compact_word_hits: usize = name_words
            .iter()
            .filter(|w| w.len() >= 3 && signals.ini_content_tokens.iter().any(|t| t == *w))
            .take(MAX_NAME_WORD_HITS)
            .count();
        if compact_word_hits > 0 {
            pts += PT_NAME_WORD_COMPACT * compact_word_hits as f32;
        }
    }

    // Tag substring (max 2)
    let tag_hits: usize = entry
        .aliases
        .iter()
        .filter(|tag| {
            let t_norm = normalizer::normalize_for_matching_default(tag);
            let t_c = t_norm.replace(' ', "");
            all_strings.iter().any(|s| {
                let sc = s.replace(' ', "");
                substring_overlaps(&t_norm, &t_c, &sc)
            })
        })
        .take(MAX_TAG_HITS)
        .count();
    pts += PT_TAG_SUBSTR * tag_hits as f32;

    // ── GameBanana evidence ──────────────────────────────────────
    let mut gb_pts = 0.0_f32;
    for stem in &config.gb_file_stems {
        let stem_norm = normalizer::normalize_for_matching_default(stem);
        let stem_c = stem_norm.replace(' ', "");
        if !name_norm.is_empty() && name_norm.len() >= 3 && !stem_c.is_empty() {
            if stem_norm == name_norm {
                gb_pts += PT_GB_EXACT_NAME;
            } else if substring_overlaps(&name_norm, &name_condensed, &stem_c) {
                gb_pts += PT_GB_SUBSTR_NAME;
            }
        }

        // alias check
        let alias_hit = entry.custom_skins.iter().any(|skin| {
            skin.aliases.iter().any(|alias| {
                let a = normalizer::normalize_for_matching_default(alias);
                let a_c = a.replace(' ', "");
                substring_overlaps(&a, &a_c, &stem_c)
            })
        });
        if alias_hit {
            gb_pts += PT_GB_SUBSTR_ALIAS;
        }

        // tag check
        let tag_hit = entry.aliases.iter().any(|tag| {
            let t = normalizer::normalize_for_matching_default(tag);
            let t_c = t.replace(' ', "");
            substring_overlaps(&t, &t_c, &stem_c)
        });
        if tag_hit {
            gb_pts += PT_GB_SUBSTR_TAG;
        }
    }
    pts += gb_pts.min(GB_CAP);

    // ── GameBanana Supplemental Enrichment ───────────────────────

    // 1. Mod Name Overlap (Exact > Substring > Word Tokens)
    if let Some(ref gb_name) = config.gb_mod_name {
        let gb_name_norm = normalizer::normalize_for_matching_default(gb_name);
        let gb_name_c = gb_name_norm.replace(' ', "");
        if !gb_name_norm.is_empty() {
            let exact_name = gb_name_norm == name_norm
                || entry.custom_skins.iter().any(|skin| {
                    skin.aliases.iter().any(|alias| {
                        let a_norm = normalizer::normalize_for_matching_default(alias);
                        !a_norm.is_empty() && a_norm == gb_name_norm
                    })
                });
            if exact_name {
                pts += PT_GB_EXACT_MOD_NAME;
            } else {
                let substr_match = (!name_norm.is_empty()
                    && substring_overlaps(&name_norm, &name_condensed, &gb_name_c))
                    || entry.custom_skins.iter().any(|skin| {
                        skin.aliases.iter().any(|alias| {
                            let a_norm = normalizer::normalize_for_matching_default(alias);
                            let a_c = a_norm.replace(' ', "");
                            substring_overlaps(&a_norm, &a_c, &gb_name_c)
                        })
                    });
                if substr_match {
                    pts += PT_GB_SUBSTR_MOD_NAME;
                } else {
                    let gb_words = normalizer::preprocess_text(gb_name);
                    let word_hits = name_words
                        .iter()
                        .filter(|word| word.len() >= 3 && gb_words.contains(*word))
                        .take(MAX_GB_WORD_HITS)
                        .count();
                    pts += PT_GB_WORD_MOD_NAME * word_hits as f32;
                }
            }
        }
    }

    // 2. Description Keyword Overlap
    if !config.gb_description_keywords.is_empty() {
        let mut desc_pts = 0.0_f32;
        let et_tokens = &db.keywords[candidate.entry_id].1; // Using entry tokens which contain name, alias, tags

        for kw in &config.gb_description_keywords {
            if et_tokens.contains(kw) || name_words.contains(kw) {
                desc_pts += PT_GB_DESC_KEYWORD;
            }
        }
        pts += desc_pts.min(GB_DESC_CAP);
    }

    // ── Token evidence ───────────────────────────────────────────
    let et = &db.keywords[candidate.entry_id].1;
    let deep_hits = signals
        .deep_name_tokens
        .iter()
        .filter(|t| et.contains(*t))
        .count();
    let deep_total = signals.deep_name_tokens.len().max(1);
    let deep_ratio = deep_hits as f32 / deep_total as f32;

    if deep_ratio >= 0.20 {
        pts += PT_DEEP_RATIO_HIGH;
    } else if deep_ratio >= 0.12 {
        pts += PT_DEEP_RATIO_MED;
    } else if deep_ratio >= 0.08 {
        pts += PT_DEEP_RATIO_LOW;
    }

    let ini_hits = signals
        .ini_section_tokens
        .iter()
        .chain(signals.ini_content_tokens.iter())
        .filter(|t| et.contains(*t))
        .count();
    if ini_hits >= 2 {
        pts += PT_INI_HITS_2;
    } else if ini_hits >= 1 {
        pts += PT_INI_HITS_1;
    }

    // ── Penalties ────────────────────────────────────────────────
    let foreign_strong = count_foreign_strong_hits(candidate, signals, db);
    pts += (PENALTY_FOREIGN * foreign_strong as f32).max(PENALTY_FOREIGN_CAP);

    if is_rescue_only(candidate) {
        pts += PENALTY_RESCUE_ONLY;
    }

    // 3. Category Mismatch Penalty
    if let Some(ref gb_cat) = config.gb_root_category {
        let cat_lower = gb_cat.trim().to_ascii_lowercase();
        let obj_type_lower = entry.object_type.to_ascii_lowercase();

        let mismatch = match cat_lower.as_str() {
            "skins" => {
                !obj_type_lower.contains("character")
                    && !obj_type_lower.contains("avatar")
                    && !obj_type_lower.contains("npc")
                    && !obj_type_lower.contains("monster")
            }
            "weapons" | "weapon" => !obj_type_lower.contains("weapon"),
            "ui" | "guis" | "gui" | "user interface" => !obj_type_lower.contains("ui"),
            _ => false,
        };
        if mismatch {
            pts += PENALTY_GB_CATEGORY_MISMATCH;
        }
    }

    pts
}

#[cfg(test)]
#[path = "../../tests/analysis/mechanical_rerank_tests.rs"]
mod tests;
