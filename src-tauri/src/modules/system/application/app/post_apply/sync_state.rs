use super::*;

pub(super) fn sync_lock_for_game(game_id: &str) -> Result<Arc<tokio::sync::Mutex<()>>, AppError> {
    let locks = KEYVIEWER_SYNC_LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut locks = locks.lock().map_err(|_| {
        AppError::Internal("KeyViewer sync lock was poisoned; restart the application".to_string())
    })?;
    Ok(locks
        .entry(game_id.to_string())
        .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
        .clone())
}

pub(super) fn request_sync_revision_with_request(
    game_id: &str,
    request: RuntimeSyncRequest,
    reload_required: bool,
) -> Result<u64, AppError> {
    if let RuntimeSyncRequest::Scoped { changes } = &request {
        validate_scoped_changes(changes)?;
    }
    let revisions = KEYVIEWER_SYNC_REVISIONS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut revisions = revisions.lock().map_err(|_| {
        AppError::Internal(
            "KeyViewer sync revision state was poisoned; restart the application".to_string(),
        )
    })?;
    let state = revisions
        .entry(game_id.to_string())
        .or_insert_with(|| RuntimeSyncRevisionState {
            revision: 0,
            pending: None,
            reload_required: false,
        });
    state.revision = state.revision.saturating_add(1);
    state.reload_required |= reload_required;
    state.pending = Some(match state.pending.take() {
        Some(pending) => {
            if matches!(
                (&pending, &request),
                (
                    RuntimeSyncRequest::Scoped { .. },
                    RuntimeSyncRequest::ScopedRoots { .. }
                ) | (
                    RuntimeSyncRequest::ScopedRoots { .. },
                    RuntimeSyncRequest::Scoped { .. }
                )
            ) {
                log::debug!(
                    "RuntimeScope game_id={game_id} publication_revision={} reason=mixed_mod_and_subtree outcome=full",
                    state.revision
                );
            }
            pending.merge_pending(request)
        }
        None => request,
    });
    Ok(state.revision)
}

#[cfg(test)]
pub(super) fn request_sync_revision(game_id: &str) -> Result<u64, AppError> {
    request_sync_revision_with_request(game_id, RuntimeSyncRequest::Full, true)
}

/// Reserve an explicit full-recovery generation for backward-compatible
/// callers. Full requests dominate any unprocessed incremental request.
#[cfg(test)]
pub(crate) fn reserve_overlay_sync_revision(game_id: &str) -> Result<u64, AppError> {
    request_sync_revision(game_id)
}

/// Reserve a generation carrying its incremental mod scope. Queue adapters can
/// store only the returned revision; the request remains process-local and is
/// merged with any older scope superseded by the latest-wins queue.
pub fn reserve_overlay_sync_revision_for_request(
    game_id: &str,
    request: RuntimeSyncRequest,
) -> Result<u64, AppError> {
    request_sync_revision_with_request(game_id, request, true)
}

pub(crate) fn reserve_overlay_sync_revision_for_cause(
    game_id: &str,
    request: RuntimeSyncRequest,
    cause: OverlaySyncCause,
) -> Result<u64, AppError> {
    request_sync_revision_with_request(game_id, request, cause.requires_game_reload())
}

pub(super) fn is_current_sync_revision(game_id: &str, revision: u64) -> Result<bool, AppError> {
    let revisions = KEYVIEWER_SYNC_REVISIONS.get_or_init(|| Mutex::new(HashMap::new()));
    let revisions = revisions.lock().map_err(|_| {
        AppError::Internal(
            "KeyViewer sync revision state was poisoned; restart the application".to_string(),
        )
    })?;
    Ok(revisions
        .get(game_id)
        .is_some_and(|current| current.revision == revision))
}

pub(super) fn sync_request_for_revision(
    game_id: &str,
    revision: u64,
) -> Result<Option<RuntimeSyncRequest>, AppError> {
    let revisions = KEYVIEWER_SYNC_REVISIONS.get_or_init(|| Mutex::new(HashMap::new()));
    let revisions = revisions.lock().map_err(|_| {
        AppError::Internal(
            "KeyViewer sync revision state was poisoned; restart the application".to_string(),
        )
    })?;
    Ok(revisions.get(game_id).and_then(|state| {
        (state.revision == revision)
            .then(|| state.pending.clone())
            .flatten()
    }))
}

