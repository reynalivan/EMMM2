use rayon::prelude::*;
use sqlx::SqlitePool;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::modules::duplicates::adapters::sqlite::dedup::cache::{
    CachedFileHash, CachedFileHashUpdate,
};
use crate::shared::errors::ScannerError;
use crate::shared::path_key::exact_location_key_for_path;

use super::super::hashing::{hash_snapshot_with_cache, HashProfile};
use super::super::snapshot::{FileEntry, ModSnapshot};

#[derive(Default)]
pub(super) struct ExactClusterCompression {
    pub(super) cluster_by_index: Vec<Option<usize>>,
    pub(super) spanning_pairs: Vec<(usize, usize)>,
    pub(super) isolated_exact_pairs: HashSet<(usize, usize)>,
    pub(super) initial_profiles: HashMap<usize, HashProfile>,
    pub(super) full_profiles: HashMap<usize, HashProfile>,
    pub(super) cache_updates: Vec<CachedFileHashUpdate>,
    pub(super) cancelled: bool,
}

#[cfg(test)]
pub(super) fn build_exact_cluster_compression(
    snapshots: &[ModSnapshot],
    path_to_mod_id: &HashMap<String, (String, bool)>,
    whitelist_pairs: &HashSet<(String, String)>,
) -> Result<ExactClusterCompression, ScannerError> {
    let empty = HashMap::new();
    build_exact_cluster_compression_with_cache(
        snapshots,
        path_to_mod_id,
        whitelist_pairs,
        &empty,
        None,
    )
}

/// Compress a complete graph of content-identical candidates into a spanning
/// forest. Exact duplicates are rendered as groups, not one result per pair,
/// so retaining every clique edge only increases CPU and memory use.
pub(super) fn build_exact_cluster_compression_with_cache(
    snapshots: &[ModSnapshot],
    path_to_mod_id: &HashMap<String, (String, bool)>,
    whitelist_pairs: &HashSet<(String, String)>,
    file_hash_cache: &HashMap<String, CachedFileHash>,
    cancel_flag: Option<&AtomicBool>,
) -> Result<ExactClusterCompression, ScannerError> {
    let mut compression = ExactClusterCompression {
        cluster_by_index: vec![None; snapshots.len()],
        ..Default::default()
    };
    let mod_ids: Vec<Option<&str>> = snapshots
        .iter()
        .map(|snapshot| {
            path_to_mod_id
                .get(&exact_location_key_for_path(&snapshot.candidate.path))
                .map(|(mod_id, _)| mod_id.as_str())
        })
        .collect();
    let mut next_cluster_id = 0;

    for layout_group in structurally_equivalent_groups(snapshots) {
        if cancel_flag.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
            compression.cancelled = true;
            return Ok(compression);
        }
        let initial_results: Vec<Option<(usize, HashProfile, Vec<CachedFileHashUpdate>)>> =
            layout_group
                .par_iter()
                .map(|index| {
                    let res = hash_snapshot_with_cache(
                        &snapshots[*index],
                        file_hash_cache,
                        false,
                        cancel_flag,
                    )?;
                    Ok(res.map(|(profile, updates)| (*index, profile, updates)))
                })
                .collect::<Result<_, ScannerError>>()?;
        if initial_results.iter().any(Option::is_none) {
            compression.cancelled = true;
            return Ok(compression);
        }
        let mut initial_profiles: Vec<(usize, HashProfile)> =
            Vec::with_capacity(initial_results.len());
        for (index, profile, updates) in initial_results.into_iter().flatten() {
            initial_profiles.push((index, profile));
            compression.cache_updates.extend(updates);
        }
        let initial_match_groups = matching_profile_groups(&initial_profiles);
        compression.initial_profiles.extend(initial_profiles);

        for initial_match_group in initial_match_groups {
            if cancel_flag.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                compression.cancelled = true;
                return Ok(compression);
            }
            let full_results: Vec<Option<(usize, HashProfile, Vec<CachedFileHashUpdate>)>> =
                initial_match_group
                    .par_iter()
                    .map(|index| {
                        let res = hash_snapshot_with_cache(
                            &snapshots[*index],
                            file_hash_cache,
                            true,
                            cancel_flag,
                        )?;
                        Ok(res.map(|(profile, updates)| (*index, profile, updates)))
                    })
                    .collect::<Result<_, ScannerError>>()?;
            if full_results.iter().any(Option::is_none) {
                compression.cancelled = true;
                return Ok(compression);
            }
            let mut full_profiles: Vec<(usize, HashProfile)> =
                Vec::with_capacity(full_results.len());
            for (index, profile, updates) in full_results.into_iter().flatten() {
                full_profiles.push((index, profile));
                compression.cache_updates.extend(updates);
            }
            let exact_groups = matching_profile_groups(&full_profiles);
            compression.full_profiles.extend(full_profiles);

            for exact_group in exact_groups {
                for &index in &exact_group {
                    compression.cluster_by_index[index] = Some(next_cluster_id);
                }
                let representatives = dedup_hardlinked_representatives(snapshots, &exact_group);
                if representatives.len() >= 2 {
                    for (members, edges) in exact_components_after_whitelist(
                        &representatives,
                        &mod_ids,
                        whitelist_pairs,
                    ) {
                        if component_has_whitelisted_pair(&members, &mod_ids, whitelist_pairs) {
                            compression
                                .isolated_exact_pairs
                                .extend(edges.iter().copied());
                        }
                        compression.spanning_pairs.extend(edges);
                    }
                }
                next_cluster_id += 1;
            }
        }
    }

    Ok(compression)
}

