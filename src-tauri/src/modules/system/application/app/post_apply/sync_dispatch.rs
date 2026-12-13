use super::*;

pub(super) fn post_apply_context_for_game(
    pool: &SqlitePool,
    settings: &crate::modules::settings::application::config::AppSettings,
    game_id: &str,
) -> Result<PostApplyContext, AppError> {
    let game = settings
        .games
        .iter()
        .find(|entry| entry.id == game_id)
        .ok_or_else(|| AppError::Internal(format!("Game {} not found", game_id)))?;
    Ok(PostApplyContext {
        pool: pool.clone(),
        game_id: game_id.to_string(),
        mods_path: game.mod_path.clone(),
        hotkeys: settings.hotkeys.clone(),
        keyviewer_enabled: settings.keyviewer.enabled,
        safe_mode: settings.safety.runtime_safe_mode_for(game_id),
        status_fields: None,
    })
}

#[cfg(test)]
pub(super) fn refresh_context_from_persisted_settings(
    mut context: PostApplyContext,
    settings: &crate::modules::settings::application::config::AppSettings,
) -> Result<PostApplyContext, AppError> {
    let game = settings
        .games
        .iter()
        .find(|entry| entry.id == context.game_id)
        .ok_or_else(|| AppError::NotFound(format!("Game {} not found", context.game_id)))?;
    context.mods_path = game.mod_path.clone();
    context.hotkeys = settings.hotkeys.clone();
    context.keyviewer_enabled = settings.keyviewer.enabled;
    context.safe_mode = settings.safety.runtime_safe_mode_for(&context.game_id);
    Ok(context)
}

/// Backward-compatible full-recovery entrypoint for externally-triggered
/// KeyViewer synchronization.
pub async fn request_overlay_sync_for_game(
    pool: &SqlitePool,
    config: &crate::modules::settings::application::config::ConfigService,
    game_id: &str,
    cause: OverlaySyncCause,
) -> Result<RuntimeSyncResult, AppError> {
    request_overlay_sync_for_game_with_request(
        pool,
        config,
        game_id,
        cause,
        RuntimeSyncRequest::Full,
    )
    .await
}

/// Incremental entrypoint for committed mod mutations. The database and disk
/// mutation must be settled before enqueueing these outcomes.
pub async fn request_overlay_sync_for_game_scoped(
    pool: &SqlitePool,
    config: &crate::modules::settings::application::config::ConfigService,
    game_id: &str,
    cause: OverlaySyncCause,
    changes: Vec<RuntimeModChange>,
) -> Result<RuntimeSyncResult, AppError> {
    request_overlay_sync_for_game_with_request(
        pool,
        config,
        game_id,
        cause,
        RuntimeSyncRequest::Scoped { changes },
    )
    .await
}

/// Incremental entrypoint for parent/object toggles and watcher bursts. Roots
/// are stored paths relative to the game's Mods directory. Disable/rename
/// callers must include the pre-mutation root so cached descendants can be
/// evicted; include the post-mutation root too when it differs.
pub async fn request_overlay_sync_for_game_scoped_roots(
    pool: &SqlitePool,
    config: &crate::modules::settings::application::config::ConfigService,
    game_id: &str,
    cause: OverlaySyncCause,
    roots: Vec<ModFolderPath>,
) -> Result<RuntimeSyncResult, AppError> {
    request_overlay_sync_for_game_with_request(
        pool,
        config,
        game_id,
        cause,
        RuntimeSyncRequest::ScopedRoots { roots },
    )
    .await
}

pub(super) async fn request_overlay_sync_for_game_with_request(
    pool: &SqlitePool,
    config: &crate::modules::settings::application::config::ConfigService,
    game_id: &str,
    cause: OverlaySyncCause,
    request: RuntimeSyncRequest,
) -> Result<RuntimeSyncResult, AppError> {
    let revision = reserve_overlay_sync_revision_for_cause(game_id, request, cause)?;
    let lock = sync_lock_for_game(game_id)?;
    let lock_wait_started = std::time::Instant::now();
    let _guard = lock.lock().await;
    log::debug!(
        "RuntimeSync game_id={game_id} revision={revision} game_lock_wait_ms={}",
        lock_wait_started.elapsed().as_millis()
    );
    if !is_current_sync_revision(game_id, revision)? {
        return Ok(superseded_sync_result(cause));
    }
    let settings = config.get_settings();
    if settings.active_game_id.as_deref() != Some(game_id) {
        settle_sync_request(game_id, revision)?;
        return Ok(superseded_sync_result(cause));
    }
    let Some(activation_authority) = ActivationAuthority::current_for(game_id) else {
        settle_sync_request(game_id, revision)?;
        return Ok(superseded_sync_result(cause));
    };
    let context = post_apply_context_for_game(pool, &settings, game_id)?;
    if !is_current_sync_revision(game_id, revision)? {
        return Ok(superseded_sync_result(cause));
    }
    let Some(request) = sync_request_for_revision(game_id, revision)? else {
        return Ok(superseded_sync_result(cause));
    };
    synchronize_overlay_context(
        context,
        cause,
        Some(settings),
        Some(revision),
        Some(activation_authority),
        request,
    )
    .await
}