pub(super) fn settle_sync_request(game_id: &str, revision: u64) -> Result<(), AppError> {
    settle_sync_request_with_reload(game_id, revision, false)
}

pub(super) fn settle_sync_request_with_reload(
    game_id: &str,
    revision: u64,
    reload_recorded: bool,
) -> Result<(), AppError> {
    let revisions = KEYVIEWER_SYNC_REVISIONS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut revisions = revisions.lock().map_err(|_| {
        AppError::Internal(
            "KeyViewer sync revision state was poisoned; restart the application".to_string(),
        )
    })?;
    if let Some(state) = revisions.get_mut(game_id) {
        if state.revision == revision {
            state.pending = None;
            if reload_recorded {
                state.reload_required = false;
            }
        }
    }
    Ok(())
}

pub(super) fn runtime_sync_request_is_current(
    game_id: &str,
    expected_sync_revision: Option<u64>,
    activation_authority: Option<&ActivationAuthority>,
) -> Result<bool, AppError> {
    if let Some(revision) = expected_sync_revision {
        if !is_current_sync_revision(game_id, revision)? {
            return Ok(false);
        }
    }
    Ok(activation_authority.is_none_or(|authority| authority.with_current(|| ()).is_some()))
}

pub(super) fn commit_if_current_sync_revision<T>(
    game_id: &str,
    revision: u64,
    activation_authority: Option<&ActivationAuthority>,
    commit: impl FnOnce() -> Result<T, AppError>,
) -> Result<Option<T>, AppError> {
    let revisions = KEYVIEWER_SYNC_REVISIONS.get_or_init(|| Mutex::new(HashMap::new()));
    let revisions = revisions.lock().map_err(|_| {
        AppError::Internal(
            "KeyViewer sync revision state was poisoned; restart the application".to_string(),
        )
    })?;
    if revisions
        .get(game_id)
        .is_none_or(|current| current.revision != revision)
    {
        return Ok(None);
    }
    match activation_authority {
        Some(authority) => authority.with_current(commit).transpose(),
        None => commit().map(Some),
    }
}

pub(crate) fn superseded_sync_result(cause: OverlaySyncCause) -> RuntimeSyncResult {
    RuntimeSyncResult {
        cause,
        publication: RuntimeSyncPublication::Superseded,
        reload: RuntimeReloadOutcome::NotRequired,
        failure: None,
    }
}

pub(super) fn publication_status(result: &RuntimeSyncResult) -> RuntimeSyncPublicationStatus {
    match result.publication {
        RuntimeSyncPublication::Published => RuntimeSyncPublicationStatus::Published,
        RuntimeSyncPublication::Unchanged => RuntimeSyncPublicationStatus::Unchanged,
        RuntimeSyncPublication::Skipped | RuntimeSyncPublication::Superseded => {
            RuntimeSyncPublicationStatus::Skipped
        }
        RuntimeSyncPublication::FailedBeforePublish => RuntimeSyncPublicationStatus::Failed,
    }
}

pub(super) fn reload_status_and_binding(
    result: &RuntimeSyncResult,
) -> (RuntimeReloadStatus, Option<String>) {
    match &result.reload {
        RuntimeReloadOutcome::NotRequired => (RuntimeReloadStatus::NotRequired, None),
        RuntimeReloadOutcome::ReloadSent { binding } => {
            (RuntimeReloadStatus::Sent, Some(binding.clone()))
        }
        RuntimeReloadOutcome::NeedsManualReload { binding, .. } => {
            (RuntimeReloadStatus::Manual, binding.clone())
        }
    }
}

