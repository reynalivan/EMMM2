//! Unpaginated whole-directory listing, kept as a test-only reference pipeline.
//!
//! Production reads go through `paged` (snapshot + cursor). These helpers have
//! no production caller; fixtures use them to build a full listing in one call.

use std::collections::HashMap;
use std::path::Path;

use rayon::prelude::*;

use crate::modules::catalog::api::sqlite::object::get_runtime_descriptors;
use crate::modules::library::api::sqlite::mods::{
    get_safety_by_folder_path_key, SafetyClassification,
};
use crate::modules::workspace::application::explorer::types::{
    ConflictGroup, ConflictMember, FolderGridResponse, ModFolder,
};
use crate::modules::workspace::domain::normalizer::{is_disabled_folder, normalize_display_name};
use crate::shared::errors::AppError;
use crate::shared::path_key::{canonical_name_key, folder_path_key, path_file_name_lossy};

use super::builder::build_mod_folder_with_path;
use super::owners::{aggregate_safety, OwnerIndex};
use super::target::resolve_listing_target;
use crate::shared::folder_policy::find_disabled_ancestor;

/// Builds a `ModFolder` for one `read_dir` entry.
pub fn build_mod_folder_from_fs_entry(
    entry: std::fs::DirEntry,
    sub_path: Option<&str>,
) -> Option<ModFolder> {
    let path = entry.path();
    let entry_meta = entry.metadata().ok();
    build_mod_folder_with_path(&path, sub_path, entry_meta)
}

/// Fast first paint while Disk Reconcile owns the authoritative deep walk.
/// It deliberately avoids classifying folders, reading INI files, and parsing
/// `info.json`; those fields are refreshed by the normal listing afterwards.
pub fn build_mod_folder_shallow_from_fs_entry(entry: std::fs::DirEntry) -> Option<ModFolder> {
    let path = entry.path();
    if !entry.file_type().ok()?.is_dir() {
        return None;
    }

    let folder_name = path.file_name()?.to_string_lossy().to_string();
    if folder_name.starts_with('.') {
        return None;
    }
    let (is_enabled, name) = if is_disabled_folder(&folder_name) {
        (false, normalize_display_name(&folder_name).into_owned())
    } else {
        (true, folder_name.clone())
    };
    Some(ModFolder {
        node_type: crate::modules::workspace::domain::classifier::NodeType::ContainerFolder
            .as_str()
            .to_string(),
        classification_reasons: Vec::new(),
        id: None,
        owner_object_id: None,
        owner_object_folder_path: None,
        name,
        folder_name,
        path: path.to_string_lossy().to_string(),
        filesystem_identity: crate::platform::fs::file_utils::filesystem_identity(&path),
        is_enabled,
        is_directory: true,
        thumbnail_path: None,
        modified_at: 0,
        size_bytes: 0,
        has_info_json: false,
        is_favorite: false,
        is_misplaced: false,
        // Unknown until the shallow listing overlays the DB's last-known
        // classification. Filtered views fail closed during recovery.
        is_safe: false,
        is_safety_classified: false,
        contains_safe_mods: false,
        contains_unsafe_mods: false,
        metadata: None,
        category: None,
        thumbnail_crop: None,
        target_skin: None,
        target_skin_source: None,
        conflict_group_id: None,
        conflict_state: None,
        warnings: Vec::new(),
    })
}

/// Reads `target` and builds a `ModFolder` per visible child directory, sorted
/// by display name. Filesystem only — no DB access, no writes.
///
/// A directory that cannot be read yields an empty listing rather than an
/// error: the caller may be pointed at a folder the user just removed.
pub fn scan_fs_folders(target: &Path, sub_path: Option<&str>) -> Result<Vec<ModFolder>, AppError> {
    let entries = match std::fs::read_dir(target) {
        Ok(e) => e,
        Err(e) => {
            log::debug!("Could not read directory (may not exist yet): {}", e);
            return Ok(Vec::new());
        }
    };

    // Every entry pays a classify pass (its own `read_dir` plus an ini read per
    // file), so the per-child work is spread across the rayon pool. `read_dir`
    // order is not meaningful here — the sort below is what fixes the order.
    let entries: Vec<std::fs::DirEntry> = entries.flatten().collect();
    let mut folders: Vec<ModFolder> = entries
        .into_par_iter()
        .filter_map(|entry| build_mod_folder_from_fs_entry(entry, sub_path))
        .collect();

    // Cached keys: `sort_by_key` would re-run the normalizer regex O(n log n) times.
    folders.sort_by_cached_key(|folder| canonical_name_key(&folder.name));

    Ok(folders)
}

