use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::sync::{Arc, OnceLock};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

use crate::modules::catalog::api::sqlite::object::get_runtime_descriptors_for_folder_path_keys;
use crate::modules::workspace::application::explorer::types::ModFolder;
use crate::modules::workspace::application::workspace_read_model::explorer_mapper::map_workspace_node;
use crate::modules::workspace::domain::normalizer::{is_disabled_folder, normalize_display_name};
use crate::modules::workspace::domain::workspace::{
    WorkspaceExplorerPage, WorkspaceExplorerPageInput, WorkspaceExplorerQuery,
    WorkspaceExplorerSafetyFilter, WorkspaceExplorerSortField,
};
use crate::shared::errors::AppError;
use crate::shared::path_key::{
    canonical_name_key, folder_path_key, key_and_ancestors, names_equal_by_key,
    path_file_name_lossy,
};

use super::builder::build_mod_folder_from_path_with_identity;
use super::target::{resolve_listing_target, ResolvedListingTarget};
use crate::shared::folder_policy::find_disabled_ancestor;

mod selection;
mod snapshot_cache;
#[cfg(test)]
use crate::modules::workspace::domain::workspace::{
    WorkspaceExplorerSelection, WorkspaceExplorerSelectionInput,
};
use selection::enrich_page_owners;
#[cfg(test)]
use selection::resolve_workspace_explorer_selection_blocking;
pub use selection::{
    resolve_workspace_explorer_selection, validate_workspace_explorer_selection_identities,
};
#[cfg(test)]
use snapshot_cache::MAX_CACHED_LISTING_CANDIDATES;
use snapshot_cache::{
    ensure_listing_snapshot_capacity, estimate_listing_candidates_bytes, get_listing_snapshot,
    register_listing_build, store_listing_snapshot, validate_listing_snapshot, ListingSnapshot,
};
pub use snapshot_cache::{
    invalidate_listing_snapshots_for_changed_roots, invalidate_listing_snapshots_for_root,
};

pub const DEFAULT_EXPLORER_PAGE_SIZE: u32 = 100;
pub const MAX_EXPLORER_PAGE_SIZE: u32 = 200;
pub(super) const CURSOR_VERSION: u8 = 3;
pub(super) const MAX_RESOLVED_SELECTION_PATHS: usize = 10_000;

static LISTING_BUILD_PERMITS: OnceLock<tokio::sync::Semaphore> = OnceLock::new();

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct CandidateSortKey {
    is_enabled: bool,
    is_favorite: bool,
    is_container: bool,
    name_key: String,
    modified_at: u64,
    size_bytes: u64,
    path_key: String,
}

#[derive(Debug, Clone)]
pub(super) struct ListingCandidate {
    path: PathBuf,
    filesystem_identity: Option<String>,
    sort_key: CandidateSortKey,
    state: ChildListingState,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct ExplorerCursor {
    version: u8,
    query_fingerprint: String,
    snapshot_id: String,
    offset: usize,
}

#[derive(Debug, Clone, Default)]
struct ChildListingState {
    is_terminal: bool,
    is_favorite: bool,
    exact_is_safe: bool,
    exact_is_classified: bool,
    contains_safe: bool,
    contains_unsafe: bool,
    size_bytes: u64,
    target_skin: Option<String>,
    target_skin_source: Option<String>,
}

#[derive(Debug, Clone, Default)]
struct PagedListingIndex {
    children: HashMap<String, ChildListingState>,
}

impl PagedListingIndex {
    fn state(&self, folder_key: &str) -> ChildListingState {
        self.children.get(folder_key).cloned().unwrap_or_default()
    }

