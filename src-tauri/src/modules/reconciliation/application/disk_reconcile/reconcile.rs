//! Disk Reconcile keeps the runtime projection aligned with filesystem reality.
//! Do not add MasterDB matching logic here.

use crate::shared::errors::AppError;
use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;

use crate::modules::catalog::api::domain::objects::ObjectRuntimeDescriptor;
use crate::modules::collections::api::domain::collection::CollectionReferenceImpact;
use crate::modules::reconciliation::application::disk_reconcile::change_summary::ChangeSummaryBuilder;
use crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::{
    collect_scoped_disk_discovery_with_progress_cancellable,
    collect_trusted_scoped_disk_discovery_with_progress_cancellable,
    inspect_startup_root_fingerprints, stat_root_with_containers_fingerprint, DiskProjectionError,
    DiskSnapshotProgress, StartupRootFingerprintPlan,
};
use crate::modules::reconciliation::application::disk_reconcile::identity_conflicts::detect_folder_name_conflicts_from_census;
use crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcilePathHint;
use crate::modules::reconciliation::application::disk_reconcile::path_classifier::{
    collect_changed_roots, collect_thumbnail_roots, is_runtime_relevant_file,
};
use crate::modules::reconciliation::application::disk_reconcile::projection_writer::{
    reconcile_projection_in_tx, ProjectionWriteRequest,
};
use crate::modules::reconciliation::application::disk_reconcile::rename_confirmation::detect_rename_confirmations;
use crate::modules::reconciliation::application::disk_reconcile::rename_healer::{
    apply_watcher_rename_hints, WatcherRenameHintsApplyRequest,
};
use crate::modules::reconciliation::application::disk_reconcile::types::{
    DiskReconcileChangeSummary, DiskReconcilePathUpdate, DiskReconcileReason,
    DiskReconcileScanScope, DiskReconcileStatus, FolderNameConflictGroup,
};
use crate::modules::workspace::api::domain::normalizer::normalize_display_name;
use crate::modules::workspace::api::scanner::watcher::ModWatchEvent;

#[derive(Debug, Clone)]
pub struct ReconcileOutcome {
    pub status: DiskReconcileStatus,
    pub scan_scope: DiskReconcileScanScope,
    pub error_message: Option<String>,
    pub folder_conflicts: Vec<FolderNameConflictGroup>,
    pub rename_confirmations: Vec<
        crate::modules::reconciliation::application::disk_reconcile::types::RenameConfirmationGroup,
    >,
    pub changed_roots: Vec<String>,
    pub thumbnail_roots: Vec<String>,
    pub objects_changed: bool,
    pub folders_changed: bool,
    pub runtime_file_changed: bool,
    pub cleared_selection_paths: Vec<String>,
    pub path_updates: Vec<DiskReconcilePathUpdate>,
    pub collection_reference_impact: CollectionReferenceImpact,
    pub change_summary: DiskReconcileChangeSummary,
    pub ini_warnings: Vec<String>,
}

pub struct ReconcileDiskProjectionRequest<'a> {
    pub pool: &'a sqlx::SqlitePool,
    pub game_id: &'a str,
    pub mods_path: &'a Path,
    pub safe_mode_keywords: &'a [String],
    pub reason: &'a DiskReconcileReason,
    pub changed_paths: &'a [String],
    pub force_full: bool,
    pub watcher_events: Option<&'a [ModWatchEvent]>,
    pub path_hints: &'a [DiskReconcilePathHint],
    pub trusted_mutation_scope: bool,
    pub progress_reporter:
        Option<Arc<crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileProgressReporter>>,
    /// A complete discovery captured by the onboarding session watcher.
    /// Generic reconciliation always leaves this unset and scans disk itself.
    pub precomputed_discovery: Option<
        crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::DiskScopedDiscovery,
    >,
}

/// Reserve SQLite's sole writer slot before projection reads can need an
/// upgrade, which prevents a concurrent runtime writer from causing SQLITE_BUSY.
pub(crate) async fn begin_projection_write_transaction(
    pool: &sqlx::SqlitePool,
) -> Result<sqlx::Transaction<'static, sqlx::Sqlite>, AppError> {
    Ok(pool.begin_with("BEGIN IMMEDIATE").await?)
}

fn collect_nested_containers_by_root<'a, I>(mod_folder_paths: I) -> HashMap<String, Vec<String>>
where
    I: IntoIterator<Item = &'a str>,
{
    let mut sets: HashMap<String, BTreeSet<String>> = HashMap::new();
    for raw in mod_folder_paths {
        let normalized = raw.replace('\\', "/");
        let parts: Vec<&str> = normalized
            .split('/')
            .filter(|part| !part.is_empty())
            .collect();
        if parts.len() <= 2 {
            continue;
        }
        let entry = sets.entry(parts[0].to_string()).or_default();
        for depth in 2..parts.len() {
            entry.insert(parts[..depth].join("/"));
        }
    }
    sets.into_iter()
        .map(|(root, dirs)| (root, dirs.into_iter().collect()))
        .collect()
}

