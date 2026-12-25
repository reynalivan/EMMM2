use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::time::UNIX_EPOCH;

use rayon::prelude::*;
use sqlx::SqlitePool;

use super::hashing::full_blake3_hash;
use super::snapshot::{collect_snapshot, FileEntry};
use crate::modules::duplicates::adapters::sqlite::dedup::cache::{
    load_file_hash_cache, upsert_file_hash_cache, CachedFileHash, CachedFileHashUpdate,
};
use crate::modules::duplicates::adapters::sqlite::dedup::{
    load_game_collection_mod_refs, load_pending_group, CollectionModRef,
};
use crate::modules::duplicates::domain::dup_scan::{
    DupFileDiffStatus, DupGroupInspection, DupInspectedFileDiff, DupInspectedMember,
    DupMemberContext, DupScanGroup,
};
use crate::modules::workspace::api::domain::normalizer::is_disabled_folder;
use crate::modules::workspace::api::scanner::core::walker::ModCandidate;
use crate::platform::fs::file_utils::filesystem_identity;
use crate::shared::errors::AppError;
use crate::shared::path_key::{canonical_path_key_for_path, exact_location_key_for_path};

pub async fn load_member_contexts_for_game(
    db: &SqlitePool,
    mods_root: &Path,
    game_id: &str,
) -> Result<Vec<DupMemberContext>, AppError> {
    let refs = load_game_collection_mod_refs(db, game_id).await?;
    let mut conn = db.acquire().await?;
    let mod_rows = crate::modules::library::api::sqlite::mods::get_all_mods_id_and_paths_tx(
        &mut conn, game_id,
    )
    .await?;
    drop(conn);

    let (by_mod_id, by_rel_key) = build_collection_lookup(&refs);

    let mut contexts = Vec::with_capacity(mod_rows.len());
    for (mod_id, folder_path, _is_safe) in mod_rows {
        let abs = folder_path.resolve(mods_root);
        let folder_key = exact_location_key_for_path(&abs);
        let collection_names = lookup_collections_for_path(
            Some(mod_id.as_str()),
            mods_root,
            &abs,
            &by_mod_id,
            &by_rel_key,
        );
        if collection_names.is_empty() {
            continue;
        }
        contexts.push(DupMemberContext {
            folder_key,
            mod_id: Some(mod_id),
            collection_names,
        });
    }

    Ok(contexts)
}

pub async fn inspect_duplicate_group(
    db: &SqlitePool,
    mods_root: &Path,
    game_id: &str,
    group_id: &str,
) -> Result<DupGroupInspection, AppError> {
    let group: DupScanGroup = load_pending_group(db, game_id, group_id)
        .await?
        .ok_or_else(|| {
            AppError::NotFound(format!(
                "Duplicate group is missing, stale, or already resolved: {group_id}"
            ))
        })?;
    let refs = load_game_collection_mod_refs(db, game_id).await?;
    let cache = load_file_hash_cache(db).await.unwrap_or_default();
    let mods_root = mods_root.to_path_buf();

    let (inspection, cache_updates) = tokio::task::spawn_blocking(move || {
        inspect_group_blocking(&group, &mods_root, &refs, &cache)
    })
    .await
    .map_err(|error| AppError::Io(format!("Failed to inspect duplicate group: {error}")))??;

    if !cache_updates.is_empty() {
        let _ = upsert_file_hash_cache(db, &cache_updates).await;
    }

    Ok(inspection)
}

type MemberFileMap = BTreeMap<String, (u64, String, Option<String>)>;