pub fn scan_fs_folders_shallow(target: &Path) -> Result<Vec<ModFolder>, AppError> {
    let entries = match std::fs::read_dir(target) {
        Ok(entries) => entries,
        Err(error) => {
            log::debug!("Could not read directory (may not exist yet): {error}");
            return Ok(Vec::new());
        }
    };
    let mut folders = entries
        .flatten()
        .filter_map(build_mod_folder_shallow_from_fs_entry)
        .collect::<Vec<_>>();
    folders.sort_by_cached_key(|folder| canonical_name_key(&folder.name));
    Ok(folders)
}

/// Stable id for a conflict group, derived from where it lives plus its
/// normalized base name so the same clash keeps the same id across listings.
///
/// BLAKE3 like every other durable identity in the crate — `DefaultHasher` is
/// explicitly not stable across Rust releases, which would silently renumber
/// every group on a toolchain bump.
fn conflict_group_id(directory: &Path, base_key: &str) -> String {
    let hash = blake3::hash(format!("{}\0{base_key}", directory.to_string_lossy()).as_bytes());
    format!("cg_{}", &hash.to_hex()[..16])
}

fn conflict_member_from_disk(path: &Path, folder_name: String, is_enabled: bool) -> ConflictMember {
    let metadata = std::fs::metadata(path).ok();
    ConflictMember {
        path: path.to_string_lossy().to_string(),
        folder_name,
        is_enabled,
        modified_at: metadata
            .as_ref()
            .and_then(|value| value.modified().ok())
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs())
            .unwrap_or(0),
        size_bytes: metadata.as_ref().map(|value| value.len()).unwrap_or(0),
    }
}

/// Listing is pure filesystem work — a `read_dir` plus a classify pass per
/// child — so it runs on the blocking pool instead of stalling a Tokio worker
/// for the whole directory.
pub async fn list_mod_folders_inner(
    mods_path: String,
    sub_path: Option<String>,
) -> Result<FolderGridResponse, AppError> {
    tokio::task::spawn_blocking(move || list_mod_folders_blocking(mods_path, sub_path, false))
        .await?
}

pub async fn list_mod_folders_inner_shallow(
    mods_path: String,
    sub_path: Option<String>,
) -> Result<FolderGridResponse, AppError> {
    tokio::task::spawn_blocking(move || list_mod_folders_blocking(mods_path, sub_path, true))
        .await?
}

