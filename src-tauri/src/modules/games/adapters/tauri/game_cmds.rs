use crate::modules::games::application::game::validator;
use crate::modules::games::domain::models::{GameType, LaunchMode, StandaloneLaunchTarget};
use crate::modules::settings::api::config::{ConfigService, GameConfig};
use crate::platform::fs::file_utils::{
    is_reparse_or_symlink as is_symlink_or_reparse, is_unc_or_device_path,
};
use crate::shared::errors::AppError;
use crate::shared::path_key::folder_path_key;
use std::path::{Path, PathBuf};
use std::time::Instant;
use uuid::Uuid;

fn canonical_game_path_key(path: &str) -> String {
    folder_path_key(path, None)
}

#[specta::specta]
#[tauri::command]
pub fn resolve_game_folder(
    path: String,
) -> Result<crate::modules::games::domain::models::GameInfo, AppError> {
    validator::validate_instance(Path::new(&path)).map(|(info, _warnings)| info)
}

/// Auto-detect games by scanning an XXMI root folder.
/// Validates each subfolder, saves valid games to ConfigService.
#[specta::specta]
#[tauri::command]
pub async fn auto_detect_games(
    state: tauri::State<'_, ConfigService>,
    root_path: String,
) -> Result<Vec<GameConfig>, AppError> {
    auto_detect_games_inner(&state, &root_path).await
}

pub async fn auto_detect_games_inner(
    service: &ConfigService,
    root_path: &str,
) -> Result<Vec<GameConfig>, AppError> {
    let owned_root = PathBuf::from(root_path);
    let owned_root_display = root_path.to_string();
    let found = tokio::task::spawn_blocking(move || {
        if !owned_root.exists() {
            return Err(AppError::NotFound(format!(
                "Path does not exist: {owned_root_display}"
            )));
        }
        let detected = validator::scan_xxmi_root(&owned_root);
        if detected.is_empty() {
            return Err(AppError::NotFound(
                "No valid 3DMigoto instances found in standard XXMI folders.".to_string(),
            ));
        }
        Ok(detected)
    })
    .await??;

    let mut new_games: Vec<GameConfig> = Vec::new();
    let settings = service.get_settings();

    for detected in &found {
        let id = Uuid::new_v4().to_string();
        let game = GameConfig {
            id,
            name: detected.game_type.display_name().to_string(),
            game_type: detected.game_type,
            instance_path: PathBuf::from(&detected.info.path),
            mod_path: PathBuf::from(&detected.info.mods_path),
            ready_to_move_path: None,
            launch_mode: detected.launch_mode,
            game_exe: None,
            loader_exe: (detected.launch_mode == LaunchMode::Standalone)
                .then(|| detected.info.launcher_path.as_ref().map(PathBuf::from))
                .flatten(),
            xxmi_launcher_exe: detected.xxmi_launcher_exe.clone(),
            launch_args: None,
            pre_launch: None,
            standalone_launch_target: StandaloneLaunchTarget::default(),
            official_launcher_exe: None,
            warnings: detected.warnings.clone(),
        };

        // Check for duplicates
        let normalized_path = canonical_game_path_key(&game.instance_path.to_string_lossy());
        let is_duplicate = settings.games.iter().any(|g| {
            canonical_game_path_key(&g.instance_path.to_string_lossy()) == normalized_path
        });

        if !is_duplicate {
            new_games.push(game);
        }
    }

    log::info!(
        "Auto-detect complete: detected {} new game(s)",
        new_games.len()
    );

    Ok(new_games)
}

/// Manually add a single game by path and type.
/// Validates the folder, checks for duplicates, saves to ConfigService.
#[specta::specta]
#[tauri::command]
pub async fn add_game_manual(
    state: tauri::State<'_, ConfigService>,
    game_type: String,
    path: String,
) -> Result<GameConfig, AppError> {
    add_game_manual_inner(&state, &game_type, &path).await
}

