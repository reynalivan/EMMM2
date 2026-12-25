//! Scoring stages specific to the full pipeline.

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::modules::matching::application::deep_matcher::analysis::scoring::{
    apply_hash_contribution, apply_learned_hash_contribution, apply_token_overlap_contribution,
};
use crate::modules::matching::application::deep_matcher::pipeline::stages::{
    apply_alias_stage_with, entry_tokens,
};
use crate::modules::matching::application::deep_matcher::state::master_db::MasterDb;
use crate::modules::matching::application::deep_matcher::ScoreState;
use crate::modules::workspace::api::scanner::sync::helpers::canonical_entry_key;

const LEARNED_HASH_BASE_WEIGHT: f32 = 2.0;
const LEARNED_HASH_MAX_BONUS: f32 = 2.5;
const MASTER_DB_SHARED_HASH_CUTOFF: usize = 4;

fn resolve_entry_id_for_owner(db: &MasterDb, owner_name: &str) -> Option<usize> {
    let key = canonical_entry_key(owner_name);
    if !key.is_empty() {
        if let Some(&idx) = db.canonical_key_index.get(&key) {
            return Some(idx);
        }
    }
    db.entries
        .iter()
        .position(|entry| entry.name.eq_ignore_ascii_case(owner_name))
}

/// Applies bounded ambiguity-discounted supporting score boosts from user-learned hashes.
pub(crate) fn apply_learned_hash_stage(
    db: &MasterDb,
    observed_hashes: &[String],
    learned_hashes: &HashMap<String, Vec<String>>,
    states: &mut HashMap<usize, ScoreState>,
) {
    if learned_hashes.is_empty() || observed_hashes.is_empty() {
        return;
    }

    let mut pending_bonus: HashMap<usize, f32> = HashMap::new();
    for hash in observed_hashes {
        let df = db.indexes.hash_df.get(hash).copied().unwrap_or(0);
        if df >= MASTER_DB_SHARED_HASH_CUTOFF {
            continue;
        }
        let Some(owners) = learned_hashes.get(hash) else {
            continue;
        };
        if owners.is_empty() {
            continue;
        }
        let per_owner_delta = LEARNED_HASH_BASE_WEIGHT / (owners.len() as f32);
        for owner_name in owners {
            let Some(entry_id) = resolve_entry_id_for_owner(db, owner_name) else {
                continue;
            };
            let acc = pending_bonus.entry(entry_id).or_insert(0.0);
            *acc = (*acc + per_owner_delta).min(LEARNED_HASH_MAX_BONUS);
        }
    }

    for (entry_id, bonus) in pending_bonus {
        let state = states.entry(entry_id).or_default();
        apply_learned_hash_contribution(state, bonus);
    }
}

pub(super) fn apply_hash_stage(
    db: &MasterDb,
    observed_hashes: &[String],
    states: &mut HashMap<usize, ScoreState>,
) {
    for hash in observed_hashes {
        let Some(posting) = db.indexes.hash_index.get(hash) else {
            continue;
        };
        let df = db
            .indexes
            .hash_df
            .get(hash)
            .copied()
            .unwrap_or(posting.len());
        let hash_weight = 1.0_f32 / ((df as f32) + 1.8).ln();
        let score_delta = (3.0 * hash_weight) + if df == 1 { 9.0 } else { 0.0 };
        let unique_overlap = if df == 1 { 1 } else { 0 };
        for entry_id in posting {
            let Some(state) = states.get_mut(entry_id) else {
                continue;
            };
            apply_hash_contribution(state, 1, unique_overlap, score_delta);
        }
    }
}

pub(super) fn apply_alias_recheck_stage(
    db: &MasterDb,
    observed_tokens: &HashSet<String>,
    states: &mut HashMap<usize, ScoreState>,
) {
    apply_alias_stage_with(
        &db.strict_skin_aliases,
        |token| observed_tokens.contains(token),
        states,
        true,
    );
    apply_alias_stage_with(
        &db.strict_entry_aliases,
        |token| observed_tokens.contains(token),
        states,
        true,
    );
}

const MAX_FOLDER_WEIGHT_TOKENS: usize = 4;

pub(super) fn apply_weighted_token_overlap_stage(
    db: &MasterDb,
    folder_tokens: &BTreeSet<String>,
    states: &mut HashMap<usize, ScoreState>,
) {
    let mut folder_weights: Vec<f32> = folder_tokens
        .iter()
        .map(|token| db.token_idf(token))
        .collect();
    folder_weights.sort_unstable_by(|a, b| b.total_cmp(a));
    let capped_folder_weight = folder_weights
        .into_iter()
        .take(MAX_FOLDER_WEIGHT_TOKENS)
        .sum::<f32>()
        .max(f32::EPSILON);

    for (entry_id, state) in states.iter_mut() {
        let et = entry_tokens(db, *entry_id);
        let overlap_weight: f32 = folder_tokens
            .iter()
            .filter(|token| et.contains(*token))
            .map(|token| db.token_idf(token))
            .sum();

        let denom = capped_folder_weight.max(overlap_weight);
        let ratio = overlap_weight / denom;
        apply_token_overlap_contribution(state, ratio, 12.0);
    }
}