fn dedup_hardlinked_representatives(
    snapshots: &[ModSnapshot],
    exact_group: &[usize],
) -> Vec<usize> {
    let mut reps: Vec<usize> = Vec::with_capacity(exact_group.len());
    for &idx in exact_group {
        let already_represented = reps
            .iter()
            .any(|&rep| are_snapshots_already_hardlinked(&snapshots[rep], &snapshots[idx]));
        if !already_represented {
            reps.push(idx);
        }
    }
    reps
}

pub(super) fn are_snapshots_already_hardlinked(left: &ModSnapshot, right: &ModSnapshot) -> bool {
    if left.files.len() != right.files.len() || left.files.is_empty() {
        return false;
    }
    let right_by_rel: HashMap<&str, &FileEntry> = right
        .files
        .iter()
        .map(|entry| (entry.rel_path.as_str(), entry))
        .collect();

    let mut checked_non_empty = false;
    for lfile in &left.files {
        if lfile.size_bytes == 0 {
            continue;
        }
        let Some(rfile) = right_by_rel.get(lfile.rel_path.as_str()) else {
            return false;
        };
        if rfile.size_bytes != lfile.size_bytes {
            return false;
        }
        let Some(lid) = crate::platform::fs::file_utils::filesystem_identity(&lfile.abs_path)
        else {
            return false;
        };
        let Some(rid) = crate::platform::fs::file_utils::filesystem_identity(&rfile.abs_path)
        else {
            return false;
        };
        if lid != rid {
            return false;
        }
        checked_non_empty = true;
    }
    checked_non_empty
}

fn structurally_equivalent_groups(snapshots: &[ModSnapshot]) -> Vec<Vec<usize>> {
    let mut groups_by_fingerprint: HashMap<String, Vec<Vec<usize>>> = HashMap::new();

    for (index, snapshot) in snapshots.iter().enumerate() {
        if snapshot.files.is_empty() {
            continue;
        }
        let groups = groups_by_fingerprint
            .entry(layout_fingerprint(snapshot))
            .or_default();
        if let Some(group) = groups.iter_mut().find(|members| {
            members
                .first()
                .is_some_and(|first| same_file_layout(&snapshots[*first], snapshot))
        }) {
            group.push(index);
        } else {
            groups.push(vec![index]);
        }
    }

    groups_by_fingerprint
        .into_values()
        .flatten()
        .filter(|members| members.len() > 1)
        .collect()
}

fn layout_fingerprint(snapshot: &ModSnapshot) -> String {
    let mut files: Vec<_> = snapshot.files.iter().collect();
    files.sort_unstable_by(|left, right| left.rel_path.cmp(&right.rel_path));

    let mut hasher = blake3::Hasher::new();
    hasher.update(&(files.len() as u64).to_le_bytes());
    for file in files {
        hasher.update(&(file.rel_path.len() as u64).to_le_bytes());
        hasher.update(file.rel_path.as_bytes());
        hasher.update(&file.size_bytes.to_le_bytes());
    }
    hasher.finalize().to_hex().to_string()
}

fn same_file_layout(left: &ModSnapshot, right: &ModSnapshot) -> bool {
    if left.files.len() != right.files.len() {
        return false;
    }

    let mut left_files: Vec<_> = left.files.iter().collect();
    let mut right_files: Vec<_> = right.files.iter().collect();
    left_files.sort_unstable_by(|first, second| first.rel_path.cmp(&second.rel_path));
    right_files.sort_unstable_by(|first, second| first.rel_path.cmp(&second.rel_path));
    left_files.iter().zip(right_files).all(|(first, second)| {
        first.rel_path == second.rel_path && first.size_bytes == second.size_bytes
    })
}

fn matching_profile_groups(profiles: &[(usize, HashProfile)]) -> Vec<Vec<usize>> {
    let profiles_by_index: HashMap<usize, &HashProfile> = profiles
        .iter()
        .map(|(index, profile)| (*index, profile))
        .collect();
    let mut groups_by_fingerprint: HashMap<String, Vec<Vec<usize>>> = HashMap::new();

    for (index, profile) in profiles {
        if profile.file_hashes.is_empty() {
            continue;
        }
        let groups = groups_by_fingerprint
            .entry(profile_fingerprint(profile))
            .or_default();
        if let Some(group) = groups.iter_mut().find(|members| {
            members.first().is_some_and(|first| {
                profiles_by_index
                    .get(first)
                    .is_some_and(|other| other.file_hashes == profile.file_hashes)
            })
        }) {
            group.push(*index);
        } else {
            groups.push(vec![*index]);
        }
    }

    groups_by_fingerprint
        .into_values()
        .flatten()
        .filter(|members| members.len() > 1)
        .collect()
}

