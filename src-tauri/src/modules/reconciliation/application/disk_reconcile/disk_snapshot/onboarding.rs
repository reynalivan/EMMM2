use super::{
    collect_scoped_disk_discovery_with_progress, filesystem_identity, list_runtime_dirs,
    push_enabled_ini_warnings, relative_path_string, runtime_dir_name, sort_census_entries,
    DiskDiscoveryScanCounts, DiskDiscoveryTimings, DiskIdentityCensus, DiskIdentityCensusEntry,
    DiskModEntry, DiskObjectEntry, DiskProjection, DiskProjectionError, DiskProjectionResult,
    DiskScopedDiscovery, OnboardingDiscoveryPhase, OnboardingDiscoveryProgress,
    OnboardingDiskDiscovery, ONBOARDING_ROOT_PARALLELISM,
};
use crate::modules::workspace::api::domain::classifier::{
    classify_folder_onboarding_from_scan, scan_folder_strict, NodeType,
};
use crate::modules::workspace::api::domain::normalizer::{
    is_disabled_folder, normalize_display_name,
};
use rayon::prelude::*;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub fn collect_onboarding_disk_discovery(
    mods_path: &Path,
) -> DiskProjectionResult<OnboardingDiskDiscovery> {
    collect_onboarding_disk_discovery_with_progress(mods_path, None)
}

pub fn collect_onboarding_disk_discovery_with_progress(
    mods_path: &Path,
    progress: Option<&(dyn Fn(OnboardingDiscoveryProgress) + Send + Sync)>,
) -> DiskProjectionResult<OnboardingDiskDiscovery> {
    collect_onboarding_disk_discovery_with_progress_and_gate(mods_path, progress, None, None)
}

/// The gate is held only while a small batch of roots is classified. This
/// lets another game's foreground scan take over without discarding roots
/// that were already completed.
pub fn collect_onboarding_disk_discovery_with_progress_and_gate(
    mods_path: &Path,
    progress: Option<&(dyn Fn(OnboardingDiscoveryProgress) + Send + Sync)>,
    gate: Option<&(dyn Fn() -> DiskProjectionResult<Box<dyn Send>> + Send + Sync)>,
    cancelled: Option<&AtomicBool>,
) -> DiskProjectionResult<OnboardingDiskDiscovery> {
    collect_onboarding_disk_discovery_with_parallelism(
        mods_path,
        progress,
        gate,
        cancelled,
        ONBOARDING_ROOT_PARALLELISM,
    )
}

