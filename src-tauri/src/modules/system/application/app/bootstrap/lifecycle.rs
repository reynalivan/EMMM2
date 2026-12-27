use tauri::{Emitter, Manager};

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct CliSwitchGameEvent {
    game_id: String,
}

/// Handle a warm second-instance launch: restore main window, process deep links, and switch active game on `--game`.
pub fn handle_single_instance(app: &tauri::AppHandle, args: &[String]) {
    crate::modules::system::application::tray::restore_main_window(app);
    if crate::modules::system::application::app::readonly_audit::is_active() {
        return;
    }
    if let Some(intent) =
        crate::modules::system::application::app::deep_link::parse_deep_link_from_args(args)
    {
        if let Some(pending) = app.try_state::<
            crate::modules::system::adapters::tauri::app_cmds::PendingDeepLinkState,
        >() {
            pending.set(intent.clone());
        }
        let _ = app.emit("emmm:deep-link", &intent);
    }
    let Some(target) =
        crate::modules::system::application::app::cli_args::parse_cli_game_target(args)
    else {
        return;
    };
    let config = app.state::<crate::modules::settings::application::config::ConfigService>();
    let settings = config.get_settings();
    let Some(resolved_id) = crate::modules::system::application::app::cli_args::resolve_cli_game_id(
        &target,
        &settings.games,
    ) else {
        return;
    };
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        use tauri::Emitter;
        let config = handle.state::<crate::modules::settings::application::config::ConfigService>();
        let current_active = config.get_settings().active_game_id;
        if current_active.as_deref() != Some(resolved_id.as_str()) {
            let pool = handle.state::<sqlx::SqlitePool>();
            let disk_reconcile = handle.state::<
                crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState,
            >();
            let watcher = handle
                .state::<crate::modules::workspace::application::scanner::watcher::WatcherState>(
            );
            match crate::modules::settings::adapters::tauri::settings_cmds::switch_active_game_internal(
                handle.clone(),
                Some(resolved_id.clone()),
                config.inner(),
                pool.inner(),
                disk_reconcile.inner(),
                watcher.inner(),
            )
            .await
            {
                Ok(result) => {
                    if matches!(
                        result.phase,
                        crate::modules::reconciliation::api::disk_reconcile::types::GameActivationPhase::Failed
                            | crate::modules::reconciliation::api::disk_reconcile::types::GameActivationPhase::SourceUnavailable
                    ) {
                        log::warn!(
                            "Warm CLI game switch to '{resolved_id}' ended in {:?} (generation {})",
                            result.phase,
                            result.generation
                        );
                        return;
                    }
                }
                Err(error) => {
                    log::warn!("Warm CLI game switch to '{resolved_id}' failed: {error}");
                    return;
                }
            }
        }
        if let Err(error) = handle.emit(
            "cli:switch-game",
            CliSwitchGameEvent {
                game_id: resolved_id,
            },
        ) {
            log::warn!("Could not emit cli:switch-game event: {error}");
        }
    });
}

/// Initialize the abnormal-exit crash marker and panic hook before `ConfigService` starts.
pub fn init_crash_marker(
    app: &tauri::App,
    app_data_dir: &std::path::Path,
) -> Option<crate::modules::system::application::telemetry::PreviousSession> {
    let crash_marker = crate::modules::system::application::telemetry::CrashMarker::new(
        app_data_dir.join("telemetry-session-marker.json"),
    );
    let previous_session = crash_marker.take_previous_session().ok().flatten();
    if crash_marker
        .begin_session(env!("CARGO_PKG_VERSION"), chrono::Utc::now())
        .is_err()
    {
        log::warn!("Could not write the local abnormal-exit marker");
    }
    let panic_marker = crash_marker.clone();
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info.location().map(|location| {
            format!(
                "{}:{}:{}",
                location.file(),
                location.line(),
                location.column()
            )
        });
        let fingerprint =
            crate::modules::system::application::telemetry::ErrorFingerprint::from_stack_frame(
                env!("CARGO_PKG_VERSION"),
                crate::modules::system::application::telemetry::TelemetryOperation::Error,
                crate::modules::system::application::telemetry::TelemetryErrorCode::Panic,
                location.as_deref(),
            );
        let _ = panic_marker.record_panic(&fingerprint);
        previous_hook(info);
    }));
    app.manage(crash_marker);
    previous_session
}