    #[cfg(test)]
    fn from_states(states: Vec<(String, bool, bool, bool)>) -> Self {
        Self {
            children: states
                .into_iter()
                .map(|(key, is_favorite, contains_safe, contains_unsafe)| {
                    (
                        key,
                        ChildListingState {
                            is_terminal: true,
                            is_favorite,
                            exact_is_safe: contains_safe && !contains_unsafe,
                            exact_is_classified: contains_safe || contains_unsafe,
                            contains_safe,
                            contains_unsafe,
                            size_bytes: 0,
                            target_skin: None,
                            target_skin_source: None,
                        },
                    )
                })
                .collect(),
        }
    }
}

#[derive(sqlx::FromRow)]
struct ChildListingRow {
    child_key: String,
    is_terminal: i64,
    is_favorite: i64,
    exact_is_safe: i64,
    exact_is_classified: i64,
    contains_safe: i64,
    contains_unsafe: i64,
    size_bytes: i64,
    target_skin: Option<String>,
    target_skin_source: Option<String>,
}

struct PageBuild {
    folders: Vec<ModFolder>,
    next_cursor: Option<String>,
    total_matching: u64,
    query_fingerprint: String,
    listing_revision: String,
    ancestor_disabled_by: Option<String>,
}

impl PageBuild {
    fn into_page(self) -> WorkspaceExplorerPage {
        WorkspaceExplorerPage {
            items: self
                .folders
                .into_iter()
                .map(|folder| map_workspace_node(folder, self.ancestor_disabled_by.as_deref()))
                .collect(),
            next_cursor: self.next_cursor,
            total_matching: self.total_matching,
            query_fingerprint: self.query_fingerprint,
            listing_revision: self.listing_revision,
        }
    }
}

pub async fn list_workspace_explorer_page(
    pool: &sqlx::SqlitePool,
    mods_path: String,
    input: WorkspaceExplorerPageInput,
) -> Result<WorkspaceExplorerPage, AppError> {
    let started_at = std::time::Instant::now();
    let resolved =
        resolve_target_blocking(&mods_path, input.query.explorer_sub_path.as_deref()).await?;
    let query_fingerprint = query_fingerprint(&input.query)?;
    let cursor = input
        .cursor
        .as_deref()
        .map(|value| decode_cursor(value, &query_fingerprint))
        .transpose()?;
    let snapshot_hit = cursor.is_some();
    let mut index_ms = 0_u128;
    let game_id = input.query.game_id.clone();
    let build_mods_path = mods_path.clone();
    let mut page = if let Some(cursor) = cursor {
        tokio::task::spawn_blocking(move || {
            build_cached_workspace_explorer_page(build_mods_path, input, resolved, cursor)
        })
        .await??
    } else {
        let current_key = folder_path_key(&resolved.target.to_string_lossy(), Some(&mods_path));
        let build_scope = physical_path_key(&resolved.target);
        let build_lease = register_listing_build(&build_scope)?;
        let index_started_at = std::time::Instant::now();
        let index = load_paged_listing_index(pool, &input.query.game_id, &current_key).await?;
        index_ms = index_started_at.elapsed().as_millis();
        ensure_build_token_active(Some(&build_lease.token))?;
        let _build_permit = LISTING_BUILD_PERMITS
            .get_or_init(|| tokio::sync::Semaphore::new(2))
            .acquire()
            .await
            .map_err(|_| AppError::Internal("Explorer listing worker pool closed".to_string()))?;
        let worker_token = Arc::clone(&build_lease.token);
        let build_result = tokio::task::spawn_blocking(move || {
            build_first_workspace_explorer_page(
                build_mods_path,
                input,
                resolved,
                index,
                query_fingerprint,
                Some(worker_token),
            )
        })
        .await;
        build_result??
    };
    log::debug!(
        "workspace explorer page game_id={} snapshot_hit={} index_ms={} returned={} total_matching={} total_ms={}",
        game_id,
        snapshot_hit,
        index_ms,
        page.folders.len(),
        page.total_matching,
        started_at.elapsed().as_millis(),
    );
    enrich_page_owners(pool, &game_id, &mods_path, &mut page.folders).await?;
    Ok(page.into_page())
}

/// Lightweight navigation context for the structure read model. Explorer
/// children are delivered exclusively by the paged endpoint; this keeps the
/// structure response bounded even when the current directory has 100k
/// folders.
pub async fn load_workspace_explorer_context(
    pool: &sqlx::SqlitePool,
    game_id: &str,
    mods_path: &str,
    explorer_sub_path: Option<&str>,
) -> Result<crate::modules::workspace::application::explorer::types::FolderGridResponse, AppError> {
    let resolved = resolve_target_blocking(mods_path, explorer_sub_path).await?;
    let target_for_owners = resolved.target.clone();
    let mods_path_owned = mods_path.to_string();
    let sub_path_owned = explorer_sub_path.map(str::to_string);
    let mut response = tokio::task::spawn_blocking(move || {
        build_workspace_explorer_context(&mods_path_owned, sub_path_owned.as_deref(), resolved)
    })
    .await??;

    if explorer_sub_path.is_some_and(|path| !path.is_empty()) {
        let key = folder_path_key(&target_for_owners.to_string_lossy(), Some(mods_path));
        let keys = key_and_ancestors(&key)
            .map(str::to_string)
            .collect::<Vec<_>>();
        let owners = get_runtime_descriptors_for_folder_path_keys(pool, game_id, &keys).await?;
        if let Some(owner) = owners
            .into_iter()
            .max_by_key(|owner| owner.folder_path_key.len())
        {
            response.self_owner_object_id = Some(owner.id);
            response.self_owner_object_folder_path = Some(owner.folder_path);
        }
    }
    Ok(response)
}

fn build_workspace_explorer_context(
    mods_path: &str,
    explorer_sub_path: Option<&str>,
    resolved: ResolvedListingTarget,
) -> Result<crate::modules::workspace::application::explorer::types::FolderGridResponse, AppError> {
    let is_root = explorer_sub_path.is_none_or(str::is_empty);
    let (node_type, classification_reasons) = if is_root {
        (
            crate::modules::workspace::domain::classifier::NodeType::ContainerFolder,
            Vec::new(),
        )
    } else {
        let (node_type, reasons, _) =
            crate::modules::workspace::domain::classifier::classify_folder(&resolved.target);
        (node_type, reasons)
    };
    let self_is_mod = matches!(
        node_type,
        crate::modules::workspace::domain::classifier::NodeType::FlatModRoot
            | crate::modules::workspace::domain::classifier::NodeType::ModPackRoot
            | crate::modules::workspace::domain::classifier::NodeType::VariantContainer
    );
    let self_is_enabled = is_root
        || path_file_name_lossy(&resolved.target).is_none_or(|name| !is_disabled_folder(&name));
    let resolved_relative_sub_path = (!is_root).then(|| {
        resolved
            .target
            .strip_prefix(&resolved.base)
            .map(|relative| relative.to_string_lossy().into_owned())
            .ok()
    });
    let effective_sub_path = resolved_relative_sub_path
        .flatten()
        .or_else(|| explorer_sub_path.map(str::to_string));
    let (mut ancestor_disabled_by, mut ancestor_disabled_path) = effective_sub_path
        .as_deref()
        .filter(|path| !path.is_empty())
        .and_then(|path| find_disabled_ancestor(mods_path, path))
        .unzip();
    if resolved.is_root_disabled && ancestor_disabled_by.is_none() {
        ancestor_disabled_by = path_file_name_lossy(&resolved.base)
            .map(|name| normalize_display_name(&name).into_owned());
        ancestor_disabled_path = Some(resolved.base.to_string_lossy().into_owned());
    }

    Ok(
        crate::modules::workspace::application::explorer::types::FolderGridResponse {
            self_node_type: Some(node_type.as_str().to_string()),
            self_is_mod,
            self_is_enabled,
            self_identity: crate::platform::fs::file_utils::filesystem_identity(&resolved.target),
            self_owner_object_id: None,
            self_owner_object_folder_path: None,
            self_classification_reasons: classification_reasons,
            children: Vec::new(),
            conflicts: Vec::new(),
            ancestor_disabled_by,
            ancestor_disabled_identity: ancestor_disabled_path.as_deref().and_then(|path| {
                crate::platform::fs::file_utils::filesystem_identity(Path::new(path))
            }),
            ancestor_disabled_path,
        },
    )
}

async fn resolve_target_blocking(
    mods_path: &str,
    sub_path: Option<&str>,
) -> Result<ResolvedListingTarget, AppError> {
    let mods_path = mods_path.to_string();
    let sub_path = sub_path.map(str::to_string);
    tokio::task::spawn_blocking(move || resolve_listing_target(&mods_path, sub_path.as_deref()))
        .await?
}

/// One indexed aggregate row per immediate child. Descendant mod rows are
/// reduced by SQLite and never materialized as a game-wide Rust map.
async fn load_paged_listing_index(
    pool: &sqlx::SqlitePool,
    game_id: &str,
    current_key: &str,
) -> Result<PagedListingIndex, AppError> {
    let rows = if current_key.is_empty() {
        sqlx::query_as::<_, ChildListingRow>(
            r#"
            WITH child_rows AS (
                SELECT
                    folder_path_key,
                    COALESCE(is_favorite, 0) AS is_favorite,
                    COALESCE(is_safe, 1) AS is_safe,
                    COALESCE(safety_source, 'unknown') AS safety_source,
                    COALESCE(size_bytes, 0) AS size_bytes,
                    target_skin,
                    target_skin_source,
                    CASE
                        WHEN instr(folder_path_key, '/') = 0 THEN folder_path_key
                        ELSE substr(folder_path_key, 1, instr(folder_path_key, '/') - 1)
                    END AS child_key
                FROM mods
                WHERE game_id = ? AND folder_path_key <> ''
            )
            SELECT
                child_key,
                MAX(CASE WHEN folder_path_key = child_key THEN 1 ELSE 0 END) AS is_terminal,
                MAX(CASE WHEN folder_path_key = child_key THEN is_favorite ELSE 0 END) AS is_favorite,
                MAX(CASE WHEN folder_path_key = child_key THEN is_safe ELSE 0 END) AS exact_is_safe,
                MAX(CASE WHEN folder_path_key = child_key AND safety_source <> 'unknown' THEN 1 ELSE 0 END) AS exact_is_classified,
                MAX(CASE WHEN safety_source <> 'unknown' AND is_safe <> 0 THEN 1 ELSE 0 END) AS contains_safe,
                MAX(CASE WHEN safety_source <> 'unknown' AND is_safe = 0 THEN 1 ELSE 0 END) AS contains_unsafe,
                CAST(COALESCE(SUM(CASE WHEN size_bytes > 0 THEN size_bytes ELSE 0 END), 0) AS INTEGER) AS size_bytes,
                MAX(CASE WHEN folder_path_key = child_key THEN target_skin ELSE NULL END) AS target_skin,
                MAX(CASE WHEN folder_path_key = child_key THEN target_skin_source ELSE NULL END) AS target_skin_source
            FROM child_rows
            GROUP BY child_key
            "#,
        )
        .bind(game_id)
        .fetch_all(pool)
        .await?
    } else {
        let (lower_bound, upper_bound) =
            crate::shared::path_key::descendant_path_key_bounds(current_key);
        sqlx::query_as::<_, ChildListingRow>(
            r#"
            WITH scoped AS (
                SELECT
                    folder_path_key,
                    COALESCE(is_favorite, 0) AS is_favorite,
                    COALESCE(is_safe, 1) AS is_safe,
                    COALESCE(safety_source, 'unknown') AS safety_source,
                    COALESCE(size_bytes, 0) AS size_bytes,
                    target_skin,
                    target_skin_source,
                    substr(folder_path_key, length(?) + 2) AS relative_key
                FROM mods
                WHERE game_id = ? AND folder_path_key >= ? AND folder_path_key < ?
            ), child_rows AS (
                SELECT
                    folder_path_key,
                    is_favorite,
                    is_safe,
                    safety_source,
                    size_bytes,
                    target_skin,
                    target_skin_source,
                    ? || '/' || CASE
                        WHEN instr(relative_key, '/') = 0 THEN relative_key
                        ELSE substr(relative_key, 1, instr(relative_key, '/') - 1)
                    END AS child_key
                FROM scoped
            )
            SELECT
                child_key,
                MAX(CASE WHEN folder_path_key = child_key THEN 1 ELSE 0 END) AS is_terminal,
                MAX(CASE WHEN folder_path_key = child_key THEN is_favorite ELSE 0 END) AS is_favorite,
                MAX(CASE WHEN folder_path_key = child_key THEN is_safe ELSE 0 END) AS exact_is_safe,
                MAX(CASE WHEN folder_path_key = child_key AND safety_source <> 'unknown' THEN 1 ELSE 0 END) AS exact_is_classified,
                MAX(CASE WHEN safety_source <> 'unknown' AND is_safe <> 0 THEN 1 ELSE 0 END) AS contains_safe,
                MAX(CASE WHEN safety_source <> 'unknown' AND is_safe = 0 THEN 1 ELSE 0 END) AS contains_unsafe,
                CAST(COALESCE(SUM(CASE WHEN size_bytes > 0 THEN size_bytes ELSE 0 END), 0) AS INTEGER) AS size_bytes,
                MAX(CASE WHEN folder_path_key = child_key THEN target_skin ELSE NULL END) AS target_skin,
                MAX(CASE WHEN folder_path_key = child_key THEN target_skin_source ELSE NULL END) AS target_skin_source
            FROM child_rows
            GROUP BY child_key
            "#,
        )
        .bind(current_key)
        .bind(game_id)
        .bind(lower_bound)
        .bind(upper_bound)
        .bind(current_key)
        .fetch_all(pool)
        .await?
    };

    Ok(PagedListingIndex {
        children: rows
            .into_iter()
            .map(|row| {
                (
                    row.child_key,
                    ChildListingState {
                        is_terminal: row.is_terminal != 0,
                        is_favorite: row.is_favorite != 0,
                        exact_is_safe: row.exact_is_safe != 0,
                        exact_is_classified: row.exact_is_classified != 0,
                        contains_safe: row.contains_safe != 0,
                        contains_unsafe: row.contains_unsafe != 0,
                        size_bytes: row.size_bytes.max(0) as u64,
                        target_skin: row.target_skin,
                        target_skin_source: row.target_skin_source,
                    },
                )
            })
            .collect(),
    })
}

fn ensure_build_token_active(build_token: Option<&AtomicBool>) -> Result<(), AppError> {
    if build_token.is_some_and(|token| !token.load(AtomicOrdering::Acquire)) {
        return Err(AppError::ExplorerSnapshotExpired);
    }
    Ok(())
}

fn build_first_workspace_explorer_page(
    mods_path: String,
    input: WorkspaceExplorerPageInput,
    resolved: ResolvedListingTarget,
    index: PagedListingIndex,
    query_fingerprint: String,
    build_token: Option<Arc<AtomicBool>>,
) -> Result<PageBuild, AppError> {
    let mut candidates = Vec::new();
    visit_matching_candidates(
        &resolved.target,
        &mods_path,
        &input.query,
        &index,
        build_token.as_deref(),
        |candidate| {
            ensure_listing_snapshot_capacity(candidates.len().saturating_add(1))?;
            candidates.push(candidate);
            Ok(())
        },
    )?;
    ensure_build_token_active(build_token.as_deref())?;
    candidates.par_sort_unstable_by(|left, right| compare_candidates(left, right, &input.query));
    ensure_build_token_active(build_token.as_deref())?;
    use rayon::prelude::*;
    candidates.par_iter_mut().try_for_each(|candidate| {
        ensure_build_token_active(build_token.as_deref())?;
        candidate.filesystem_identity =
            crate::modules::reconciliation::api::disk_reconcile::disk_snapshot::filesystem_identity(
                &candidate.path,
            );
        Ok::<(), AppError>(())
    })?;
    let estimated_bytes = estimate_listing_candidates_bytes(&candidates);
    let snapshot = Arc::new(ListingSnapshot {
        query_fingerprint: query_fingerprint.clone(),
        target_key: physical_path_key(&resolved.target),
        candidates,
        estimated_bytes,
    });
    let snapshot_id = store_listing_snapshot(Arc::clone(&snapshot))?;
    build_workspace_explorer_page_from_snapshot(
        mods_path,
        input,
        resolved,
        snapshot_id,
        snapshot,
        0,
        false,
    )
}

fn build_cached_workspace_explorer_page(
    mods_path: String,
    input: WorkspaceExplorerPageInput,
    resolved: ResolvedListingTarget,
    cursor: ExplorerCursor,
) -> Result<PageBuild, AppError> {
    let snapshot = get_listing_snapshot(&cursor.snapshot_id)?;
    validate_listing_snapshot(&snapshot, &resolved.target, &cursor.query_fingerprint)?;
    build_workspace_explorer_page_from_snapshot(
        mods_path,
        input,
        resolved,
        cursor.snapshot_id,
        snapshot,
        cursor.offset,
        true,
    )
}

fn build_workspace_explorer_page_from_snapshot(
    mods_path: String,
    input: WorkspaceExplorerPageInput,
    resolved: ResolvedListingTarget,
    snapshot_id: String,
    snapshot: Arc<ListingSnapshot>,
    offset: usize,
    verify_identity: bool,
) -> Result<PageBuild, AppError> {
    if offset > snapshot.candidates.len() {
        return Err(AppError::ExplorerSnapshotExpired);
    }
    let requested_page_size = if input.page_size == 0 {
        DEFAULT_EXPLORER_PAGE_SIZE
    } else {
        input.page_size
    };
    let page_size = requested_page_size.clamp(1, MAX_EXPLORER_PAGE_SIZE) as usize;
    let end = offset
        .saturating_add(page_size)
        .min(snapshot.candidates.len());
    let next_cursor = if end < snapshot.candidates.len() {
        Some(encode_cursor(
            &snapshot.query_fingerprint,
            &snapshot_id,
            end,
        )?)
    } else {
        None
    };
    use rayon::prelude::*;
    let sub_path = input.query.explorer_sub_path.as_deref();
    let parent_referenced_subs = if sub_path.is_some_and(|path| !path.is_empty()) {
        crate::modules::workspace::domain::classifier::collect_referenced_subfolders(
            &resolved.target,
        )
    } else {
        Vec::new()
    };
    let folders: Vec<ModFolder> = snapshot.candidates[offset..end]
        .par_iter()
        .map(|candidate| {
            let current_identity = if verify_identity {
                let current_identity =
                    crate::modules::reconciliation::api::disk_reconcile::disk_snapshot::filesystem_identity(
                        &candidate.path,
                    );
                if let Some(expected) = candidate.filesystem_identity.as_deref() {
                    if current_identity.as_deref() != Some(expected) {
                        return Err(AppError::ExplorerSnapshotExpired);
                    }
                }
                current_identity
            } else {
                candidate.filesystem_identity.clone()
            };
            let mut folder = build_mod_folder_from_path_with_identity(
                &candidate.path,
                sub_path,
                current_identity,
            )
            .ok_or(AppError::ExplorerSnapshotExpired)?;
            if folder.node_type
                == crate::modules::workspace::domain::classifier::NodeType::ContainerFolder.as_str()
                && parent_referenced_subs
                    .iter()
                    .any(|referenced| names_equal_by_key(referenced, &folder.folder_name))
            {
                folder.node_type =
                    crate::modules::workspace::domain::classifier::NodeType::InternalAssets
                        .as_str()
                        .to_string();
            }
            apply_child_state(&mut folder, candidate.state.clone());
            Ok(folder)
        })
        .collect::<Result<Vec<_>, AppError>>()?;

    let resolved_relative_sub_path = sub_path
        .filter(|path| !path.is_empty())
        .and_then(|_| resolved.target.strip_prefix(&resolved.base).ok())
        .map(|relative| relative.to_string_lossy().into_owned());
    let mut ancestor_disabled_by = resolved_relative_sub_path
        .as_deref()
        .or(sub_path)
        .filter(|path| !path.is_empty())
        .and_then(|path| find_disabled_ancestor(&mods_path, path))
        .map(|(name, _)| name);
    if resolved.is_root_disabled && ancestor_disabled_by.is_none() {
        ancestor_disabled_by = path_file_name_lossy(&resolved.base)
            .map(|name| normalize_display_name(&name).into_owned());
    }

    Ok(PageBuild {
        folders,
        next_cursor,
        total_matching: snapshot.candidates.len() as u64,
        query_fingerprint: snapshot.query_fingerprint.clone(),
        listing_revision: snapshot_id,
        ancestor_disabled_by,
    })
}

fn apply_child_state(folder: &mut ModFolder, state: ChildListingState) {
    folder.is_favorite = state.is_favorite;
    folder.contains_safe_mods = state.contains_safe;
    folder.contains_unsafe_mods = state.contains_unsafe;
    if state.is_terminal && state.exact_is_classified {
        folder.is_safe = state.exact_is_safe;
        folder.is_safety_classified = true;
    }
    if state.is_terminal {
        if state.target_skin.is_some() || state.target_skin_source.as_deref() == Some("auto") {
            folder.target_skin = state.target_skin;
        }
        if state.target_skin_source.is_some() {
            folder.target_skin_source = state.target_skin_source;
        }
    }
}

fn visit_matching_candidates(
    target: &Path,
    mods_path: &str,
    query: &WorkspaceExplorerQuery,
    index: &PagedListingIndex,
    build_token: Option<&AtomicBool>,
    mut visit: impl FnMut(ListingCandidate) -> Result<(), AppError>,
) -> Result<(), AppError> {
    let entries = std::fs::read_dir(target).map_err(|error| {
        AppError::Io(format!(
            "Could not read explorer directory {}: {error}",
            target.display()
        ))
    })?;
    let search = query
        .search_query
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_lowercase);