pub(crate) fn collect_onboarding_disk_discovery_with_parallelism(
    mods_path: &Path,
    progress: Option<&(dyn Fn(OnboardingDiscoveryProgress) + Send + Sync)>,
    gate: Option<&(dyn Fn() -> DiskProjectionResult<Box<dyn Send>> + Send + Sync)>,
    cancelled: Option<&AtomicBool>,
    parallelism: NonZeroUsize,
) -> DiskProjectionResult<OnboardingDiskDiscovery> {
    check_onboarding_cancelled(cancelled)?;
    if !mods_path.exists() || !mods_path.is_dir() {
        return Err(DiskProjectionError::SourceUnavailable(format!(
            "Disk Reconcile mods path is unavailable: {}",
            mods_path.display()
        )));
    }

    let top_level_list_started = std::time::Instant::now();
    let top_level_paths = list_runtime_dirs(mods_path)?;
    let mut census_duration = top_level_list_started.elapsed();
    let total_roots = top_level_paths.len();
    if let Some(progress) = progress {
        progress(OnboardingDiscoveryProgress {
            phase: OnboardingDiscoveryPhase::Metadata,
            completed_roots: 0,
            total_roots,
            folders_classified: 0,
            current_root: None,
            is_terminal: false,
        });
        progress(OnboardingDiscoveryProgress {
            phase: OnboardingDiscoveryPhase::Classifying,
            completed_roots: 0,
            total_roots,
            folders_classified: 0,
            current_root: None,
            is_terminal: total_roots == 0,
        });
    }

    let completed_roots = AtomicUsize::new(0);
    let classified_directories = AtomicUsize::new(0);
    let mut roots = Vec::with_capacity(total_roots);
    for batch in top_level_paths.chunks(parallelism.get()) {
        check_onboarding_cancelled(cancelled)?;
        let _permit = gate.map(|acquire| acquire()).transpose()?;
        let child_parallelism = parallelism.get() / batch.len();
        let scanned = batch
            .par_iter()
            .map(|root_path| {
                let root_name = runtime_dir_name(root_path);
                let last_reported_at = Mutex::new(None);
                let activity = OnboardingTraversalProgress {
                    progress,
                    cancelled,
                    completed_roots: &completed_roots,
                    classified_directories: &classified_directories,
                    total_roots,
                    root_name: &root_name,
                    last_reported_at: &last_reported_at,
                };
                let root = collect_onboarding_root_discovery(
                    mods_path,
                    root_path,
                    &classified_directories,
                    &activity,
                    child_parallelism,
                )?;
                check_onboarding_cancelled(cancelled)?;
                let completed = completed_roots.fetch_add(1, Ordering::Relaxed) + 1;
                if let Some(progress) = progress {
                    progress(OnboardingDiscoveryProgress {
                        phase: OnboardingDiscoveryPhase::Classifying,
                        completed_roots: completed,
                        total_roots,
                        folders_classified: classified_directories.load(Ordering::Relaxed),
                        current_root: Some(runtime_dir_name(root_path)),
                        is_terminal: completed == total_roots,
                    });
                }
                Ok(root)
            })
            .collect::<DiskProjectionResult<Vec<_>>>()?;
        roots.extend(scanned);
    }

    let mut census_entries = Vec::new();
    let mut projection = DiskProjection::default();
    let mut ini_warnings = Vec::new();
    let mut classification_duration = Duration::ZERO;
    for root in roots {
        census_duration += root.branch.census_duration;
        classification_duration += root.branch.classification_duration;
        census_entries.extend(root.branch.census_entries);
        projection.objects.push(root.object);
        projection.mods.extend(root.branch.mods);
        ini_warnings.extend(root.branch.ini_warnings);
    }
    sort_census_entries(&mut census_entries);
    let census_directories = census_entries.len();

    Ok(OnboardingDiskDiscovery {
        discovery: DiskScopedDiscovery {
            census: DiskIdentityCensus {
                entries: census_entries,
                top_level_roots: total_roots,
            },
            projection,
            scoped: false,
            scan_counts: DiskDiscoveryScanCounts {
                census_directories,
                classified_roots: total_roots,
                classified_directories: classified_directories.load(Ordering::Relaxed),
            },
            timings: DiskDiscoveryTimings {
                census_ms: duration_ms(census_duration),
                classification_ms: duration_ms(classification_duration),
            },
            ini_warnings,
        },
    })
}

struct OnboardingRootDiscovery {
    object: DiskObjectEntry,
    branch: OnboardingBranchDiscovery,
}

#[derive(Default)]
struct OnboardingBranchDiscovery {
    census_entries: Vec<DiskIdentityCensusEntry>,
    mods: Vec<DiskModEntry>,
    ini_warnings: Vec<String>,
    census_duration: Duration,
    classification_duration: Duration,
}

fn check_onboarding_cancelled(cancelled: Option<&AtomicBool>) -> DiskProjectionResult<()> {
    if cancelled.is_some_and(|flag| flag.load(Ordering::Acquire)) {
        Err(DiskProjectionError::Cancelled)
    } else {
        Ok(())
    }
}

struct OnboardingTraversalProgress<'a> {
    progress: Option<&'a (dyn Fn(OnboardingDiscoveryProgress) + Send + Sync)>,
    cancelled: Option<&'a AtomicBool>,
    completed_roots: &'a AtomicUsize,
    classified_directories: &'a AtomicUsize,
    total_roots: usize,
    root_name: &'a str,
    last_reported_at: &'a Mutex<Option<Instant>>,
}