pub async fn add_game_manual_inner(
    service: &ConfigService,
    game_type: &str,
    path: &str,
) -> Result<GameConfig, AppError> {
    // Parse game type
    let gt: GameType = game_type.parse().map_err(AppError::Validation)?;
    let folder = PathBuf::from(path);

    // Validate folder structure off the Tokio worker thread (returns warnings, not hard errors).
    let (info, warnings) =
        tokio::task::spawn_blocking(move || validator::validate_instance(&folder)).await??;

    let settings = service.get_settings();

    // Duplicate path check (TC-1.5-01, NC-1.3-02)
    let normalized_path = canonical_game_path_key(&info.path);
    for g in &settings.games {
        let existing_normalized = canonical_game_path_key(&g.instance_path.to_string_lossy());
        if existing_normalized == normalized_path {
            return Err(AppError::Validation(format!(
                "This game path is already registered as '{}'.",
                g.name
            )));
        }
    }

    let id = Uuid::new_v4().to_string();
    let game = GameConfig {
        id,
        name: gt.display_name().to_string(),
        game_type: gt,
        instance_path: PathBuf::from(&info.path),
        mod_path: PathBuf::from(&info.mods_path),
        ready_to_move_path: None,
        launch_mode: LaunchMode::Standalone,
        game_exe: None,
        loader_exe: info.launcher_path.map(PathBuf::from),
        xxmi_launcher_exe: None,
        launch_args: None,
        pre_launch: None,
        standalone_launch_target: StandaloneLaunchTarget::default(),
        official_launcher_exe: None,
        warnings,
    };

    if game.warnings.is_empty() {
        log::info!("Game added manually: {} ({})", game.name, game.game_type);
    } else {
        log::warn!(
            "Game added manually with {} warning(s): {} ({})",
            game.warnings.len(),
            game.name,
            game.game_type
        );
    }

    Ok(game)
}

/// Save confirmed games from onboarding into the database/settings
#[specta::specta]
#[tauri::command]
pub async fn save_onboarding_games(
    app: tauri::AppHandle,
    state: tauri::State<'_, ConfigService>,
    disk_reconcile_state: tauri::State<
        '_,
        crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    telemetry: tauri::State<'_, crate::modules::system::api::telemetry::TelemetryStore>,
    games: Vec<GameConfig>,
) -> Result<(), AppError> {
    let diagnostics_enabled = state.get_settings().diagnostics.telemetry_enabled;
    let telemetry = telemetry.capture();
    let started_at = Instant::now();
    if diagnostics_enabled {
        let _ = telemetry
            .record_rollup(
                env!("CARGO_PKG_VERSION"),
                crate::modules::system::api::telemetry::TelemetryEvent::new(
                    crate::modules::system::api::telemetry::TelemetryOperation::Onboarding,
                    crate::modules::system::api::telemetry::TelemetryOutcome::Started,
                    crate::modules::system::api::telemetry::TelemetryErrorCode::None,
                ),
                chrono::Utc::now(),
            )
            .await;
    }
    use tauri::Manager;
    let app_data_dir = app.path().app_data_dir().ok();
    for game in &games {
        if game.id.trim().is_empty() {
            return Err(AppError::Validation("Game id cannot be empty".to_string()));
        }
        crate::modules::settings::api::config::validate_game_mod_path(
            &game.mod_path,
            app_data_dir.as_deref(),
        )?;
        for (label, path) in [
            ("Game executable", game.game_exe.as_ref()),
            ("Loader executable", game.loader_exe.as_ref()),
            ("XXMI launcher executable", game.xxmi_launcher_exe.as_ref()),
        ] {
            if let Some(exe) = path {
                let raw = exe.to_string_lossy();
                if !raw.is_empty() {
                    crate::modules::games::api::executable_profiles::validate_local_path(&raw)
                        .map_err(|error| {
                            AppError::Validation(format!("{label} is invalid: {error}"))
                        })?;
                }
            }
        }
        if let Some(args) = &game.launch_args {
            if args.contains(['\0', '\r', '\n']) {
                return Err(AppError::Validation(
                    "Launch arguments cannot contain newlines or NUL characters.".to_string(),
                ));
            }
        }
    }
    let _activation_guard = disk_reconcile_state.activation_guard().await;
    let result = save_onboarding_games_inner(&state, games).await;
    if result.is_ok() {
        crate::modules::system::api::sync_asset_protocol_scope(&app);
        if let (Some(snapshot_dir), Some(pool)) =
            (app_data_dir.clone(), app.try_state::<sqlx::SqlitePool>())
        {
            let snapshot_pool = pool.inner().clone();
            tauri::async_runtime::spawn(async move {
                if let Err(err) =
                    crate::modules::system::application::backup::snapshot::ensure_daily_snapshot(
                        &snapshot_dir,
                        &snapshot_pool,
                    )
                    .await
                {
                    log::warn!("Post-onboarding daily snapshot skipped: {err}");
                }
            });
        }
    }
    if diagnostics_enabled && result.is_ok() {
        let event = crate::modules::system::api::telemetry::TelemetryEvent::new(
            crate::modules::system::api::telemetry::TelemetryOperation::Onboarding,
            crate::modules::system::api::telemetry::TelemetryOutcome::Success,
            crate::modules::system::api::telemetry::TelemetryErrorCode::None,
        )
        .with_duration(started_at.elapsed());
        let _ = telemetry
            .record_rollup(env!("CARGO_PKG_VERSION"), event, chrono::Utc::now())
            .await;
    }
    result
}