pub(super) async fn request_overlay_sync_for_game_at_revision(
    pool: &SqlitePool,
    config: &crate::modules::settings::application::config::ConfigService,
    game_id: &str,
    cause: OverlaySyncCause,
    revision: u64,
    activation_authority: Option<ActivationAuthority>,
) -> Result<RuntimeSyncResult, AppError> {
    let Some(activation_authority) = activation_authority else {
        if is_current_sync_revision(game_id, revision)? {
            settle_sync_request(game_id, revision)?;
        }
        return Ok(superseded_sync_result(cause));
    };
    let lock = sync_lock_for_game(game_id)?;
    let lock_wait_started = std::time::Instant::now();
    let _guard = lock.lock().await;
    log::debug!(
        "RuntimeSync game_id={game_id} revision={revision} game_lock_wait_ms={}",
        lock_wait_started.elapsed().as_millis()
    );
    if !is_current_sync_revision(game_id, revision)? {
        return Ok(superseded_sync_result(cause));
    }
    let settings = config.get_settings();
    let context = post_apply_context_for_game(pool, &settings, game_id)?;
    if !is_current_sync_revision(game_id, revision)? {
        return Ok(superseded_sync_result(cause));
    }
    let Some(request) = sync_request_for_revision(game_id, revision)? else {
        return Ok(superseded_sync_result(cause));
    };
    synchronize_overlay_context(
        context,
        cause,
        Some(settings),
        Some(revision),
        Some(activation_authority),
        request,
    )
    .await
}

/// Retries only a failed pre-publication attempt. Input replay is never
/// retried: `NeedsManualReload` is a user-visible result, not a failed write.
pub async fn request_overlay_sync_with_retry_for_game(
    pool: &SqlitePool,
    config: &crate::modules::settings::application::config::ConfigService,
    game_id: &str,
    cause: OverlaySyncCause,
) -> Result<RuntimeSyncResult, AppError> {
    let first = request_overlay_sync_for_game(pool, config, game_id, cause).await?;
    if first.requires_retry() {
        request_overlay_sync_for_game(pool, config, game_id, cause).await
    } else {
        Ok(first)
    }
}

pub async fn request_overlay_sync_with_retry_for_game_scoped(
    pool: &SqlitePool,
    config: &crate::modules::settings::application::config::ConfigService,
    game_id: &str,
    cause: OverlaySyncCause,
    changes: Vec<RuntimeModChange>,
) -> Result<RuntimeSyncResult, AppError> {
    let first =
        request_overlay_sync_for_game_scoped(pool, config, game_id, cause, changes.clone()).await?;
    if first.requires_retry() {
        request_overlay_sync_for_game_scoped(pool, config, game_id, cause, changes).await
    } else {
        Ok(first)
    }
}

pub async fn request_overlay_sync_with_retry_for_game_scoped_roots(
    pool: &SqlitePool,
    config: &crate::modules::settings::application::config::ConfigService,
    game_id: &str,
    cause: OverlaySyncCause,
    roots: Vec<ModFolderPath>,
) -> Result<RuntimeSyncResult, AppError> {
    let first =
        request_overlay_sync_for_game_scoped_roots(pool, config, game_id, cause, roots.clone())
            .await?;
    if first.requires_retry() {
        request_overlay_sync_for_game_scoped_roots(pool, config, game_id, cause, roots).await
    } else {
        Ok(first)
    }
}

pub(crate) async fn request_overlay_sync_with_retry_for_game_at_revision(
    pool: &SqlitePool,
    config: &crate::modules::settings::application::config::ConfigService,
    game_id: &str,
    cause: OverlaySyncCause,
    revision: u64,
    activation_authority: Option<ActivationAuthority>,
) -> Result<RuntimeSyncResult, AppError> {
    let first = request_overlay_sync_for_game_at_revision(
        pool,
        config,
        game_id,
        cause,
        revision,
        activation_authority.clone(),
    )
    .await?;
    if first.requires_retry() && is_current_sync_revision(game_id, revision)? {
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        if !is_current_sync_revision(game_id, revision)?
            || activation_authority
                .as_ref()
                .is_some_and(|authority| authority.with_current(|| ()).is_none())
        {
            return Ok(superseded_sync_result(cause));
        }
        request_overlay_sync_for_game_at_revision(
            pool,
            config,
            game_id,
            cause,
            revision,
            activation_authority,
        )
        .await
    } else {
        Ok(first)
    }
}