fn list_mod_folders_blocking(
    mods_path: String,
    sub_path: Option<String>,
    shallow: bool,
) -> Result<FolderGridResponse, AppError> {
    // `resolve_listing_target` is the traversal guard: a crafted sub_path like
    // "../../etc" cannot escape the declared mods root.
    let resolved_target = resolve_listing_target(&mods_path, sub_path.as_deref())?;
    let base = resolved_target.base;
    let target = resolved_target.target;
    let is_root_disabled = resolved_target.is_root_disabled;

    log::debug!("Listing mods at base: {}", base.display());
    log::info!("Scanning filesystem for mods at {}", target.display());

    let mut folders = if shallow {
        scan_fs_folders_shallow(&target)?
    } else {
        scan_fs_folders(&target, sub_path.as_deref())?
    };

    log::info!(
        "Listed {} mod folders from {} (sub: {:?})",
        folders.len(),
        mods_path,
        sub_path
    );

    // ── Conflict grouping pass (O(n)) ────────────────────────────────────────
    // Group folders by normalized base name (stripped of DISABLED prefix, lowercased).
    // If a group has >1 member → conflict (e.g. both "X" and "DISABLED X" exist).
    let mut groups: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, f) in folders.iter().enumerate() {
        // `canonical_name_key` already strips the DISABLED prefix.
        groups
            .entry(canonical_name_key(&f.folder_name))
            .or_default()
            .push(i);
    }

    let mut conflicts: Vec<ConflictGroup> = Vec::new();
    for (base_key, indices) in &groups {
        if indices.len() < 2 {
            continue;
        }

        // Skip expected DISABLED/ENABLED pairs — these are created by the
        // PrivacyManager mode toggle (adding/removing "DISABLED " prefix).
        // They are NOT user-caused naming conflicts.
        if indices.len() == 2 {
            let has_enabled = indices.iter().any(|&i| folders[i].is_enabled);
            let has_disabled = indices.iter().any(|&i| !folders[i].is_enabled);
            if has_enabled && has_disabled {
                continue;
            }
        }
        let group_id = conflict_group_id(&target, base_key);
        let base_name = normalize_display_name(&folders[indices[0]].folder_name).into_owned();

        let members: Vec<ConflictMember> = indices
            .iter()
            .map(|&i| {
                let f = &folders[i];
                ConflictMember {
                    path: f.path.clone(),
                    folder_name: f.folder_name.clone(),
                    is_enabled: f.is_enabled,
                    modified_at: f.modified_at,
                    size_bytes: f.size_bytes,
                }
            })
            .collect();

        // Annotate each folder in the conflict group
        for &i in indices {
            folders[i].conflict_group_id = Some(group_id.clone());
            folders[i].conflict_state = Some("EnabledDisabledBothPresent".to_string());
        }

        conflicts.push(ConflictGroup {
            group_id,
            base_name,
            members,
        });
    }

    // ── Self-sibling conflict check ──────────────────────────────────────────
    // When navigated into a sub_path (e.g. "stelle_simple_black_v1_00"),
    // check the parent directory for a sibling with the opposite DISABLED prefix.
    // This catches the common case where both "X" and "DISABLED X" exist as
    // siblings at the Mods root but the user is viewing inside one of them.
    if let Some(sp) = &sub_path {
        if !sp.is_empty() {
            let self_name = target
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let self_base = normalize_display_name(&self_name).into_owned();
            let self_disabled = is_disabled_folder(&self_name);

            // Build the expected sibling name (toggle the prefix)
            let sibling_name = if self_disabled {
                // Self is disabled → look for the enabled version (no prefix)
                self_base.clone()
            } else {
                // Self is enabled → look for the disabled version
                format!("{}{}", crate::DISABLED_PREFIX, self_name)
            };

            let parent_dir = target.parent().unwrap_or(&target);
            let sibling_path = parent_dir.join(&sibling_name);

            if sibling_path.exists() && sibling_path.is_dir() {
                // An expected pair (one DISABLED, one not) is not a user-caused
                // conflict; only a sibling with the same prefix state is.
                let sibling_disabled = is_disabled_folder(&sibling_name);
                if self_disabled == sibling_disabled {
                    conflicts.push(ConflictGroup {
                        group_id: conflict_group_id(parent_dir, &canonical_name_key(&self_base)),
                        base_name: self_base,
                        members: vec![
                            conflict_member_from_disk(&target, self_name.clone(), !self_disabled),
                            conflict_member_from_disk(
                                &sibling_path,
                                sibling_name.clone(),
                                self_disabled,
                            ),
                        ],
                    });
                }
            }
        }
    }

    let (self_node_type, self_classification_reasons, _) = if shallow {
        (
            crate::modules::workspace::domain::classifier::NodeType::ContainerFolder,
            Vec::new(),
            Vec::new(),
        )
    } else {
        crate::modules::workspace::domain::classifier::classify_folder(&target)
    };
    let self_is_mod = self_node_type
        == crate::modules::workspace::domain::classifier::NodeType::FlatModRoot
        || self_node_type == crate::modules::workspace::domain::classifier::NodeType::ModPackRoot
        || self_node_type
            == crate::modules::workspace::domain::classifier::NodeType::VariantContainer;

    // Determine self_is_enabled based on the final path directory component prefix
    let self_is_enabled = if sub_path.as_ref().is_some_and(|sp| !sp.is_empty()) {
        let name = path_file_name_lossy(&target).unwrap_or_default();
        !is_disabled_folder(&name)
    } else {
        true
    };

    let (mut ancestor_disabled_by, mut ancestor_disabled_path) = sub_path
        .as_deref()
        .filter(|sp| !sp.is_empty())
        .and_then(|sp| find_disabled_ancestor(&mods_path, sp))
        .unzip();

    // If the root itself is disabled, treat it as the "ultimate" ancestor lock
    if is_root_disabled && ancestor_disabled_by.is_none() {
        ancestor_disabled_by = Some(
            path_file_name_lossy(&base)
                .map(|n| normalize_display_name(&n).into_owned())
                .unwrap_or_else(|| "Mods".to_string()),
        );
        ancestor_disabled_path = Some(base.to_string_lossy().to_string());
    }

    Ok(FolderGridResponse {
        self_node_type: Some(self_node_type.as_str().to_string()),
        self_is_mod,
        self_is_enabled,
        self_identity: crate::platform::fs::file_utils::filesystem_identity(&target),
        self_owner_object_id: None,
        self_owner_object_folder_path: None,
        self_classification_reasons,
        children: folders,
        conflicts,
        ancestor_disabled_by,
        ancestor_disabled_identity: ancestor_disabled_path
            .as_deref()
            .and_then(|path| crate::platform::fs::file_utils::filesystem_identity(Path::new(path))),
        ancestor_disabled_path,
    })
}

