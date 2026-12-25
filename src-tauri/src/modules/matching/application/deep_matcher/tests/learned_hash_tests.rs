use crate::modules::matching::application::deep_matcher::analysis::ai_rerank::AiRerankConfig;
use crate::modules::matching::application::deep_matcher::analysis::content::IniTokenizationConfig;
use crate::modules::matching::application::deep_matcher::models::types::{
    DbEntry, EntryKind, MatchStatus,
};
use crate::modules::matching::application::deep_matcher::state::master_db::MasterDb;
use crate::modules::matching::application::deep_matcher::state::signal_cache::SignalCache;
use crate::modules::matching::application::deep_matcher::{match_folder_phased_cached, Confidence};
use crate::modules::workspace::api::scanner::core::walker::{FolderContent, ModCandidate};
use std::collections::HashMap;

fn make_entry(name: &str, aliases: &[&str], hash: Option<&str>) -> DbEntry {
    let mut hash_db = HashMap::new();
    if let Some(h) = hash {
        hash_db.insert("Default".to_string(), vec![h.to_string()]);
    }
    DbEntry {
        name: name.to_string(),
        aliases: aliases.iter().map(|s| (*s).to_string()).collect(),
        object_type: "Character".to_string(),
        entry_kind: EntryKind::Canonical,
        custom_skins: vec![],
        thumbnail_path: None,
        metadata: None,
        hash_db,
        runtime_targets: vec![],
    }
}

#[test]
fn learned_hashes_tiebreak_when_tokens_agree_and_do_not_hijack_master_db() {
    let temp = tempfile::tempdir().unwrap();
    let ini_filters = IniTokenizationConfig::default().prepare();
    let ai_config = AiRerankConfig::default();

    // 1. Conflicting static MasterDb hash (`cafe1234`) MUST NOT be hijacked even when
    // `deadbeef` was learned across 3 Objects.
    let conflict_dir = temp.path().join("MysteryMod");
    std::fs::create_dir_all(&conflict_dir).unwrap();
    std::fs::write(
        conflict_dir.join("mod.ini"),
        "[TextureOverrideBody]\nhash = deadbeef\nhash = cafe1234\n",
    )
    .unwrap();

    let db = MasterDb::new(vec![
        make_entry("Hero Alpha", &["vanguard"], None),
        make_entry("Hero Beta", &["vanguard"], None),
        make_entry("Gamma Hero", &[], Some("cafe1234")),
        make_entry("Crimson Knight", &["lance"], None),
    ]);
    let conflict_candidate = ModCandidate {
        path: conflict_dir.clone(),
        raw_name: "MysteryMod".to_string(),
        display_name: "MysteryMod".to_string(),
        is_disabled: false,
    };
    let conflict_content = FolderContent {
        subfolder_names: vec![],
        files: vec![],
        ini_files: vec![conflict_dir.join("mod.ini")],
    };

    let mut cache_multi = SignalCache::new();
    cache_multi.set_learned_hashes(HashMap::from([(
        "deadbeef".to_string(),
        vec![
            "Hero Alpha".to_string(),
            "Hero Beta".to_string(),
            "Crimson Knight".to_string(),
        ],
    )]));
    let conflicted = match_folder_phased_cached(
        &conflict_candidate,
        &db,
        &conflict_content,
        &ini_filters,
        &ai_config,
        &mut cache_multi,
    );
    assert_eq!(conflicted.status, MatchStatus::AutoMatched);
    assert_eq!(
        conflicted.best.as_ref().map(|c| c.confidence),
        Some(Confidence::High)
    );
    assert_eq!(
        conflicted.best.as_ref().map(|c| c.name.as_str()),
        Some("Gamma Hero")
    );

    // 2. Without static MasterDb hit, shared token ties between Hero Alpha / Hero Beta
    // break in favor of the single-owner learned hash without exceeding the +2.5 cap.
    let tie_dir = temp.path().join("Hero");
    std::fs::create_dir_all(&tie_dir).unwrap();
    std::fs::write(
        tie_dir.join("mod.ini"),
        "[TextureOverrideBody]\nhash = deadbeef\n",
    )
    .unwrap();
    let db_no_static = MasterDb::new(vec![
        make_entry("Hero Alpha", &[], None),
        make_entry("Hero Beta", &[], None),
        make_entry("Crimson Knight", &["lance"], None),
        make_entry("Frost Mage", &["staff"], None),
    ]);
    let tie_candidate = ModCandidate {
        path: tie_dir.clone(),
        raw_name: "Hero".to_string(),
        display_name: "Hero".to_string(),
        is_disabled: false,
    };
    let tie_content = FolderContent {
        subfolder_names: vec![],
        files: vec![],
        ini_files: vec![tie_dir.join("mod.ini")],
    };
    let mut cache_learned = SignalCache::new();
    cache_learned.set_learned_hashes(HashMap::from([(
        "deadbeef".to_string(),
        vec!["Hero Alpha".to_string()],
    )]));
    let learned_result = match_folder_phased_cached(
        &tie_candidate,
        &db_no_static,
        &tie_content,
        &ini_filters,
        &ai_config,
        &mut cache_learned,
    );
    assert_ne!(learned_result.status, MatchStatus::NoMatch);
    let alpha_score = learned_result
        .candidates_all
        .iter()
        .find(|c| c.name == "Hero Alpha")
        .map(|c| c.score)
        .unwrap_or(0.0);
    let beta_score = learned_result
        .candidates_all
        .iter()
        .find(|c| c.name == "Hero Beta")
        .map(|c| c.score)
        .unwrap_or(0.0);
    assert!(alpha_score > beta_score);
    assert!(alpha_score - beta_score <= 2.51);
}