pub async fn save_onboarding_games_inner(
    service: &ConfigService,
    games: Vec<GameConfig>,
) -> Result<(), AppError> {
    let added_count = service.update_settings(move |settings| {
        let mut added_count = 0;
        for game in games {
            // Double check against the latest committed list, not the snapshot
            // from when onboarding detection started.
            let normalized_path = canonical_game_path_key(&game.instance_path.to_string_lossy());

            let is_duplicate = settings.games.iter().any(|configured| {
                canonical_game_path_key(&configured.instance_path.to_string_lossy())
                    == normalized_path
            });

            if !is_duplicate {
                if game.id.trim().is_empty() {
                    return Err(AppError::Validation("Game id cannot be empty".to_string()));
                }
                settings.games.push(game);
                added_count += 1;
            }
        }
        crate::modules::settings::api::config::ensure_unique_game_ids(settings)?;
        Ok(added_count)
    })?;
    log::info!("Onboarding complete: saved {} game(s)", added_count);

    Ok(())
}

/// Get all configured games.
#[specta::specta]
#[tauri::command]
pub async fn get_games(
    state: tauri::State<'_, ConfigService>,
) -> Result<Vec<GameConfig>, AppError> {
    Ok(state.get_settings().games)
}

/// Return IDs of configured games whose resolved process executable is currently running.
#[specta::specta]
#[tauri::command]
pub async fn get_running_game_ids(
    state: tauri::State<'_, ConfigService>,
) -> Result<Vec<String>, AppError> {
    let resolved_games: Vec<(String, Option<PathBuf>)> = state.with_settings(|settings| {
        settings
            .games
            .iter()
            .map(|g| {
                (
                    g.id.clone(),
                    crate::modules::games::api::executable_profiles::resolve_process_executable(
                        g.game_type,
                        g.game_exe.as_deref(),
                    ),
                )
            })
            .collect()
    });
    let mut running_ids: Vec<String> = tokio::task::spawn_blocking(move || {
        crate::modules::system::api::game_detector::running_game_ids(
            resolved_games
                .iter()
                .map(|(id, exe)| (id.as_str(), exe.as_deref())),
        )
        .into_iter()
        .collect()
    })
    .await
    .map_err(|error| AppError::Internal(format!("Running game detection task failed: {error}")))?;
    running_ids.sort();
    Ok(running_ids)
}

/// Launch a game through its configured XXMI or standalone topology.
#[specta::specta]
#[tauri::command]
pub async fn launch_game(
    app: tauri::AppHandle,
    state: tauri::State<'_, ConfigService>,
    telemetry: tauri::State<'_, crate::modules::system::api::telemetry::TelemetryStore>,
    game_id: String,
) -> Result<(), AppError> {
    launch_game_inner(app, state, telemetry, game_id, None).await
}

/// Launch a game with an optional one-shot launch mode override (e.g. from the Play dropdown).
#[specta::specta]
#[tauri::command]
pub async fn launch_game_with_mode(
    app: tauri::AppHandle,
    state: tauri::State<'_, ConfigService>,
    telemetry: tauri::State<'_, crate::modules::system::api::telemetry::TelemetryStore>,
    game_id: String,
    mode_override: Option<LaunchMode>,
) -> Result<(), AppError> {
    launch_game_inner(app, state, telemetry, game_id, mode_override).await
}

/// Launch a game temporarily without active mods (atomic disable + crash-recoverable restore).
#[specta::specta]
#[tauri::command]
pub async fn launch_game_vanilla(
    app: tauri::AppHandle,
    pool: tauri::State<'_, sqlx::SqlitePool>,
    state: tauri::State<'_, ConfigService>,
    watcher: tauri::State<'_, crate::modules::workspace::api::scanner::watcher::WatcherState>,
    telemetry: tauri::State<'_, crate::modules::system::api::telemetry::TelemetryStore>,
    game_id: String,
    mode_override: Option<LaunchMode>,
) -> Result<crate::modules::games::application::vanilla_launch::VanillaLaunchStateDto, AppError> {
    use crate::modules::games::application::vanilla_launch;
    use tauri::Emitter;

    let settings = state.get_settings();
    let game = settings
        .games
        .into_iter()
        .find(|g| g.id == game_id)
        .ok_or_else(|| AppError::NotFound("Game config not found".to_string()))?;
    let safe_mode_active = settings.safety.runtime_safe_mode_for(&game_id);
    let effective_mode = mode_override.unwrap_or(game.launch_mode);
    let require_loader = mode_override == Some(LaunchMode::Standalone);
    // Fail fast before renaming any mod folders to DISABLED.
    validate_mode_requirements(&game, effective_mode, require_loader)?;

    let vanilla_state = vanilla_launch::prepare_vanilla_run(
        &pool,
        &game_id,
        &game.mod_path,
        Some(&watcher.suppressor),
    )
    .await?;

    if let Err(err) = launch_game_inner(
        app.clone(),
        state.clone(),
        telemetry,
        game_id.clone(),
        mode_override,
    )
    .await
    {
        let _ = vanilla_launch::restore_vanilla_run(
            &pool,
            &game_id,
            safe_mode_active,
            Some(&watcher.suppressor),
        )
        .await;
        let _ = app.emit(vanilla_launch::VANILLA_STATE_CHANGED_EVENT, &game_id);
        return Err(err);
    }

    vanilla_launch::spawn_vanilla_exit_monitor(
        app.clone(),
        pool.inner().clone(),
        watcher.suppressor.clone(),
        game.clone(),
    );

    let _ = app.emit(vanilla_launch::VANILLA_STATE_CHANGED_EVENT, &game_id);
    Ok(vanilla_state)
}