impl OnboardingTraversalProgress<'_> {
    fn visit(&self) -> DiskProjectionResult<()> {
        check_onboarding_cancelled(self.cancelled)?;
        if self.progress.is_none() {
            return Ok(());
        }
        let mut last_reported_at = self.last_reported_at.lock().map_err(|_| {
            DiskProjectionError::Failed("Onboarding progress lock was poisoned".to_string())
        })?;
        if last_reported_at.is_some_and(|last| last.elapsed() < Duration::from_millis(250)) {
            return Ok(());
        }
        if let Some(progress) = self.progress {
            progress(OnboardingDiscoveryProgress {
                phase: OnboardingDiscoveryPhase::Classifying,
                completed_roots: self.completed_roots.load(Ordering::Relaxed),
                total_roots: self.total_roots,
                folders_classified: self.classified_directories.load(Ordering::Relaxed),
                current_root: Some(self.root_name.to_string()),
                is_terminal: false,
            });
        }
        *last_reported_at = Some(Instant::now());
        check_onboarding_cancelled(self.cancelled)
    }
}

fn collect_onboarding_root_discovery(
    mods_path: &Path,
    root_path: &Path,
    classified_directories: &AtomicUsize,
    activity: &OnboardingTraversalProgress<'_>,
    child_parallelism: usize,
) -> DiskProjectionResult<OnboardingRootDiscovery> {
    check_onboarding_cancelled(activity.cancelled)?;
    let root_name = runtime_dir_name(root_path);
    let object = DiskObjectEntry {
        folder_path: root_name.clone(),
        folder_path_key: crate::shared::path_key::folder_path_key(&root_name, None),
        name: normalize_display_name(&root_name).into_owned(),
        is_disabled: is_disabled_folder(&root_name),
        absolute_path: root_path.to_path_buf(),
        filesystem_identity: filesystem_identity(root_path),
    };
    let mut result = OnboardingRootDiscovery {
        object,
        branch: OnboardingBranchDiscovery {
            census_entries: vec![census_entry(mods_path, root_path)?],
            ..Default::default()
        },
    };
    let object_folder_path_key = result.object.folder_path_key.clone();
    let root_children = timed_runtime_dirs(root_path, &mut result.branch.census_duration)?;
    if child_parallelism == 1 {
        for child_path in root_children {
            collect_onboarding_folder(
                &child_path,
                mods_path,
                &object_folder_path_key,
                &mut result.branch,
                classified_directories,
                activity,
            )?;
        }
    } else {
        // Spare root slots are shared by immediate children; recursion stays serial.
        for batch in root_children.chunks(child_parallelism) {
            check_onboarding_cancelled(activity.cancelled)?;
            let branches = batch
                .par_iter()
                .map(|child_path| {
                    let mut branch = OnboardingBranchDiscovery::default();
                    collect_onboarding_folder(
                        child_path,
                        mods_path,
                        &object_folder_path_key,
                        &mut branch,
                        classified_directories,
                        activity,
                    )?;
                    Ok(branch)
                })
                .collect::<DiskProjectionResult<Vec<_>>>()?;
            for branch in branches {
                result.branch.census_entries.extend(branch.census_entries);
                result.branch.mods.extend(branch.mods);
                result.branch.ini_warnings.extend(branch.ini_warnings);
                result.branch.census_duration += branch.census_duration;
                result.branch.classification_duration += branch.classification_duration;
            }
        }
    }
    Ok(result)
}

