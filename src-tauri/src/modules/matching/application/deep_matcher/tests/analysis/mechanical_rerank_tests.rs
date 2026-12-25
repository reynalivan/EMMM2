use super::*;
use crate::modules::matching::application::deep_matcher::analysis::content::FolderSignals;
use crate::modules::matching::application::deep_matcher::models::types::Confidence;
use crate::modules::matching::application::deep_matcher::models::types::DbEntry;
use crate::modules::matching::application::deep_matcher::{Candidate, MasterDb};
use std::collections::HashMap;

fn mock_db_with_entry(entry_id: usize, entry: DbEntry) -> MasterDb {
    let mut entries = Vec::new();

    // Add entry
    while entries.len() <= entry_id {
        entries.push(DbEntry {
            name: "Dummy".to_string(),
            aliases: vec![],
            object_type: "Other".to_string(),
            entry_kind: Default::default(),
            custom_skins: vec![],
            thumbnail_path: None,
            metadata: None,
            hash_db: HashMap::new(),
            runtime_targets: vec![],
        });
    }
    entries[entry_id] = entry.clone();

    MasterDb::new(entries)
}

fn base_candidate(entry_id: usize) -> Candidate {
    Candidate {
        entry_id,
        name: "Test".to_string(),
        object_type: "Character".to_string(),
        score: 0.0,
        confidence: Confidence::None,
        reasons: vec![],
    }
}

#[test]
fn test_gb_exact_mod_name_bonus() {
    let entry = DbEntry {
        name: "Zibai Lunar Qilin".to_string(),
        aliases: vec![],
        object_type: "Character".to_string(),
        entry_kind: Default::default(),
        custom_skins: vec![],
        thumbnail_path: None,
        metadata: None,
        hash_db: HashMap::new(),
        runtime_targets: vec![],
    };
    let db = mock_db_with_entry(0, entry);
    let candidate = base_candidate(0);
    let signals = FolderSignals::default();

    // config without gb_mod_name
    let mut config = MechanicalRerankConfig::default();
    let score_without = compute_points(&candidate, &signals, &db, &config);

    // config WITH gb_mod_name
    config.gb_mod_name = Some("[Mod] Zibai Lunar Qilin".to_string()); // Normalize will strip prefix
    let score_with = compute_points(&candidate, &signals, &db, &config);

    assert!(
        score_with > score_without,
        "Expected significant bonus for gb_mod_name match"
    );
    assert_eq!(score_with - score_without, PT_GB_EXACT_MOD_NAME);
}

#[test]
fn test_gb_category_mismatch_penalty() {
    let entry = DbEntry {
        name: "Skyward Harp Replacement".to_string(),
        aliases: vec![],
        object_type: "Weapon".to_string(), // It's a Weapon
        entry_kind: Default::default(),
        custom_skins: vec![],
        thumbnail_path: None,
        metadata: None,
        hash_db: HashMap::new(),
        runtime_targets: vec![],
    };
    let db = mock_db_with_entry(0, entry);
    let candidate = base_candidate(0);
    let signals = FolderSignals::default();

    // config where GB says it's a "Skins", but we know it's a "Weapon"
    let config = MechanicalRerankConfig {
        gb_root_category: Some("Skins".to_string()),
        ..Default::default()
    };

    let score = compute_points(&candidate, &signals, &db, &config);

    assert!(
        score < 0.0,
        "Expected penalty for category mismatch to make score negative"
    );
    assert_eq!(score, PENALTY_GB_CATEGORY_MISMATCH); // Base score is 0, minus penalty (-15)
}

#[test]
fn test_gb_description_keywords_bonus() {
    let entry = DbEntry {
        name: "Raiden Shogun Outfit".to_string(),
        aliases: vec![],
        object_type: "Character".to_string(),
        entry_kind: Default::default(),
        custom_skins: vec![],
        thumbnail_path: None,
        metadata: None,
        hash_db: HashMap::new(),
        runtime_targets: vec![],
    };
    let db = mock_db_with_entry(0, entry);
    let candidate = base_candidate(0);
    let signals = FolderSignals::default();

    let mut config = MechanicalRerankConfig::default();
    let score_no_desc = compute_points(&candidate, &signals, &db, &config);

    // Add keywords: 'raiden' and 'shogun' match the name/tokens
    config.gb_description_keywords = vec![
        "raiden".to_string(),
        "shogun".to_string(),
        "outfit".to_string(),
    ];
    let score_desc = compute_points(&candidate, &signals, &db, &config);

    assert!(score_desc > score_no_desc);
    assert_eq!(score_desc, 6.0); // 3 keywords * 2 points each = 6 points
}

