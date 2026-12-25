use super::*;

/// Run tasks that should execute after any mod state change (Toggle, Apply, Switch).
///
/// Tasks include:
/// 1. Recomputing runtime signature (DB)
/// 2. Harvesting hashes from enabled mods
/// 3. Matching characters & generating KeyViewer.ini + keybind texts
/// 4. Refreshing conflict cache
/// 5. Updating runtime status banner
pub async fn run_post_apply_tasks(ctx: PostApplyContext) -> Result<(), AppError> {
    run_post_apply_tasks_with_options(ctx, false, None, None, RuntimeSyncRequest::Full)
        .await
        .map(|_| ())
}

pub(super) async fn run_post_apply_tasks_with_options(
    ctx: PostApplyContext,
    force_publish: bool,
    expected_sync_revision: Option<u64>,
    activation_authority: Option<ActivationAuthority>,
    request: RuntimeSyncRequest,
) -> Result<PostApplyPublication, AppError> {
    if super::super::readonly_audit::is_active() {
        log::info!("Read-only audit: runtime artifact publication skipped");
        return Ok(PostApplyPublication::Skipped);
    }
    let total_started = std::time::Instant::now();
    let pool = &ctx.pool;
    let game_id = &ctx.game_id;
    log::info!(
        "[post_apply] Starting post-apply tasks for game={} request={request:?}",
        game_id,
    );
    if !runtime_sync_request_is_current(
        game_id,
        expected_sync_revision,
        activation_authority.as_ref(),
    )? {
        return Ok(PostApplyPublication::Skipped);
    }

    let game_type = crate::modules::games::api::sqlite::game::get_game_type(pool, game_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Game {game_id} not found")))?;
    let importer_root = sqlx::query("SELECT path FROM games WHERE id = ?")
        .bind(game_id)
        .fetch_optional(pool)
        .await?
        .map(|row| PathBuf::from(row.get::<String, _>("path")))
        .ok_or_else(|| AppError::NotFound(format!("Game {game_id} not found")))?;
    if !runtime_sync_request_is_current(
        game_id,
        expected_sync_revision,
        activation_authority.as_ref(),
    )? {
        return Ok(PostApplyPublication::Skipped);
    }
    let preflight_started = std::time::Instant::now();
    let preflight_importer_root = importer_root.clone();
    let preflight_mods_path = ctx.mods_path.clone();
    let runtime_preflight = tokio::task::spawn_blocking(move || {
        read_runtime_preflight(&preflight_importer_root, &preflight_mods_path, game_type)
    })
    .await??;
    let preflight_ms = preflight_started.elapsed().as_millis();
    if !runtime_sync_request_is_current(
        game_id,
        expected_sync_revision,
        activation_authority.as_ref(),
    )? {
        return Ok(PostApplyPublication::Skipped);
    }
    for diagnostic in &runtime_preflight.diagnostics {
        log::warn!("[post_apply] {diagnostic}");
    }
    let requires_text_renderer = ctx.hotkeys.preset_status_overlay_enabled
        || (ctx.keyviewer.enabled
            && ctx.keyviewer.render_mode
                == crate::modules::automation::api::hotkeys::KeyViewerRenderMode::TextOnly);
    if requires_text_renderer
        && importer_root.join("d3dx.ini").is_file()
        && !runtime_preflight.renderer_available
    {
        return Err(AppError::Validation(
            "RendererUnsupported: package text renderer is unavailable; KeyViewer was not published"
                .to_string(),
        ));
    }
    let mods_path = &runtime_preflight.runtime_mods_root;
    if !mods_path.is_dir() {
        return Err(AppError::NotFound(format!(
            "Mods folder not found: {}",
            mods_path.display()
        )));
    }

    // 3. KeyViewer Pipeline (Req-43)
    let emmm_data_dir = mods_path.join(".emmm_data");
    let entrypoint = emmm_data_dir.join("KeyViewer.ini");
    if generator::recover_atomic_write(&entrypoint)? {
        log::warn!(
            "Recovered KeyViewer entrypoint after an interrupted atomic replacement: {}",
            entrypoint.display()
        );
    }
    let manifest_file = manifest_path(&emmm_data_dir);
    let _ = generator::recover_atomic_write(&manifest_file)?;
    if !ctx.keyviewer.enabled && !ctx.hotkeys.preset_status_overlay_enabled {
        let duplicates =
            duplicate_keyviewer_entrypoints(&runtime_preflight.runtime_include_roots, mods_path);
        if !duplicates.is_empty() {
            return Err(AppError::Validation(format!(
                "DuplicateOverlay: {} additional verified EMMM entrypoint(s) remain in the effective include tree",
                duplicates.len()
            )));
        }
        let disabled = match expected_sync_revision {
            Some(revision) => commit_if_current_sync_revision(
                game_id,
                revision,
                activation_authority.as_ref(),
                || disable_owned_entrypoint(&emmm_data_dir),
            )?,
            None => Some(disable_owned_entrypoint(&emmm_data_dir)?),
        };
        let Some(changed) = disabled else {
            return Ok(PostApplyPublication::Skipped);
        };
        remove_mod_composition(game_id)?;
        log::info!(
            "[post_apply] KeyViewer entrypoint disabled game={game_id} preflight_ms={preflight_ms} harvest_ms=0 publish_ms=0 total_ms={}",
            total_started.elapsed().as_millis()
        );
        return Ok(if changed {
            PostApplyPublication::Published
        } else {
            PostApplyPublication::Unchanged
        });
    }

    let is_current = || {
        runtime_sync_request_is_current(
            game_id,
            expected_sync_revision,
            activation_authority.as_ref(),
        )
    };
    let (
        panels,
        effective_ini_fingerprints,
        catalog_checksum,
        harvest_ms,
        catalog_load_ms,
        matching_ms,
    ) = if ctx.keyviewer.enabled {
        let harvest_capabilities = harvester::HarvestCapabilities::from_callback_slots(
            runtime_preflight.callback_slots.iter(),
        );
        let harvest_metrics_before = harvester::harvest_cache_metrics();
        let Some(prepared) = prepare_mod_composition(
            pool,
            game_id,
            mods_path,
            &harvest_capabilities,
            request,
            &is_current,
        )
        .await?
        else {
            return Ok(PostApplyPublication::Skipped);
        };
        if !runtime_sync_request_is_current(
            game_id,
            expected_sync_revision,
            activation_authority.as_ref(),
        )? {
            return Ok(PostApplyPublication::Skipped);
        }
        let cache_committed = match expected_sync_revision {
            Some(revision) => commit_if_current_sync_revision(
                game_id,
                revision,
                activation_authority.as_ref(),
                || store_mod_composition(game_id, &prepared),
            )?,
            None => Some(store_mod_composition(game_id, &prepared)?),
        };
        if cache_committed.is_none() {
            return Ok(PostApplyPublication::Skipped);
        }
        let harvest_metrics_after = harvester::harvest_cache_metrics();
        log::info!(
            "[post_apply] KeyViewer composition game={game_id} mode={:?} visited_mods={} total_mods={} cache_hits={} cache_misses={} harvested_count={} estimated_retained_entries={}",
            prepared.mode,
            prepared.harvested_mods,
            prepared.cache.mods.len(),
            harvest_metrics_after
                .cache_hits
                .saturating_sub(harvest_metrics_before.cache_hits),
            harvest_metrics_after
                .cache_misses
                .saturating_sub(harvest_metrics_before.cache_misses),
            harvest_metrics_after
                .harvested_mods
                .saturating_sub(harvest_metrics_before.harvested_mods),
            harvest_metrics_after.retained_entries,
        );

        let Some(assembled) = assemble_keyviewer_panels(
            pool,
            game_id,
            game_type,
            &runtime_preflight,
            &prepared,
            &is_current,
        )
        .await?
        else {
            return Ok(PostApplyPublication::Skipped);
        };
        (
            assembled.panels,
            assembled.effective_ini_fingerprints,
            assembled.catalog_checksum,
            assembled.harvest_ms,
            assembled.catalog_load_ms,
            assembled.matching_ms,
        )
    } else {
        remove_mod_composition(game_id)?;
        (Vec::new(), Vec::new(), String::new(), 0, 0, 0)
    };
    let publish_started = std::time::Instant::now();
    if !runtime_sync_request_is_current(
        game_id,
        expected_sync_revision,
        activation_authority.as_ref(),
    )? {
        return Ok(PostApplyPublication::Skipped);
    }
    recover_duplicate_migration(&emmm_data_dir, &entrypoint)?;
    let legacy_entrypoint = if entrypoint.exists() {
        let content = std::fs::read(&entrypoint)?;
        if is_current_emmm_entrypoint(&content) {
            None
        } else if is_verified_emmm_entrypoint(&content) {
            Some(String::from_utf8(content).map_err(|_| {
                AppError::Validation(format!(
                    "LegacyOverlayEncoding: {} is not valid UTF-8 and was left unchanged",
                    entrypoint.display()
                ))
            })?)
        } else {
            return Err(AppError::Validation(format!(
                "AmbiguousOverlayOwnership: {} was left unchanged",
                entrypoint.display()
            )));
        }
    } else {
        None
    };

    // 4. Update Runtime Status (Req-42)
    //
    // A caller that already settled the applied collection supplies the answer
    // directly. Otherwise read the persisted label only, not a live projection.
    let caller_knows_preset = ctx
        .status_fields
        .as_ref()
        .is_some_and(|fields| fields.preset_name.is_some());

    let mut preset_name = None;
    if !caller_knows_preset {
        match active_preset_name(pool, game_id).await {
            Ok(name) => preset_name = name,
            Err(error) => log::warn!("[post_apply] Could not derive runtime status: {error}"),
        }
    }

    let mut status = generator::StatusFields {
        safe_mode: ctx.safe_mode,
        preset_name,
        keyviewer_enabled: ctx.keyviewer.enabled,
        reload_binding: generator::discover_reload_key(&importer_root.join("d3dx.ini"))
            .ok()
            .map(|config| config.reload_config_key),
    };

    // Override with fields from the mutation source if provided
    if let Some(overrides) = ctx.status_fields.as_ref() {
        if overrides.preset_name.is_some() {
            status.preset_name = overrides.preset_name.clone();
        }
    }

    let fingerprint = runtime_input_fingerprint(
        &ctx,
        &importer_root,
        &runtime_preflight,
        &panels,
        &status,
        &effective_ini_fingerprints,
        &catalog_checksum,
    );
    let expected_resources = ExpectedKeyViewerResources {
        panels: &panels,
        toggle_key: &ctx.hotkeys.toggle_overlay,
        keyviewer: ctx.keyviewer.clone(),
        status_text: ctx
            .hotkeys
            .preset_status_overlay_enabled
            .then(|| generator::generate_status_text(&status, &ctx.hotkeys)),
        game_type,
        text_namespace: (!runtime_preflight.text_namespace.is_empty())
            .then_some(runtime_preflight.text_namespace.as_str()),
    };
    if !force_publish
        && published_artifact_matches(
            &emmm_data_dir,
            &entrypoint,
            &fingerprint,
            &expected_resources,
        )
    {
        if !runtime_sync_request_is_current(
            game_id,
            expected_sync_revision,
            activation_authority.as_ref(),
        )? {
            return Ok(PostApplyPublication::Skipped);
        }
        log::info!(
            "[post_apply] KeyViewer inputs unchanged game={game_id} preflight_ms={preflight_ms} harvest_ms={harvest_ms} catalog_load_ms={catalog_load_ms} matching_ms={matching_ms} publish_ms={} total_ms={}",
            publish_started.elapsed().as_millis(),
            total_started.elapsed().as_millis(),
        );
        return Ok(PostApplyPublication::Unchanged);
    }
    if !runtime_sync_request_is_current(
        game_id,
        expected_sync_revision,
        activation_authority.as_ref(),
    )? {
        return Ok(PostApplyPublication::Skipped);
    }

    // Stage one immutable content-addressed generation. The entrypoint is the
    // only runtime pointer and is replaced last, so a crash cannot expose a
    // half-written resource tree or create a no-artifact window.
    let mut effective_keyviewer = ctx.keyviewer.clone();
    let mut effective_fingerprint = fingerprint;
    let prepared_cards: Option<Vec<Vec<Vec<u8>>>> = if ctx.keyviewer.enabled
        && ctx.keyviewer.render_mode
            == crate::modules::automation::api::hotkeys::KeyViewerRenderMode::CardImage
    {
        match expected_resources.render_card_dds_pages() {
            Ok(cards) => Some(cards),
            Err(error) => {
                log::warn!(
                    "[post_apply] KeyViewer card image render failed; falling back to text_only: {error}"
                );
                effective_keyviewer.render_mode =
                    crate::modules::automation::api::hotkeys::KeyViewerRenderMode::TextOnly;
                let mut fallback_ctx = ctx.clone();
                fallback_ctx.keyviewer = effective_keyviewer.clone();
                effective_fingerprint = runtime_input_fingerprint(
                    &fallback_ctx,
                    &importer_root,
                    &runtime_preflight,
                    &panels,
                    &status,
                    &effective_ini_fingerprints,
                    &catalog_checksum,
                );
                None
            }
        }
    } else {
        None
    };
    let expected_resources = ExpectedKeyViewerResources {
        keyviewer: effective_keyviewer,
        ..expected_resources
    };
    let generation_id =
        select_generation_id(&emmm_data_dir, &effective_fingerprint, &expected_resources);
    let generations_dir = emmm_data_dir.join(KEYVIEWER_RESOURCE_ROOT);
    let generation_dir = generations_dir.join(&generation_id);
    let kv_ini_content = expected_resources.entrypoint_text(&generation_id)?;
    let staging_artifacts = generator::create_staging_directory(&generation_dir)?;
    let staging_keybinds = staging_artifacts.join("keybinds").join("active");
    let staging_status = staging_artifacts.join("status");
    if ctx.keyviewer.enabled {
        if let Some(ref card_panels) = prepared_cards {
            if let Err(error) = generator::write_card_shader(&staging_artifacts) {
                return Err(cleanup_staging_after_error(&staging_artifacts, error));
            }
            if let Err(error) = std::fs::create_dir_all(&staging_keybinds) {
                return Err(cleanup_staging_after_error(
                    &staging_artifacts,
                    error.into(),
                ));
            }
            for (panel_index, pages) in card_panels.iter().enumerate() {
                for (page_index, dds_bytes) in pages.iter().enumerate() {
                    let file_path = staging_keybinds
                        .join(generator::keybind_card_file_name(panel_index, page_index));
                    if let Err(error) = generator::atomic_write_bytes(&file_path, dds_bytes) {
                        return Err(cleanup_staging_after_error(&staging_artifacts, error));
                    }
                }
            }
        } else if let Err(write_error) = generator::write_keybind_files_with_config(
            &staging_keybinds,
            &panels,
            &ctx.hotkeys.toggle_overlay,
            &ctx.keyviewer.page_prev_key,
            &ctx.keyviewer.page_next_key,
            generator::KeybindTextOptions {
                compact: ctx.keyviewer.compact_text,
                skip_keyless: true,
                show_cycle_summary: ctx.keyviewer.show_cycle_summary,
            },
        ) {
            return Err(cleanup_staging_after_error(&staging_artifacts, write_error));
        }
    }

    if ctx.hotkeys.preset_status_overlay_enabled {
        if let Err(error) = generator::write_status_file(&staging_status, &status, &ctx.hotkeys) {
            return Err(cleanup_staging_after_error(&staging_artifacts, error));
        }
    }
    let manifest = KeyViewerManifest {
        version: KEYVIEWER_MANIFEST_VERSION,
        fingerprint: effective_fingerprint,
        generation_id: generation_id.clone(),
    };
    let manifest_content = serde_json::to_string_pretty(&manifest).map_err(|error| {
        AppError::Internal(format!("Could not serialize KeyViewer manifest: {error}"))
    })?;
    let previous_manifest = std::fs::read_to_string(manifest_path(&emmm_data_dir)).ok();
    let publish = || -> Result<(), AppError> {
        if generation_dir.exists() {
            if !generation_resources_match(&generation_dir, &expected_resources) {
                return Err(cleanup_staging_after_error(
                    &staging_artifacts,
                    AppError::Validation(
                        "KeyViewer generation changed during publication; retry synchronization"
                            .to_string(),
                    ),
                ));
            }
            std::fs::remove_dir_all(&staging_artifacts)?;
        } else if let Err(error) = std::fs::rename(&staging_artifacts, &generation_dir) {
            return Err(cleanup_staging_after_error(
                &staging_artifacts,
                error.into(),
            ));
        }
        let migrated_entrypoints = migrate_duplicate_keyviewer_entrypoints(
            &runtime_preflight.runtime_include_roots,
            mods_path,
            &emmm_data_dir,
            &generation_id,
        )?;
        if let Some(content) = legacy_entrypoint.as_deref() {
            if let Err(error) = preserve_legacy_entrypoint(&entrypoint, content) {
                return Err(rollback_duplicate_migration_after_error(
                    &emmm_data_dir,
                    &migrated_entrypoints,
                    error,
                ));
            }
        }
        let manifest_file = manifest_path(&emmm_data_dir);
        if let Err(error) = generator::atomic_write(&manifest_file, &manifest_content) {
            return Err(rollback_duplicate_migration_after_error(
                &emmm_data_dir,
                &migrated_entrypoints,
                error,
            ));
        }
        if let Err(error) = generator::atomic_write(&entrypoint, &kv_ini_content) {
            match previous_manifest.as_deref() {
                Some(previous) => {
                    let _ = generator::atomic_write(&manifest_file, previous);
                }
                None => {
                    let _ = std::fs::remove_file(&manifest_file);
                }
            }
            return Err(rollback_duplicate_migration_after_error(
                &emmm_data_dir,
                &migrated_entrypoints,
                error,
            ));
        }
        if let Err(error) = clear_duplicate_migration_journal(&emmm_data_dir) {
            // The entrypoint is already the durable publication point. A
            // journal left behind is recovered against this generation.
            log::warn!("KeyViewer duplicate migration journal cleanup was deferred: {error}");
        }
        Ok(())
    };
    let committed = match expected_sync_revision {
        Some(revision) => commit_if_current_sync_revision(
            game_id,
            revision,
            activation_authority.as_ref(),
            publish,
        )?,
        None => Some(publish()?),
    };
    if committed.is_none() {
        let _ = std::fs::remove_dir_all(&staging_artifacts);
        return Ok(PostApplyPublication::Skipped);
    }

    log::info!(
        "[post_apply] Completed game={game_id} preflight_ms={preflight_ms} harvest_ms={harvest_ms} catalog_load_ms={catalog_load_ms} matching_ms={matching_ms} publish_ms={} total_ms={}",
        publish_started.elapsed().as_millis(),
        total_started.elapsed().as_millis(),
    );
    Ok(PostApplyPublication::Published)
}