pub(super) fn record_runtime_sync_result(game_id: &str, result: &RuntimeSyncResult) {
    let snapshots = KEYVIEWER_RUNTIME_SYNC_SNAPSHOTS.get_or_init(|| Mutex::new(HashMap::new()));
    let Ok(mut snapshots) = snapshots.lock() else {
        log::warn!("KeyViewer runtime diagnostics could not record a sync result");
        return;
    };
    let (mut reload, mut reload_binding) = reload_status_and_binding(result);
    if result.failure.is_some() {
        if let Some(previous) = snapshots
            .get(game_id)
            .filter(|previous| matches!(previous.reload, RuntimeReloadStatus::Manual))
        {
            reload = RuntimeReloadStatus::Manual;
            reload_binding = previous.reload_binding.clone();
        }
    }
    snapshots.insert(
        game_id.to_string(),
        RuntimeSyncSnapshot {
            last_sync_unix_ms: chrono::Utc::now().timestamp_millis(),
            publication: publication_status(result),
            reload,
            reload_binding,
        },
    );
}

pub(super) fn runtime_reload_pending(game_id: &str) -> Result<bool, AppError> {
    let snapshots = KEYVIEWER_RUNTIME_SYNC_SNAPSHOTS.get_or_init(|| Mutex::new(HashMap::new()));
    let snapshots = snapshots.lock().map_err(|_| {
        AppError::Internal("Runtime reload state was poisoned; restart the application".to_string())
    })?;
    let manual = snapshots
        .get(game_id)
        .is_some_and(|snapshot| matches!(snapshot.reload, RuntimeReloadStatus::Manual));
    drop(snapshots);
    let revisions = KEYVIEWER_SYNC_REVISIONS.get_or_init(|| Mutex::new(HashMap::new()));
    let revisions = revisions.lock().map_err(|_| {
        AppError::Internal(
            "Runtime reload intent was poisoned; restart the application".to_string(),
        )
    })?;
    Ok(manual
        || revisions
            .get(game_id)
            .is_some_and(|state| state.reload_required))
}

pub(super) fn record_runtime_sync_result_if_current(
    game_id: &str,
    result: &RuntimeSyncResult,
    expected_sync_revision: Option<u64>,
    activation_authority: Option<&ActivationAuthority>,
) -> Result<bool, AppError> {
    match expected_sync_revision {
        Some(revision) => {
            Ok(
                commit_if_current_sync_revision(game_id, revision, activation_authority, || {
                    record_runtime_sync_result(game_id, result);
                    Ok(())
                })?
                .is_some(),
            )
        }
        None => {
            record_runtime_sync_result(game_id, result);
            Ok(true)
        }
    }
}

pub fn keyviewer_runtime_diagnostics(
    settings: &crate::modules::settings::api::config::AppSettings,
    game_id: &str,
) -> Result<KeyViewerRuntimeDiagnostics, AppError> {
    let game = settings
        .games
        .iter()
        .find(|game| game.id == game_id)
        .ok_or_else(|| AppError::NotFound(format!("Game {game_id} was not found")))?;
    let snapshots = KEYVIEWER_RUNTIME_SYNC_SNAPSHOTS.get_or_init(|| Mutex::new(HashMap::new()));
    let snapshot = snapshots
        .lock()
        .map_err(|_| {
            AppError::Internal(
                "KeyViewer runtime diagnostics state was poisoned; restart the application"
                    .to_string(),
            )
        })?
        .get(game_id)
        .cloned();
    let discovered_reload_binding = (settings.active_game_id.as_deref() == Some(game_id))
        .then(|| {
            crate::modules::automation::api::hotkeys::reload::configured_reload_config_binding(
                settings,
            )
        })
        .and_then(Result::ok);

    Ok(KeyViewerRuntimeDiagnostics {
        last_sync_unix_ms: snapshot.as_ref().map(|entry| entry.last_sync_unix_ms),
        publication: snapshot.as_ref().map(|entry| entry.publication.clone()),
        reload: snapshot.as_ref().map(|entry| entry.reload.clone()),
        reload_binding: snapshot
            .and_then(|entry| entry.reload_binding)
            .or(discovered_reload_binding),
        cleanup_automatic_disabled: game.game_exe.is_none(),
        diagnostics: cached_preflight_diagnostics(
            &game.instance_path,
            &game.mod_path,
            game.game_type,
        ),
    })
}
