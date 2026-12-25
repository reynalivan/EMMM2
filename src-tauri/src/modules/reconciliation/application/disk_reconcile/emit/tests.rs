use super::*;

#[test]
fn conflict_scope_blocks_only_its_candidate_and_descendants() {
    let scope = "E:/Mods/Alice";
    assert!(path_is_within_conflict_scope("E:/Mods/Alice/Blue", scope));
    assert!(path_is_within_conflict_scope("e:\\mods\\alice", scope));
    assert!(!path_is_within_conflict_scope("E:/Mods/Bob/Blue", scope));
}

#[test]
fn conflict_scope_blocks_parent_mutations_that_cover_a_candidate() {
    assert!(path_is_within_conflict_scope(
        "E:/Mods/Alice",
        "E:/Mods/Alice/Variants/Blue"
    ));
}

#[test]
fn conflict_scope_treats_windows_verbatim_and_regular_paths_as_equal() {
    assert!(path_is_within_conflict_scope(
        r"\\?\C:\Mods\Alice\Blue",
        r"C:\Mods\Alice\Blue"
    ));
}

#[test]
fn conflict_scope_classifies_mixed_mutation_targets_independently() {
    use crate::modules::reconciliation::application::disk_reconcile::types::{
        FolderNameConflictCandidate, FolderNameConflictGroup,
    };

    let conflicts = vec![FolderNameConflictGroup {
        group_id: "alice-blue".to_string(),
        identity: "alice/blue".to_string(),
        display_name: "Blue".to_string(),
        candidates: vec![FolderNameConflictCandidate {
            path: "E:/Mods/Alice/DISABLED Blue".to_string(),
            folder_name: "DISABLED Blue".to_string(),
            base_name: "Blue".to_string(),
            is_enabled: false,
        }],
    }];
    let conflicted = vec!["E:/Mods/Alice/DISABLED Blue".to_string()];
    let safe = vec!["E:/Mods/Bob/DISABLED Red".to_string()];

    assert!(conflicts_intersect_paths(&conflicts, &conflicted));
    assert!(!conflicts_intersect_paths(&conflicts, &safe));
}
