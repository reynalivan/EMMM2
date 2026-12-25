use crate::modules::duplicates::adapters::sqlite::dedup::cache::{
    CachedFileHash, CachedFileHashUpdate,
};
use crate::modules::duplicates::domain::dup_scan::DupScanGroup;
#[cfg(test)]
use crate::modules::workspace::api::scanner::core::walker;
use crate::modules::workspace::api::scanner::core::walker::ModCandidate;
use crate::shared::errors::ScannerError;
use crate::shared::path_key::exact_location_key_for_path;
use rayon::prelude::*;

use sqlx::SqlitePool;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use super::grouping::{build_groups, ScoredPair};
use super::hashing::{hash_snapshot_with_cache, HashProfile};
use super::signals::aggregate_signals;
use super::snapshot::{collect_snapshot_with_cancel, ModSnapshot};

mod clustering;
mod phase1;

#[cfg(test)]
use clustering::build_exact_cluster_compression;
use clustering::{
    apply_whitelist_filter, are_snapshots_already_hardlinked,
    build_exact_cluster_compression_with_cache, fetch_whitelist_pairs,
};
#[cfg(test)]
use phase1::phase1_candidate_filtering;
use phase1::{
    collect_shared_large_asset_pairs, phase1_candidate_filtering_without_exact_cliques,
    phase1_core_asset_candidates,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum DedupScanStatus {
    Completed,
    Cancelled,
}

#[derive(Debug, Clone, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DedupScanOutcome {
    pub status: DedupScanStatus,
    pub groups: Vec<DupScanGroup>,
    #[specta(type = f64)]
    pub total_folders: usize,
}

#[derive(Debug, Clone)]
pub struct DedupScanProgressUpdate {
    pub processed_folders: usize,
    pub total_folders: usize,
    pub current_folder: String,
    pub percent: u8,
}

struct ProgressEmitter<'a> {
    total_folders: usize,
    processed: AtomicUsize,
    last_emit: Mutex<Instant>,
    callback: Option<&'a (dyn Fn(DedupScanProgressUpdate) + Sync)>,
}

impl<'a> ProgressEmitter<'a> {
    fn new(
        total_folders: usize,
        callback: Option<&'a (dyn Fn(DedupScanProgressUpdate) + Sync)>,
    ) -> Self {
        Self {
            total_folders,
            processed: AtomicUsize::new(0),
            last_emit: Mutex::new(Instant::now() - std::time::Duration::from_secs(1)),
            callback,
        }
    }

    fn reset(&self) {
        self.processed.store(0, Ordering::Relaxed);
    }

    fn tick(&self, stage: &str, label: &str, base_percent: u8, span_percent: u8) {
        let Some(callback) = self.callback else {
            return;
        };
        let done = (self.processed.fetch_add(1, Ordering::Relaxed) + 1).min(self.total_folders);
        let is_last = done >= self.total_folders;
        if let Ok(mut guard) = self.last_emit.lock() {
            if !is_last && guard.elapsed().as_millis() < 80 {
                return;
            }
            *guard = Instant::now();
        }
        let ratio = if self.total_folders == 0 {
            1.0
        } else {
            done as f64 / self.total_folders as f64
        };
        let percent = base_percent
            .saturating_add((ratio * f64::from(span_percent)).round() as u8)
            .min(99);
        callback(DedupScanProgressUpdate {
            processed_folders: done,
            total_folders: self.total_folders,
            current_folder: format!("[{stage}] {label}"),
            percent,
        });
    }

    fn emit_stage(&self, stage: &str, label: &str, percent: u8) {
        let Some(callback) = self.callback else {
            return;
        };
        callback(DedupScanProgressUpdate {
            processed_folders: self.total_folders,
            total_folders: self.total_folders,
            current_folder: format!("[{stage}] {label}"),
            percent: percent.min(99),
        });
    }
}

#[cfg(test)]
pub async fn scan_duplicates(
    mods_root: &Path,
    game_id: &str,
    db: &SqlitePool,
    cancel_flag: Arc<AtomicBool>,
) -> Result<DedupScanOutcome, ScannerError> {
    let candidates = walker::scan_mod_folders(mods_root)?;
    scan_duplicates_for_candidates(mods_root, candidates, game_id, db, cancel_flag).await
}