#[specta::specta]
#[tauri::command]
pub async fn get_vanilla_launch_state(
    pool: tauri::State<'_, sqlx::SqlitePool>,
    game_id: String,
) -> Result<
    Option<crate::modules::games::application::vanilla_launch::VanillaLaunchStateDto>,
    AppError,
> {
    crate::modules::games::application::vanilla_launch::get_vanilla_state_dto(&pool, &game_id).await
}

#[specta::specta]
#[tauri::command]
pub async fn restore_vanilla_launch_state(
    app: tauri::AppHandle,
    pool: tauri::State<'_, sqlx::SqlitePool>,
    state: tauri::State<'_, ConfigService>,
    watcher: tauri::State<'_, crate::modules::workspace::api::scanner::watcher::WatcherState>,
    game_id: String,
) -> Result<crate::modules::games::application::vanilla_launch::RestoreVanillaResultDto, AppError> {
    use crate::modules::games::application::vanilla_launch;
    use tauri::Emitter;

    let safe_mode_active = state.get_settings().safety.runtime_safe_mode_for(&game_id);
    let result = vanilla_launch::restore_vanilla_run(
        &pool,
        &game_id,
        safe_mode_active,
        Some(&watcher.suppressor),
    )
    .await?;
    let _ = app.emit(vanilla_launch::VANILLA_STATE_CHANGED_EVENT, &game_id);
    Ok(result)
}

async fn launch_game_inner(
    app: tauri::AppHandle,
    state: tauri::State<'_, ConfigService>,
    telemetry: tauri::State<'_, crate::modules::system::api::telemetry::TelemetryStore>,
    game_id: String,
    mode_override: Option<LaunchMode>,
) -> Result<(), AppError> {
    use tauri::Emitter;

    let diagnostics_enabled = state.get_settings().diagnostics.telemetry_enabled;
    let telemetry = telemetry.capture();
    let started_at = Instant::now();
    let games = get_games(state).await?;
    let game = games
        .into_iter()
        .find(|g| g.id == game_id)
        .ok_or_else(|| AppError::NotFound("Game config not found".to_string()))?;

    let effective_mode = mode_override.unwrap_or(game.launch_mode);
    let require_loader = mode_override == Some(LaunchMode::Standalone);
    let use_custom_args = effective_mode == game.launch_mode;

    validate_mode_requirements(&game, effective_mode, require_loader)?;

    let _ = app.emit("launch:phase", "starting");
    if let Some(ref hook) = game.pre_launch {
        if hook.enabled && !hook.executable_path.trim().is_empty() {
            let _ = app.emit("launch:phase", "pre_launch_hook");
            if let Err(err) = execute_pre_launch_hook(hook).await {
                if hook.abort_launch_on_failure {
                    let _ = app.emit("launch:phase", "failed");
                    return Err(err);
                }
                log::warn!(
                    "Pre-launch hook failed for '{}' (continuing launch): {}",
                    game.name,
                    err
                );
            }
        }
    }

    let _ = app.emit("launch:phase", "launching_game");
    let result = match effective_mode {
        LaunchMode::XxmiManaged => launch_xxmi_managed_game(&game, use_custom_args).await,
        LaunchMode::Standalone => {
            launch_standalone_game(&game, use_custom_args, require_loader).await
        }
    };
    let _ = app.emit(
        "launch:phase",
        if result.is_ok() { "done" } else { "failed" },
    );
    if diagnostics_enabled && result.is_ok() {
        let event = crate::modules::system::api::telemetry::TelemetryEvent::new(
            crate::modules::system::api::telemetry::TelemetryOperation::Launch,
            crate::modules::system::api::telemetry::TelemetryOutcome::Success,
            crate::modules::system::api::telemetry::TelemetryErrorCode::None,
        )
        .with_duration(started_at.elapsed());
        let _ = telemetry
            .record_rollup(env!("CARGO_PKG_VERSION"), event, chrono::Utc::now())
            .await;
    }
    result
}

