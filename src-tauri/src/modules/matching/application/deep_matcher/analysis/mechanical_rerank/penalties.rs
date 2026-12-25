//! Penalty detectors used by the points scorer.

use crate::modules::matching::application::deep_matcher::analysis::content::FolderSignals;
use crate::modules::matching::application::deep_matcher::state::master_db::MasterDb;
use crate::modules::matching::application::deep_matcher::{Candidate, Reason};

pub(super) fn count_foreign_strong_hits(
    candidate: &Candidate,
    _signals: &FolderSignals,
    _db: &MasterDb,
) -> usize {
    candidate
        .reasons
        .iter()
        .filter(|r| matches!(r, Reason::NegativeEvidence { .. }))
        .count()
}

pub(super) fn is_rescue_only(candidate: &Candidate) -> bool {
    candidate.reasons.iter().all(|reason| {
        matches!(
            reason,
            Reason::FolderNameRescue { .. } | Reason::FuzzyName { .. }
        )
    }) && !candidate.reasons.is_empty()
}
