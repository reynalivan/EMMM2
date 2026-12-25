//! Deep Matcher Pipeline — The "Brain" of EMMM.
//!
//! Identifies mod categories by running a staged Quick → FullScoring pipeline
//! with evidence-based scoring, acceptance gates, and optional AI reranking.
// Module structure
pub mod analysis;
pub mod models;
pub mod pipeline;
pub mod state;

// Test-only modules
#[cfg(test)]
#[path = "tests/alias_resolution_tests.rs"]
mod alias_resolution_tests;
#[cfg(test)]
pub mod golden_corpus;
#[cfg(test)]
#[path = "tests/learned_hash_tests.rs"]
mod learned_hash_tests;
#[cfg(test)]
#[path = "tests/required_tests.rs"]
mod required_tests;

// Public types and matcher entrypoints used by commands and sync services.
pub use models::types::{
    sort_candidates_deterministic, Candidate, Confidence, CustomSkin, DbEntry, EntryKind, Evidence,
    MatchMode, MatchStatus, Reason, ScoreState, StagedMatchResult, MAX_EVIDENCE_HASHES,
    MAX_EVIDENCE_SECTIONS, MAX_EVIDENCE_TOKENS, MAX_REASONS_PER_CANDIDATE,
};
pub use pipeline::full_pipeline::match_folder_full;
pub use pipeline::quick_pipeline::match_folder_quick;
pub use state::master_db::MasterDb;

pub use analysis::gamebanana::GameBananaResult;

use crate::modules::workspace::api::scanner::core::walker::{FolderContent, ModCandidate};
use analysis::content::PreparedTokenFilters;

/// Parse a GameBanana item only from a canonical site URL.
pub fn gamebanana_reference_from_url(url: &str) -> Option<analysis::gamebanana::GameBananaRef> {
    analysis::gamebanana::gamebanana_reference_from_url(url)
}

/// Fetch optional public metadata for a verified GameBanana item.
///
/// Network and parse failures are represented by an empty result so callers can
/// preserve their local matching flow.
pub fn enrich_gamebanana_item(item_type: String, item_id: u64) -> GameBananaResult {
    analysis::gamebanana::fetch_gamebanana_metadata_with_timeout(
        &[analysis::gamebanana::GameBananaRef { item_type, item_id }],
        &analysis::gamebanana::GameBananaConfig {
            enabled: true,
            game: None,
        },
        std::time::Duration::from_secs(2),
    )
}

/// Phased matcher: Try Quick first, then fall back to FullScoring if NeedsReview or NoMatch.
/// Preserves NeedsReview and NoMatch statuses without auto-apply.
pub fn match_folder_phased<'a>(
    candidate: &ModCandidate,
    db: &MasterDb,
    content: &FolderContent,
    ini_filters: &PreparedTokenFilters,
    ai_config: &crate::modules::matching::application::deep_matcher::analysis::ai_rerank::AiRerankConfig<'a>,
) -> StagedMatchResult {
    let mut local_cache = state::signal_cache::SignalCache::new();
    match_folder_phased_cached(
        candidate,
        db,
        content,
        ini_filters,
        ai_config,
        &mut local_cache,
    )
}

/// Same as `match_folder_phased` but accepts an external `SignalCache`
/// so signals are not recomputed across calls within a scan batch.
pub fn match_folder_phased_cached<'a>(
    candidate: &ModCandidate,
    db: &MasterDb,
    content: &FolderContent,
    ini_filters: &PreparedTokenFilters,
    ai_config: &crate::modules::matching::application::deep_matcher::analysis::ai_rerank::AiRerankConfig<'a>,
    cache: &mut state::signal_cache::SignalCache,
) -> StagedMatchResult {
    match_folder_phased_cached_with_metadata(
        candidate,
        db,
        content,
        ini_filters,
        ai_config,
        None,
        cache,
    )
}

pub fn match_folder_phased_cached_with_metadata<'a>(
    candidate: &ModCandidate,
    db: &MasterDb,
    content: &FolderContent,
    ini_filters: &PreparedTokenFilters,
    ai_config: &crate::modules::matching::application::deep_matcher::analysis::ai_rerank::AiRerankConfig<'a>,
    gb_preflight: Option<&GameBananaResult>,
    cache: &mut state::signal_cache::SignalCache,
) -> StagedMatchResult {
    let quick_result = pipeline::quick_pipeline::match_folder_quick_cached(
        candidate,
        db,
        content,
        ini_filters,
        ai_config,
        cache,
    );

    // Only fall back to full scoring if quick didn't auto-match
    if quick_result.status == MatchStatus::AutoMatched {
        return quick_result;
    }

    // Fall back to full scoring for NeedsReview and NoMatch
    pipeline::full_pipeline::match_folder_full_cached_with_gb(
        candidate,
        db,
        content,
        ini_filters,
        ai_config,
        &crate::modules::matching::application::deep_matcher::analysis::gamebanana::GameBananaConfig::default(),
        gb_preflight,
        cache,
    )
}