pub(crate) async fn execute_pre_launch_hook(
    hook: &crate::modules::games::domain::models::PreLaunchHookConfig,
) -> Result<(), AppError> {
    let hook = hook.clone().normalized();
    if !hook.enabled {
        return Ok(());
    }
    if hook.executable_path.is_empty() {
        return Err(AppError::Validation(
            "Pre-launch hook executable path cannot be empty.".to_string(),
        ));
    }

    let exe_path = PathBuf::from(&hook.executable_path);
    validate_pre_launch_executable(&exe_path)?;
    if let Some(ref raw_args) = hook.args {
        validate_launch_arguments(raw_args)?;
    }

    let working_dir = match hook.working_dir.as_deref() {
        Some(dir) => {
            let wd = PathBuf::from(dir);
            let meta = std::fs::symlink_metadata(&wd).map_err(|_| {
                AppError::NotFound(format!(
                    "Pre-launch hook working directory not found: {}",
                    wd.display()
                ))
            })?;
            if is_symlink_or_reparse(&meta) || !meta.is_dir() || is_unc_or_device_path(&wd) {
                return Err(AppError::Validation(
                    "Pre-launch hook working directory must be a non-symlink local folder."
                        .to_string(),
                ));
            }
            wd
        }
        None => exe_path.parent().unwrap_or(&exe_path).to_path_buf(),
    };

    if hook.run_as_admin {
        let exe_owned = exe_path.clone();
        let wd_owned = working_dir.clone();
        let args_owned = hook.args.clone();
        tokio::task::spawn_blocking(move || {
            crate::platform::process::launch_elevated_with_raw_args(
                &exe_owned,
                &wd_owned,
                args_owned.as_deref(),
            )
            .map_err(|error| {
                AppError::Io(format!("Failed to start elevated pre-launch hook: {error}"))
            })
        })
        .await
        .map_err(|error| AppError::Internal(format!("Pre-launch hook task failed: {error}")))??;
        return Ok(());
    }

    let mut command = tokio::process::Command::new(&exe_path);
    command.current_dir(&working_dir);
    if let Some(ref args_str) = hook.args {
        apply_tokio_launch_arguments(&mut command, args_str);
    }

    let mut child = command.spawn().map_err(|error| {
        AppError::Io(format!(
            "Failed to spawn pre-launch hook '{}': {error}",
            exe_path.display()
        ))
    })?;

    if !hook.wait_for_exit {
        return Ok(());
    }

    let timeout = std::time::Duration::from_secs(u64::from(hook.timeout_secs));
    match tokio::time::timeout(timeout, child.wait()).await {
        Ok(Ok(status)) if status.success() => Ok(()),
        Ok(Ok(status)) => Err(AppError::Io(format!(
            "Pre-launch hook exited with status {status}"
        ))),
        Ok(Err(error)) => Err(AppError::Io(format!(
            "Failed waiting for pre-launch hook: {error}"
        ))),
        Err(_) => {
            let _ = child.kill().await;
            Err(AppError::Io(format!(
                "Pre-launch hook timed out after {} seconds",
                hook.timeout_secs
            )))
        }
    }
}

pub(crate) fn validate_pre_launch_executable(path: &Path) -> Result<(), AppError> {
    if !path.is_absolute() || is_unc_or_device_path(path) {
        return Err(AppError::Validation(
            "Pre-launch hook must use a local absolute executable path.".to_string(),
        ));
    }
    let meta = std::fs::symlink_metadata(path).map_err(|_| {
        AppError::NotFound(format!(
            "Pre-launch hook executable not found: {}",
            path.display()
        ))
    })?;
    if is_symlink_or_reparse(&meta) || !meta.is_file() {
        return Err(AppError::Validation(
            "Pre-launch hook must point to a regular, non-symlink executable file.".to_string(),
        ));
    }
    let is_exe = path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"));
    if !is_exe {
        return Err(AppError::Validation(
            "Pre-launch hook must be a direct .exe binary (batch scripts and shells are disabled)."
                .to_string(),
        ));
    }
    if path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("cmd.exe"))
    {
        return Err(AppError::Validation(
            "Direct invocation of cmd.exe as a pre-launch hook is forbidden.".to_string(),
        ));
    }
    Ok(())
}

fn apply_tokio_launch_arguments(command: &mut tokio::process::Command, arguments: &str) {
    #[cfg(windows)]
    {
        command.raw_arg(arguments);
    }
    #[cfg(not(windows))]
    command.args(arguments.split_whitespace());
}

