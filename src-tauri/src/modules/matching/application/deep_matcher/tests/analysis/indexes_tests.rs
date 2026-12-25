use std::collections::HashSet;

use crate::modules::workspace::api::domain::normalizer;

use super::*;
use crate::modules::matching::application::deep_matcher::CustomSkin;

fn db_entries() -> Vec<DbEntry> {
    vec![
        DbEntry {
            name: "Raiden Shogun".to_string(),
            aliases: vec!["Ei".to_string(), "Electro".to_string()],
            object_type: "Character".to_string(),
            entry_kind: Default::default(),
            custom_skins: vec![],
            thumbnail_path: None,
            metadata: None,
            hash_db: std::collections::HashMap::from([(
                "Default".to_string(),
                vec!["D94C8962".to_string(), "0x00000000d94c8962".to_string()],
            )]),
            runtime_targets: vec![],
        },
        DbEntry {
            name: "Albedo".to_string(),
            aliases: vec!["Kreideprinz".to_string()],
            object_type: "Character".to_string(),
            entry_kind: Default::default(),
            custom_skins: vec![CustomSkin {
                name: "Default".to_string(),
                aliases: vec![],
                thumbnail_skin_path: None,
                rarity: None,
            }],
            thumbnail_path: None,
            metadata: None,
            hash_db: std::collections::HashMap::from([(
                "Default".to_string(),
                vec!["d94c8962".to_string(), "0xC77E380B".to_string()],
            )]),
            runtime_targets: vec![],
        },
        DbEntry {
            name: "NoHash".to_string(),
            aliases: vec!["Support".to_string()],
            object_type: "Other".to_string(),
            entry_kind: Default::default(),
            custom_skins: vec![],
            thumbnail_path: None,
            metadata: None,
            hash_db: std::collections::HashMap::from([(
                "Default".to_string(),
                vec!["invalid".to_string(), "123".to_string()],
            )]),
            runtime_targets: vec![],
        },
    ]
}

fn keywords(entries: &[DbEntry]) -> Vec<(usize, HashSet<String>)> {
    entries
        .iter()
        .enumerate()
        .map(|(idx, entry)| {
            let mut tokens = normalizer::preprocess_text(&entry.name);
            for tag in &entry.aliases {
                tokens.extend(normalizer::preprocess_text(tag));
            }
            (idx, tokens)
        })
        .collect()
}

// Covers: TC-2.2-05 (index build determinism)
#[test]
fn test_index_build_is_deterministic() {
    let entries = db_entries();
    let keyword_sets = keywords(&entries);

    let first = MatcherIndexes::build(&entries, &keyword_sets);
    let second = MatcherIndexes::build(&entries, &keyword_sets);

    assert_eq!(first, second);
    assert_eq!(first.hash_index.get("d94c8962"), Some(&vec![0, 1]));
    assert_eq!(first.hash_df.get("d94c8962"), Some(&2));
    assert_eq!(first.hash_index.get("c77e380b"), Some(&vec![1]));
    assert!(!first.hash_index.contains_key("invalid"));
}

// Covers: TC-2.2-06 (empty index safety)
#[test]
fn test_index_build_empty_db_safe() {
    let indexes = MatcherIndexes::build(&[], &[]);

    assert!(indexes.token_index.is_empty());
    assert!(indexes.hash_index.is_empty());
    assert!(indexes.token_df.is_empty());
    assert!(indexes.hash_df.is_empty());
    assert!(indexes.token_idf("anything", 0).is_finite());
    assert!(indexes.hash_idf("deadbeef", 0).is_finite());
}

#[test]
fn mmr_malformed_unicode_hashes_are_ignored_without_panicking() {
    for invalid in ["1234567é1234567", "😺😺😺😺", "1234567890abcdeg"] {
        assert_eq!(normalize_hash(invalid), None);
    }
    assert_eq!(
        normalize_hash(" 0x12345678ABCDEF90 "),
        Some("abcdef90".to_string())
    );
    assert_eq!(normalize_hash("ABCDEF90"), Some("abcdef90".to_string()));
}

#[test]
fn test_runtime_targets_index_resources_and_skip_shaders() {
    use crate::modules::matching::application::deep_matcher::models::types::{
        RuntimeResourceKind, RuntimeTarget, RuntimeTargetProvenance,
    };

    let provenance = RuntimeTargetProvenance {
        source_repo: "test-repo".to_string(),
        commit: "abc123".to_string(),
        path: "characters/test.json".to_string(),
    };
    let entries = vec![DbEntry {
        name: "RuntimeHero".to_string(),
        aliases: vec![],
        object_type: "Character".to_string(),
        entry_kind: Default::default(),
        custom_skins: vec![],
        thumbnail_path: None,
        metadata: None,
        hash_db: std::collections::HashMap::new(),
        runtime_targets: vec![
            RuntimeTarget {
                variant: "Default".to_string(),
                component: None,
                resource_kind: RuntimeResourceKind::PositionVb,
                hash: "11223344".to_string(),
                slot: None,
                match_first_index: None,
                provenance: provenance.clone(),
            },
            RuntimeTarget {
                variant: "Default".to_string(),
                component: None,
                resource_kind: RuntimeResourceKind::Shader,
                hash: "0011223344556677".to_string(),
                slot: None,
                match_first_index: None,
                provenance,
            },
        ],
    }];

    let indexes = MatcherIndexes::build(&entries, &[]);
    assert_eq!(indexes.hash_index.get("11223344"), Some(&vec![0]));
    assert!(!indexes.hash_index.contains_key("44556677"));
}
