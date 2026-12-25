//! Explorer selection resolution, identity revalidation, and page owner enrichment.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use crate::modules::catalog::api::domain::objects::ObjectRuntimeDescriptor;
use crate::modules::catalog::api::sqlite::object::get_runtime_descriptors_for_folder_path_keys;
use crate::modules::workspace::application::explorer::types::ModFolder;
use crate::modules::workspace::domain::workspace::{
    ResolvedWorkspaceExplorerSelection, WorkspaceExplorerSelection, WorkspaceExplorerSelectionInput,
};
use crate::shared::errors::AppError;
use crate::shared::path_key::{folder_path_key, key_and_ancestors};

use super::resolve_target_blocking;
use super::snapshot_cache::{get_listing_snapshot, validate_listing_snapshot, ListingSnapshot};
use super::sort_cursor::{physical_path_key, query_fingerprint, selection_limit_error};
use super::{ListingCandidate, MAX_RESOLVED_SELECTION_PATHS};

pub async fn resolve_workspace_explorer_selection(
    mods_path: String,
    input: WorkspaceExplorerSelectionInput,
) -> Result<ResolvedWorkspaceExplorerSelection, AppError> {
    let resolved =
        resolve_target_blocking(&mods_path, input.query.explorer_sub_path.as_deref()).await?;
    let snapshot = get_listing_snapshot(&input.listing_revision)?;
    let query_fingerprint = query_fingerprint(&input.query)?;
    validate_listing_snapshot(&snapshot, &resolved.target, &query_fingerprint)?;
    tokio::task::spawn_blocking(move || {
        resolve_workspace_explorer_selection_blocking(input, snapshot)
    })
    .await?
}

pub(super) async fn enrich_page_owners(
    pool: &sqlx::SqlitePool,
    game_id: &str,
    mods_path: &str,
    folders: &mut [ModFolder],
) -> Result<(), AppError> {
    let mut owner_keys = HashSet::new();
    for folder in folders.iter() {
        let key = folder_path_key(&folder.path, Some(mods_path));
        owner_keys.extend(key_and_ancestors(&key).map(str::to_string));
    }
    let owner_keys = owner_keys.into_iter().collect::<Vec<_>>();
    let owners = get_runtime_descriptors_for_folder_path_keys(pool, game_id, &owner_keys).await?;
    let owner_index = owners.into_iter().fold(
        HashMap::<String, ObjectRuntimeDescriptor>::new(),
        |mut index, owner| {
            index.entry(owner.folder_path_key.clone()).or_insert(owner);
            index
        },
    );

    for folder in folders {
        let mut key = folder_path_key(&folder.path, Some(mods_path));
        while !key.is_empty() {
            if let Some(owner) = owner_index.get(&key) {
                folder.owner_object_id = Some(owner.id.clone());
                folder.owner_object_folder_path = Some(owner.folder_path.clone());
                break;
            }
            let Some((parent, _)) = key.rsplit_once('/') else {
                break;
            };
            key.truncate(parent.len());
        }
    }
    Ok(())
}

pub(super) fn resolve_workspace_explorer_selection_blocking(
    input: WorkspaceExplorerSelectionInput,
    snapshot: Arc<ListingSnapshot>,
) -> Result<ResolvedWorkspaceExplorerSelection, AppError> {
    let mut selected = Vec::new();
    let mut expected_identities = Vec::new();

    match input.selection {
        WorkspaceExplorerSelection::Explicit { paths } => {
            if paths.len() > MAX_RESOLVED_SELECTION_PATHS {
                return Err(selection_limit_error());
            }
            let mut requested = paths
                .iter()
                .map(|path| physical_path_key(Path::new(path)))
                .collect::<HashSet<_>>();
            if requested.len() > MAX_RESOLVED_SELECTION_PATHS {
                return Err(selection_limit_error());
            }
            for candidate in &snapshot.candidates {
                if requested.remove(&candidate.sort_key.path_key) {
                    push_snapshot_candidate(candidate, &mut selected, &mut expected_identities)?;
                }
            }
            if !requested.is_empty() {
                return Err(AppError::Validation(
                    "Explorer selection contains paths outside the current query scope".to_string(),
                ));
            }
        }
        WorkspaceExplorerSelection::AllMatching { excluded_paths } => {
            if excluded_paths.len() > MAX_RESOLVED_SELECTION_PATHS {
                return Err(selection_limit_error());
            }
            let excluded = excluded_paths
                .iter()
                .map(|path| physical_path_key(Path::new(path)))
                .collect::<HashSet<_>>();
            for candidate in &snapshot.candidates {
                if excluded.contains(&candidate.sort_key.path_key) {
                    continue;
                }
                if selected.len() == MAX_RESOLVED_SELECTION_PATHS {
                    return Err(selection_limit_error());
                }
                push_snapshot_candidate(candidate, &mut selected, &mut expected_identities)?;
            }
        }
    }

    Ok(ResolvedWorkspaceExplorerSelection {
        paths: selected,
        expected_identities,
    })
}

fn push_snapshot_candidate(
    candidate: &ListingCandidate,
    selected: &mut Vec<String>,
    expected_identities: &mut Vec<(String, String)>,
) -> Result<(), AppError> {
    let path = candidate.path.to_string_lossy().into_owned();
    let identity = candidate
        .filesystem_identity
        .clone()
        .or_else(|| {
            crate::modules::reconciliation::api::disk_reconcile::disk_snapshot::filesystem_identity(
                &candidate.path,
            )
        })
        .ok_or(AppError::ExplorerSnapshotExpired)?;
    selected.push(path.clone());
    expected_identities.push((path, identity));
    Ok(())
}

/// Revalidate the exact directories shown by the listing snapshot. Callers
/// must hold the game's mutation lock so an ABA replacement cannot slip
/// between this check and mutation planning.
pub fn validate_workspace_explorer_selection_identities(
    expected_identities: &[(String, String)],
) -> Result<(), AppError> {
    use rayon::prelude::*;
    let unchanged = expected_identities.par_iter().all(|(path, expected)| {
        crate::modules::reconciliation::api::disk_reconcile::disk_snapshot::filesystem_identity(
            Path::new(path),
        )
        .as_deref()
            == Some(expected.as_str())
    });
    if unchanged {
        Ok(())
    } else {
        Err(AppError::ExplorerSnapshotExpired)
    }
}