async fn launch_xxmi_managed_game(
    game: &GameConfig,
    use_custom_args: bool,
) -> Result<(), AppError> {
    let launcher_path = game
        .xxmi_launcher_exe
        .as_ref()
        .ok_or_else(|| {
            AppError::Validation("XXMI launcher is not configured for this game.".to_string())
        })?
        .clone();
    ensure_executable_file(&launcher_path, "XXMI launcher", false)?;

    let launcher_dir = launcher_path
        .parent()
        .unwrap_or(&launcher_path)
        .to_path_buf();
    let custom_args = use_custom_args
        .then(|| {
            game.launch_args
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
        })
        .flatten();
    if let Some(ref raw_args) = custom_args {
        validate_launch_arguments(raw_args)?;
    }
    let default_args = xxmi_launch_args(game.game_type);
    tokio::task::spawn_blocking(move || {
        if let Some(raw_args) = custom_args {
            crate::platform::process::launch_detached(
                &launcher_path,
                &launcher_dir,
                Some(&raw_args),
                true,
            )
        } else {
            crate::platform::process::launch_detached_with_args(
                &launcher_path,
                &launcher_dir,
                &default_args,
                true,
            )
        }
        .map_err(|error| AppError::Io(format!("Failed to start XXMI launcher: {error}")))
    })
    .await
    .map_err(|error| AppError::Internal(format!("Launch task failed: {error}")))??;

    Ok(())
}

fn xxmi_launch_args(game_type: GameType) -> [String; 3] {
    [
        "--nogui".to_string(),
        "--xxmi".to_string(),
        game_type.to_string(),
    ]
}

async fn start_configured_loader(launcher_path: &Path) -> Result<(), AppError> {
    use sysinfo::System;

    ensure_executable_file(launcher_path, "Loader", false)?;

    let probe_path = launcher_path.to_path_buf();
    let is_loader_running = tokio::task::spawn_blocking(move || {
        let mut sys = System::new();
        sys.refresh_processes_specifics(
            sysinfo::ProcessesToUpdate::All,
            true,
            sysinfo::ProcessRefreshKind::nothing().with_exe(sysinfo::UpdateKind::OnlyIfNotSet),
        );
        configured_loader_is_running(
            &probe_path,
            sys.processes().values().filter_map(|process| process.exe()),
        )
    })
    .await
    .map_err(|error| AppError::Internal(format!("Loader probe failed: {error}")))??;

    if !is_loader_running {
        log::info!("Starting Loader: {}", launcher_path.display());

        let launcher_path_owned = launcher_path.to_path_buf();
        let launcher_dir = launcher_path
            .parent()
            .unwrap_or(launcher_path)
            .to_path_buf();

        #[cfg(target_os = "windows")]
        {
            tokio::task::spawn_blocking(move || {
                crate::platform::process::launch_detached(
                    &launcher_path_owned,
                    &launcher_dir,
                    None,
                    true,
                )
            })
            .await
            .map_err(|error| AppError::Internal(format!("Loader launch failed: {error}")))??;
        }

        #[cfg(not(target_os = "windows"))]
        {
            std::process::Command::new(&launcher_path_owned)
                .current_dir(&launcher_dir)
                .spawn()
                .map_err(|error| AppError::Io(format!("Failed to start loader: {error}")))?;
        }

        wait_for_loader_startup(launcher_path).await;
    }

    Ok(())
}

fn has_configured_path(path: Option<&PathBuf>) -> bool {
    path.is_some_and(|p| !p.as_os_str().is_empty() && !p.to_string_lossy().trim().is_empty())
}

fn validate_mode_requirements(
    game: &GameConfig,
    effective_mode: LaunchMode,
    require_loader: bool,
) -> Result<(), AppError> {
    match effective_mode {
        LaunchMode::XxmiManaged => {
            if !has_configured_path(game.xxmi_launcher_exe.as_ref()) {
                return Err(AppError::Validation(
                    "XXMI launcher is not configured for this game.".to_string(),
                ));
            }
        }
        LaunchMode::Standalone => {
            if (require_loader
                || game.standalone_launch_target == StandaloneLaunchTarget::LoaderOnly)
                && !has_configured_path(game.loader_exe.as_ref())
            {
                return Err(AppError::Validation(
                    "Loader executable is not configured. Select your loader .exe in Launch settings."
                        .to_string(),
                ));
            }
            match game.standalone_launch_target {
                StandaloneLaunchTarget::DirectExe => {
                    if !has_configured_path(game.game_exe.as_ref()) {
                        return Err(AppError::Validation(
                            "Game executable is not configured. Select the game's .exe before using Play."
                                .to_string(),
                        ));
                    }
                }
                StandaloneLaunchTarget::OfficialLauncher => {
                    if !has_configured_path(game.official_launcher_exe.as_ref()) {
                        return Err(AppError::Validation(
                            "Official launcher executable is not configured. Select your launcher .exe in Launch settings."
                                .to_string(),
                        ));
                    }
                }
                StandaloneLaunchTarget::LoaderOnly => {}
            }
        }
    }
    Ok(())
}