    for (entry_index, entry) in entries.enumerate() {
        if entry_index % 64 == 0
            && build_token.is_some_and(|token| !token.load(AtomicOrdering::Acquire))
        {
            return Err(AppError::ExplorerSnapshotExpired);
        }
        let entry = entry.map_err(|error| {
            AppError::Io(format!(
                "Explorer directory enumeration was incomplete for {}: {error}",
                target.display()
            ))
        })?;
        let path = entry.path();
        if !entry.file_type().is_ok_and(|file_type| file_type.is_dir()) {
            continue;
        }
        let Some(folder_name) = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
        else {
            continue;
        };
        if folder_name.starts_with('.') {
            continue;
        }
        let is_enabled = !is_disabled_folder(&folder_name);
        let display_name = if is_enabled {
            folder_name
        } else {
            normalize_display_name(&folder_name).into_owned()
        };
        if search
            .as_ref()
            .is_some_and(|search| !display_name.to_lowercase().contains(search))
        {
            continue;
        }

        let child_key = folder_path_key(&path.to_string_lossy(), Some(mods_path));
        let state = index.state(&child_key);
        let safety_matches = match query.safety_filter {
            WorkspaceExplorerSafetyFilter::All => true,
            WorkspaceExplorerSafetyFilter::Safe => !state.is_terminal || state.contains_safe,
            WorkspaceExplorerSafetyFilter::Unsafe => !state.is_terminal || state.contains_unsafe,
        };
        if !safety_matches {
            continue;
        }

        // Directory `metadata().len()` is 0/inode size on NTFS/ext4; use the DB-cached aggregate instead.
        let needs_metadata = matches!(query.sort_field, WorkspaceExplorerSortField::ModifiedAt);
        let metadata = if needs_metadata {
            entry.metadata().ok()
        } else {
            None
        };
        let modified_at = metadata
            .as_ref()
            .and_then(|value| value.modified().ok())
            .and_then(|value| value.duration_since(UNIX_EPOCH).ok())
            .map(|value| value.as_secs())
            .unwrap_or(0);
        let size_bytes = state.size_bytes;
        visit(ListingCandidate {
            filesystem_identity: None,
            sort_key: CandidateSortKey {
                is_enabled,
                is_favorite: state.is_favorite,
                is_container: !state.is_terminal,
                name_key: canonical_name_key(&display_name),
                modified_at,
                size_bytes,
                path_key: physical_path_key(&path),
            },
            path,
            state,
        })?;
    }
    Ok(())
}

mod sort_cursor;
use sort_cursor::{
    compare_candidates, decode_cursor, encode_cursor, physical_path_key, query_fingerprint,
};

#[cfg(test)]
mod tests;