fn inspect_group_blocking(
    group: &DupScanGroup,
    mods_root: &Path,
    refs: &[CollectionModRef],
    cache: &HashMap<String, CachedFileHash>,
) -> Result<(DupGroupInspection, Vec<CachedFileHashUpdate>), AppError> {
    let (by_mod_id, by_rel_key) = build_collection_lookup(refs);
    let mut member_files: Vec<MemberFileMap> = Vec::with_capacity(group.members.len());
    let mut all_rel_paths: BTreeSet<String> = BTreeSet::new();
    let mut inspected_members: Vec<DupInspectedMember> = Vec::with_capacity(group.members.len());
    let mut member_volumes: Vec<Option<String>> = Vec::with_capacity(group.members.len());
    let mut cache_updates: Vec<CachedFileHashUpdate> = Vec::new();

    for member in &group.members {
        let path = Path::new(&member.folder_path);
        let raw_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(&member.display_name)
            .to_string();
        let is_enabled = !is_disabled_folder(&raw_name);
        let collection_names = lookup_collections_for_path(
            member.mod_id.as_deref(),
            mods_root,
            path,
            &by_mod_id,
            &by_rel_key,
        );
        let modified_at = std::fs::metadata(path)
            .ok()
            .and_then(|meta| meta.modified().ok())
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|dur| dur.as_millis().min(u64::MAX as u128) as u64);

        let mut files_map = BTreeMap::new();
        let mut total_size_bytes = member.total_size_bytes;
        let mut file_count = member.file_count;

        if path.is_dir() {
            member_volumes
                .push(filesystem_identity(path).map(|id| super::volume_prefix(&id).to_string()));
            let candidate = ModCandidate {
                path: path.to_path_buf(),
                raw_name,
                display_name: member.display_name.clone(),
                is_disabled: !is_enabled,
            };
            if let Ok(snapshot) = collect_snapshot(&candidate) {
                total_size_bytes = snapshot.total_size_bytes;
                file_count = snapshot.files.len() as u64;
                let hashed = hash_entries_parallel(&snapshot.files, cache);
                for (entry, hash, fs_id, update) in hashed {
                    all_rel_paths.insert(entry.rel_path.clone());
                    files_map.insert(entry.rel_path.clone(), (entry.size_bytes, hash, fs_id));
                    if let Some(item) = update {
                        cache_updates.push(item);
                    }
                }
            }
        } else {
            member_volumes.push(None);
        }

        inspected_members.push(DupInspectedMember {
            folder_path: member.folder_path.clone(),
            display_name: member.display_name.clone(),
            is_enabled,
            collection_names,
            total_size_bytes,
            file_count,
            modified_at,
        });
        member_files.push(files_map);
    }

    let already_hardlinked = are_members_already_hardlinked(&member_files);
    let (can_hardlink, hardlink_block_reason) =
        evaluate_hardlink_eligibility(group.confidence_score, &member_volumes, already_hardlinked);

    // Index content hashes present in each member to spot moved/renamed identical files across layouts.
    let mut hash_locations_per_member: Vec<HashMap<(u64, String), Vec<String>>> =
        Vec::with_capacity(member_files.len());
    for map in &member_files {
        let mut idx: HashMap<(u64, String), Vec<String>> = HashMap::new();
        for (rel_path, (size, hash, _)) in map {
            if *size == 0 {
                continue;
            }
            idx.entry((*size, hash.clone()))
                .or_default()
                .push(rel_path.clone());
        }
        hash_locations_per_member.push(idx);
    }

    let mut shared_exact_bytes = 0_u64;
    let mut diffs: Vec<DupInspectedFileDiff> = Vec::with_capacity(all_rel_paths.len());

    for rel_path in all_rel_paths {
        let mut sizes: Vec<Option<u64>> = Vec::with_capacity(member_files.len());
        let mut present_entries: Vec<(usize, u64, &str)> = Vec::with_capacity(member_files.len());
        let mut present_size = 0_u64;
        for (member_idx, map) in member_files.iter().enumerate() {
            if let Some((size, hash, _)) = map.get(&rel_path) {
                sizes.push(Some(*size));
                present_entries.push((member_idx, *size, hash.as_str()));
                present_size = *size;
            } else {
                sizes.push(None);
            }
        }

        let mut note = None;
        let status = if present_entries.len() < member_files.len() {
            if let Some((owner_idx, owner_size, owner_hash)) =
                present_entries.iter().find(|(_, sz, _)| *sz > 0).copied()
            {
                let mut alt_paths = Vec::new();
                for (other_idx, loc_map) in hash_locations_per_member.iter().enumerate() {
                    if other_idx == owner_idx {
                        continue;
                    }
                    if let Some(paths) = loc_map.get(&(owner_size, owner_hash.to_string())) {
                        for p in paths {
                            if p != &rel_path {
                                alt_paths
                                    .push(format!("{}: {p}", (b'A' + other_idx as u8) as char));
                            }
                        }
                    }
                }
                if !alt_paths.is_empty() {
                    note = Some(alt_paths.join(", "));
                    DupFileDiffStatus::MovedOrRenamed
                } else {
                    DupFileDiffStatus::Unique
                }
            } else {
                DupFileDiffStatus::Unique
            }
        } else if present_entries
            .first()
            .is_some_and(|(_, _, first)| present_entries.iter().all(|(_, _, h)| h == first))
        {
            shared_exact_bytes = shared_exact_bytes.saturating_add(present_size);
            DupFileDiffStatus::Identical
        } else {
            DupFileDiffStatus::Modified
        };

        diffs.push(DupInspectedFileDiff {
            rel_path,
            status,
            member_sizes: sizes,
            note,
        });
    }

    diffs.sort_by_key(|diff| match diff.status {
        DupFileDiffStatus::Modified => 0,
        DupFileDiffStatus::Unique => 1,
        DupFileDiffStatus::MovedOrRenamed => 2,
        DupFileDiffStatus::Identical => 3,
    });

    Ok((
        DupGroupInspection {
            group_id: group.group_id.clone(),
            confidence_score: group.confidence_score,
            can_hardlink,
            hardlink_block_reason,
            shared_exact_bytes,
            members: inspected_members,
            files: diffs,
        },
        cache_updates,
    ))
}