/// DB metadata shared by root and active-folder listings in one workspace read.
/// Loading it once avoids repeating full owner and safety-table reads whenever
/// a selected folder requires both listings.
pub struct ListingEnrichment {
    owner_index: OwnerIndex,
    known_safety: HashMap<String, SafetyClassification>,
    safety_aggregate: HashMap<String, (bool, bool)>,
}

pub async fn load_listing_enrichment(
    pool: &sqlx::SqlitePool,
    game_id: &str,
    mods_path: &str,
) -> Result<ListingEnrichment, AppError> {
    let owners = get_runtime_descriptors(pool, game_id).await?;
    let known_safety = get_safety_by_folder_path_key(pool, game_id).await?;
    Ok(ListingEnrichment {
        owner_index: OwnerIndex::build(owners, mods_path),
        safety_aggregate: aggregate_safety(&known_safety),
        known_safety,
    })
}

fn enrich_owner_metadata(
    response: &mut FolderGridResponse,
    index: &OwnerIndex,
    mods_path: &str,
    sub_path: Option<&str>,
) {
    for folder in &mut response.children {
        let folder_key = folder_path_key(&folder.path, Some(mods_path));
        let Some(owner) = index.resolve(&folder_key) else {
            continue;
        };
        folder.owner_object_id = Some(owner.id.clone());
        folder.owner_object_folder_path = Some(owner.folder_path.clone());
    }

    let Some(relative_sub_path) = sub_path.filter(|value| !value.is_empty()) else {
        return;
    };

    let self_path = Path::new(mods_path).join(relative_sub_path);
    let self_key = folder_path_key(&self_path.to_string_lossy(), Some(mods_path));
    let Some(owner) = index.resolve(&self_key) else {
        return;
    };
    response.self_owner_object_id = Some(owner.id.clone());
    response.self_owner_object_folder_path = Some(owner.folder_path.clone());
}

fn enrich_safety(
    response: &mut FolderGridResponse,
    known_safety: &HashMap<String, SafetyClassification>,
    safety_aggregate: &HashMap<String, (bool, bool)>,
    mods_path: &str,
) {
    for folder in &mut response.children {
        let key = folder_path_key(&folder.path, Some(mods_path));
        if let Some(classification) = known_safety.get(&key) {
            folder.is_safe = classification.is_safe;
            folder.is_safety_classified = classification.is_classified;
        }

        if let Some((contains_safe, contains_unsafe)) = safety_aggregate.get(&key) {
            folder.contains_safe_mods = *contains_safe;
            folder.contains_unsafe_mods = *contains_unsafe;
        }
    }
}

fn enrich_listing(
    mut response: FolderGridResponse,
    enrichment: &ListingEnrichment,
    mods_path: &str,
    sub_path: Option<&str>,
) -> FolderGridResponse {
    enrich_safety(
        &mut response,
        &enrichment.known_safety,
        &enrichment.safety_aggregate,
        mods_path,
    );
    enrich_owner_metadata(&mut response, &enrichment.owner_index, mods_path, sub_path);
    response
}

pub async fn list_mod_folders_for_game(
    pool: &sqlx::SqlitePool,
    game_id: &str,
    mods_path: String,
    sub_path: Option<String>,
) -> Result<FolderGridResponse, AppError> {
    let enrichment = load_listing_enrichment(pool, game_id, &mods_path).await?;
    list_mod_folders_for_game_with_enrichment(&enrichment, mods_path, sub_path).await
}

pub async fn list_mod_folders_for_game_with_enrichment(
    enrichment: &ListingEnrichment,
    mods_path: String,
    sub_path: Option<String>,
) -> Result<FolderGridResponse, AppError> {
    let response = list_mod_folders_inner(mods_path.clone(), sub_path.clone()).await?;
    Ok(enrich_listing(
        response,
        enrichment,
        &mods_path,
        sub_path.as_deref(),
    ))
}

pub async fn list_mod_folders_for_game_shallow(
    pool: &sqlx::SqlitePool,
    game_id: &str,
    mods_path: String,
    sub_path: Option<String>,
) -> Result<FolderGridResponse, AppError> {
    let enrichment = load_listing_enrichment(pool, game_id, &mods_path).await?;
    list_mod_folders_for_game_shallow_with_enrichment(&enrichment, mods_path, sub_path).await
}

pub async fn list_mod_folders_for_game_shallow_with_enrichment(
    enrichment: &ListingEnrichment,
    mods_path: String,
    sub_path: Option<String>,
) -> Result<FolderGridResponse, AppError> {
    let response = list_mod_folders_inner_shallow(mods_path.clone(), sub_path.clone()).await?;
    Ok(enrich_listing(
        response,
        enrichment,
        &mods_path,
        sub_path.as_deref(),
    ))
}
