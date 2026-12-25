//! Entry point and winner promotion for the mechanical reranker.

use std::collections::HashMap;

use crate::modules::matching::application::deep_matcher::analysis::content::FolderSignals;
use crate::modules::matching::application::deep_matcher::analysis::scoring::cap_reasons;
use crate::modules::matching::application::deep_matcher::models::acceptance::has_primary_evidence_for_candidate;
use crate::modules::matching::application::deep_matcher::pipeline::stages::ObservedTokenBuckets;
use crate::modules::matching::application::deep_matcher::state::master_db::MasterDb;
use crate::modules::matching::application::deep_matcher::{
    sort_candidates_deterministic, Candidate, Confidence, EntryKind, MatchStatus, Reason,
    StagedMatchResult,
};

use super::config::MechanicalRerankConfig;
use super::points::compute_points;

const SCORE_DIVISOR: f32 = 30.0;
const MIN_POINT_DELTA: f32 = 1.0;

// ── Entry Point ──────────────────────────────────────────────────────

/// Run the mechanical points-based reranker.
///
/// Only processes `NeedsReview` results. Returns the result unchanged if
/// disabled or if the accept gate fails.
pub fn mechanical_rerank(
    result: StagedMatchResult,
    signals: &FolderSignals,
    db: &MasterDb,
    config: &MechanicalRerankConfig,
) -> StagedMatchResult {
    if !config.enabled || result.status != MatchStatus::NeedsReview {
        return result;
    }
    if result.candidates_topk.is_empty() {
        return result;
    }

    // Score each candidate
    let scores: Vec<(usize, f32)> = result
        .candidates_topk
        .iter()
        .map(|c| {
            let pts = compute_points(c, signals, db, config);
            (c.entry_id, pts)
        })
        .collect();

    let ai_scores: HashMap<usize, f32> = scores
        .iter()
        .map(|(id, pts)| (*id, (*pts / SCORE_DIVISOR).clamp(0.0, 1.0)))
        .collect();

    // Find best and second-best deterministically
    let mut sorted = scores.clone();
    sorted.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let (best_id, best_pts) = sorted[0];
    let second_pts = sorted.get(1).map(|s| s.1).unwrap_or(0.0);
    let best_ai = (best_pts / SCORE_DIVISOR).clamp(0.0, 1.0);
    let second_ai = (second_pts / SCORE_DIVISOR).clamp(0.0, 1.0);

    // Accept gate: all must pass
    if best_ai < config.ai_accept_min {
        return result;
    }
    if (best_ai - second_ai) < config.ai_accept_gap {
        return result;
    }
    if (best_pts - second_pts) < MIN_POINT_DELTA {
        return result;
    }

    // Check primary evidence for winner using full deep/INI evidence rules
    let observed_buckets = ObservedTokenBuckets::from_signals(signals);
    let winner = result
        .candidates_topk
        .iter()
        .find(|c| c.entry_id == best_id);
    if let Some(w) = winner {
        if !has_primary_evidence_for_candidate(db, w, &observed_buckets) {
            return result;
        }
    } else {
        return result;
    }

    // Promote to AutoMatched
    promote_winner(result, best_id, &ai_scores)
}

pub(crate) fn rescue_from_pool_with_metadata(
    entry_ids: &[usize],
    signals: &FolderSignals,
    db: &MasterDb,
    config: &MechanicalRerankConfig,
    top_k: usize,
) -> Option<StagedMatchResult> {
    if !config.enabled || entry_ids.is_empty() {
        return None;
    }
    let mut candidates = Vec::new();
    for &entry_id in entry_ids {
        let Some(entry) = db.entries.get(entry_id) else {
            continue;
        };
        if entry.entry_kind == EntryKind::Taxonomy {
            continue;
        }
        let stub = Candidate {
            entry_id,
            name: entry.name.clone(),
            object_type: entry.object_type.clone(),
            score: 0.0,
            confidence: Confidence::Low,
            reasons: Vec::new(),
        };
        let pts = compute_points(&stub, signals, db, config);
        if pts < 12.0 {
            continue;
        }
        let ai_score = (pts / SCORE_DIVISOR).clamp(0.0, 1.0);
        let pct = (ai_score * 100.0).clamp(0.0, 100.0);
        candidates.push(Candidate {
            entry_id,
            name: entry.name.clone(),
            object_type: entry.object_type.clone(),
            score: pct,
            confidence: if pct >= 70.0 {
                Confidence::High
            } else {
                Confidence::Medium
            },
            reasons: vec![Reason::MechanicalRerank {
                reason: format!("Metadata rescue ({:.0}%)", pct),
            }],
        });
    }
    if candidates.is_empty() {
        return None;
    }
    sort_candidates_deterministic(&mut candidates);
    let candidates_all = candidates.clone();
    candidates.truncate(top_k);
    let best = candidates.first().cloned();
    Some(StagedMatchResult {
        status: MatchStatus::NeedsReview,
        best,
        candidates_topk: candidates,
        candidates_all,
        evidence:
            crate::modules::matching::application::deep_matcher::pipeline::quick_pipeline_result::empty_evidence(
                signals,
            ),
    })
}

// ── Promotion ────────────────────────────────────────────────────────

fn promote_winner(
    mut result: StagedMatchResult,
    best_id: usize,
    ai_scores: &HashMap<usize, f32>,
) -> StagedMatchResult {
    for candidate in &mut result.candidates_topk {
        let ai_score = ai_scores.get(&candidate.entry_id).copied().unwrap_or(0.0);
        candidate.score = (ai_score * 100.0).clamp(0.0, 100.0);

        if candidate.entry_id != best_id {
            continue;
        }

        candidate.confidence = Confidence::High;
        candidate.reasons.push(Reason::MechanicalRerank {
            reason: format!("Mechanical tiebreaker ({:.0}%)", ai_score * 100.0),
        });
        cap_reasons(&mut candidate.reasons);
    }

    sort_candidates_deterministic(&mut result.candidates_topk);
    let best = result
        .candidates_topk
        .iter()
        .find(|c| c.entry_id == best_id)
        .cloned()
        .or_else(|| result.candidates_topk.first().cloned());

    StagedMatchResult {
        status: MatchStatus::AutoMatched,
        best,
        candidates_topk: result.candidates_topk,
        candidates_all: result.candidates_all,
        evidence: result.evidence,
    }
}