fn should_run_scoped_disk_reconcile(
    reason: &DiskReconcileReason,
    changed_roots: &[String],
) -> bool {
    if changed_roots.is_empty() {
        return false;
    }

    matches!(
        reason,
        DiskReconcileReason::WatcherBatch | DiskReconcileReason::InternalMutation
    )
}

fn has_mods_root_event(mods_path: &Path, changed_paths: &[String]) -> bool {
    changed_paths.iter().any(|changed_path| {
        let path = Path::new(changed_path);
        path == mods_path
            || path
                .to_string_lossy()
                .eq_ignore_ascii_case(&mods_path.to_string_lossy())
    })
}

fn runtime_roots(descriptors: &[ObjectRuntimeDescriptor]) -> BTreeSet<String> {
    descriptors
        .iter()
        .map(|entry| entry.folder_path.clone())
        .collect()
}

fn merge_changed_roots(
    changed_roots: &[String],
    before_roots: &BTreeSet<String>,
    after_roots: &BTreeSet<String>,
) -> Vec<String> {
    let mut roots: BTreeSet<String> = changed_roots.iter().cloned().collect();
    roots.extend(before_roots.symmetric_difference(after_roots).cloned());
    roots.into_iter().collect()
}

/// The mods root disappeared or could not be read. Everything the caller
/// already computed from the change list still stands; nothing was written.
fn source_unavailable(
    error_message: String,
    changed_roots: Vec<String>,
    thumbnail_roots: Vec<String>,
    runtime_file_changed: bool,
    change_summary: DiskReconcileChangeSummary,
) -> ReconcileOutcome {
    ReconcileOutcome {
        status: DiskReconcileStatus::SourceUnavailable,
        scan_scope: DiskReconcileScanScope::None,
        error_message: Some(error_message),
        folder_conflicts: Vec::new(),
        rename_confirmations: Vec::new(),
        changed_roots,
        thumbnail_roots,
        objects_changed: false,
        folders_changed: false,
        runtime_file_changed,
        cleared_selection_paths: Vec::new(),
        path_updates: Vec::new(),
        collection_reference_impact: CollectionReferenceImpact::default(),
        change_summary,
        ini_warnings: Vec::new(),
    }
}

fn collect_runtime_file_changed(changed_paths: &[String]) -> bool {
    changed_paths
        .iter()
        .any(|value| is_runtime_relevant_file(Path::new(value)))
}

fn internal_mutation_rename_evidence(
    mods_path: &Path,
    changed_paths: &[String],
) -> Vec<ModWatchEvent> {
    let mut paths_by_identity = std::collections::BTreeMap::<String, Vec<&str>>::new();
    for changed_path in changed_paths {
        let path = Path::new(changed_path);
        let Ok(relative) = path.strip_prefix(mods_path) else {
            continue;
        };
        let key = crate::shared::path_key::folder_path_key(&relative.to_string_lossy(), None);
        let paths = paths_by_identity.entry(key).or_default();
        if !paths
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(changed_path))
        {
            paths.push(changed_path);
        }
    }

    paths_by_identity
        .into_values()
        .filter_map(|paths| {
            if paths.len() != 2 {
                return None;
            }
            let existing = paths
                .iter()
                .filter(|path| Path::new(path).exists())
                .copied()
                .collect::<Vec<_>>();
            let missing = paths
                .iter()
                .filter(|path| !Path::new(path).exists())
                .copied()
                .collect::<Vec<_>>();
            if existing.len() != 1 || missing.len() != 1 {
                return None;
            }
            Some(ModWatchEvent::Renamed {
                from: missing[0].to_string(),
                to: existing[0].to_string(),
            })
        })
        .collect()
}

fn record_runtime_modifications(
    mods_path: &Path,
    changed_paths: &[String],
    change_summary: &mut ChangeSummaryBuilder,
) {
    let mut seen_parents = BTreeSet::new();

    for changed_path in changed_paths {
        if !is_runtime_relevant_file(Path::new(changed_path)) {
            continue;
        }

        let Ok(relative) = Path::new(changed_path).strip_prefix(mods_path) else {
            continue;
        };

        // The mod a runtime file belongs to is the folder containing it —
        // fixed-index components misname an ini sitting directly in an object
        // root (reports the file) or nested under a container (reports the
        // container). A file directly in the mods root has no parent folder.
        let Some(parent) = relative
            .parent()
            .filter(|value| !value.as_os_str().is_empty())
        else {
            continue;
        };
        if !seen_parents.insert(parent.to_path_buf()) {
            continue;
        }

        if let Some(folder_name) = parent.file_name() {
            change_summary
                .record_mod_modified(&normalize_display_name(&folder_name.to_string_lossy()));
        }
    }
}

/// Disk Reconcile updates the runtime projection from filesystem reality only.
/// Runtime-discovered folders remain `Other` until the explicit Deep Match Scanner runs.
pub async fn reconcile_disk_projection(
    request: ReconcileDiskProjectionRequest<'_>,
) -> Result<ReconcileOutcome, AppError> {
    reconcile_disk_projection_cancellable(request, None).await
}

