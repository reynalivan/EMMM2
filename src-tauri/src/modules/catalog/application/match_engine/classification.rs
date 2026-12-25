use crate::modules::ingestion::api::import_batch::types::{
    CategorySuggestion, ConfidenceTier, MatchEvidence, StableCategory,
};
use crate::modules::matching::api::deep_matcher::analysis::ai_rerank::AiRerankConfig;
use crate::modules::matching::api::deep_matcher::analysis::content::{
    FolderSignals, PreparedTokenFilters,
};
use crate::modules::matching::api::deep_matcher::models::result_summary::score_to_percentage;
use crate::modules::matching::api::deep_matcher::state::signal_cache::SignalCache;
use crate::modules::matching::api::deep_matcher::{
    match_folder_phased_cached, MasterDb, MatchMode, StagedMatchResult,
};
use crate::modules::workspace::api::scanner::core::walker::{
    scan_folder_content, FolderContent, ModCandidate,
};
use std::collections::BTreeMap;
use std::path::Path;
use std::str::FromStr;

pub fn category_suggestions(result: &StagedMatchResult) -> Vec<CategorySuggestion> {
    let mut scores = BTreeMap::<String, u8>::new();
    for candidate in &result.candidates_all {
        let percentage = score_to_percentage(candidate);
        scores
            .entry(candidate.object_type.clone())
            .and_modify(|score| *score = (*score).max(percentage))
            .or_insert(percentage);
    }
    let mut suggestions = scores
        .into_iter()
        .filter_map(|(category, score)| {
            let category = StableCategory::from_str(&category).ok()?;
            Some(CategorySuggestion {
                category,
                sub_category: None,
                confidence_percentage: score,
                confidence_tier: ConfidenceTier::from_percentage(score),
                evidence: vec![MatchEvidence {
                    source: "deep_matcher".to_string(),
                    value: category.as_str().to_string(),
                    score: f64::from(score),
                }],
                metadata: serde_json::json!({}),
            })
        })
        .collect::<Vec<_>>();
    suggestions.sort_by(|left, right| {
        right
            .confidence_percentage
            .cmp(&left.confidence_percentage)
            .then_with(|| left.category.as_str().cmp(right.category.as_str()))
    });
    suggestions
}

pub fn classify_source(
    source_path: &Path,
    planned_name: &str,
    master_db: &MasterDb,
    ini_filters: &PreparedTokenFilters,
) -> Vec<CategorySuggestion> {
    let content = scan_folder_content(source_path, 3);
    let mut signal_cache = SignalCache::new();
    classify_source_with_content(
        source_path,
        planned_name,
        master_db,
        ini_filters,
        &content,
        &mut signal_cache,
    )
}

/// Classify a source using the caller's fresh directory snapshot and signal
/// cache. Import analysis uses this with canonical matching so the same INI
/// signals are read and tokenized at most once per matching mode.
pub fn classify_source_with_content(
    source_path: &Path,
    planned_name: &str,
    master_db: &MasterDb,
    ini_filters: &PreparedTokenFilters,
    content: &FolderContent,
    signal_cache: &mut SignalCache,
) -> Vec<CategorySuggestion> {
    let candidate = ModCandidate {
        path: source_path.to_path_buf(),
        raw_name: planned_name.to_string(),
        display_name: crate::modules::workspace::api::domain::normalizer::normalize_display_name(
            planned_name,
        )
        .into_owned(),
        is_disabled: crate::modules::workspace::api::domain::normalizer::is_disabled_folder(
            planned_name,
        ),
    };
    let result = match_folder_phased_cached(
        &candidate,
        master_db,
        content,
        ini_filters,
        &AiRerankConfig::default(),
        signal_cache,
    );
    let mut suggestions = category_suggestions(&result);
    if suggestions
        .first()
        .is_none_or(|top| top.confidence_percentage < 60)
    {
        let signals =
            signal_cache.get_or_compute(source_path, content, MatchMode::FullScoring, ini_filters);
        append_structural_category_fallbacks(signals, &mut suggestions);
    }
    suggestions
}

fn append_structural_category_fallbacks(
    signals: &FolderSignals,
    suggestions: &mut Vec<CategorySuggestion>,
) {
    const UI_TOKENS: &[&str] = &[
        "ui",
        "hud",
        "menu",
        "minimap",
        "loading",
        "portrait",
        "icon",
        "gui",
        "interface",
        "font",
        "crosshair",
    ];
    const WEAPON_TOKENS: &[&str] = &[
        "weapon",
        "sword",
        "claymore",
        "polearm",
        "spear",
        "bow",
        "catalyst",
        "blade",
        "katana",
        "greatsword",
        "scythe",
        "pistol",
        "rifle",
    ];

    let token_hits = |keywords: &[&str]| -> usize {
        let mut seen = std::collections::BTreeSet::new();
        for token in signals
            .folder_tokens
            .iter()
            .chain(signals.deep_name_tokens.iter())
            .chain(signals.ini_section_tokens.iter())
            .chain(signals.ini_content_tokens.iter())
        {
            let lower = token.to_ascii_lowercase();
            if keywords.contains(&lower.as_str()) {
                seen.insert(lower);
            }
        }
        seen.len()
    };

    let ui_hits = token_hits(UI_TOKENS);
    if ui_hits >= 2 || (ui_hits >= 1 && signals.ini_hashes.is_empty()) {
        upsert_structural_fallback(suggestions, StableCategory::UI, 50, "ui_tokens");
    }

    if token_hits(WEAPON_TOKENS) >= 1 {
        upsert_structural_fallback(suggestions, StableCategory::Weapon, 50, "weapon_tokens");
    }

    suggestions.sort_by(|left, right| {
        right
            .confidence_percentage
            .cmp(&left.confidence_percentage)
            .then_with(|| left.category.as_str().cmp(right.category.as_str()))
    });
}

fn upsert_structural_fallback(
    suggestions: &mut Vec<CategorySuggestion>,
    category: StableCategory,
    confidence_percentage: u8,
    signal_kind: &str,
) {
    if suggestions.iter().any(|existing| {
        existing.category == category && existing.confidence_percentage >= confidence_percentage
    }) {
        return;
    }
    if let Some(existing) = suggestions
        .iter_mut()
        .find(|existing| existing.category == category)
    {
        existing.confidence_percentage = confidence_percentage;
        existing.confidence_tier = ConfidenceTier::from_percentage(confidence_percentage);
        return;
    }
    suggestions.push(CategorySuggestion {
        category,
        sub_category: None,
        confidence_percentage,
        confidence_tier: ConfidenceTier::from_percentage(confidence_percentage),
        evidence: vec![MatchEvidence {
            source: "structural_ini".to_string(),
            value: format!("{}:{signal_kind}", category.as_str()),
            score: f64::from(confidence_percentage),
        }],
        metadata: serde_json::json!({}),
    });
}
