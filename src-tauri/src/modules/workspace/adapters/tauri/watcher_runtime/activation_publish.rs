use super::emit_reconcile_result_for_current_session;
use super::prewarm::prewarm_inactive_games;
use crate::modules::reconciliation::application::disk_reconcile::orchestrator::{
    ActivationAuthority, DiskReconcileState, InitialRecoveryOutcome,
};
use crate::modules::reconciliation::application::disk_reconcile::types::{
    DiskReconcileResult, DiskReconcileStatus, GameActivationPhase, GameActivationStatus,
    OnboardingIndexingBackgroundPhase,
};
use crate::modules::system::application::telemetry::{
    TelemetryErrorCode, TelemetryEvent, TelemetryOperation, TelemetryOutcome, TelemetrySink,
};
use crate::modules::workspace::application::scanner::watcher::lifecycle::{
    activation_publication_allowed, activation_result_is_accepted, WatcherActivation,
};
use crate::modules::workspace::application::scanner::watcher::{
    WatcherSession, WatcherState, WatcherSuppressor,
};
use tauri::{Emitter, Manager};

pub(super) fn enqueue_telemetry(
    app: &tauri::AppHandle,
    events: impl IntoIterator<Item = TelemetryEvent>,
) {
    if !app
        .state::<crate::modules::settings::application::config::ConfigService>()
        .get_settings()
        .diagnostics
        .telemetry_enabled
    {
        return;
    }
    if let Some(sink) = app.try_state::<TelemetrySink>() {
        sink.inner().try_enqueue(events);
    }
}

pub(super) fn emit_watcher_reconcile_telemetry(
    app: &tauri::AppHandle,
    outcome: TelemetryOutcome,
    error_code: TelemetryErrorCode,
) {
    enqueue_telemetry(
        app,
        [
            TelemetryEvent::new(TelemetryOperation::Watcher, outcome, error_code),
            TelemetryEvent::new(TelemetryOperation::Reconcile, outcome, error_code),
        ],
    );
}

fn settle_pending_onboarding_indexing_after_activation(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    game_id: &str,
    result: &DiskReconcileResult,
) {
    let phase = if result.status.applied() {
        OnboardingIndexingBackgroundPhase::Ready
    } else {
        OnboardingIndexingBackgroundPhase::NeedsAttention
    };
    let sessions = app.state::<
        crate::modules::reconciliation::application::disk_reconcile::onboarding_session::OnboardingIndexingSessionStore,
    >();
    let Some(status) = sessions.set_background_phase_for_game(game_id, phase) else {
        return;
    };
    if let Err(error) = app.emit("onboarding_indexing:background_status", status) {
        log::debug!("Could not emit activation onboarding indexing status: {error}");
    }
    if !result.status.applied() {
        return;
    }
    let pool = pool.clone();
    let game_id = game_id.to_string();
    tauri::async_runtime::spawn(async move {
        if let Err(error) = crate::modules::reconciliation::application::disk_reconcile::onboarding_recovery::remove_pending_game_id(
            &pool,
            &game_id,
        )
        .await
        {
            log::warn!("Could not clear completed onboarding game after activation: {error}");
        }
    });
}

fn emit_activation_result_with_current_authority(
    app: &tauri::AppHandle,
    game_id: &str,
    activation: WatcherActivation,
    result: &DiskReconcileResult,
    authority: ActivationAuthority,
) {
    let phase = match result.status {
        DiskReconcileStatus::Applied | DiskReconcileStatus::AppliedWithFolderConflicts => {
            GameActivationPhase::Ready
        }
        DiskReconcileStatus::SourceUnavailable => GameActivationPhase::SourceUnavailable,
        DiskReconcileStatus::NeedsRenameConfirmation => GameActivationPhase::Failed,
    };
    let is_ready = matches!(phase, GameActivationPhase::Ready);
    let runtime_sync_generation = is_ready.then(|| {
        crate::modules::reconciliation::api::enqueue_runtime_sync_with_authority(
            app,
            app.state::<sqlx::SqlitePool>().inner(),
            game_id,
            crate::modules::reconciliation::api::RuntimeSyncCause::GameActivated,
            authority,
        )
    });
    let status = GameActivationStatus {
        game_id: Some(game_id.to_string()),
        generation: activation.activation_generation,
        phase,
        reconcile_revision: Some(result.reconcile_revision),
        runtime_sync_generation,
        error: result.error_message.clone(),
    };
    if let Err(error) = app.emit("game_activation:status", status) {
        log::warn!("Could not emit game activation status: {error}");
    }
    if is_ready {
        prewarm_inactive_games(app, game_id, activation.activation_generation);
    }
}

pub(crate) enum RecoveredActivationPublication {
    Published,
    Retry,
    Superseded,
}

pub(crate) fn publish_activation_outcome(
    app: &tauri::AppHandle,
    game_id: &str,
    session: &WatcherSession,
    suppressor: &WatcherSuppressor,
    mods_root: &std::path::Path,
    activation: WatcherActivation,
    result: &DiskReconcileResult,
) -> RecoveredActivationPublication {
    if !app.state::<WatcherState>().is_current_session(session) {
        return RecoveredActivationPublication::Superseded;
    }
    let state = app.state::<DiskReconcileState>();
    if !state.initial_recovery_generation_is_current(game_id, activation.recovery_generation) {
        return RecoveredActivationPublication::Superseded;
    }
    let Some(authority) =
        state.activation_authority_for_generation(game_id, activation.activation_generation)
    else {
        return RecoveredActivationPublication::Superseded;
    };
    let coordinator = app.state::<crate::modules::mutation::coordinator::MutationCoordinator>();
    let pool = app.state::<sqlx::SqlitePool>();
    authority
        .with_current(|| {
            if !state.initial_recovery_generation_is_current(game_id, activation.recovery_generation)
            {
                return RecoveredActivationPublication::Superseded;
            }
            let validate_ready = || {
                activation_result_is_accepted(
                    state.inner(),
                    suppressor,
                    coordinator.inner(),
                    game_id,
                    mods_root,
                    session,
                    result,
                )
            };
            if !activation_publication_allowed(result, validate_ready) {
                return RecoveredActivationPublication::Retry;
            }
            if !emit_reconcile_result_for_current_session(app, session, result.clone()) {
                return RecoveredActivationPublication::Superseded;
            }
            if !activation_publication_allowed(result, validate_ready) {
                return RecoveredActivationPublication::Retry;
            }
            if !state.initial_recovery_generation_is_current(game_id, activation.recovery_generation)
            {
                return RecoveredActivationPublication::Superseded;
            }
            state.finish_initial_recovery(
                game_id,
                activation.recovery_generation,
                InitialRecoveryOutcome::Completed(Box::new(result.clone())),
            );
            settle_pending_onboarding_indexing_after_activation(app, pool.inner(), game_id, result);
            emit_activation_result_with_current_authority(
                app,
                game_id,
                activation,
                result,
                authority.clone(),
            );
            RecoveredActivationPublication::Published
        })
        .unwrap_or(RecoveredActivationPublication::Superseded)
}
