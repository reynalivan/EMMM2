use std::path::PathBuf;

use tempfile::TempDir;

use crate::modules::workspace::api::scanner::core::walker::{scan_folder_content, ModCandidate};

use crate::modules::matching::application::deep_matcher::analysis::ai_rerank::AiRerankConfig;
use crate::modules::matching::application::deep_matcher::analysis::content::IniTokenizationConfig;
use crate::modules::matching::application::deep_matcher::analysis::content::FULL_MAX_INI_FILES;

use super::match_folder_full;
use crate::modules::matching::application::deep_matcher::state::master_db::MasterDb;
use crate::modules::matching::application::deep_matcher::{
    CustomSkin, DbEntry, MatchStatus, Reason,
};

fn candidate_for(path: PathBuf, display_name: &str) -> ModCandidate {
    ModCandidate {
        path,
        raw_name: display_name.to_string(),
        display_name: display_name.to_string(),
        is_disabled: false,
    }
}

// Covers: TC-2.2-Task12-01
#[test]
fn test_full_alias_recheck_rescues_match_after_deep_ini_collection() {
    let temp = TempDir::new().expect("temp dir");
    let folder = temp.path().join("target_mystery_mod_pack");
    std::fs::create_dir_all(&folder).expect("create folder");
    std::fs::write(
        folder.join("mod.ini"),
        "[TextureOverrideX]\nfilename = Textures/radiantshadow/body_diffuse.dds\n",
    )
    .expect("write ini");

    let content = scan_folder_content(&folder, 3);
    let candidate = candidate_for(folder.clone(), "Mystery Pack");
    let db = MasterDb::new(vec![
        DbEntry {
            name: "Target Hero".to_string(),
            aliases: vec![],
            object_type: "Character".to_string(),
            entry_kind: Default::default(),
            custom_skins: vec![CustomSkin {
                name: "Radiant Shadow".to_string(),
                aliases: vec!["radiantshadow".to_string()],
                thumbnail_skin_path: None,
                rarity: None,
            }],
            thumbnail_path: None,
            metadata: None,
            hash_db: std::collections::HashMap::new(),
            runtime_targets: vec![],
        },
        DbEntry {
            name: "Control Hero".to_string(),
            aliases: vec![],
            object_type: "Character".to_string(),
            entry_kind: Default::default(),
            custom_skins: vec![],
            thumbnail_path: None,
            metadata: None,
            hash_db: std::collections::HashMap::new(),
            runtime_targets: vec![],
        },
    ]);

    let result = match_folder_full(
        &candidate,
        &db,
        &content,
        &IniTokenizationConfig::default().prepare(),
        &AiRerankConfig::default(),
        &Default::default(),
    );

    assert_eq!(result.status, MatchStatus::AutoMatched);
    let best = result.best.expect("best candidate");
    assert_eq!(best.name, "Target Hero");
    assert!(best
        .reasons
        .iter()
        .any(|reason| matches!(reason, Reason::AliasStrict { .. })));
}

