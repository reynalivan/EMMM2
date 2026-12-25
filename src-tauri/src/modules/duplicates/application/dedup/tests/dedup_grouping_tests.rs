use super::{build_groups, ScoredPair};
use crate::modules::duplicates::application::dedup::snapshot::{FileEntry, ModSnapshot};
use crate::modules::duplicates::domain::dup_scan::DupScanSignal;
use crate::modules::workspace::api::scanner::core::walker::ModCandidate;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;

fn snapshot(name: &str) -> ModSnapshot {
    let path = PathBuf::from(name);
    let file = FileEntry {
        rel_path: "body.dds".to_string(),
        abs_path: path.join("body.dds"),
        size_bytes: 10,
        modified_ns: 0,
        extension: "dds".to_string(),
    };

    ModSnapshot {
        candidate: ModCandidate {
            path,
            raw_name: name.to_string(),
            display_name: name.to_string(),
            is_disabled: false,
        },
        files: vec![file],
        total_size_bytes: 10,
        ini_headers: BTreeSet::new(),
        keybindings: BTreeSet::new(),
        target_hashes: BTreeSet::new(),
        extensions: HashMap::from([("dds".to_string(), 1)]),
        file_set: BTreeSet::from(["body.dds".to_string()]),
        normalized_name: name.to_ascii_lowercase(),
        version_stripped_name: name.to_ascii_lowercase(),
    }
}

fn inexact_pair(left: usize, right: usize) -> ScoredPair {
    (
        left,
        right,
        85,
        vec![DupScanSignal {
            key: "similarity".to_string(),
            detail: "similar but not identical".to_string(),
            score: 85,
        }],
        "High name + structure similarity".to_string(),
    )
}

#[test]
fn inexact_similarity_edges_do_not_form_transitive_groups() {
    let snapshots = [snapshot("A"), snapshot("B"), snapshot("C")];
    let pairs = [inexact_pair(0, 1), inexact_pair(1, 2)];

    let groups = build_groups(&snapshots, &pairs, &HashMap::new(), &HashSet::new());

    assert_eq!(groups.len(), 2);
    assert!(groups.iter().all(|group| group.members.len() == 2));
    assert!(groups.iter().all(|group| {
        let paths: Vec<_> = group
            .members
            .iter()
            .map(|member| member.folder_path.as_str())
            .collect();
        paths == ["A", "B"] || paths == ["B", "C"]
    }));
}

#[test]
fn enabled_and_disabled_locations_keep_distinct_member_metadata() {
    let snapshots = [snapshot("A"), snapshot("DISABLED A"), snapshot("C")];
    let pairs = [inexact_pair(0, 2), inexact_pair(1, 2)];
    let path_to_mod_id = HashMap::from([
        (
            crate::shared::path_key::exact_location_key_for_path(&snapshots[0].candidate.path),
            ("enabled-a".to_string(), true),
        ),
        (
            crate::shared::path_key::exact_location_key_for_path(&snapshots[1].candidate.path),
            ("disabled-a".to_string(), false),
        ),
        (
            crate::shared::path_key::exact_location_key_for_path(&snapshots[2].candidate.path),
            ("mod-c".to_string(), true),
        ),
    ]);

    let groups = build_groups(&snapshots, &pairs, &path_to_mod_id, &HashSet::new());

    assert_eq!(groups.len(), 2);
    assert!(!groups[0].is_unsafe);
    assert_eq!(groups[0].members[0].mod_id.as_deref(), Some("enabled-a"));
    assert!(groups[0].members[0].is_safe);
    assert!(groups[1].is_unsafe);
    assert_eq!(groups[1].members[0].mod_id.as_deref(), Some("disabled-a"));
    assert!(!groups[1].members[0].is_safe);
}