pub(crate) async fn reconcile_disk_projection_cancellable(
    request: ReconcileDiskProjectionRequest<'_>,
    cancellation: Option<
        Arc<crate::modules::reconciliation::application::disk_reconcile::orchestrator::ReconcileCancellation>,
    >,
) -> Result<ReconcileOutcome, AppError> {
    let reconcile_started = std::time::Instant::now();
    let ReconcileDiskProjectionRequest {
        pool,
        game_id,
        mods_path,
        safe_mode_keywords,
        reason,
        changed_paths,
        force_full,
        watcher_events,
        path_hints,
        trusted_mutation_scope,
        progress_reporter,
        precomputed_discovery,
    } = request;

    // A durable toggle journal stores canonical Windows endpoints. Keep the
    // whole trusted batch in that namespace, including physical scanner joins;
    // never canonicalize historical source paths that no longer exist.
    let trusted_root = trusted_mutation_scope
        .then(|| super::super::toggle_projection::projection_physical_path(mods_path))
        .transpose()?;
    let mods_path = trusted_root.as_deref().unwrap_or(mods_path);
    let trusted_paths = trusted_mutation_scope
        .then(|| {
            changed_paths
                .iter()
                .map(|path| {
                    super::super::toggle_projection::projection_physical_path(Path::new(path))
                        .map(|path| path.to_string_lossy().into_owned())
                })
                .collect::<std::io::Result<Vec<_>>>()
        })
        .transpose()?;
    let changed_paths = trusted_paths.as_deref().unwrap_or(changed_paths);

    let mut changed_roots = collect_changed_roots(mods_path, changed_paths);
    let mut thumbnail_roots = collect_thumbnail_roots(mods_path, changed_paths);
    let mut image_invalidations = Vec::new();
    let mut folder_invalidations = BTreeSet::new();
    for changed_path in changed_paths {
        let path = Path::new(changed_path);
        if crate::modules::reconciliation::application::disk_reconcile::path_classifier::is_thumbnail_path(path) {
            image_invalidations.push(path.to_path_buf());
        } else if path.extension().is_none() || path.is_dir() {
            folder_invalidations.insert(changed_path.clone());
        }
    }
    if !folder_invalidations.is_empty() {
        let dir_paths: Vec<String> = folder_invalidations.iter().cloned().collect();
        for root in collect_changed_roots(mods_path, &dir_paths) {
            if !thumbnail_roots.contains(&root) {
                thumbnail_roots.push(root);
            }
        }
    }
    if !image_invalidations.is_empty() || !folder_invalidations.is_empty() {
        let folder_paths: Vec<String> = folder_invalidations.into_iter().collect();
        tokio::task::spawn_blocking(move || {
            for path in image_invalidations {
                crate::platform::images::thumbnail_cache::ThumbnailCache::invalidate(&path);
            }
            for folder in folder_paths {
                crate::platform::images::thumbnail_cache::ThumbnailCache::invalidate_folder(
                    &folder,
                );
            }
        })
        .await
        .map_err(|error| AppError::Io(error.to_string()))?;
    }
    let runtime_file_changed = collect_runtime_file_changed(changed_paths);
    let mut effective_watcher_events = watcher_events.unwrap_or_default().to_vec();
    if trusted_mutation_scope {
        for event in &mut effective_watcher_events {
            if let ModWatchEvent::Renamed { from, to } = event {
                *from = super::super::toggle_projection::projection_physical_path(Path::new(from))?
                    .to_string_lossy()
                    .into_owned();
                *to = super::super::toggle_projection::projection_physical_path(Path::new(to))?
                    .to_string_lossy()
                    .into_owned();
            }
        }
    }
    effective_watcher_events.extend(path_hints.iter().map(|hint| ModWatchEvent::Renamed {
        from: mods_path.join(&hint.old_path).to_string_lossy().to_string(),
        to: mods_path.join(&hint.new_path).to_string_lossy().to_string(),
    }));
    if matches!(reason, DiskReconcileReason::InternalMutation) {
        effective_watcher_events
            .extend(internal_mutation_rename_evidence(mods_path, changed_paths));
    }
    if !mods_path.exists() || !mods_path.is_dir() {
        return Ok(source_unavailable(
            format!(
                "Disk Reconcile mods path is unavailable: {}",
                mods_path.display()
            ),
            changed_roots,
            thumbnail_roots,
            runtime_file_changed,
            ChangeSummaryBuilder::default().build(),
        ));
    }

    let thumbnail_only_watcher_batch = !force_full
        && matches!(reason, DiskReconcileReason::WatcherBatch)
        && !changed_paths.is_empty()
        && changed_paths.iter().all(|path| {
            crate::modules::reconciliation::application::disk_reconcile::path_classifier::is_thumbnail_path(Path::new(path))
        });
    if thumbnail_only_watcher_batch {
        return Ok(ReconcileOutcome {
            status: DiskReconcileStatus::Applied,
            scan_scope: DiskReconcileScanScope::ThumbnailOnly,
            error_message: None,
            folder_conflicts: Vec::new(),
            rename_confirmations: Vec::new(),
            changed_roots,
            thumbnail_roots,
            objects_changed: false,
            folders_changed: false,
            runtime_file_changed: false,
            cleared_selection_paths: Vec::new(),
            path_updates: Vec::new(),
            collection_reference_impact: CollectionReferenceImpact::default(),
            change_summary: DiskReconcileChangeSummary::default(),
            ini_warnings: Vec::new(),
        });
    }

    let mods_root_event = has_mods_root_event(mods_path, changed_paths);
    let should_reconcile = force_full
        || mods_root_event
        || !matches!(reason, DiskReconcileReason::WatcherBatch)
        || !changed_roots.is_empty();

    let mut objects_changed = false;
    let mut folders_changed = false;
    let mut cleared_selection_paths = Vec::new();
    let mut path_updates = Vec::new();
    let mut collection_reference_impact = CollectionReferenceImpact::default();
    let mut change_summary = ChangeSummaryBuilder::default();
    let mut folder_conflicts = Vec::new();
    let mut rename_confirmations = Vec::new();
    let mut scan_scope = DiskReconcileScanScope::None;
    let mut ini_warnings = Vec::new();

    if runtime_file_changed {
        record_runtime_modifications(mods_path, changed_paths, &mut change_summary);
    }

    if should_reconcile {
        let mut incremental_scoped = false;
        if precomputed_discovery.is_none()
            && matches!(reason, DiskReconcileReason::StartupBoot)
            && !force_full
            && !mods_root_event
            && changed_roots.is_empty()
            && effective_watcher_events.is_empty()
        {
            let cached_rows: Vec<(String, Option<i64>, Option<i64>)> = sqlx::query_as(
                "SELECT folder_path, dir_mtime_ns, dir_entry_count FROM objects WHERE game_id = ?",
            )
            .bind(game_id)
            .fetch_all(pool)
            .await
            .unwrap_or_default();
            let all_fingerprinted = !cached_rows.is_empty()
                && cached_rows
                    .iter()
                    .all(|(_, mtime, count)| mtime.is_some() && count.is_some());
            if all_fingerprinted {
                let projection_count: i64 = sqlx::query_scalar(
                    "SELECT COUNT(*) FROM object_runtime_projection WHERE game_id = ?",
                )
                .bind(game_id)
                .fetch_one(pool)
                .await
                .unwrap_or(0);
                if projection_count == cached_rows.len() as i64 {
                    let cached_roots: HashMap<String, (i64, i64)> = cached_rows
                        .into_iter()
                        .filter_map(|(folder_path, mtime, count)| {
                            Some((folder_path, (mtime?, count?)))
                        })
                        .collect();
                    let mod_paths: Option<Vec<String>> = match sqlx::query_scalar(
                        "SELECT folder_path FROM mods WHERE game_id = ?",
                    )
                    .bind(game_id)
                    .fetch_all(pool)
                    .await
                    {
                        Ok(paths) => Some(paths),
                        Err(err) => {
                            log::warn!(
                                    "Skipping startup fingerprint fast-path for '{game_id}': failed to query mod paths: {err}"
                                );
                            None
                        }
                    };
                    let plan = if let Some(mod_paths) = mod_paths {
                        let nested_containers =
                            collect_nested_containers_by_root(mod_paths.iter().map(String::as_str));
                        let check_path = mods_path.to_path_buf();
                        let roots_for_check = cached_roots.clone();
                        if let Some(cancellation) = &cancellation {
                            cancellation
                                .run_blocking(move |_| {
                                    inspect_startup_root_fingerprints(
                                        &check_path,
                                        &roots_for_check,
                                        &nested_containers,
                                    )
                                })
                                .await?
                        } else {
                            tokio::task::spawn_blocking(move || {
                                inspect_startup_root_fingerprints(
                                    &check_path,
                                    &roots_for_check,
                                    &nested_containers,
                                )
                            })
                            .await?
                        }
                    } else {
                        Ok(StartupRootFingerprintPlan::FullScanRequired)
                    };
                    let root_count = cached_roots.len();
                    match plan {
                        Ok(StartupRootFingerprintPlan::AllClean) => {
                            log::info!(
                                "disk reconcile timing game_id={} reason={:?} scan_scope=None incremental_clean=true cached_roots={} total_ms={}",
                                game_id,
                                reason,
                                root_count,
                                reconcile_started.elapsed().as_millis(),
                            );
                            return Ok(ReconcileOutcome {
                                status: DiskReconcileStatus::Applied,
                                scan_scope: DiskReconcileScanScope::None,
                                error_message: None,
                                folder_conflicts: Vec::new(),
                                rename_confirmations: Vec::new(),
                                changed_roots: Vec::new(),
                                thumbnail_roots: Vec::new(),
                                objects_changed: false,
                                folders_changed: false,
                                runtime_file_changed,
                                cleared_selection_paths: Vec::new(),
                                path_updates: Vec::new(),
                                collection_reference_impact: CollectionReferenceImpact::default(),
                                change_summary: change_summary.build(),
                                ini_warnings: Vec::new(),
                            });
                        }
                        Ok(StartupRootFingerprintPlan::DirtyRoots(dirty_roots)) => {
                            log::info!(
                                "disk reconcile incremental startup game_id={} dirty_roots={}/{}",
                                game_id,
                                dirty_roots.len(),
                                root_count,
                            );
                            changed_roots = dirty_roots;
                            incremental_scoped = true;
                        }
                        Ok(StartupRootFingerprintPlan::FullScanRequired) => {}
                        Err(DiskProjectionError::Cancelled) => return Err(AppError::Cancelled),
                        Err(DiskProjectionError::SourceUnavailable(message)) => {
                            return Ok(source_unavailable(
                                message,
                                changed_roots,
                                thumbnail_roots,
                                runtime_file_changed,
                                change_summary.build(),
                            ));
                        }
                        Err(error) => return Err(AppError::Internal(error.into_message())),
                    }
                }
            }
        }

        let discovery = if let Some(discovery) = precomputed_discovery {
            discovery
        } else {
            let requested_scoped = incremental_scoped
                || (!force_full
                    && !mods_root_event
                    && should_run_scoped_disk_reconcile(reason, &changed_roots));
            // Discovery reads the global directory-name census, then strictly
            // classifies only changed roots unless that census proves a cross-root
            // identity ambiguity. All filesystem work remains on the blocking pool.
            let snapshot_path = mods_path.to_path_buf();
            let snapshot_roots = changed_roots.clone();
            let snapshot_progress = progress_reporter.clone();
            let run_snapshot = move |cancel: Option<&std::sync::atomic::AtomicBool>| {
                let on_progress = |progress: DiskSnapshotProgress| {
                    if let Some(reporter) = &snapshot_progress {
                        reporter.emit(
                            crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcilePhase::ScanningRoots,
                            progress.completed_roots as u64,
                            Some(progress.total_roots as u64),
                            progress.current_root,
                        );
                    }
                };
                if (trusted_mutation_scope || incremental_scoped) && requested_scoped {
                    collect_trusted_scoped_disk_discovery_with_progress_cancellable(
                        &snapshot_path,
                        &snapshot_roots,
                        Some(&on_progress),
                        cancel,
                    )
                } else {
                    collect_scoped_disk_discovery_with_progress_cancellable(
                        &snapshot_path,
                        &snapshot_roots,
                        requested_scoped,
                        Some(&on_progress),
                        cancel,
                    )
                }
            };
            let snapshot = if let Some(cancellation) = &cancellation {
                cancellation
                    .run_blocking(move |cancel| run_snapshot(Some(cancel)))
                    .await?
            } else {
                tokio::task::spawn_blocking(move || run_snapshot(None)).await?
            };
            match snapshot {
                Ok(value) => value,
                Err(DiskProjectionError::Cancelled) => return Err(AppError::Cancelled),
                Err(DiskProjectionError::SourceUnavailable(message)) => {
                    return Ok(source_unavailable(
                        message,
                        changed_roots,
                        thumbnail_roots,
                        runtime_file_changed,
                        change_summary.build(),
                    ));
                }
                Err(error) => return Err(AppError::Internal(error.into_message())),
            }
        };
        let scoped = discovery.scoped;
        let scan_counts = discovery.scan_counts;
        let discovery_timings = discovery.timings;
        scan_scope = if scoped {
            DiskReconcileScanScope::Scoped
        } else {
            DiskReconcileScanScope::Full
        };
        let census = discovery.census;
        let mut projection = discovery.projection;
        ini_warnings = discovery.ini_warnings;
        let scope_root_keys = changed_roots
            .iter()
            .map(|root| crate::shared::path_key::canonical_name_key(root))
            .collect::<Vec<_>>();
        let before_descriptors = if scoped {
            crate::modules::catalog::api::sqlite::object::get_runtime_descriptors_for_folder_path_keys(
                pool,
                game_id,
                &scope_root_keys,
            )
            .await?
        } else {
            crate::modules::catalog::api::sqlite::object::get_runtime_descriptors(pool, game_id)
                .await?
        };
        let projection_started = std::time::Instant::now();
        if force_full {
            crate::platform::images::thumbnail_cache::ThumbnailCache::clear_memory();
            thumbnail_roots = projection
                .objects
                .iter()
                .map(|entry| entry.folder_path.clone())
                .collect();
        }
        if let Some(reporter) = &progress_reporter {
            reporter.emit(
                crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcilePhase::Projecting,
                0,
                None,
                None,
            );
        }

        folder_conflicts = detect_folder_name_conflicts_from_census(game_id, &census);
        let (mut protected_object_keys, mut protected_mod_keys) = if folder_conflicts.is_empty() {
            (
                std::collections::HashSet::new(),
                std::collections::HashSet::new(),
            )
        } else {
            let object_keys_by_path = projection
                .objects
                .iter()
                .map(|entry| {
                    (
                        entry.absolute_path.to_string_lossy().into_owned(),
                        entry.folder_path_key.as_str(),
                    )
                })
                .collect::<HashMap<_, _>>();
            let mod_keys_by_path = projection
                .mods
                .iter()
                .map(|entry| {
                    (
                        entry.absolute_path.to_string_lossy().into_owned(),
                        entry.folder_path_key.as_str(),
                    )
                })
                .collect::<HashMap<_, _>>();
            let protected_objects = folder_conflicts
                .iter()
                .flat_map(|group| group.candidates.iter())
                .filter_map(|candidate| {
                    object_keys_by_path
                        .get(candidate.path.as_str())
                        .map(|key| (*key).to_string())
                })
                .collect::<std::collections::HashSet<_>>();
            let protected_mods = folder_conflicts
                .iter()
                .flat_map(|group| group.candidates.iter())
                .filter_map(|candidate| {
                    mod_keys_by_path
                        .get(candidate.path.as_str())
                        .map(|key| (*key).to_string())
                })
                .collect::<std::collections::HashSet<_>>();
            (protected_objects, protected_mods)
        };
        let mut mod_key_counts = HashMap::<&str, usize>::with_capacity(projection.mods.len());
        for disk_mod in &projection.mods {
            *mod_key_counts.entry(&disk_mod.folder_path_key).or_default() += 1;
        }
        protected_mod_keys.extend(
            mod_key_counts
                .into_iter()
                .filter(|(_, count)| *count > 1)
                .map(|(key, _)| key.to_string()),
        );
        // Ambiguous identities are read-only until resolved. Do not choose a
        // writable DB representative for a duplicated normalized mod key:
        // omitting every candidate preserves any prior row through the
        // protected-key prune guards and avoids inserting the same stable ID
        // twice during onboarding.
        projection
            .objects
            .retain(|entry| !protected_object_keys.contains(&entry.folder_path_key));
        projection.mods.retain(|entry| {
            !protected_object_keys.contains(&entry.object_folder_path_key)
                && !protected_mod_keys.contains(&entry.folder_path_key)
        });
        let rename_detection = detect_rename_confirmations(
            pool,
            game_id,
            mods_path,
            &projection,
            &effective_watcher_events,
            scoped.then_some(scope_root_keys.as_slice()),
        )
        .await?;
        protected_object_keys.extend(rename_detection.protected_object_keys);
        protected_mod_keys.extend(rename_detection.protected_mod_keys);
        rename_confirmations = rename_detection.groups;
        // Rename ambiguity protects only the candidate keys returned by the
        // scoped detector. The same writer transaction still converges every
        // unrelated object and mod in this snapshot.
        projection
            .objects
            .retain(|entry| !protected_object_keys.contains(&entry.folder_path_key));
        projection.mods.retain(|entry| {
            !protected_object_keys.contains(&entry.object_folder_path_key)
                && !protected_mod_keys.contains(&entry.folder_path_key)
        });
        // Keep the write input coherent with the full preflight snapshot.
        // Pruning remains scoped below, but identity transitions (including
        // cross-root swaps) must be able to see every physical folder.
        let projection = &projection;
        // Read mod metadata (`info.json`) off the SQLite writer lock before `BEGIN IMMEDIATE`,
        // skipping unchanged files whose mtime matches the persisted DB sentinel.
        let cached_info_mtimes: std::collections::HashMap<String, i64> = if projection
            .mods
            .is_empty()
        {
            std::collections::HashMap::new()
        } else if scoped && projection.mods.len() <= 150 {
            let mut qb = sqlx::QueryBuilder::<sqlx::Sqlite>::new(
                "SELECT folder_path_key, info_json_mtime_ns FROM mods WHERE game_id = ",
            );
            qb.push_bind(game_id)
                .push(" AND info_json_mtime_ns IS NOT NULL AND folder_path_key IN (");
            let mut sep = qb.separated(", ");
            for m in &projection.mods {
                sep.push_bind(&m.folder_path_key);
            }
            sep.push_unseparated(")");
            qb.build_query_as::<(String, i64)>()
                .fetch_all(pool)
                .await
                .unwrap_or_default()
                .into_iter()
                .collect()
        } else {
            sqlx::query_as::<_, (String, i64)>(
                    "SELECT folder_path_key, info_json_mtime_ns FROM mods WHERE game_id = ? AND info_json_mtime_ns IS NOT NULL",
                )
                .bind(game_id)
                .fetch_all(pool)
                .await
                .unwrap_or_default()
                .into_iter()
                .collect()
        };
        let precomputed_metadata =
            super::projection_writer::observe_metadata_batch_cancellable_cached(
                &projection.mods,
                &cached_info_mtimes,
                cancellation.as_ref(),
            )
            .await?;
        // Compute updated root directory fingerprints off the SQLite writer lock so the next
        // StartupBoot can skip unchanged roots in O(objects). Only cache when clean (no conflicts
        // or pending rename confirmations) so unresolved ambiguities are always re-checked.
        let computed_root_fingerprints: Vec<(String, i64, i64)> =
            if folder_conflicts.is_empty() && rename_confirmations.is_empty() {
                let fp_mods_path = mods_path.to_path_buf();
                let object_roots: Vec<(String, String)> = projection
                    .objects
                    .iter()
                    .map(|entry| (entry.folder_path.clone(), entry.folder_path_key.clone()))
                    .collect();
                let nested_containers = collect_nested_containers_by_root(
                    projection
                        .mods
                        .iter()
                        .map(|entry| entry.folder_path.as_str()),
                );
                tokio::task::spawn_blocking(move || {
                    use rayon::prelude::*;
                    object_roots
                        .par_iter()
                        .filter_map(|(root_name, folder_path_key)| {
                            let containers = nested_containers
                                .get(root_name)
                                .map(Vec::as_slice)
                                .unwrap_or(&[]);
                            let (mtime_ns, entry_count) = stat_root_with_containers_fingerprint(
                                &fp_mods_path,
                                root_name,
                                containers,
                            )?;
                            Some((folder_path_key.clone(), mtime_ns, entry_count))
                        })
                        .collect::<Vec<_>>()
                })
                .await
                .unwrap_or_else(|err| {
                    log::warn!("Failed to compute root fingerprints for '{game_id}': {err}");
                    Vec::new()
                })
            } else {
                Vec::new()
            };
        let mut tx = begin_projection_write_transaction(pool).await?;

        if !effective_watcher_events.is_empty() {
            apply_watcher_rename_hints(WatcherRenameHintsApplyRequest {
                conn: &mut tx,
                game_id,
                mods_path,
                safe_mode_keywords,
                watcher_events: &effective_watcher_events,
                protected_object_keys: &protected_object_keys,
                protected_mod_keys: &protected_mod_keys,
                path_updates: &mut path_updates,
                collection_reference_impact: &mut collection_reference_impact,
                change_summary: &mut change_summary,
            })
            .await?;
        }

        let report_projection_progress = |phase, completed, total| {
            if let Some(reporter) = &progress_reporter {
                reporter.emit(phase, completed, total, None);
            }
        };
        let write_outcome = reconcile_projection_in_tx(
            &mut tx,
            ProjectionWriteRequest {
                game_id,
                mods_path,
                safe_mode_keywords,
                projection,
                changed_roots: &changed_roots,
                scoped,
                force_full,
                path_updates: &mut path_updates,
                collection_reference_impact: &mut collection_reference_impact,
                change_summary: &mut change_summary,
                protected_object_keys: &protected_object_keys,
                protected_mod_keys: &protected_mod_keys,
                metadata_observations: Some(&precomputed_metadata),
                on_progress: Some(&report_projection_progress),
            },
        )
        .await?;

        let read_model_started = std::time::Instant::now();
        if scoped {
            crate::modules::workspace::api::sqlite::runtime_projection::refresh_projection_for_object_ids_tx(
                &mut tx,
                game_id,
                write_outcome.touched_object_ids.iter().cloned(),
            )
            .await?;
        } else {
            crate::modules::workspace::api::sqlite::runtime_projection::rebuild_game_projection_tx(
                &mut tx, game_id,
            )
            .await?;
        }
        if !folder_conflicts.is_empty() || !rename_confirmations.is_empty() {
            // Invalidate persisted fingerprints whenever ambiguities remain so
            // StartupBoot re-checks disk even on coarse filesystem mtime ticks.
            if scoped && !scope_root_keys.is_empty() {
                for root_key in &scope_root_keys {
                    sqlx::query(
                        "UPDATE objects SET dir_mtime_ns = NULL, dir_entry_count = NULL \
                         WHERE game_id = ? AND folder_path_key = ?",
                    )
                    .bind(game_id)
                    .bind(root_key)
                    .execute(&mut *tx)
                    .await?;
                }
            } else {
                sqlx::query(
                    "UPDATE objects SET dir_mtime_ns = NULL, dir_entry_count = NULL \
                     WHERE game_id = ?",
                )
                .bind(game_id)
                .execute(&mut *tx)
                .await?;
            }
        } else {
            for chunk in computed_root_fingerprints.chunks(150) {
                let mut qb = sqlx::QueryBuilder::<sqlx::Sqlite>::new(
                    "UPDATE objects SET dir_mtime_ns = CASE folder_path_key ",
                );
                for (folder_path_key, dir_mtime_ns, _) in chunk {
                    qb.push("WHEN ")
                        .push_bind(folder_path_key)
                        .push(" THEN ")
                        .push_bind(*dir_mtime_ns)
                        .push(" ");
                }
                qb.push("END, dir_entry_count = CASE folder_path_key ");
                for (folder_path_key, _, dir_entry_count) in chunk {
                    qb.push("WHEN ")
                        .push_bind(folder_path_key)
                        .push(" THEN ")
                        .push_bind(*dir_entry_count)
                        .push(" ");
                }
                qb.push("END WHERE game_id = ")
                    .push_bind(game_id)
                    .push(" AND folder_path_key IN (");
                let mut sep = qb.separated(", ");
                for (folder_path_key, _, _) in chunk {
                    sep.push_bind(folder_path_key);
                }
                sep.push_unseparated(")");
                qb.build().execute(&mut *tx).await?;
            }
        }
        let read_model_time = read_model_started.elapsed();
        let commit_started = std::time::Instant::now();
        tx.commit().await?;
        if !write_outcome.pending_skin_checks.is_empty() {
            super::projection_writer::apply_pending_skin_inference_after_commit(
                pool,
                game_id,
                mods_path,
                &write_outcome.pending_skin_checks,
            )
            .await?;
        }
        if write_outcome.objects_changed
            || write_outcome.folders_changed
            || !path_updates.is_empty()
        {
            if scoped && !changed_roots.is_empty() {
                let mut invalidation_roots: BTreeSet<String> =
                    changed_roots.iter().cloned().collect();
                for update in &path_updates {
                    for raw_path in [&update.from, &update.to] {
                        if let Some(root) = raw_path
                            .split(['/', '\\'])
                            .find(|segment| !segment.is_empty())
                        {
                            invalidation_roots.insert(root.to_string());
                        }
                    }
                }
                let invalidation_vec: Vec<String> = invalidation_roots.into_iter().collect();
                crate::modules::workspace::api::explorer::listing::invalidate_listing_snapshots_for_changed_roots(
                    mods_path,
                    &invalidation_vec,
                );
            } else {
                crate::modules::workspace::api::explorer::listing::invalidate_listing_snapshots_for_root(
                    mods_path,
                );
            }
        }
        if write_outcome.objects_removed {
            crate::modules::workspace::api::scanner::master_db::committed_object_removal();
        }
        log::info!(
            "disk projection phases game_id={} initial_index_us={} identity_us={} objects_us={} mods_us={} metadata_within_mods_us={} finalization_us={} read_model_us={} commit_us={}",
            game_id,
            write_outcome.timings.initial_index.as_micros(),
            write_outcome.timings.identity.as_micros(),
            write_outcome.timings.objects.as_micros(),
            write_outcome.timings.mods.as_micros(),
            write_outcome.timings.metadata_within_mods.as_micros(),
            write_outcome.timings.finalization.as_micros(),
            read_model_time.as_micros(),
            commit_started.elapsed().as_micros(),
        );
        let db_projection_ms = projection_started
            .elapsed()
            .as_millis()
            .min(u128::from(u64::MAX)) as u64;
        log::info!(
            "disk reconcile timing game_id={} reason={:?} scan_scope={:?} full_scan_count={} affected_roots={} census_directories={} classified_roots={} classified_directories={} db_object_rows_loaded={} db_mod_rows_loaded={} census_ms={} classification_ms={} db_projection_ms={} total_ms={}",
            game_id,
            reason,
            scan_scope,
            usize::from(scan_scope == DiskReconcileScanScope::Full),
            changed_roots.len(),
            scan_counts.census_directories,
            scan_counts.classified_roots,
            scan_counts.classified_directories,
            write_outcome.db_object_rows_loaded,
            write_outcome.db_mod_rows_loaded,
            discovery_timings.census_ms,
            discovery_timings.classification_ms,
            db_projection_ms,
            reconcile_started.elapsed().as_millis(),
        );

        objects_changed = write_outcome.objects_changed;
        folders_changed = write_outcome.folders_changed;

        let after_descriptors = if scoped {
            crate::modules::catalog::api::sqlite::object::get_runtime_descriptors_for_folder_path_keys(
                pool,
                game_id,
                &scope_root_keys,
            )
            .await?
        } else {
            crate::modules::catalog::api::sqlite::object::get_runtime_descriptors(pool, game_id)
                .await?
        };

        // Both the cleared-selection diff and the changed-root merge compare the
        // same two descriptor sets; build each set once.
        let before_roots = runtime_roots(&before_descriptors);
        let after_roots = runtime_roots(&after_descriptors);
        cleared_selection_paths = before_roots.difference(&after_roots).cloned().collect();

        if objects_changed || folders_changed {
            changed_roots = merge_changed_roots(&changed_roots, &before_roots, &after_roots);
        }
    }

    Ok(ReconcileOutcome {
        status: if !rename_confirmations.is_empty() {
            DiskReconcileStatus::NeedsRenameConfirmation
        } else if folder_conflicts.is_empty() {
            DiskReconcileStatus::Applied
        } else {
            DiskReconcileStatus::AppliedWithFolderConflicts
        },
        scan_scope,
        error_message: None,
        folder_conflicts,
        rename_confirmations,
        changed_roots,
        thumbnail_roots,
        objects_changed,
        folders_changed,
        runtime_file_changed,
        cleared_selection_paths,
        path_updates,
        collection_reference_impact,
        change_summary: change_summary.build(),
        ini_warnings,
    })
}