async fn launch_standalone_game(
    game: &GameConfig,
    use_custom_args: bool,
    require_loader: bool,
) -> Result<(), AppError> {
    validate_mode_requirements(game, LaunchMode::Standalone, require_loader)?;
    match game.standalone_launch_target {
        StandaloneLaunchTarget::LoaderOnly => {
            let launcher_path = game.loader_exe.as_ref().ok_or_else(|| {
                AppError::Validation(
                    "Loader executable is not configured. Select your loader .exe before using Loader Only."
                        .to_string(),
                )
            })?;
            start_configured_loader(launcher_path).await?;
            return Ok(());
        }
        StandaloneLaunchTarget::OfficialLauncher => {
            let official_path = game.official_launcher_exe.as_ref().ok_or_else(|| {
                AppError::Validation(
                    "Official launcher executable is not configured. Select your launcher .exe in Launch settings."
                        .to_string(),
                )
            })?;
            ensure_official_launcher_file(official_path)?;
            if let Some(launcher_path) = &game.loader_exe {
                start_configured_loader(launcher_path).await?;
            }
            let normalized_path =
                crate::platform::process::strip_windows_verbatim_prefix(official_path);
            let launcher_dir = normalized_path
                .parent()
                .unwrap_or(&normalized_path)
                .to_path_buf();
            log::info!("Starting Official Launcher: {}", normalized_path.display());
            #[cfg(target_os = "windows")]
            {
                tokio::task::spawn_blocking(move || {
                    crate::platform::process::launch_detached(
                        &normalized_path,
                        &launcher_dir,
                        None,
                        false,
                    )
                    .map_err(|e| AppError::Io(format!("Failed to start official launcher: {e}")))
                })
                .await
                .map_err(|error| AppError::Internal(format!("Launch task failed: {error}")))??;
            }
            #[cfg(not(target_os = "windows"))]
            {
                std::process::Command::new(&normalized_path)
                    .current_dir(&launcher_dir)
                    .spawn()
                    .map_err(|e| AppError::Io(format!("Failed to start official launcher: {e}")))?;
            }
            return Ok(());
        }
        StandaloneLaunchTarget::DirectExe => {}
    }

    let game_path = game.game_exe.as_ref().ok_or_else(|| {
        AppError::Validation(
            "Game executable is not configured. Select the game's .exe before using Play."
                .to_string(),
        )
    })?;
    ensure_executable_file(game_path, "Game executable", true)?;

    if let Some(launcher_path) = &game.loader_exe {
        start_configured_loader(launcher_path).await?;
    }

    let normalized_game_path = crate::platform::process::strip_windows_verbatim_prefix(game_path);
    log::info!("Starting Game: {}", normalized_game_path.display());
    let game_dir = normalized_game_path
        .parent()
        .unwrap_or(&normalized_game_path)
        .to_path_buf();

    let is_script = normalized_game_path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("bat") || ext.eq_ignore_ascii_case("cmd"));
    let custom_args = use_custom_args
        .then(|| {
            game.launch_args
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
        })
        .flatten();
    if let Some(args_str) = custom_args {
        validate_launch_arguments_for_target(args_str, is_script)?;
    }

    if normalized_game_path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("lnk"))
    {
        if custom_args.is_some() {
            return Err(AppError::Validation(
                "Custom launch arguments are not supported for .lnk game shortcuts.".to_string(),
            ));
        }
        tokio::task::spawn_blocking(move || {
            crate::platform::process::launch_detached(&normalized_game_path, &game_dir, None, false)
                .map_err(|e| AppError::Io(format!("Failed to start game shortcut: {e}")))
        })
        .await
        .map_err(|error| AppError::Internal(format!("Launch task failed: {error}")))??;
        return Ok(());
    }

    #[cfg(target_os = "windows")]
    {
        let args_owned = custom_args.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            crate::platform::process::launch_detached(
                &normalized_game_path,
                &game_dir,
                args_owned.as_deref(),
                false,
            )
            .map_err(|e| AppError::Io(format!("Failed to start game: {e}")))
        })
        .await
        .map_err(|error| AppError::Internal(format!("Launch task failed: {error}")))??;
    }

    #[cfg(not(target_os = "windows"))]
    {
        let mut cmd = std::process::Command::new(&normalized_game_path);
        cmd.current_dir(&game_dir);

        // Apply args
        if let Some(trimmed) = custom_args {
            apply_launch_arguments(&mut cmd, trimmed);
        }

        cmd.spawn()
            .map_err(|e| AppError::Io(format!("Failed to start game: {e}")))?;
    }

    Ok(())
}