/// Manage telemetry store/sink, record any prior abnormal-exit report, and spawn scheduled exports.
pub fn init_telemetry_services(
    app: &tauri::App,
    pool: &sqlx::SqlitePool,
    previous_session: Option<crate::modules::system::application::telemetry::PreviousSession>,
) {
    let app_handle = app.handle();
    let telemetry_store = crate::modules::system::application::telemetry::TelemetryStore::new(
        pool.clone(),
        app_handle
            .state::<crate::modules::settings::application::config::ConfigService>()
            .with_settings(|settings| settings.diagnostics.telemetry_enabled),
    );
    app.manage(telemetry_store.clone());
    app.manage(
        crate::modules::system::application::telemetry::TelemetrySink::start(
            telemetry_store.clone(),
        ),
    );
    if let Some(previous_session) = previous_session {
        let telemetry_store = telemetry_store.capture();
        let diagnostics_enabled = app_handle
            .state::<crate::modules::settings::application::config::ConfigService>()
            .get_settings()
            .diagnostics
            .telemetry_enabled;
        let was_panic = previous_session.panic_fingerprint.is_some();
        let crash_fingerprint = previous_session
            .panic_fingerprint
            .clone()
            .map(
                |digest| crate::modules::system::application::telemetry::ErrorFingerprint {
                    release: previous_session.release.clone(),
                    operation:
                        crate::modules::system::application::telemetry::TelemetryOperation::Error,
                    error_code:
                        crate::modules::system::application::telemetry::TelemetryErrorCode::Panic,
                    digest,
                },
            )
            .unwrap_or_else(|| {
                crate::modules::system::application::telemetry::ErrorFingerprint::from_stack_frame(
                    &previous_session.release,
                    crate::modules::system::application::telemetry::TelemetryOperation::Error,
                    crate::modules::system::application::telemetry::TelemetryErrorCode::Unknown,
                    None,
                )
            });
        tauri::async_runtime::spawn(async move {
            if diagnostics_enabled {
                let _ = telemetry_store
                    .record_rollup(
                        env!("CARGO_PKG_VERSION"),
                        crate::modules::system::application::telemetry::TelemetryEvent::new(
                            crate::modules::system::application::telemetry::TelemetryOperation::Error,
                            crate::modules::system::application::telemetry::TelemetryOutcome::Failed,
                            if was_panic {
                                crate::modules::system::application::telemetry::TelemetryErrorCode::Panic
                            } else {
                                crate::modules::system::application::telemetry::TelemetryErrorCode::Unknown
                            },
                        ),
                        chrono::Utc::now(),
                    )
                    .await;
            }
            let _ = telemetry_store
                .save_pending_crash(
                    crate::modules::system::application::telemetry::PendingCrashReport {
                        fingerprint: crash_fingerprint,
                        source: if was_panic {
                            crate::modules::system::application::telemetry::CrashSource::RustPanic
                        } else {
                            crate::modules::system::application::telemetry::CrashSource::PreviousSession
                        },
                        created_at_utc: chrono::Utc::now().to_rfc3339(),
                    },
                )
                .await;
        });
    }
    let telemetry_exporter =
        crate::modules::system::application::telemetry_exporter::TelemetryExporter::from_build_environment();
    let telemetry_handle = app_handle.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            let enabled = telemetry_handle
                .try_state::<crate::modules::settings::application::config::ConfigService>()
                .map(|config| config.get_settings().diagnostics.telemetry_enabled)
                .unwrap_or(false);
            let store = telemetry_handle
                .try_state::<crate::modules::system::application::telemetry::TelemetryStore>()
                .map(|state| state.inner().clone());
            if enabled {
                if let Some(store) = store {
                    telemetry_exporter.export_scheduled(&store).await;
                }
            }
            tokio::time::sleep(std::time::Duration::from_secs(24 * 60 * 60)).await;
        }
    });
}

/// Register startup/runtime deep-link listeners and schedule the daily profile snapshot.
pub fn init_deep_link_and_daily_snapshot(app_handle: &tauri::AppHandle) {
    use tauri_plugin_deep_link::DeepLinkExt;

    let startup_args: Vec<String> = std::env::args().collect();
    if let Some(intent) =
        crate::modules::system::application::app::deep_link::parse_deep_link_from_args(
            &startup_args,
        )
    {
        app_handle
            .state::<crate::modules::system::adapters::tauri::app_cmds::PendingDeepLinkState>()
            .set(intent);
    }

    let dl_app = app_handle.clone();
    app_handle.deep_link().on_open_url(move |event| {
        if crate::modules::system::application::app::readonly_audit::is_active() {
            return;
        }
        for url in event.urls() {
            if let Ok(intent) =
                crate::modules::system::application::app::deep_link::parse_emmm_uri(url.as_str())
            {
                if let Some(pending) = dl_app.try_state::<
                    crate::modules::system::adapters::tauri::app_cmds::PendingDeepLinkState,
                >() {
                    pending.set(intent.clone());
                }
                let _ = dl_app.emit("emmm:deep-link", &intent);
            }
        }
    });

    let has_configured_games = app_handle
        .try_state::<crate::modules::settings::application::config::ConfigService>()
        .is_some_and(|config| config.with_settings(|settings| !settings.games.is_empty()));
    if has_configured_games {
        if let Ok(snapshot_dir) = app_handle.path().app_data_dir() {
            let snapshot_pool = app_handle.state::<sqlx::SqlitePool>().inner().clone();
            tauri::async_runtime::spawn(async move {
                if let Err(err) =
                    crate::modules::system::application::backup::snapshot::ensure_daily_snapshot(
                        &snapshot_dir,
                        &snapshot_pool,
                    )
                    .await
                {
                    log::warn!("Daily profile snapshot skipped: {err}");
                }
            });
        }
    }
}