// Covers: TC-2.2-Task12-02
#[test]
fn test_full_budget_overflow_keeps_partial_signals_and_continues_matching() {
    let temp = TempDir::new().expect("temp dir");
    let folder = temp.path().join("full_budget_pipeline_mod");
    std::fs::create_dir_all(&folder).expect("create folder");

    let payload = "x".repeat(220 * 1024);
    for idx in 1..=12 {
        let ini = format!(
            "[TextureOverrideBudget{idx}]\nfilename = Characters/arlecchino/body_diffuse.dds\n;{payload}\n"
        );
        std::fs::write(folder.join(format!("{idx:02}.ini")), ini).expect("write ini");
    }
    std::fs::write(folder.join("arlecchino_mesh.buf"), "dummy").expect("write mesh");

    let content = scan_folder_content(&folder, 3);
    let candidate = candidate_for(folder.clone(), "Budget Stress Folder");
    let db = MasterDb::new(vec![DbEntry {
        name: "Arlecchino".to_string(),
        aliases: vec![],
        object_type: "Character".to_string(),
        entry_kind: Default::default(),
        custom_skins: vec![],
        thumbnail_path: None,
        metadata: None,
        hash_db: std::collections::HashMap::new(),
        runtime_targets: vec![],
    }]);

    let result = match_folder_full(
        &candidate,
        &db,
        &content,
        &IniTokenizationConfig::default().prepare(),
        &AiRerankConfig::default(),
        &Default::default(),
    );

    assert!(matches!(
        result.status,
        MatchStatus::AutoMatched | MatchStatus::NeedsReview | MatchStatus::NoMatch
    ));
    assert!(result.evidence.scanned_ini_files < FULL_MAX_INI_FILES);
    assert_eq!(result.evidence.scanned_ini_files, 5);
    assert!(result.evidence.scanned_name_items > 0);
}

// Covers: TC-2.2-Task15-05
#[test]
fn test_full_pipeline_rejects_fuzzy_below_floor() {
    let temp = TempDir::new().expect("temp dir");
    let folder = temp.path().join("albato");
    std::fs::create_dir_all(&folder).expect("create folder");

    let content = scan_folder_content(&folder, 3);
    let candidate = candidate_for(folder.clone(), "Albato");
    let db = MasterDb::new(vec![DbEntry {
        name: "Albedo".to_string(),
        aliases: vec![],
        object_type: "Character".to_string(),
        entry_kind: Default::default(),
        custom_skins: vec![],
        thumbnail_path: None,
        metadata: None,
        hash_db: std::collections::HashMap::new(),
        runtime_targets: vec![],
    }]);

    let result = match_folder_full(
        &candidate,
        &db,
        &content,
        &IniTokenizationConfig::default().prepare(),
        &AiRerankConfig::default(),
        &Default::default(),
    );

    assert_eq!(result.status, MatchStatus::NoMatch);
    assert!(result.best.is_none());
    assert!(result.candidates_topk.is_empty());
}

#[test]
fn test_full_pipeline_fuzzy_rescue_never_auto_matches() {
    let temp = TempDir::new().expect("temp dir");
    let folder = temp.path().join("arlechino");
    std::fs::create_dir_all(&folder).expect("create folder");

    let content = scan_folder_content(&folder, 3);
    let candidate = candidate_for(folder, "Arlechino");
    let db = MasterDb::new(vec![DbEntry {
        name: "Arlecchino".to_string(),
        aliases: vec![],
        object_type: "Character".to_string(),
        entry_kind: Default::default(),
        custom_skins: vec![],
        thumbnail_path: None,
        metadata: None,
        hash_db: std::collections::HashMap::new(),
        runtime_targets: vec![],
    }]);

    let result = match_folder_full(
        &candidate,
        &db,
        &content,
        &IniTokenizationConfig::default().prepare(),
        &AiRerankConfig::default(),
        &Default::default(),
    );

    assert_eq!(result.status, MatchStatus::NeedsReview);
    let best = result.best.expect("fuzzy candidate");
    assert_eq!(best.name, "Arlecchino");
    assert_eq!(
        best.confidence,
        crate::modules::matching::application::deep_matcher::Confidence::Low
    );
    assert!(best
        .reasons
        .iter()
        .any(|reason| matches!(reason, Reason::FuzzyName { .. })));
}