pub(super) async fn synchronize_overlay_context(
    context: PostApplyContext,
    cause: OverlaySyncCause,
    reload_settings: Option<crate::modules::settings::application::config::AppSettings>,
    expected_sync_revision: Option<u64>,
    activation_authority: Option<ActivationAuthority>,
    request: RuntimeSyncRequest,
) -> Result<RuntimeSyncResult, AppError> {
    if super::super::readonly_audit::is_active() {
        log::info!("Read-only audit: runtime publication, reload and generation cleanup skipped");
        return Ok(RuntimeSyncResult {
            cause,
            publication: RuntimeSyncPublication::Skipped,
            reload: RuntimeReloadOutcome::NotRequired,
            failure: None,
        });
    }
    let game_id = context.game_id.clone();
    let emmm_data_dir = context.mods_path.join(".emmm_data");
    let publication_started = std::time::Instant::now();
    let publication = match run_post_apply_tasks_with_options(
        context,
        cause.forces_publish(),
        expected_sync_revision,
        activation_authority.clone(),
        request,
    )
    .await
    {
        Ok(publication) => match publication {
            PostApplyPublication::Published => RuntimeSyncPublication::Published,
            PostApplyPublication::Unchanged => RuntimeSyncPublication::Unchanged,
            PostApplyPublication::Skipped => RuntimeSyncPublication::Skipped,
        },
        Err(error) => {
            log::error!(
                "Runtime publication failed game_id={game_id} cause={cause:?} revision={expected_sync_revision:?}: {error}"
            );
            let result = RuntimeSyncResult {
                cause,
                publication: RuntimeSyncPublication::FailedBeforePublish,
                reload: RuntimeReloadOutcome::NotRequired,
                failure: Some(error.to_string()),
            };
            if !record_runtime_sync_result_if_current(
                &game_id,
                &result,
                expected_sync_revision,
                activation_authority.as_ref(),
            )? {
                return Ok(superseded_sync_result(cause));
            }
            return Ok(result);
        }
    };
    let publication_ms = publication_started.elapsed().as_millis();
    if !runtime_sync_request_is_current(
        &game_id,
        expected_sync_revision,
        activation_authority.as_ref(),
    )? {
        return Ok(superseded_sync_result(cause));
    }

    let game_stopped = reload_settings
        .as_ref()
        .is_some_and(|settings| game_is_confirmed_stopped(settings, &game_id));
    let reload_started = std::time::Instant::now();
    let reload = if !game_stopped
        && (publication == RuntimeSyncPublication::Published
            || cause.requires_game_reload()
            || runtime_reload_pending(&game_id)?)
        && reload_settings
            .as_ref()
            .is_some_and(|settings| settings.active_game_id.as_deref() == Some(game_id.as_str()))
    {
        let settings = reload_settings
            .as_ref()
            .expect("reload settings were checked above");
        let send_reload = || {
            Ok(match crate::modules::automation::application::hotkeys::reload::trigger_reload_config(
                settings,
            ) {
                Ok(binding) => RuntimeReloadOutcome::ReloadSent { binding },
                Err(error) => RuntimeReloadOutcome::NeedsManualReload {
                    binding: crate::modules::automation::application::hotkeys::reload::configured_reload_config_binding(settings)
                        .ok(),
                    reason: error.to_string(),
                },
            })
        };
        match expected_sync_revision {
            Some(revision) => commit_if_current_sync_revision(
                &game_id,
                revision,
                activation_authority.as_ref(),
                send_reload,
            )?
            .unwrap_or(RuntimeReloadOutcome::NotRequired),
            None => send_reload()?,
        }
    } else {
        RuntimeReloadOutcome::NotRequired
    };
    let reload_ms = reload_started.elapsed().as_millis();

    if should_cleanup_generations(&reload, game_stopped) {
        let cleanup = || cleanup_generation_siblings(&emmm_data_dir);
        let cleanup_result = match expected_sync_revision {
            Some(revision) => commit_if_current_sync_revision(
                &game_id,
                revision,
                activation_authority.as_ref(),
                cleanup,
            )
            .map(|_| ()),
            None => cleanup(),
        };
        if let Err(error) = cleanup_result {
            // Cleanup is intentionally deferred maintenance. It must never
            // turn a valid current snapshot into a failed synchronization.
            log::warn!("KeyViewer generation cleanup was deferred: {error}");
        }
    }

    let result = RuntimeSyncResult {
        cause,
        publication,
        reload,
        failure: None,
    };
    let authoritative = record_runtime_sync_result_if_current(
        &game_id,
        &result,
        expected_sync_revision,
        activation_authority.as_ref(),
    )?;
    if let Some(revision) = expected_sync_revision {
        settle_sync_request_with_reload(&game_id, revision, authoritative)?;
    }
    if !authoritative {
        return Ok(superseded_sync_result(cause));
    }
    log::info!(
        "runtime sync timing game_id={game_id} cause={cause:?} publication={:?} publish_ms={publication_ms} reload_ms={reload_ms}",
        result.publication,
    );
    Ok(result)
}
