//! One reconcile pass: resolves the game, runs the disk projection, then
//! applies runtime side-effects and builds the result.

use crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::DiskScopedDiscovery;
use crate::modules::reconciliation::application::disk_reconcile::reconcile::{
    reconcile_disk_projection_cancellable, ReconcileDiskProjectionRequest, ReconcileOutcome,
};
use crate::modules::reconciliation::application::disk_reconcile::types::{
    DiskReconcilePhase, DiskReconcileReason, DiskReconcileResult, DiskReconcileScanScope,
    DiskReconcileStatus, DiskReconcileWarning, DiskReconcileWarningKind, PendingRuntimeEffects,
};
use crate::modules::workspace::api::scanner::watcher::ModWatchEvent;
use crate::shared::errors::AppError;

use super::request::DiskReconcileContext;

struct RuntimeEffectsRequest<'a> {
    context: DiskReconcileContext<'a>,
    game_id: &'a str,
    reason: DiskReconcileReason,
    outcome: ReconcileOutcome,
    defer_overlay_sync: bool,
}

fn requested_runtime_effects(
    reason: &DiskReconcileReason,
    status: &DiskReconcileStatus,
    folders_changed: bool,
    objects_changed: bool,
    runtime_file_changed: bool,
    defer_overlay_sync: bool,
) -> PendingRuntimeEffects {
    let applied = status.applied();
    let authority_boundary = matches!(
        reason,
        DiskReconcileReason::StartupBoot | DiskReconcileReason::OnboardingCompleted
    );

    PendingRuntimeEffects {
        collections_dirty: applied
            && (authority_boundary || folders_changed || objects_changed || runtime_file_changed),
        // The first index must publish even for an empty library: the unified
        // status panel is still a valid F7 overlay without any character mod.
        overlay_refresh: !defer_overlay_sync
            && applied
            && (authority_boundary || folders_changed || runtime_file_changed),
    }
}

fn should_settle_runtime_effects(applied: bool, defer_overlay_sync: bool) -> bool {
    applied && !defer_overlay_sync
}

const MAX_FULL_RECONCILE_IPC_ROOTS: usize = 256;

/// Caps root-list payloads emitted for full-library scans so Tauri JSON IPC
/// stays bounded at 10k–100k+ mods. Scoped scans keep exact root lists.
fn cap_full_scan_ipc_lists(
    scan_scope: &DiskReconcileScanScope,
    changed_roots: &mut Vec<String>,
    thumbnail_roots: &mut Vec<String>,
    cleared_selection_paths: &mut Vec<String>,
) {
    if *scan_scope != DiskReconcileScanScope::Full {
        return;
    }
    changed_roots.truncate(MAX_FULL_RECONCILE_IPC_ROOTS);
    thumbnail_roots.truncate(MAX_FULL_RECONCILE_IPC_ROOTS);
    cleared_selection_paths.truncate(MAX_FULL_RECONCILE_IPC_ROOTS);
}