/// Shared shutdown signal for background schedulers decoupled from subsystem-specific state.
#[derive(Default)]
pub struct AppShutdownFlag(pub std::sync::Arc<std::sync::atomic::AtomicBool>);

/// Handle top-level Tauri `RunEvent` lifecycle callbacks.
pub fn handle_run_event(app: &tauri::AppHandle, event: tauri::RunEvent) {
    match event {
        tauri::RunEvent::Ready => {
            if !crate::modules::system::application::app::readonly_audit::is_active() {
                super::run_deferred_staging_cleanup(app.clone());
                crate::modules::workspace::application::scanner::master_db::catalog_import::start_cleanup(app);
                crate::modules::duplicates::application::cold_storage::start_auto_sweeper(
                    app.clone(),
                );
                crate::modules::system::application::tray::sync_tray(app);
                crate::modules::automation::application::gamepad::start_gamepad_poller(app.clone());
                if let Some(shutdown) = app.try_state::<AppShutdownFlag>() {
                    crate::modules::discover::application::update_checker::spawn_auto_update_scheduler(
                        app.clone(),
                        shutdown.0.clone(),
                    );
                }
                #[cfg(any(windows, target_os = "linux"))]
                {
                    let dl_reg_app = app.clone();
                    tauri::async_runtime::spawn_blocking(move || {
                        use tauri_plugin_deep_link::DeepLinkExt;
                        if let Err(err) = dl_reg_app.deep_link().register_all() {
                            log::warn!("Could not register emmm:// protocol handler: {err}");
                        }
                    });
                }
            }
            // Register global hotkeys once after the native event loop is ready.
            let settings = app
                .try_state::<crate::modules::settings::application::config::ConfigService>()
                .map(|config| config.get_settings().hotkeys);
            if let (Some(settings), Some(manager)) = (
                settings,
                app.try_state::<crate::modules::automation::application::hotkeys::manager::HotkeyManager>(),
            ) {
                if let Err(error) = manager.update_bindings(app, &settings) {
                    log::warn!("ready: global hotkey registration failed: {error}");
                }
            }
        }
        tauri::RunEvent::Exit => {
            if let Some(shutdown) = app.try_state::<AppShutdownFlag>() {
                shutdown.0.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            if let Some(gamepad) = app.try_state::<crate::modules::automation::application::gamepad::GamepadRuntimeState>() {
                gamepad.stop_flag.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            crate::modules::system::application::tray::remove_tray(app);
            crate::modules::mcp::api::stop_bridge(app);
            crate::modules::system::application::external_tools::terminate_tracked_tools();
            if let Some(marker) =
                app.try_state::<crate::modules::system::application::telemetry::CrashMarker>()
            {
                if let Err(err) = marker.clear() {
                    log::warn!("Failed to clear crash marker on exit: {err}");
                }
            }
        }
        tauri::RunEvent::WindowEvent { label, event, .. } if label == "main" => match event {
            tauri::WindowEvent::CloseRequested { api, .. } => {
                if crate::modules::system::application::tray::should_hide_on_close(app) {
                    api.prevent_close();
                    if let Some(win) = app.get_webview_window("main") {
                        let _ = win.hide();
                    }
                } else if let Some(overlay) = app.get_webview_window(
                    crate::modules::automation::adapters::tauri::overlay_cmds::OVERLAY_WINDOW_LABEL,
                ) {
                    let _ = overlay.destroy();
                }
            }
            tauri::WindowEvent::Resized(_)
                if crate::modules::system::application::tray::should_hide_on_minimize(app) =>
            {
                if let Some(win) = app.get_webview_window("main") {
                    if win.is_minimized().unwrap_or(false) {
                        let _ = win.hide();
                    }
                }
            }
            _ => {}
        },
        _ => {}
    }
}
