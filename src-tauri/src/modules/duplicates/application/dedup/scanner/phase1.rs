use rayon::prelude::*;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::modules::duplicates::adapters::sqlite::dedup::cache::{
    CachedFileHash, CachedFileHashUpdate,
};
use crate::shared::errors::ScannerError;
use crate::shared::path_key::exact_location_key_for_path;

use super::super::hashing::{partial_blake3_hash, PARTIAL_HASH_THRESHOLD_BYTES};
use super::super::signals::weights as w;
use super::super::size_ratio;
use super::super::snapshot::{is_core_mod_file, FileEntry, ModSnapshot};

fn same_exact_cluster(clusters: &[Option<usize>], left: usize, right: usize) -> bool {
    clusters
        .get(left)
        .copied()
        .flatten()
        .is_some_and(|cluster| clusters.get(right).copied().flatten() == Some(cluster))
}

#[cfg(test)]
pub(super) fn phase1_candidate_filtering(snapshots: &[ModSnapshot]) -> Vec<(usize, usize)> {
    phase1_candidate_filtering_without_exact_cliques(snapshots, &[])
}

pub(super) fn phase1_candidate_filtering_without_exact_cliques(
    snapshots: &[ModSnapshot],
    exact_cluster_by_index: &[Option<usize>],
) -> Vec<(usize, usize)> {
    let mut by_file_count: Vec<usize> = (0..snapshots.len())
        .filter(|index| !snapshots[*index].files.is_empty())
        .collect();
    by_file_count.sort_unstable_by_key(|index| snapshots[*index].files.len());

    let mut pairs = Vec::new();
    for (position, &left) in by_file_count.iter().enumerate() {
        let left_count = snapshots[left].files.len();
        for &right in &by_file_count[position + 1..] {
            if snapshots[right].files.len() - left_count > w::CANDIDATE_FILE_COUNT_WINDOW {
                break;
            }
            if same_exact_cluster(exact_cluster_by_index, left, right) {
                continue;
            }
            let ratio = size_ratio(
                snapshots[left].total_size_bytes,
                snapshots[right].total_size_bytes,
            );
            if ratio < w::CANDIDATE_MIN_SIZE_RATIO {
                continue;
            }
            pairs.push((left.min(right), left.max(right)));
        }
    }

    pairs.sort_unstable();
    pairs
}

pub(super) fn phase1_core_asset_candidates(
    snapshots: &[ModSnapshot],
    exact_cluster_by_index: &[Option<usize>],
) -> Vec<(usize, usize)> {
    let core_stats: Vec<(usize, u64, bool)> = snapshots
        .iter()
        .map(|snapshot| {
            let mut count = 0usize;
            let mut bytes = 0u64;
            let mut has_noise = false;
            for file in &snapshot.files {
                if is_core_mod_file(file) {
                    count += 1;
                    bytes = bytes.saturating_add(file.size_bytes);
                } else {
                    has_noise = true;
                }
            }
            (count, bytes, has_noise)
        })
        .collect();

    let mut by_core_count: Vec<usize> = (0..snapshots.len())
        .filter(|index| core_stats[*index].0 > 0)
        .collect();
    by_core_count.sort_unstable_by_key(|index| core_stats[*index].0);

    let mut pairs = Vec::new();
    for (position, &left) in by_core_count.iter().enumerate() {
        let (left_count, left_bytes, left_noise) = core_stats[left];
        for &right in &by_core_count[position + 1..] {
            let (right_count, right_bytes, right_noise) = core_stats[right];
            if right_count - left_count > w::CANDIDATE_FILE_COUNT_WINDOW {
                break;
            }
            if !left_noise && !right_noise {
                continue;
            }
            if same_exact_cluster(exact_cluster_by_index, left, right) {
                continue;
            }
            if size_ratio(left_bytes, right_bytes) < w::CANDIDATE_MIN_SIZE_RATIO {
                continue;
            }
            pairs.push((left.min(right), left.max(right)));
        }
    }
    pairs
}

type SharedAssetPairsResult = (Vec<(usize, usize)>, Vec<CachedFileHashUpdate>);

pub(super) fn collect_shared_large_asset_pairs(
    snapshots: &[ModSnapshot],
    exact_cluster_by_index: &[Option<usize>],
    file_hash_cache: &HashMap<String, CachedFileHash>,
    cancel_flag: Option<&AtomicBool>,
) -> Result<SharedAssetPairsResult, ScannerError> {
    let mut by_size: HashMap<u64, Vec<(usize, &FileEntry)>> = HashMap::new();
    for (snap_index, snapshot) in snapshots.iter().enumerate() {
        for file in &snapshot.files {
            if file.size_bytes >= PARTIAL_HASH_THRESHOLD_BYTES {
                by_size
                    .entry(file.size_bytes)
                    .or_default()
                    .push((snap_index, file));
            }
        }
    }

    let colliding_files: Vec<(usize, &FileEntry)> = by_size
        .into_values()
        .filter(|entries| {
            entries.len() > 1
                && entries
                    .first()
                    .is_some_and(|(first, _)| entries.iter().any(|(other, _)| other != first))
        })
        .flatten()
        .collect();

    if colliding_files.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }

    type HashedFileEntry = Option<(usize, u64, String, Option<CachedFileHashUpdate>)>;
    let hashed_entries: Vec<HashedFileEntry> = colliding_files
        .par_iter()
        .map(|(snap_index, file)| {
            if cancel_flag.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                return Ok(None);
            }
            let path_key = exact_location_key_for_path(&file.abs_path);
            let cached = file_hash_cache.get(&path_key).filter(|entry| {
                file.modified_ns != 0
                    && entry.modified_ns == file.modified_ns
                    && entry.file_size == file.size_bytes
            });
            if let Some(partial) = cached.and_then(|entry| entry.partial_blake3.as_ref()) {
                return Ok(Some((*snap_index, file.size_bytes, partial.clone(), None)));
            }
            let computed = partial_blake3_hash(&file.abs_path)?;
            let update = (file.modified_ns != 0).then(|| CachedFileHashUpdate {
                path_key,
                file_size: file.size_bytes,
                modified_ns: file.modified_ns,
                partial_blake3: Some(computed.clone()),
                full_blake3: None,
            });
            Ok(Some((*snap_index, file.size_bytes, computed, update)))
        })
        .collect::<Result<_, ScannerError>>()?;

    if cancel_flag.is_some_and(|flag| flag.load(Ordering::Relaxed))
        || hashed_entries.iter().any(Option::is_none)
    {
        return Ok((Vec::new(), Vec::new()));
    }

    let mut groups_by_key: HashMap<(u64, String), Vec<usize>> = HashMap::new();
    let mut cache_updates = Vec::new();
    for (snap_index, size, partial, update) in hashed_entries.into_iter().flatten() {
        if let Some(entry) = update {
            cache_updates.push(entry);
        }
        groups_by_key
            .entry((size, partial))
            .or_default()
            .push(snap_index);
    }

    let mut pairs = Vec::new();
    for mut owners in groups_by_key.into_values() {
        owners.sort_unstable();
        owners.dedup();
        if owners.len() < 2 {
            continue;
        }
        for (pos, &left) in owners.iter().enumerate() {
            for &right in &owners[pos + 1..] {
                if same_exact_cluster(exact_cluster_by_index, left, right) {
                    continue;
                }
                pairs.push((left, right));
            }
        }
    }

    Ok((pairs, cache_updates))
}