async fn finalize_runtime_effects(request: RuntimeEffectsRequest<'_>) -> DiskReconcileResult {
    let applied = request.outcome.status.applied();
    let current_effects = requested_runtime_effects(
        &request.reason,
        &request.outcome.status,
        request.outcome.folders_changed,
        request.outcome.objects_changed,
        request.outcome.runtime_file_changed,
        request.defer_overlay_sync,
    );
    let settlement = if should_settle_runtime_effects(applied, request.defer_overlay_sync) {
        let pending_effects = request
            .context
            .state
            .stage_runtime_effects(request.game_id, current_effects);
        Some(
            crate::modules::system::api::app::runtime_effects::settle_committed_runtime_effects(
                request.context.state,
                crate::modules::system::api::app::runtime_effects::RuntimeSideEffects {
                    pool: request.context.pool,
                    config: request.context.config,
                    game_id: request.game_id,
                    collections_dirty: pending_effects.collections_dirty,
                    overlay_refresh: pending_effects.overlay_refresh,
                    overlay_cause: match request.reason {
                        DiskReconcileReason::StartupBoot => crate::modules::system::api::app::post_apply::OverlaySyncCause::Startup,
                        DiskReconcileReason::OnboardingCompleted => crate::modules::system::api::app::post_apply::OverlaySyncCause::FirstIndex,
                        DiskReconcileReason::ManualRepair => crate::modules::system::api::app::post_apply::OverlaySyncCause::Recovery,
                        DiskReconcileReason::GameSwitched => crate::modules::system::api::app::post_apply::OverlaySyncCause::GameActivated,
                        DiskReconcileReason::WatcherBatch => crate::modules::system::api::app::post_apply::OverlaySyncCause::EffectiveIniChanged,
                        DiskReconcileReason::InternalMutation => crate::modules::system::api::app::post_apply::OverlaySyncCause::EffectiveModsChanged,
                        DiskReconcileReason::ModsViewEntered | DiskReconcileReason::WindowRefocused => crate::modules::system::api::app::post_apply::OverlaySyncCause::Recovery,
                    },
                    overlay_roots: matches!(request.reason, DiskReconcileReason::WatcherBatch)
                        .then_some(request.outcome.changed_roots.as_slice()),
                },
            )
            .await,
        )
    } else {
        None
    };
    let collections_changed = applied && current_effects.collections_dirty;
    let result_pending_effects = settlement
        .as_ref()
        .map_or(PendingRuntimeEffects::default(), |result| {
            result.pending_runtime_effects
        });
    let mut warnings: Vec<DiskReconcileWarning> = settlement
        .and_then(|result| {
            result.warning.map(|message| DiskReconcileWarning {
                kind: DiskReconcileWarningKind::RuntimeEffectsPending,
                message,
            })
        })
        .into_iter()
        .collect();
    if applied
        && request
            .context
            .config
            .get_settings()
            .safety
            .runtime_safe_mode_for(request.game_id)
        && crate::modules::library::api::sqlite::mods::any_enabled_safe_mode_ineligible_mod(
            request.context.pool,
            request.game_id,
        )
        .await
        .unwrap_or(false)
    {
        warnings.push(DiskReconcileWarning {
            kind: DiskReconcileWarningKind::SafeModeBreach,
            message: "Unsafe or unclassified mods are enabled on disk while Safe Mode is active."
                .to_string(),
        });
    }

    if !request.outcome.ini_warnings.is_empty() {
        const MAX_SHOWN: usize = 2;
        let summarize = |items: &[&str]| -> String {
            let shown: Vec<&str> = items.iter().take(MAX_SHOWN).copied().collect();
            let remaining = items.len().saturating_sub(MAX_SHOWN);
            if remaining > 0 {
                format!("{} (+{remaining} more)", shown.join("; "))
            } else {
                shown.join("; ")
            }
        };
        let mut corrupt_items = Vec::new();
        let mut encoding_items = Vec::new();
        for warning in &request.outcome.ini_warnings {
            if warning.contains("[WARNING] Corrupt INI file:") {
                corrupt_items.push(warning.as_str());
            } else {
                encoding_items.push(warning.as_str());
            }
        }
        if !corrupt_items.is_empty() {
            warnings.push(DiskReconcileWarning {
                kind: DiskReconcileWarningKind::CorruptIniFile,
                message: summarize(&corrupt_items),
            });
        }
        if !encoding_items.is_empty() {
            warnings.push(DiskReconcileWarning {
                kind: DiskReconcileWarningKind::IniEncodingFallback,
                message: summarize(&encoding_items),
            });
        }
    }

    let mut changed_roots = request.outcome.changed_roots;
    let mut thumbnail_roots = request.outcome.thumbnail_roots;
    let mut cleared_selection_paths = request.outcome.cleared_selection_paths;
    cap_full_scan_ipc_lists(
        &request.outcome.scan_scope,
        &mut changed_roots,
        &mut thumbnail_roots,
        &mut cleared_selection_paths,
    );

    DiskReconcileResult {
        game_id: request.game_id.to_string(),
        reconcile_revision: 0,
        reason: request.reason,
        status: request.outcome.status,
        scan_scope: request.outcome.scan_scope,
        error_message: request.outcome.error_message,
        folder_conflicts: request.outcome.folder_conflicts,
        rename_confirmations: request.outcome.rename_confirmations,
        changed_roots,
        objects_changed: request.outcome.objects_changed,
        folders_changed: request.outcome.folders_changed,
        collections_changed,
        runtime_file_changed: request.outcome.runtime_file_changed,
        thumbnail_roots,
        cleared_selection_paths,
        path_updates: request.outcome.path_updates,
        collection_reference_impact: request.outcome.collection_reference_impact,
        change_summary: request.outcome.change_summary,
        pending_runtime_effects: result_pending_effects,
        warnings,
    }
}