#[cfg_attr(not(test), allow(dead_code))]
pub async fn scan_duplicates_for_candidates(
    mods_root: &Path,
    candidates: Vec<ModCandidate>,
    game_id: &str,
    db: &SqlitePool,
    cancel_flag: Arc<AtomicBool>,
) -> Result<DedupScanOutcome, ScannerError> {
    scan_duplicates_with_progress(mods_root, candidates, game_id, db, cancel_flag, |_| {}).await
}

/// Scan a candidate snapshot that was already enumerated for progress reporting.
/// Reuses persisted `(size, mtime) -> BLAKE3` hashes when unchanged and emits
/// throttled progress updates.
pub async fn scan_duplicates_with_progress<F>(
    mods_root: &Path,
    candidates: Vec<ModCandidate>,
    game_id: &str,
    db: &SqlitePool,
    cancel_flag: Arc<AtomicBool>,
    on_progress: F,
) -> Result<DedupScanOutcome, ScannerError>
where
    F: Fn(DedupScanProgressUpdate) + Send + Sync + 'static,
{
    let mut conn = db.acquire().await?;
    let mod_rows = crate::modules::library::api::sqlite::mods::get_all_mods_id_and_paths_tx(
        &mut conn, game_id,
    )
    .await?;
    drop(conn);

    let total_folders = candidates.len();

    if is_cancelled(&cancel_flag) {
        return Ok(cancelled(total_folders));
    }

    let path_to_mod_id: HashMap<String, (String, bool)> = mod_rows
        .into_iter()
        .map(|(id, folder_path, is_safe)| {
            let absolute = folder_path.resolve(mods_root);
            (exact_location_key_for_path(&absolute), (id, is_safe))
        })
        .collect();
    let whitelist_pairs = fetch_whitelist_pairs(db, game_id).await?;
    let file_hash_cache =
        crate::modules::duplicates::adapters::sqlite::dedup::cache::load_file_hash_cache(db)
            .await
            .unwrap_or_default();

    let cancel_for_blocking = Arc::clone(&cancel_flag);
    let (outcome, cache_updates, seen_keys) = tokio::task::spawn_blocking(move || {
        run_pipeline_blocking_with_cache(
            candidates,
            cancel_for_blocking,
            total_folders,
            path_to_mod_id,
            whitelist_pairs,
            file_hash_cache,
            Some(&on_progress),
        )
    })
    .await??;

    if outcome.status == DedupScanStatus::Completed {
        if !cache_updates.is_empty() {
            if let Err(error) =
                crate::modules::duplicates::adapters::sqlite::dedup::cache::upsert_file_hash_cache(
                    db,
                    &cache_updates,
                )
                .await
            {
                log::warn!("Failed to update duplicate file hash cache: {error}");
            }
        }
        let root_key = exact_location_key_for_path(mods_root);
        if let Err(error) =
            crate::modules::duplicates::adapters::sqlite::dedup::cache::prune_stale_file_hash_cache(
                db, &root_key, &seen_keys,
            )
            .await
        {
            log::warn!("Failed to prune stale duplicate file hash cache: {error}");
        }
    }

    Ok(outcome)
}

#[cfg_attr(not(test), allow(dead_code))]
fn run_pipeline_blocking(
    candidates: Vec<ModCandidate>,
    cancel_flag: Arc<AtomicBool>,
    total_folders: usize,
    path_to_mod_id: HashMap<String, (String, bool)>,
    whitelist_pairs: HashSet<(String, String)>,
) -> Result<DedupScanOutcome, ScannerError> {
    let (outcome, _, _) = run_pipeline_blocking_with_cache(
        candidates,
        cancel_flag,
        total_folders,
        path_to_mod_id,
        whitelist_pairs,
        HashMap::new(),
        None,
    )?;
    Ok(outcome)
}