fn profile_fingerprint(profile: &HashProfile) -> String {
    let mut hasher = blake3::Hasher::new();
    for (path, hash) in &profile.file_hashes {
        hasher.update(&(path.len() as u64).to_le_bytes());
        hasher.update(path.as_bytes());
        hasher.update(&(hash.len() as u64).to_le_bytes());
        hasher.update(hash.as_bytes());
    }
    hasher.finalize().to_hex().to_string()
}

type ExactComponent = (Vec<usize>, Vec<(usize, usize)>);

fn exact_components_after_whitelist(
    members: &[usize],
    mod_ids: &[Option<&str>],
    whitelist_pairs: &HashSet<(String, String)>,
) -> Vec<ExactComponent> {
    if whitelist_pairs.is_empty() {
        return vec![(
            members.to_vec(),
            members.windows(2).map(|pair| (pair[0], pair[1])).collect(),
        )];
    }

    let mut unvisited: BTreeSet<usize> = members.iter().copied().collect();
    let mut components = Vec::new();
    while let Some(seed) = unvisited.first().copied() {
        unvisited.remove(&seed);
        let mut queue = VecDeque::from([seed]);
        let mut component_members = vec![seed];
        let mut component_edges = Vec::new();

        while let Some(current) = queue.pop_front() {
            let connected: Vec<usize> = unvisited
                .iter()
                .copied()
                .filter(|candidate| {
                    !pair_is_whitelisted(current, *candidate, mod_ids, whitelist_pairs)
                })
                .collect();
            for candidate in connected {
                unvisited.remove(&candidate);
                component_members.push(candidate);
                component_edges.push((current.min(candidate), current.max(candidate)));
                queue.push_back(candidate);
            }
        }

        if component_has_whitelisted_pair(&component_members, mod_ids, whitelist_pairs) {
            component_edges.clear();
            for (position, &left) in component_members.iter().enumerate() {
                for &right in &component_members[position + 1..] {
                    if !pair_is_whitelisted(left, right, mod_ids, whitelist_pairs) {
                        component_edges.push((left.min(right), left.max(right)));
                    }
                }
            }
        }
        components.push((component_members, component_edges));
    }

    components
}

fn pair_is_whitelisted(
    left: usize,
    right: usize,
    mod_ids: &[Option<&str>],
    whitelist_pairs: &HashSet<(String, String)>,
) -> bool {
    let (Some(left_id), Some(right_id)) = (mod_ids[left], mod_ids[right]) else {
        return false;
    };
    whitelist_pairs.contains(&canonical_pair(left_id, right_id))
}

fn component_has_whitelisted_pair(
    members: &[usize],
    mod_ids: &[Option<&str>],
    whitelist_pairs: &HashSet<(String, String)>,
) -> bool {
    let member_ids: HashSet<&str> = members.iter().filter_map(|index| mod_ids[*index]).collect();
    whitelist_pairs.iter().any(|(left, right)| {
        left != right && member_ids.contains(left.as_str()) && member_ids.contains(right.as_str())
    })
}

pub(super) fn apply_whitelist_filter(
    candidate_pairs: Vec<(usize, usize)>,
    snapshots: &[ModSnapshot],
    path_to_mod_id: &HashMap<String, (String, bool)>,
    whitelist_pairs: &HashSet<(String, String)>,
) -> Vec<(usize, usize)> {
    candidate_pairs
        .into_iter()
        .filter(|(left_index, right_index)| {
            let left_path = exact_location_key_for_path(&snapshots[*left_index].candidate.path);
            let right_path = exact_location_key_for_path(&snapshots[*right_index].candidate.path);

            let Some((left_id, _)) = path_to_mod_id.get(&left_path) else {
                return true;
            };
            let Some((right_id, _)) = path_to_mod_id.get(&right_path) else {
                return true;
            };

            let key = canonical_pair(left_id, right_id);
            !whitelist_pairs.contains(&key)
        })
        .collect()
}

pub(super) async fn fetch_whitelist_pairs(
    db: &SqlitePool,
    game_id: &str,
) -> Result<HashSet<(String, String)>, ScannerError> {
    let rows = crate::modules::duplicates::adapters::sqlite::dedup::get_duplicate_whitelist_pairs(
        db, game_id,
    )
    .await?;

    let mut pairs = HashSet::new();
    for (folder_a_id, folder_b_id) in rows {
        pairs.insert(canonical_pair(&folder_a_id, &folder_b_id));
    }

    Ok(pairs)
}

fn canonical_pair(left: &str, right: &str) -> (String, String) {
    if left <= right {
        (left.to_string(), right.to_string())
    } else {
        (right.to_string(), left.to_string())
    }
}