fn collect_onboarding_folder(
    path: &Path,
    mods_path: &Path,
    object_folder_path_key: &str,
    result: &mut OnboardingBranchDiscovery,
    classified_directories: &AtomicUsize,
    activity: &OnboardingTraversalProgress<'_>,
) -> DiskProjectionResult<()> {
    check_onboarding_cancelled(activity.cancelled)?;
    result.census_entries.push(census_entry(mods_path, path)?);
    let scan_started = std::time::Instant::now();
    let scan =
        scan_folder_strict(path).map_err(|error| DiskProjectionError::Failed(error.to_string()))?;
    result.census_duration += scan_started.elapsed();
    let classification_started = std::time::Instant::now();
    let (node_type, _reasons, warnings) = classify_folder_onboarding_from_scan(&scan)
        .map_err(|error| DiskProjectionError::Failed(error.to_string()))?;
    push_enabled_ini_warnings(&mut result.ini_warnings, mods_path, path, warnings);
    result.classification_duration += classification_started.elapsed();
    classified_directories.fetch_add(1, Ordering::Relaxed);
    activity.visit()?;

    let children = scan.child_dirs;
    match node_type {
        NodeType::ModPackRoot | NodeType::FlatModRoot | NodeType::VariantContainer => {
            result.mods.push(onboarding_mod_entry(
                mods_path,
                object_folder_path_key,
                path,
            )?);
            for child_path in children {
                collect_onboarding_census_only(&child_path, mods_path, result, activity)?;
            }
        }
        NodeType::InternalAssets => {
            for child_path in children {
                collect_onboarding_census_only(&child_path, mods_path, result, activity)?;
            }
        }
        NodeType::ContainerFolder => {
            for child_path in children {
                collect_onboarding_folder(
                    &child_path,
                    mods_path,
                    object_folder_path_key,
                    result,
                    classified_directories,
                    activity,
                )?;
            }
        }
    }
    Ok(())
}

fn collect_onboarding_census_only(
    path: &Path,
    mods_path: &Path,
    result: &mut OnboardingBranchDiscovery,
    activity: &OnboardingTraversalProgress<'_>,
) -> DiskProjectionResult<()> {
    activity.visit()?;
    result.census_entries.push(census_entry(mods_path, path)?);
    for child_path in timed_runtime_dirs(path, &mut result.census_duration)? {
        collect_onboarding_census_only(&child_path, mods_path, result, activity)?;
    }
    Ok(())
}

fn census_entry(mods_path: &Path, path: &Path) -> DiskProjectionResult<DiskIdentityCensusEntry> {
    let folder_path = relative_path_string(mods_path, path)?;
    Ok(DiskIdentityCensusEntry {
        folder_path_key: crate::shared::path_key::folder_path_key(&folder_path, None),
        raw_name: runtime_dir_name(path),
        absolute_path: path.to_path_buf(),
        folder_path,
    })
}

fn timed_runtime_dirs(path: &Path, duration: &mut Duration) -> DiskProjectionResult<Vec<PathBuf>> {
    let started = std::time::Instant::now();
    let dirs = list_runtime_dirs(path)?;
    *duration += started.elapsed();
    Ok(dirs)
}

fn onboarding_mod_entry(
    mods_path: &Path,
    object_folder_path_key: &str,
    path: &Path,
) -> DiskProjectionResult<DiskModEntry> {
    let folder_path = relative_path_string(mods_path, path)?;
    let raw_name = path
        .file_name()
        .map(|value| value.to_string_lossy().to_string())
        .ok_or_else(|| {
            DiskProjectionError::Failed(format!(
                "Disk Reconcile mod path has no name: {}",
                path.display()
            ))
        })?;
    Ok(DiskModEntry {
        folder_path_key: crate::shared::path_key::folder_path_key(&folder_path, None),
        folder_path,
        object_folder_path_key: object_folder_path_key.to_string(),
        raw_name,
        absolute_path: path.to_path_buf(),
        filesystem_identity: filesystem_identity(path),
    })
}

fn duration_ms(duration: Duration) -> u64 {
    duration.as_millis().min(u128::from(u64::MAX)) as u64
}

/// Rebuild only the changed onboarding roots. The global directory census is
/// still collected by scoped discovery to retain conflict correctness.
pub fn collect_scoped_onboarding_disk_discovery(
    mods_path: &Path,
    changed_roots: &[String],
) -> DiskProjectionResult<OnboardingDiskDiscovery> {
    let discovery =
        collect_scoped_disk_discovery_with_progress(mods_path, changed_roots, true, None)?;
    Ok(OnboardingDiskDiscovery { discovery })
}
