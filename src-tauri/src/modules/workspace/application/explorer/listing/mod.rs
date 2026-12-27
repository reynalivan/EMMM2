mod builder;
mod owners;
mod paged;
mod target;

#[cfg(test)]
mod legacy;

// Named rather than globbed so the module's public surface stays legible:
// everything else in `listing` is internal to the pass, or test-only.
pub use crate::shared::folder_policy::find_disabled_ancestor;
pub use builder::build_mod_folder_from_path;
pub use owners::enrich_mod_folder_for_game;
pub use paged::{
    invalidate_listing_snapshots_for_changed_roots, invalidate_listing_snapshots_for_root,
    list_workspace_explorer_page, load_workspace_explorer_context,
    resolve_workspace_explorer_selection, validate_workspace_explorer_selection_identities,
};

#[cfg(test)]
pub use legacy::{
    build_mod_folder_from_fs_entry, list_mod_folders_for_game, list_mod_folders_for_game_shallow,
    list_mod_folders_for_game_shallow_with_enrichment, list_mod_folders_for_game_with_enrichment,
    list_mod_folders_inner, list_mod_folders_inner_shallow, load_listing_enrichment,
    scan_fs_folders, scan_fs_folders_shallow,
};

#[cfg(test)]
#[path = "../tests/listing_tests.rs"]
mod tests;