#[test]
fn test_mechanical_rerank_promotion_emits_mechanical_rerank_reason() {
    use crate::modules::matching::application::deep_matcher::{
        Evidence, MatchStatus, Reason, StagedMatchResult,
    };

    let entry = DbEntry {
        name: "Zibai Lunar Qilin".to_string(),
        aliases: vec![],
        object_type: "Character".to_string(),
        entry_kind: Default::default(),
        custom_skins: vec![],
        thumbnail_path: None,
        metadata: None,
        hash_db: HashMap::new(),
        runtime_targets: vec![],
    };
    let db = mock_db_with_entry(0, entry);
    let signals = FolderSignals {
        ini_section_tokens: vec!["zibai".to_string()],
        ..FolderSignals::default()
    };
    let winner = Candidate {
        entry_id: 0,
        name: "Zibai Lunar Qilin".to_string(),
        object_type: "Character".to_string(),
        score: 14.0,
        confidence: Confidence::Medium,
        reasons: vec![Reason::IniSectionToken {
            token: "zibai".to_string(),
        }],
    };
    let result = StagedMatchResult {
        status: MatchStatus::NeedsReview,
        best: Some(winner.clone()),
        candidates_topk: vec![winner],
        candidates_all: vec![],
        evidence: Evidence::new(),
    };
    let config = MechanicalRerankConfig {
        enabled: true,
        gb_mod_name: Some("Zibai Lunar Qilin".to_string()),
        ..Default::default()
    };

    let reranked =
        crate::modules::matching::application::deep_matcher::analysis::mechanical_rerank::mechanical_rerank(
            result,
            &signals,
            &db,
            &config,
        );
    assert_eq!(reranked.status, MatchStatus::AutoMatched);
    let best = reranked.best.expect("promoted best");
    assert!(best
        .reasons
        .iter()
        .any(|r| matches!(r, Reason::MechanicalRerank { .. })));
    assert!(!best
        .reasons
        .iter()
        .any(|r| matches!(r, Reason::AiRerank { .. })));
}

#[test]
fn test_gb_stems_ignore_empty_or_too_short_entry_names() {
    for short_name in ["", "???", "Ai"] {
        let entry = DbEntry {
            name: short_name.to_string(),
            aliases: vec![],
            object_type: "Character".to_string(),
            entry_kind: Default::default(),
            custom_skins: vec![],
            thumbnail_path: None,
            metadata: None,
            hash_db: HashMap::new(),
            runtime_targets: vec![],
        };
        let db = mock_db_with_entry(0, entry);
        let candidate = base_candidate(0);
        let signals = FolderSignals::default();
        let config = MechanicalRerankConfig {
            gb_file_stems: vec!["aiko skin".to_string()],
            ..Default::default()
        };
        assert_eq!(compute_points(&candidate, &signals, &db, &config), 0.0);
    }
}

#[test]
fn gb_mod_name_partial_match_and_weapon_ui_category_penalties() {
    let hu_tao = DbEntry {
        name: "Hu Tao".to_string(),
        aliases: vec![],
        object_type: "Character".to_string(),
        entry_kind: Default::default(),
        custom_skins: vec![],
        thumbnail_path: None,
        metadata: None,
        hash_db: HashMap::new(),
        runtime_targets: vec![],
    };
    let db = mock_db_with_entry(0, hu_tao);
    let candidate = base_candidate(0);
    let signals = FolderSignals::default();
    let config = MechanicalRerankConfig {
        gb_mod_name: Some("Summer Hu Tao Outfit [NSFW]".to_string()),
        ..Default::default()
    };
    assert!(compute_points(&candidate, &signals, &db, &config) >= 16.0);

    let weapon_mismatch = MechanicalRerankConfig {
        gb_root_category: Some("Weapons".to_string()),
        ..Default::default()
    };
    assert_eq!(
        compute_points(&candidate, &signals, &db, &weapon_mismatch),
        -15.0
    );

    let ui_mismatch = MechanicalRerankConfig {
        gb_root_category: Some("GUIs".to_string()),
        ..Default::default()
    };
    assert_eq!(
        compute_points(&candidate, &signals, &db, &ui_mismatch),
        -15.0
    );
}