pub(super) struct RefreshRequest<'a> {
    pub(super) context: DiskReconcileContext<'a>,
    pub(super) game_id: &'a str,
    pub(super) reason: DiskReconcileReason,
    pub(super) changed_paths: Vec<String>,
    pub(super) force_full: bool,
    pub(super) watcher_events: Vec<ModWatchEvent>,
    pub(super) path_hints: Vec<super::request::DiskReconcilePathHint>,
    pub(super) trusted_mutation_scope: bool,
    pub(super) defer_overlay_sync: bool,
    pub(super) precomputed_discovery: Option<DiskScopedDiscovery>,
    pub(super) cancellation: Option<std::sync::Arc<super::request::ReconcileCancellation>>,
}

pub(super) async fn run_refresh_once(
    request: RefreshRequest<'_>,
) -> Result<DiskReconcileResult, AppError> {
    let settings = request.context.config.get_settings();
    let game = settings
        .games
        .iter()
        .find(|entry| entry.id == request.game_id)
        .ok_or_else(|| {
            AppError::Internal(format!(
                "Game '{}' not found for disk reconcile",
                request.game_id
            ))
        })?;
    let watcher_events = if request.watcher_events.is_empty() {
        None
    } else {
        Some(request.watcher_events.as_slice())
    };
    if let Some(progress) = &request.context.progress_reporter {
        progress.emit(DiskReconcilePhase::DiscoveringRoots, 0, None, None);
    }
    let reconcile = match reconcile_disk_projection_cancellable(
        ReconcileDiskProjectionRequest {
            pool: request.context.pool,
            game_id: request.game_id,
            mods_path: &game.mod_path,
            safe_mode_keywords: &settings.safety.keywords,
            reason: &request.reason,
            changed_paths: &request.changed_paths,
            force_full: request.force_full,
            watcher_events,
            path_hints: &request.path_hints,
            trusted_mutation_scope: request.trusted_mutation_scope,
            progress_reporter: request.context.progress_reporter.clone(),
            precomputed_discovery: request.precomputed_discovery,
        },
        request.cancellation,
    )
    .await
    {
        Ok(reconcile) => reconcile,
        Err(error) => {
            if let Some(progress) = &request.context.progress_reporter {
                progress.emit(DiskReconcilePhase::Failed, 0, None, None);
            }
            return Err(error);
        }
    };

    if let Some(progress) = &request.context.progress_reporter {
        progress.emit(DiskReconcilePhase::Finalizing, 0, None, None);
    }

    let progress_reporter = request.context.progress_reporter.clone();
    let result = finalize_runtime_effects(RuntimeEffectsRequest {
        context: request.context,
        game_id: request.game_id,
        reason: request.reason,
        outcome: reconcile,
        defer_overlay_sync: request.defer_overlay_sync,
    })
    .await;
    if let Some(progress) = &progress_reporter {
        progress.emit(DiskReconcilePhase::Completed, 0, None, None);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_retries_runtime_projection_even_when_disk_rows_are_unchanged() {
        let effects = requested_runtime_effects(
            &DiskReconcileReason::StartupBoot,
            &DiskReconcileStatus::Applied,
            false,
            false,
            false,
            false,
        );

        assert_eq!(
            effects,
            PendingRuntimeEffects {
                collections_dirty: true,
                overlay_refresh: true,
            }
        );
    }

    #[test]
    fn first_index_publishes_the_status_overlay_for_an_empty_library() {
        let effects = requested_runtime_effects(
            &DiskReconcileReason::OnboardingCompleted,
            &DiskReconcileStatus::Applied,
            false,
            false,
            false,
            false,
        );

        assert_eq!(
            effects,
            PendingRuntimeEffects {
                collections_dirty: true,
                overlay_refresh: true,
            }
        );
    }

    #[test]
    fn ordinary_noop_reconcile_does_not_repeat_runtime_effects() {
        let effects = requested_runtime_effects(
            &DiskReconcileReason::ModsViewEntered,
            &DiskReconcileStatus::Applied,
            false,
            false,
            false,
            false,
        );

        assert_eq!(effects, PendingRuntimeEffects::default());
    }

    #[test]
    fn deferred_internal_mutation_never_waits_for_runtime_settlement() {
        assert!(!should_settle_runtime_effects(true, true));
        assert!(should_settle_runtime_effects(true, false));
        assert!(!should_settle_runtime_effects(false, false));
    }

    #[test]
    fn partial_conflict_reconcile_still_refreshes_safe_runtime_effects() {
        let effects = requested_runtime_effects(
            &DiskReconcileReason::WatcherBatch,
            &DiskReconcileStatus::AppliedWithFolderConflicts,
            true,
            false,
            false,
            false,
        );

        assert_eq!(
            effects,
            PendingRuntimeEffects {
                collections_dirty: true,
                overlay_refresh: true,
            }
        );
    }

    #[test]
    fn deferred_root_reconcile_keeps_projection_work_but_not_the_overlay_publish() {
        let effects = requested_runtime_effects(
            &DiskReconcileReason::ManualRepair,
            &DiskReconcileStatus::Applied,
            true,
            true,
            false,
            true,
        );

        assert_eq!(
            effects,
            PendingRuntimeEffects {
                collections_dirty: true,
                overlay_refresh: false,
            }
        );
    }

    #[test]
    fn full_scan_ipc_lists_are_capped_for_massive_libraries() {
        let mut changed: Vec<String> = (0..1000).map(|i| format!("Root{i}")).collect();
        let mut thumbs: Vec<String> = (0..600).map(|i| format!("Root{i}")).collect();
        let mut cleared: Vec<String> = (0..400).map(|i| format!("Root{i}/Mod")).collect();

        cap_full_scan_ipc_lists(
            &DiskReconcileScanScope::Full,
            &mut changed,
            &mut thumbs,
            &mut cleared,
        );

        assert_eq!(changed.len(), MAX_FULL_RECONCILE_IPC_ROOTS);
        assert_eq!(thumbs.len(), MAX_FULL_RECONCILE_IPC_ROOTS);
        assert_eq!(cleared.len(), MAX_FULL_RECONCILE_IPC_ROOTS);
    }

    #[test]
    fn scoped_scan_ipc_lists_are_never_truncated() {
        let mut changed: Vec<String> = (0..300).map(|i| format!("Root{i}")).collect();
        let mut thumbs: Vec<String> = (0..300).map(|i| format!("Root{i}")).collect();
        let mut cleared: Vec<String> = (0..300).map(|i| format!("Root{i}/Mod")).collect();

        cap_full_scan_ipc_lists(
            &DiskReconcileScanScope::Scoped,
            &mut changed,
            &mut thumbs,
            &mut cleared,
        );

        assert_eq!(changed.len(), 300);
        assert_eq!(thumbs.len(), 300);
        assert_eq!(cleared.len(), 300);
    }
}
