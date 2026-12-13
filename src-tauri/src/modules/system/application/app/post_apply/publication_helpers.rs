use super::*;

pub(super) fn cleanup_staging_after_error(staging: &std::path::Path, error: AppError) -> AppError {
    match std::fs::remove_dir_all(staging) {
        Ok(()) => error,
        Err(cleanup_error) if cleanup_error.kind() == std::io::ErrorKind::NotFound => error,
        Err(cleanup_error) => AppError::Io(format!(
            "KeyViewer artifact error ({error}); staging cleanup also failed ({cleanup_error}): {}",
            staging.display()
        )),
    }
}

#[allow(clippy::too_many_arguments)] // These are independent immutable fingerprint inputs.
pub(super) fn runtime_input_fingerprint(
    ctx: &PostApplyContext,
    importer_root: &Path,
    preflight: &RuntimePreflight,
    panels: &[KeyViewerPanel],
    status: &generator::StatusFields,
    ini_fingerprints: &[String],
    catalog_manifest_checksum: &str,
) -> String {
    let mut inputs = vec![
        format!("importer={}", normalized_windows_path(importer_root)),
        format!(
            "mods={}",
            normalized_windows_path(&preflight.runtime_mods_root)
        ),
        format!("namespace={}", preflight.text_namespace),
        format!("renderer={}", preflight.renderer_available),
        format!("layout={}", generator::KEYVIEWER_LAYOUT_REVISION),
        format!("safe={}", ctx.safe_mode),
        format!("keyviewer={}", ctx.keyviewer_enabled),
        format!(
            "preset_status_overlay={}",
            ctx.hotkeys.preset_status_overlay_enabled
        ),
        format!("hotkeys={:?}", ctx.hotkeys),
        format!("status={status:?}"),
        format!("catalog_manifest={catalog_manifest_checksum}"),
    ];
    let mut include_roots = preflight
        .runtime_include_roots
        .iter()
        .map(|path| normalized_windows_path(path))
        .collect::<Vec<_>>();
    include_roots.sort_unstable();
    inputs.extend(
        include_roots
            .into_iter()
            .map(|path| format!("include={path}")),
    );

    let mut callback_slots = preflight.callback_slots.iter().cloned().collect::<Vec<_>>();
    callback_slots.sort_unstable();
    inputs.extend(
        callback_slots
            .into_iter()
            .map(|slot| format!("callback={slot}")),
    );

    let mut rendered_matches = panels
        .iter()
        .map(|panel| format!("match={:?}", panel.match_result))
        .collect::<Vec<_>>();
    rendered_matches.sort_unstable();
    inputs.extend(rendered_matches);

    let mut rendered_sources = panels
        .iter()
        .enumerate()
        .map(|(index, panel)| format!("sources={index}:{:?}", panel.sources))
        .collect::<Vec<_>>();
    rendered_sources.sort_unstable();
    inputs.extend(rendered_sources);

    let mut effective_ini_fingerprints = ini_fingerprints.to_vec();
    effective_ini_fingerprints.sort_unstable();
    inputs.extend(
        effective_ini_fingerprints
            .into_iter()
            .map(|fingerprint| format!("ini={fingerprint}")),
    );

    let mut hasher = Sha256::new();
    for input in inputs {
        hasher.update(input.as_bytes());
        hasher.update(b"\n");
    }
    format!("{:x}", hasher.finalize())
}

/// Read only the persisted active preset label for the status banner. Building
/// the live collection projection here would scan the library during every
/// overlay sync, despite the banner not needing that information.
pub(super) async fn active_preset_name(pool: &SqlitePool, game_id: &str) -> Result<Option<String>, AppError> {
    let active_id = crate::modules::collections::adapters::sqlite::runtime::get(pool, game_id)
        .await?
        .and_then(|state| state.active_collection_id);
    let Some(active_id) = active_id else {
        return Ok(None);
    };
    Ok(
        crate::modules::collections::adapters::sqlite::get_by_id(pool, &active_id)
            .await?
            .filter(|collection| collection.game_id == game_id && !collection.is_draft)
            .map(|collection| collection.name),
    )
}

pub(super) fn game_is_confirmed_stopped(
    settings: &crate::modules::settings::application::config::AppSettings,
    game_id: &str,
) -> bool {
    let game_exe = settings
        .games
        .iter()
        .find(|game| game.id == game_id)
        .and_then(|game| {
            crate::modules::games::api::executable_profiles::resolve_process_executable(
                game.game_type,
                game.game_exe.as_deref(),
            )
        });
    game_exe.is_some()
        && !crate::modules::system::application::game_detector::is_game_running(game_exe.as_deref())
}

pub(super) fn cleanup_generation_siblings(emmm_data_dir: &Path) -> Result<(), AppError> {
    let entries = std::fs::read_dir(emmm_data_dir)?
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            (name.starts_with("generations.staging.")
                || name.starts_with("generations.recover.")
                || matches!(name.as_str(), "keybinds" | "status"))
            .then_some(entry.path())
        })
        .collect::<Vec<_>>();
    for path in entries {
        std::fs::remove_dir_all(&path).map_err(|error| {
            AppError::Io(format!(
                "Could not remove stale KeyViewer artifact {}: {error}",
                path.display()
            ))
        })?;
    }
    cleanup_inactive_generation_children(emmm_data_dir)?;
    Ok(())
}

/// Remove managed generations except the one named by the durable manifest.
/// Callers only run this after reload or after confirming the game is stopped.
pub(super) fn cleanup_inactive_generation_children(emmm_data_dir: &Path) -> Result<(), AppError> {
    let generations_dir = emmm_data_dir.join(KEYVIEWER_RESOURCE_ROOT);
    if !generations_dir.is_dir() {
        return Ok(());
    }
    let active_generation = read_manifest(emmm_data_dir)
        .filter(|manifest| manifest.version == KEYVIEWER_MANIFEST_VERSION)
        .map(|manifest| manifest.generation_id);
    let entries = std::fs::read_dir(&generations_dir)?
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            active_generation.as_deref() != Some(name.as_str())
                && (is_legacy_generation_id(&name)
                    || is_content_generation_id(&name)
                    || matches!(name.as_str(), "status" | "keybinds")
                    || name.contains(".staging.")
                    || name.contains(".recover."))
        })
        .map(|entry| entry.path())
        .collect::<Vec<_>>();
    for path in entries {
        std::fs::remove_dir_all(&path).map_err(|error| {
            AppError::Io(format!(
                "Could not remove legacy KeyViewer generation {}: {error}",
                path.display()
            ))
        })?;
    }
    Ok(())
}

/// Keep one published generation on disk. Cleanup is only called after the
/// game has stopped or the newly published snapshot was successfully reloaded;
/// a manual-reload result keeps the previous folder until it is safe to remove.
pub(super) fn should_cleanup_generations(reload: &RuntimeReloadOutcome, game_stopped: bool) -> bool {
    game_stopped || matches!(reload, RuntimeReloadOutcome::ReloadSent { .. })
}