async fn wait_for_loader_startup(launcher_path: &Path) {
    use sysinfo::System;

    let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(2500);
    while tokio::time::Instant::now() < deadline {
        let probe_path = launcher_path.to_path_buf();
        let running = tokio::task::spawn_blocking(move || {
            let mut sys = System::new();
            sys.refresh_processes_specifics(
                sysinfo::ProcessesToUpdate::All,
                true,
                sysinfo::ProcessRefreshKind::nothing().with_exe(sysinfo::UpdateKind::OnlyIfNotSet),
            );
            configured_loader_is_running(
                &probe_path,
                sys.processes().values().filter_map(|process| process.exe()),
            )
            .unwrap_or(false)
        })
        .await
        .unwrap_or(false);

        if running {
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
}

fn configured_loader_is_running<'a>(
    configured: &Path,
    mut executables: impl Iterator<Item = &'a Path>,
) -> Result<bool, AppError> {
    let proof = crate::platform::fs::file_utils::FilesystemIdentityProof::capture(configured)?;
    Ok(executables.any(|path| {
        crate::platform::fs::file_utils::filesystem_identity(path).as_deref()
            == Some(proof.identity())
    }))
}

fn validate_launch_arguments(arguments: &str) -> Result<(), AppError> {
    validate_launch_arguments_for_target(arguments, false)
}

fn validate_launch_arguments_for_target(arguments: &str, is_script: bool) -> Result<(), AppError> {
    if arguments.chars().any(char::is_control) {
        return Err(AppError::Validation(
            "Launch arguments cannot contain control characters, newlines, or NUL bytes."
                .to_string(),
        ));
    }
    if is_script
        && arguments.chars().any(|ch| {
            matches!(
                ch,
                '&' | '|' | ';' | '<' | '>' | '^' | '%' | '`' | '$' | '(' | ')'
            )
        })
    {
        return Err(AppError::Validation(
            "Launch arguments for .bat/.cmd targets cannot contain shell metacharacters."
                .to_string(),
        ));
    }
    Ok(())
}

#[cfg(any(not(target_os = "windows"), test))]
fn apply_launch_arguments(command: &mut std::process::Command, arguments: &str) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.raw_arg(arguments);
    }
    #[cfg(not(windows))]
    command.args(arguments.split_whitespace());
}

fn ensure_local_regular_file(
    path: &Path,
    label: &str,
    require_absolute: bool,
) -> Result<(), AppError> {
    if (require_absolute && !path.is_absolute()) || is_unc_or_device_path(path) {
        return Err(AppError::Validation(format!(
            "{label} must use a local absolute path, not a UNC or device path: {}",
            path.display()
        )));
    }
    let meta = std::fs::symlink_metadata(path).map_err(|_| {
        AppError::NotFound(format!(
            "{label} executable not found at: {}",
            path.display()
        ))
    })?;
    if is_symlink_or_reparse(&meta) || !meta.is_file() {
        return Err(AppError::Validation(format!(
            "{label} must point to a regular, non-symlink file: {}",
            path.display()
        )));
    }
    Ok(())
}

pub(crate) fn ensure_official_launcher_file(path: &Path) -> Result<(), AppError> {
    ensure_local_regular_file(path, "Official launcher", true)?;
    let valid_ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe") || ext.eq_ignore_ascii_case("lnk"));
    if !valid_ext {
        return Err(AppError::Validation(
            "Official launcher must be a .exe or .lnk file (batch scripts are disabled)."
                .to_string(),
        ));
    }
    if path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("cmd.exe"))
    {
        return Err(AppError::Validation(
            "Direct invocation of cmd.exe as an official launcher is forbidden.".to_string(),
        ));
    }
    Ok(())
}

fn ensure_executable_file(path: &Path, label: &str, allow_scripts: bool) -> Result<(), AppError> {
    ensure_local_regular_file(path, label, true)?;
    let valid_ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ext.eq_ignore_ascii_case("exe")
                || (allow_scripts
                    && (ext.eq_ignore_ascii_case("lnk")
                        || ext.eq_ignore_ascii_case("bat")
                        || ext.eq_ignore_ascii_case("cmd")))
        });
    if !valid_ext {
        return Err(AppError::Validation(if allow_scripts {
            format!(
                "{label} must be a .exe, .lnk, .bat, or .cmd file: {}",
                path.display()
            )
        } else {
            format!(
                "{label} must be a .exe file for elevated launch: {}",
                path.display()
            )
        }));
    }
    if !allow_scripts
        && path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.eq_ignore_ascii_case("cmd.exe"))
    {
        return Err(AppError::Validation(format!(
            "Direct elevated invocation of cmd.exe as {label} is forbidden."
        )));
    }

    Ok(())
}

#[cfg(test)]
#[path = "tests/game_cmds_tests.rs"]
mod tests;
