//! Regression tests for geometry-first KeyViewer sentinel selection.

use std::collections::{HashMap, HashSet};

use crate::modules::automation::application::keyviewer::matcher::{
    match_objects, KvObjectEntry, MatchConfidence, RuntimeSentinel, SentinelIdentity,
};
use crate::modules::matching::api::deep_matcher::models::types::{
    RuntimeResourceKind, RuntimeTarget, RuntimeTargetProvenance,
};

fn target(hash: &str, resource_kind: RuntimeResourceKind, slot: Option<&str>) -> RuntimeTarget {
    RuntimeTarget {
        variant: "Default".to_string(),
        component: None,
        resource_kind,
        hash: hash.to_string(),
        slot: slot.map(str::to_string),
        match_first_index: None,
        provenance: RuntimeTargetProvenance {
            source_repo: "fixture".to_string(),
            commit: "abc123".to_string(),
            path: "hash.json".to_string(),
        },
    }
}

fn entry(name: &str, runtime_targets: Vec<RuntimeTarget>) -> KvObjectEntry {
    let code_hashes = runtime_targets
        .iter()
        .map(|target| target.hash.to_ascii_lowercase())
        .collect();
    KvObjectEntry {
        name: name.to_string(),
        object_type: "Character".to_string(),
        code_hashes,
        skin_hashes: HashMap::new(),
        runtime_targets,
        tags: Vec::new(),
        thumbnail_path: None,
    }
}

fn active(entries: &[KvObjectEntry], hashes: &[&str]) -> HashSet<SentinelIdentity> {
    entries
        .iter()
        .flat_map(|entry| &entry.runtime_targets)
        .filter(|target| hashes.contains(&target.hash.as_str()))
        .filter_map(RuntimeSentinel::from_catalog)
        .map(|target| SentinelIdentity::from(&target))
        .collect()
}

#[test]
fn arlecchino_prefers_position_over_ib_and_face_texture_regardless_of_order() {
    let entries = vec![entry(
        "Arlecchino",
        vec![
            target("a44625da", RuntimeResourceKind::Texture, Some("ps-t0")),
            target("e811d2a1", RuntimeResourceKind::IndexBuffer, Some("ib")),
            target("6895f405", RuntimeResourceKind::PositionVb, Some("vb0")),
        ],
    )];

    let results = match_objects(
        &entries,
        &active(&entries, &["a44625da", "e811d2a1", "6895f405"]),
    );

    assert_eq!(results.len(), 1);
    assert_eq!(results[0].sentinels.len(), 1);
    assert_eq!(results[0].sentinels[0].hash, "6895f405");
    assert_eq!(
        results[0].sentinels[0].resource_kind,
        RuntimeResourceKind::PositionVb
    );
}

#[test]
fn boss_keeps_all_position_targets_as_one_or_group() {
    let entries = vec![entry(
        "Arlecchino Boss",
        vec![
            target("55c132a8", RuntimeResourceKind::PositionVb, Some("vb0")),
            target("725e36bd", RuntimeResourceKind::PositionVb, Some("vb0")),
            target("e811d2a1", RuntimeResourceKind::IndexBuffer, Some("ib")),
        ],
    )];

    let results = match_objects(
        &entries,
        &active(&entries, &["55c132a8", "725e36bd", "e811d2a1"]),
    );

    assert_eq!(results.len(), 1);
    assert_eq!(
        results[0]
            .sentinels
            .iter()
            .map(|sentinel| sentinel.hash.as_str())
            .collect::<Vec<_>>(),
        vec!["55c132a8", "725e36bd"]
    );
}

#[test]
fn face_only_mod_uses_texture_when_no_geometry_hash_is_present() {
    let entries = vec![entry(
        "Arlecchino",
        vec![
            target("6895f405", RuntimeResourceKind::PositionVb, Some("vb0")),
            target("a44625da", RuntimeResourceKind::Texture, Some("ps-t0")),
        ],
    )];

    let results = match_objects(&entries, &active(&entries, &["a44625da"]));

    assert_eq!(results.len(), 1);
    assert_eq!(results[0].sentinels[0].hash, "a44625da");
    assert_eq!(
        results[0].sentinels[0].resource_kind,
        RuntimeResourceKind::Texture
    );
}

#[test]
fn index_buffer_without_draw_context_is_not_a_runtime_sentinel() {
    let entries = vec![entry(
        "Index Only",
        vec![target(
            "e811d2a1",
            RuntimeResourceKind::IndexBuffer,
            Some("ib"),
        )],
    )];

    let results = match_objects(&entries, &active(&entries, &["e811d2a1"]));

    assert!(results.is_empty());
}

#[test]
fn shared_geometry_hash_does_not_choose_an_arbitrary_character_panel() {
    let entries = vec![
        entry(
            "Character A",
            vec![target(
                "abcdef12",
                RuntimeResourceKind::PositionVb,
                Some("vb0"),
            )],
        ),
        entry(
            "Character B",
            vec![target(
                "abcdef12",
                RuntimeResourceKind::PositionVb,
                Some("vb0"),
            )],
        ),
    ];

    let results = match_objects(&entries, &active(&entries, &["abcdef12"]));

    assert!(results.is_empty());
}

#[test]
fn shader_targets_are_never_selected_for_keyviewer() {
    let entries = vec![entry(
        "Shader Only",
        vec![target(
            "12345678abcdef00",
            RuntimeResourceKind::Shader,
            None,
        )],
    )];

    let results = match_objects(&entries, &active(&entries, &["12345678abcdef00"]));

    assert!(results.is_empty());
}

#[test]
fn matching_requires_the_observed_resource_kind_and_slot() {
    use crate::modules::automation::application::keyviewer::harvester::HarvestedTarget;

    let entries = vec![entry(
        "Character",
        vec![target(
            "abcdef12",
            RuntimeResourceKind::Texture,
            Some("ps-t0"),
        )],
    )];
    for (kind, slot, expected_count) in [
        (RuntimeResourceKind::Texture, "ps-t1", 0),
        (RuntimeResourceKind::PositionVb, "vb0", 0),
        (RuntimeResourceKind::Texture, "PS-T0", 1),
    ] {
        let observed = HarvestedTarget {
            hash: "ABCDEF12".to_string(),
            resource_kind: kind,
            callback_slot: slot.to_string(),
            match_first_index: None,
            section_name: "TextureOverrideFixture".to_string(),
            file_path: "fixture.ini".into(),
        };
        let results = match_objects(
            &entries,
            &HashSet::from([SentinelIdentity::from(&observed)]),
        );
        assert_eq!(results.len(), expected_count);
    }
}

#[test]
fn position_vb_match_outranks_multiple_texture_only_matches() {
    let entries = vec![
        entry(
            "TexOnly",
            vec![
                target("22222222", RuntimeResourceKind::Texture, Some("ps-t0")),
                target("33333333", RuntimeResourceKind::Texture, Some("ps-t0")),
                target("44444444", RuntimeResourceKind::Texture, Some("ps-t0")),
            ],
        ),
        entry(
            "GeomVerified",
            vec![target(
                "11111111",
                RuntimeResourceKind::PositionVb,
                Some("vb0"),
            )],
        ),
    ];
    let active_targets = active(&entries, &["11111111", "22222222", "33333333", "44444444"]);
    let results = match_objects(&entries, &active_targets);
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].object_name, "GeomVerified");
    assert_eq!(results[0].confidence, MatchConfidence::Excellent);
    assert!(results[0].score > results[1].score);
}