fn hash_entries_parallel<'a>(
    entries: &'a [FileEntry],
    cache: &HashMap<String, CachedFileHash>,
) -> Vec<(
    &'a FileEntry,
    String,
    Option<String>,
    Option<CachedFileHashUpdate>,
)> {
    entries
        .par_iter()
        .filter_map(|entry| {
            let path_key = exact_location_key_for_path(&entry.abs_path);
            let cached = cache.get(&path_key).filter(|c| {
                entry.modified_ns != 0
                    && c.modified_ns == entry.modified_ns
                    && c.file_size == entry.size_bytes
            });
            let (hash, update) = if let Some(hit) = cached.and_then(|c| c.full_blake3.as_ref()) {
                (hit.clone(), None)
            } else {
                let computed = full_blake3_hash(&entry.abs_path).ok()?;
                let upd = (entry.modified_ns != 0).then(|| CachedFileHashUpdate {
                    path_key,
                    file_size: entry.size_bytes,
                    modified_ns: entry.modified_ns,
                    partial_blake3: None,
                    full_blake3: Some(computed.clone()),
                });
                (computed, upd)
            };
            let fs_id = (entry.size_bytes > 0)
                .then(|| filesystem_identity(&entry.abs_path))
                .flatten();
            Some((entry, hash, fs_id, update))
        })
        .collect()
}

fn are_members_already_hardlinked(member_files: &[MemberFileMap]) -> bool {
    let Some(first) = member_files.first() else {
        return false;
    };
    if member_files.len() < 2 || first.is_empty() {
        return false;
    }
    let mut checked_non_empty = false;
    for (rel_path, (size, _, first_id)) in first {
        if *size == 0 {
            continue;
        }
        let Some(first_id) = first_id.as_deref() else {
            return false;
        };
        checked_non_empty = true;
        for other in &member_files[1..] {
            let Some((other_size, _, other_id)) = other.get(rel_path) else {
                return false;
            };
            if *other_size != *size || other_id.as_deref() != Some(first_id) {
                return false;
            }
        }
    }
    checked_non_empty
}

fn evaluate_hardlink_eligibility(
    confidence_score: u8,
    member_volumes: &[Option<String>],
    already_hardlinked: bool,
) -> (bool, Option<String>) {
    if confidence_score != 100 {
        return (
            false,
            Some("Hardlinks require a 100% exact BLAKE3 match".to_string()),
        );
    }
    if member_volumes.iter().any(Option::is_none) {
        return (
            false,
            Some("One or more mod folders no longer exist on disk".to_string()),
        );
    }
    if already_hardlinked {
        return (
            false,
            Some("Files are already hardlinked on disk".to_string()),
        );
    }
    let first = member_volumes.first().and_then(|vol| vol.as_deref());
    let same_volume = first.is_some() && member_volumes.iter().all(|vol| vol.as_deref() == first);
    if !same_volume {
        return (
            false,
            Some("Hardlinks require all folders to be on the same volume".to_string()),
        );
    }
    (true, None)
}

type CollectionLookup = (
    HashMap<String, BTreeSet<String>>,
    HashMap<String, BTreeSet<String>>,
);

fn build_collection_lookup(refs: &[CollectionModRef]) -> CollectionLookup {
    let mut by_mod_id: HashMap<String, BTreeSet<String>> = HashMap::new();
    let mut by_rel_key: HashMap<String, BTreeSet<String>> = HashMap::new();

    for entry in refs {
        if let Some(mod_id) = entry.mod_id.as_deref() {
            by_mod_id
                .entry(mod_id.to_string())
                .or_default()
                .insert(entry.collection_name.clone());
        }
        let rel_key = entry
            .mod_path_key
            .clone()
            .unwrap_or_else(|| canonical_path_key_for_path(Path::new(&entry.mod_path)));
        if !rel_key.is_empty() {
            by_rel_key
                .entry(rel_key)
                .or_default()
                .insert(entry.collection_name.clone());
        }
    }

    (by_mod_id, by_rel_key)
}

fn lookup_collections_for_path(
    mod_id: Option<&str>,
    mods_root: &Path,
    abs_path: &Path,
    by_mod_id: &HashMap<String, BTreeSet<String>>,
    by_rel_key: &HashMap<String, BTreeSet<String>>,
) -> Vec<String> {
    let mut names = BTreeSet::new();
    if let Some(id) = mod_id {
        if let Some(found) = by_mod_id.get(id) {
            names.extend(found.iter().cloned());
        }
    }
    let abs_key = canonical_path_key_for_path(abs_path);
    if let Some(found) = by_rel_key.get(&abs_key) {
        names.extend(found.iter().cloned());
    }
    if let Ok(rel) = abs_path.strip_prefix(mods_root) {
        let rel_key = canonical_path_key_for_path(rel);
        if let Some(found) = by_rel_key.get(&rel_key) {
            names.extend(found.iter().cloned());
        }
    }
    names.into_iter().collect()
}