#[test]
fn test_full_pipeline_noisy_folder_tokens_resist_weight_dilution() {
    let temp = TempDir::new().expect("temp dir");
    let display = "[Remix] Edition Pack Extra Deluxe Special Edition - Kamisato Ayaka";
    let folder = temp.path().join(display);
    std::fs::create_dir_all(&folder).expect("create folder");
    std::fs::write(
        folder.join("mod.ini"),
        "[TextureOverrideMod]\nhash = deadbeef\n[TextureOverrideModB]\nhash = cafe1234\nrun = 1\n",
    )
    .expect("write ini");

    let content = scan_folder_content(&folder, 3);
    let candidate = candidate_for(folder, display);
    let entry = |name: &str, shared_hashes: bool| DbEntry {
        name: name.to_string(),
        aliases: vec![],
        object_type: "Character".to_string(),
        entry_kind: Default::default(),
        custom_skins: vec![],
        thumbnail_path: None,
        metadata: None,
        hash_db: if shared_hashes {
            std::collections::HashMap::from([(
                "Default".to_string(),
                vec!["deadbeef".to_string(), "cafe1234".to_string()],
            )])
        } else {
            std::collections::HashMap::new()
        },
        runtime_targets: vec![],
    };
    let db = MasterDb::new(vec![
        entry("Kamisato Ayaka", true),
        entry("Raiden Shogun", true),
        entry("Nahida", false),
        entry("Zhongli", false),
    ]);

    let result = match_folder_full(
        &candidate,
        &db,
        &content,
        &IniTokenizationConfig::default().prepare(),
        &AiRerankConfig::default(),
        &Default::default(),
    );

    let best = result.best.expect("best candidate");
    assert_eq!(best.name, "Kamisato Ayaka");
    let overlap_ratio = best
        .reasons
        .iter()
        .find_map(|reason| match reason {
            Reason::TokenOverlap { ratio } => Some(*ratio),
            _ => None,
        })
        .expect("token overlap reason");
    assert!(
        overlap_ratio > 0.35,
        "expected capped denominator to keep ratio above 0.35, got {overlap_ratio}"
    );
}

#[test]
fn test_gb_preflight_rescues_vaguely_named_folder_into_review() {
    let temp = TempDir::new().expect("temp dir");
    let folder = temp.path().join("Summer_Pack_v2");
    std::fs::create_dir_all(&folder).expect("create folder");
    std::fs::write(
        folder.join("mod.ini"),
        "[TextureOverrideBody]\nhash = dead0000\n",
    )
    .expect("write ini");

    let content = scan_folder_content(&folder, 3);
    let candidate = candidate_for(folder.clone(), "Summer Pack v2");
    let db = MasterDb::new(vec![
        DbEntry {
            name: "Clorinde".to_string(),
            aliases: vec![],
            object_type: "Character".to_string(),
            entry_kind: Default::default(),
            custom_skins: vec![],
            thumbnail_path: None,
            metadata: None,
            hash_db: std::collections::HashMap::new(),
            runtime_targets: vec![],
        },
        DbEntry {
            name: "Ayaka".to_string(),
            aliases: vec![],
            object_type: "Character".to_string(),
            entry_kind: Default::default(),
            custom_skins: vec![],
            thumbnail_path: None,
            metadata: None,
            hash_db: std::collections::HashMap::new(),
            runtime_targets: vec![],
        },
    ]);
    let gb_preflight = crate::modules::matching::application::deep_matcher::analysis::gamebanana::GameBananaResult {
        mod_name: Some("Summer Clorinde Outfit [NSFW]".to_string()),
        root_category: Some("Skins".to_string()),
        file_stems: vec!["clorinde_summer".to_string()],
        description_keywords: vec![],
    };
    let mut cache =
        crate::modules::matching::application::deep_matcher::state::signal_cache::SignalCache::new(
        );
    let result = super::match_folder_full_cached_with_gb(
        &candidate,
        &db,
        &content,
        &IniTokenizationConfig::default().prepare(),
        &AiRerankConfig::default(),
        &Default::default(),
        Some(&gb_preflight),
        &mut cache,
    );

    assert_eq!(result.status, MatchStatus::NeedsReview);
    assert_eq!(
        result.best.as_ref().map(|item| item.name.as_str()),
        Some("Clorinde")
    );
}