fn run_pipeline_blocking_with_cache(
    candidates: Vec<ModCandidate>,
    cancel_flag: Arc<AtomicBool>,
    total_folders: usize,
    path_to_mod_id: HashMap<String, (String, bool)>,
    whitelist_pairs: HashSet<(String, String)>,
    file_hash_cache: HashMap<String, CachedFileHash>,
    progress_cb: Option<&(dyn Fn(DedupScanProgressUpdate) + Sync)>,
) -> Result<(DedupScanOutcome, Vec<CachedFileHashUpdate>, HashSet<String>), ScannerError> {
    let emitter = ProgressEmitter::new(total_folders, progress_cb);

    let snapshot_options: Vec<Option<ModSnapshot>> = candidates
        .par_iter()
        .map(|candidate| {
            let result = collect_snapshot_with_cancel(candidate, Some(&cancel_flag));
            emitter.tick("walk", &candidate.display_name, 0, 50);
            result
        })
        .collect::<Result<_, _>>()?;

    if is_cancelled(&cancel_flag) || snapshot_options.iter().any(Option::is_none) {
        return Ok((cancelled(total_folders), Vec::new(), HashSet::new()));
    }
    let snapshots: Vec<ModSnapshot> = snapshot_options.into_iter().flatten().collect();
    let seen_keys: HashSet<String> = snapshots
        .iter()
        .flat_map(|s| {
            s.files
                .iter()
                .map(|f| exact_location_key_for_path(&f.abs_path))
        })
        .collect();

    let mut cache_updates = Vec::new();
    let exact_compression = build_exact_cluster_compression_with_cache(
        &snapshots,
        &path_to_mod_id,
        &whitelist_pairs,
        &file_hash_cache,
        Some(&cancel_flag),
    )?;
    if exact_compression.cancelled || is_cancelled(&cancel_flag) {
        return Ok((cancelled(total_folders), Vec::new(), HashSet::new()));
    }
    cache_updates.extend(exact_compression.cache_updates);

    let mut candidate_pairs = phase1_candidate_filtering_without_exact_cliques(
        &snapshots,
        &exact_compression.cluster_by_index,
    );
    candidate_pairs.extend(phase1_core_asset_candidates(
        &snapshots,
        &exact_compression.cluster_by_index,
    ));
    let (large_asset_pairs, large_asset_cache_updates) = collect_shared_large_asset_pairs(
        &snapshots,
        &exact_compression.cluster_by_index,
        &file_hash_cache,
        Some(&cancel_flag),
    )?;
    if is_cancelled(&cancel_flag) {
        return Ok((cancelled(total_folders), Vec::new(), HashSet::new()));
    }
    cache_updates.extend(large_asset_cache_updates);
    candidate_pairs.extend(large_asset_pairs);
    candidate_pairs.extend(exact_compression.spanning_pairs.iter().copied());
    candidate_pairs.sort_unstable();
    candidate_pairs.dedup();

    let candidate_pairs = apply_whitelist_filter(
        candidate_pairs,
        &snapshots,
        &path_to_mod_id,
        &whitelist_pairs,
    );
    if is_cancelled(&cancel_flag) {
        return Ok((cancelled(total_folders), Vec::new(), HashSet::new()));
    }

    let pair_indices: HashSet<usize> = candidate_pairs.iter().flat_map(|(a, b)| [*a, *b]).collect();
    let mut hash_profiles = exact_compression.initial_profiles;
    let missing_initial_indices: Vec<usize> = pair_indices
        .iter()
        .copied()
        .filter(|index| !hash_profiles.contains_key(index))
        .collect();
    emitter.reset();
    let initial_results: Vec<Option<(usize, HashProfile, Vec<CachedFileHashUpdate>)>> =
        missing_initial_indices
            .par_iter()
            .map(|index| {
                let snapshot = &snapshots[*index];
                let res = hash_snapshot_with_cache(
                    snapshot,
                    &file_hash_cache,
                    false,
                    Some(&cancel_flag),
                )?;
                emitter.tick("hash", &snapshot.candidate.display_name, 50, 30);
                Ok(res.map(|(profile, updates)| (*index, profile, updates)))
            })
            .collect::<Result<_, ScannerError>>()?;
    if is_cancelled(&cancel_flag) || initial_results.iter().any(Option::is_none) {
        return Ok((cancelled(total_folders), Vec::new(), HashSet::new()));
    }
    for (index, profile, updates) in initial_results.into_iter().flatten() {
        hash_profiles.insert(index, profile);
        cache_updates.extend(updates);
    }

    let preliminary_pairs: Vec<ScoredPair> = candidate_pairs
        .into_iter()
        .filter_map(|(left, right)| {
            let left_hash = hash_profiles.get(&left)?;
            let right_hash = hash_profiles.get(&right)?;
            let (score, signals, reason) =
                aggregate_signals(&snapshots[left], &snapshots[right], left_hash, right_hash);
            if score < super::signals::weights::MIN_REPORTED_SCORE {
                return None;
            }
            Some((left, right, score, signals, reason))
        })
        .collect();

    let full_hash_indices: HashSet<usize> = preliminary_pairs
        .iter()
        .filter(|(_, _, score, _, _)| *score == 100)
        .flat_map(|(left, right, _, _, _)| [*left, *right])
        .collect();
    let mut full_hash_profiles = exact_compression.full_profiles;
    let missing_full_indices: Vec<usize> = full_hash_indices
        .iter()
        .copied()
        .filter(|index| !full_hash_profiles.contains_key(index))
        .collect();
    emitter.reset();
    let full_results: Vec<Option<(usize, HashProfile, Vec<CachedFileHashUpdate>)>> =
        missing_full_indices
            .par_iter()
            .map(|index| {
                let snapshot = &snapshots[*index];
                let res =
                    hash_snapshot_with_cache(snapshot, &file_hash_cache, true, Some(&cancel_flag))?;
                emitter.tick("hash", &snapshot.candidate.display_name, 80, 15);
                Ok(res.map(|(profile, updates)| (*index, profile, updates)))
            })
            .collect::<Result<_, ScannerError>>()?;
    if is_cancelled(&cancel_flag) || full_results.iter().any(Option::is_none) {
        return Ok((cancelled(total_folders), Vec::new(), HashSet::new()));
    }
    for (index, profile, updates) in full_results.into_iter().flatten() {
        full_hash_profiles.insert(index, profile);
        cache_updates.extend(updates);
    }

    let scored_pairs: Vec<ScoredPair> = preliminary_pairs
        .into_iter()
        .filter_map(|pair| {
            if pair.2 < 100 {
                return Some(pair);
            }
            let left_hash = full_hash_profiles.get(&pair.0)?;
            let right_hash = full_hash_profiles.get(&pair.1)?;
            let (score, signals, reason) = aggregate_signals(
                &snapshots[pair.0],
                &snapshots[pair.1],
                left_hash,
                right_hash,
            );
            if score == 100
                && are_snapshots_already_hardlinked(&snapshots[pair.0], &snapshots[pair.1])
            {
                return None;
            }
            (score >= super::signals::weights::MIN_REPORTED_SCORE)
                .then_some((pair.0, pair.1, score, signals, reason))
        })
        .collect();

    emitter.emit_stage("group", "Grouping duplicate clusters", 96);
    let groups = build_groups(
        &snapshots,
        &scored_pairs,
        &path_to_mod_id,
        &exact_compression.isolated_exact_pairs,
    );
    if is_cancelled(&cancel_flag) {
        return Ok((cancelled(total_folders), Vec::new(), HashSet::new()));
    }
    Ok((
        DedupScanOutcome {
            status: DedupScanStatus::Completed,
            groups,
            total_folders,
        },
        cache_updates,
        seen_keys,
    ))
}

fn is_cancelled(cancel_flag: &AtomicBool) -> bool {
    cancel_flag.load(Ordering::Relaxed)
}

fn cancelled(total_folders: usize) -> DedupScanOutcome {
    DedupScanOutcome {
        status: DedupScanStatus::Cancelled,
        groups: Vec::new(),
        total_folders,
    }
}

#[cfg(test)]
#[path = "../tests/dedup_scanner_tests.rs"]
mod dedup_scanner_tests;

#[cfg(test)]
#[path = "../tests/dedup_phase1_tests.rs"]
mod dedup_phase1_tests;
