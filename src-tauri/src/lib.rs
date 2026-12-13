#[cfg(not(test))]
use tauri::Manager;
#[cfg(not(test))]
use tauri_plugin_log::{Target, TargetKind};

pub mod modules;
pub mod platform;
pub mod shared;
#[cfg(test)]
pub mod test_utils;

/// Standard prefix for disabled mod folders. Shared across commands.
pub const DISABLED_PREFIX: &str = "DISABLED ";

macro_rules! emmm_collect_commands {
    () => {
        tauri_specta::collect_commands![
            crate::modules::system::adapters::tauri::app_cmds::exit_app,
            crate::modules::system::adapters::tauri::app_cmds::check_config_status,
            crate::modules::system::adapters::tauri::app_cmds::get_pending_crash_report,
            crate::modules::system::adapters::tauri::app_cmds::discard_pending_crash_report,
            crate::modules::system::adapters::tauri::app_cmds::record_native_error_metric,
            crate::modules::system::adapters::tauri::file_lock_cmds::get_file_lock_info,
            crate::modules::system::adapters::tauri::file_lock_cmds::control_file_lock_process,
            crate::modules::system::adapters::tauri::file_lock_cmds::dismiss_file_lock_recovery,
            crate::modules::dashboard::adapters::tauri::dashboard_cmds::get_dashboard_stats,
            crate::modules::dashboard::adapters::tauri::dashboard_cmds::get_active_keybindings,
            crate::modules::workspace::adapters::tauri::workspace_cmds::get_workspace_structure,
            crate::modules::workspace::adapters::tauri::workspace_cmds::get_workspace_explorer_page,
            crate::modules::workspace::adapters::tauri::workspace_cmds::execute_workspace_explorer_bulk,
            crate::modules::workspace::adapters::tauri::workspace_cmds::get_workspace_preview,
            crate::modules::workspace::adapters::tauri::workspace_cmds::execute_workspace_switch,
            crate::modules::reconciliation::adapters::tauri::toggle_projection::get_workspace_switch_snapshot,
            crate::modules::workspace::adapters::tauri::workspace_cmds::admit_workspace_switch_intent,
            crate::modules::workspace::adapters::tauri::workspace_cmds::execute_workspace_object_bulk_switch,
            crate::modules::system::adapters::tauri::app_cmds::get_logs,
            crate::modules::system::adapters::tauri::app_cmds::open_log_folder,
            crate::modules::system::adapters::tauri::app_cmds::reset_database,
            crate::modules::system::adapters::tauri::app_cmds::check_configured_path_exists_cmd,
            crate::modules::games::adapters::tauri::game_cmds::auto_detect_games,
            crate::modules::games::adapters::tauri::executable_cmds::discover_game_executables,
            crate::modules::games::adapters::tauri::executable_cmds::validate_game_executable,
            crate::modules::games::adapters::tauri::game_cmds::resolve_game_folder,
            crate::modules::games::adapters::tauri::game_cmds::add_game_manual,
            crate::modules::games::adapters::tauri::game_cmds::save_onboarding_games,
            crate::modules::games::adapters::tauri::game_cmds::get_games,
            crate::modules::games::adapters::tauri::game_cmds::launch_game,
            crate::modules::catalog::adapters::tauri::master_db_cmds::get_game_schema,
            crate::modules::catalog::adapters::tauri::master_db_cmds::get_object,
            crate::modules::catalog::adapters::tauri::master_db_cmds::get_master_db,
            crate::modules::catalog::adapters::tauri::master_db_cmds::get_catalog_pack_status,
            crate::modules::catalog::adapters::tauri::master_db_cmds::open_catalog_pack_folder,
            crate::modules::catalog::adapters::tauri::master_db_cmds::refresh_catalog_pack,
            crate::modules::catalog::adapters::tauri::master_db_cmds::check_catalog_update,
            crate::modules::catalog::adapters::tauri::master_db_cmds::install_catalog_update,
            crate::modules::catalog::adapters::tauri::master_db_cmds::preview_catalog_github_import,
            crate::modules::catalog::adapters::tauri::master_db_cmds::preview_catalog_local_import,
            crate::modules::catalog::adapters::tauri::master_db_cmds::install_catalog_import,
            crate::modules::catalog::adapters::tauri::master_db_cmds::discard_catalog_import,
            crate::modules::catalog::adapters::tauri::master_db_cmds::get_object_identity_suggestion_status,
            crate::modules::catalog::adapters::tauri::master_db_cmds::list_object_identity_suggestions,
            crate::modules::catalog::adapters::tauri::master_db_cmds::retry_object_identity_suggestions,
            crate::modules::catalog::adapters::tauri::master_db_cmds::dismiss_object_identity_suggestion,
            crate::modules::catalog::adapters::tauri::master_db_cmds::reset_object_identity_suggestion_dismissals,
            crate::modules::catalog::adapters::tauri::master_db_cmds::search_master_db,
            crate::modules::catalog::adapters::tauri::master_db_cmds::pin_object,
            crate::modules::workspace::adapters::tauri::scanner_conflict_cmds::detect_conflicts_cmd,
            crate::modules::workspace::adapters::tauri::scanner_conflict_cmds::detect_conflicts_in_folder_cmd,
            crate::modules::library::adapters::tauri::thumbnail_cmds::get_mod_thumbnail,
            crate::modules::library::adapters::tauri::mod_core_cmds::open_in_explorer,
            crate::modules::library::adapters::tauri::mod_core_cmds::open_ini_in_editor,
            crate::modules::library::adapters::tauri::mod_core_cmds::reveal_object_in_explorer,
            crate::modules::library::adapters::tauri::mod_core_cmds::create_mod_folder,
            crate::modules::library::adapters::tauri::conflict_cmds::get_folder_conflict_details,
            crate::modules::library::adapters::tauri::conflict_cmds::open_folder_conflict_candidate,
            crate::modules::library::adapters::tauri::conflict_cmds::resolve_folder_name_conflict,
            crate::modules::library::adapters::tauri::conflict_cmds::trash_folder_conflict_candidate,
            crate::modules::library::adapters::tauri::conflict_cmds::ignore_object_conflict,
            crate::modules::library::adapters::tauri::conflict_cmds::revoke_object_conflict,
            crate::modules::library::adapters::tauri::conflict_cmds::list_ignored_object_conflicts,
            crate::modules::library::adapters::tauri::mod_core_cmds::rename_mod_folder,
            crate::modules::library::adapters::tauri::mod_bulk_cmds::bulk_toggle_mods,
            crate::modules::library::adapters::tauri::mod_bulk_cmds::bulk_delete_mods,
            crate::modules::library::adapters::tauri::mod_bulk_cmds::bulk_update_info,
            crate::modules::library::adapters::tauri::mod_bulk_cmds::bulk_set_mod_safety,
            crate::modules::library::adapters::tauri::mod_bulk_cmds::bulk_toggle_favorite,
            crate::modules::library::adapters::tauri::mod_bulk_cmds::bulk_pin_mods,
            crate::modules::library::adapters::tauri::mod_bulk_cmds::bulk_cancel,
            crate::modules::library::adapters::tauri::mod_meta_cmds::toggle_mod_safe,
            crate::modules::library::adapters::tauri::mod_meta_cmds::suggest_random_mods,
            crate::modules::library::adapters::tauri::mod_meta_cmds::preview_randomized_loadout,
            crate::modules::library::adapters::tauri::mod_meta_cmds::apply_randomized_loadout,
            crate::modules::library::adapters::tauri::mod_meta_cmds::get_active_mod_conflicts,
            crate::modules::library::adapters::tauri::mod_meta_cmds::list_ignored_active_mod_conflict_group_keys,
            crate::modules::library::adapters::tauri::mod_meta_cmds::set_active_mod_conflict_groups_ignored,
            crate::modules::library::adapters::tauri::mod_meta_cmds::read_mod_info,
            crate::modules::library::adapters::tauri::mod_meta_cmds::update_mod_info,
            crate::modules::library::adapters::tauri::mod_meta_cmds::set_mod_category,
            crate::modules::library::adapters::tauri::mod_meta_cmds::set_object_mods_category,
            crate::modules::library::adapters::tauri::mod_meta_cmds::list_move_targets_for_object,
            crate::modules::library::adapters::tauri::mod_meta_cmds::move_mods_to_object,
            crate::modules::library::adapters::tauri::mod_thumbnail_cmds::update_mod_thumbnail,
            crate::modules::library::adapters::tauri::mod_thumbnail_cmds::paste_thumbnail,
            crate::modules::library::adapters::tauri::thumbnail_cmds::delete_mod_thumbnail,
            crate::modules::library::adapters::tauri::trash_cmds::delete_mod,
            crate::modules::library::adapters::tauri::trash_cmds::open_recycle_bin,
            crate::modules::library::adapters::tauri::preview_cmds::list_mod_ini_files,
            crate::modules::library::adapters::tauri::preview_cmds::read_mod_ini,
            crate::modules::library::adapters::tauri::preview_cmds::read_mod_ini_documents,
            crate::modules::library::adapters::tauri::preview_cmds::write_mod_ini,
            crate::modules::library::adapters::tauri::preview_cmds::list_mod_preview_images_with_visibility,
            crate::modules::library::adapters::tauri::preview_cmds::set_mod_preview_image_hidden,
            crate::modules::library::adapters::tauri::preview_cmds::save_mod_preview_image,
            crate::modules::library::adapters::tauri::preview_cmds::remove_mod_preview_image,
            crate::modules::library::adapters::tauri::preview_cmds::clear_mod_preview_images,
            crate::modules::library::adapters::tauri::mod_health_cmds::analyze_mod_health,
            modules::ingestion::adapters::tauri::tauri::create_import_batch,
            modules::ingestion::adapters::tauri::tauri::get_import_batch,
            modules::ingestion::adapters::tauri::tauri::list_import_batches,
            modules::ingestion::adapters::tauri::tauri::analyze_import_batch,
            modules::ingestion::adapters::tauri::tauri::analyze_import_batch_with_options,
            modules::ingestion::adapters::tauri::tauri::set_import_item_classification,
            modules::ingestion::adapters::tauri::tauri::refresh_import_item_suggestions,
            modules::ingestion::adapters::tauri::tauri::preview_import_library_readiness,
            modules::ingestion::adapters::tauri::tauri::refresh_import_batch_matches,
            modules::ingestion::adapters::tauri::tauri::mark_import_batch_review_started,
            modules::ingestion::adapters::tauri::tauri::set_import_item_decision,
            modules::ingestion::adapters::tauri::tauri::rename_import_item_plan,
            modules::ingestion::adapters::tauri::tauri::get_import_source_preview,
            modules::ingestion::adapters::tauri::tauri::reveal_import_source,
            modules::ingestion::adapters::tauri::tauri::reveal_import_destination,
            modules::ingestion::adapters::tauri::tauri::cancel_import_batch,
            modules::ingestion::adapters::tauri::tauri::commit_import_batch,
            modules::ingestion::adapters::tauri::tauri::get_mod_inbox,
            modules::ingestion::adapters::tauri::tauri::create_mod_inbox_folder,
            modules::ingestion::adapters::tauri::tauri::open_mod_inbox_folder,
            modules::ingestion::adapters::tauri::tauri::create_mod_inbox_batch,
            modules::ingestion::adapters::tauri::tauri::delete_processed_mod_inbox_sources,
            modules::ingestion::adapters::tauri::tauri::start_mod_inbox_watcher,
            modules::ingestion::adapters::tauri::tauri::stop_mod_inbox_watcher,
            modules::ingestion::adapters::tauri::tauri::preview_object_classification_batch,
            modules::ingestion::adapters::tauri::tauri::list_canonical_classification_catalog,
            modules::ingestion::adapters::tauri::tauri::apply_object_classification_batch,
            modules::ingestion::adapters::tauri::tauri::preview_relocation_batch,
            crate::modules::settings::adapters::tauri::settings_cmds::get_settings,
            crate::modules::settings::adapters::tauri::settings_cmds::get_keyviewer_runtime_diagnostics,
            crate::modules::settings::adapters::tauri::settings_cmds::save_settings,
            crate::modules::settings::adapters::tauri::settings_cmds::set_ai_api_key,
            crate::modules::settings::adapters::tauri::settings_cmds::delete_ai_api_key,
            crate::modules::settings::adapters::tauri::settings_cmds::test_ai_connection,
            crate::modules::settings::adapters::tauri::settings_cmds::set_active_game,
            crate::modules::settings::adapters::tauri::settings_cmds::set_auto_close_launcher,
            crate::modules::settings::adapters::tauri::settings_cmds::set_telemetry_enabled,
            crate::modules::settings::adapters::tauri::settings_cmds::set_mod_viewer_executable,
            crate::modules::settings::adapters::tauri::settings_cmds::launch_mod_viewer,
            crate::modules::settings::adapters::tauri::settings_cmds::run_maintenance,
            crate::modules::settings::adapters::tauri::settings_cmds::clear_old_thumbnails,
            crate::modules::system::adapters::tauri::theme_cmds::list_custom_themes,
            crate::modules::system::adapters::tauri::theme_cmds::load_custom_theme,
            crate::modules::system::adapters::tauri::theme_cmds::import_custom_theme,
            crate::modules::system::adapters::tauri::theme_cmds::export_custom_theme_template,
            crate::modules::catalog::adapters::tauri::object_cmds::get_objects_cmd,
            crate::modules::catalog::adapters::tauri::object_cmds::get_category_counts_cmd,
            crate::modules::catalog::adapters::tauri::object_cmds::create_object_cmd,
            crate::modules::catalog::adapters::tauri::object_cmds::update_object_cmd,
            crate::modules::catalog::adapters::tauri::object_cmds::delete_object_cmd,
            modules::collections::adapters::tauri::tauri::get_collection_runtime_state,
            modules::collections::adapters::tauri::tauri::get_collection_runtime_descriptor,
            modules::collections::adapters::tauri::tauri::get_apply_progress,
            modules::collections::adapters::tauri::tauri::list_collections,
            modules::collections::adapters::tauri::tauri::create_collection,
            modules::collections::adapters::tauri::tauri::save_current_runtime_as_collection,
            modules::collections::adapters::tauri::tauri::apply_collection,
            modules::collections::adapters::tauri::tauri::update_collection,
            modules::collections::adapters::tauri::tauri::replace_collection_with_current_state,
            modules::collections::adapters::tauri::tauri::save_collection_changes,
            modules::collections::adapters::tauri::tauri::restore_last_changes,
            modules::collections::adapters::tauri::tauri::clear_last_changes,
            modules::collections::adapters::tauri::tauri::delete_collection,
            modules::collections::adapters::tauri::tauri::app_startup_check,
            modules::collections::adapters::tauri::tauri::resolve_recovery_task,
            modules::collections::adapters::tauri::tauri::get_collection_preview,
            modules::collections::adapters::tauri::tauri::preview_apply_collection,
            crate::modules::workspace::adapters::tauri::folder_entries_cmds::list_folder_entries_cmd,
            crate::modules::reconciliation::adapters::tauri::disk_reconcile_cmds::apply_game_mods_directory,
            crate::modules::reconciliation::adapters::tauri::disk_reconcile_cmds::reconcile_disk_state_cmd,
            crate::modules::reconciliation::adapters::tauri::runtime_sync::retry_runtime_sync,
            crate::modules::reconciliation::adapters::tauri::disk_reconcile_cmds::begin_onboarding_indexing,
            crate::modules::reconciliation::adapters::tauri::disk_reconcile_cmds::reconcile_onboarding_indexing_game,
            crate::modules::reconciliation::adapters::tauri::disk_reconcile_cmds::continue_onboarding_indexing_in_background,
            crate::modules::reconciliation::adapters::tauri::disk_reconcile_cmds::get_onboarding_indexing_background_status,
            crate::modules::reconciliation::adapters::tauri::disk_reconcile_cmds::cancel_onboarding_indexing,
            crate::modules::reconciliation::adapters::tauri::disk_reconcile_cmds::inspect_game_mods_directory,
            crate::modules::reconciliation::adapters::tauri::disk_reconcile_cmds::resolve_rename_confirmations,
            crate::modules::duplicates::adapters::tauri::tauri::dup_scan_start,
            crate::modules::duplicates::adapters::tauri::tauri::dup_scan_cancel,
            crate::modules::duplicates::adapters::tauri::tauri::dup_scan_get_report,
            crate::modules::duplicates::adapters::tauri::tauri::dup_resolve_batch,
            crate::modules::duplicates::adapters::tauri::tauri::get_ignored_pairs,
            crate::modules::duplicates::adapters::tauri::tauri::remove_ignored_pair,
            crate::modules::updates::adapters::tauri::update_cmds::check_app_update,
            crate::modules::updates::adapters::tauri::update_cmds::install_app_update,
            crate::modules::automation::adapters::tauri::hotkey_cmds::save_hotkey_configuration,
            crate::modules::automation::adapters::tauri::hotkey_cmds::get_reload_key,
            crate::modules::automation::adapters::tauri::hotkey_notice::get_hotkey_notice,
            crate::modules::automation::adapters::tauri::hotkey_notice::hotkey_notice_ready,
            modules::browser::adapters::tauri::tauri::browser_open_tab,
            modules::browser::adapters::tauri::tauri::browser_navigate,
            modules::browser::adapters::tauri::tauri::browser_go_back,
            modules::browser::adapters::tauri::tauri::browser_go_forward,
            modules::browser::adapters::tauri::tauri::browser_reload_tab,
            modules::browser::adapters::tauri::tauri::browser_open_externally,
            modules::browser::adapters::tauri::tauri::browser_set_zoom,
            modules::browser::adapters::tauri::tauri::browser_find_in_page,
            modules::browser::adapters::tauri::tauri::browser_get_adblock_enabled,
            modules::browser::adapters::tauri::tauri::browser_set_adblock_enabled,
            modules::browser::adapters::tauri::tauri::browser_clear_cookies_and_site_data,
            modules::browser::adapters::tauri::tauri::browser_clear_cache,
            modules::browser::adapters::tauri::tauri::browser_list_bookmarks,
            modules::browser::adapters::tauri::tauri::browser_add_bookmark,
            modules::browser::adapters::tauri::tauri::browser_delete_bookmark,
            modules::browser::adapters::tauri::tauri::browser_update_bookmark,
            modules::browser::adapters::tauri::tauri::browser_list_history,
            modules::browser::adapters::tauri::tauri::browser_clear_history,
            modules::browser::adapters::tauri::tauri::browser_get_session_tabs,
            modules::browser::adapters::tauri::tauri::browser_save_session_tabs,
            modules::browser::adapters::tauri::tauri::browser_get_privacy_summary,
            modules::browser::adapters::tauri::tauri::browser_get_homepage,
            modules::browser::adapters::tauri::tauri::browser_set_homepage,
            modules::browser::adapters::tauri::tauri::browser_get_retention_days,
            modules::browser::adapters::tauri::tauri::browser_set_retention_days,
            modules::browser::adapters::tauri::tauri::browser_list_downloads,
            modules::browser::adapters::tauri::tauri::browser_cancel_download,
            modules::browser::adapters::tauri::tauri::browser_pause_download,
            modules::browser::adapters::tauri::tauri::browser_resume_download,
            modules::browser::adapters::tauri::tauri::browser_confirm_download,
            modules::browser::adapters::tauri::tauri::browser_reject_download,
            modules::browser::adapters::tauri::tauri::browser_retry_download,
            modules::browser::adapters::tauri::tauri::browser_refresh_download_link,
            modules::browser::adapters::tauri::tauri::browser_open_download_source,
            modules::browser::adapters::tauri::tauri::browser_delete_download,
            modules::browser::adapters::tauri::tauri::browser_rename_download,
            modules::browser::adapters::tauri::tauri::browser_open_download_file,
            modules::browser::adapters::tauri::tauri::browser_open_download_location,
            modules::browser::adapters::tauri::tauri::browser_clear_old_downloads,
        ]
    };
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
#[cfg(not(test))]
pub fn run() {
    let builder = tauri_specta::Builder::<tauri::Wry>::new().commands(emmm_collect_commands!());
    let application_handler = builder.invoke_handler();

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.set_focus();
                let _ = window.unminimize();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    use tauri_plugin_global_shortcut::ShortcutState;
                    if let Some(hotkey_manager) =
                        app.try_state::<crate::modules::automation::application::hotkeys::manager::HotkeyManager>()
                    {
                        match event.state {
                            ShortcutState::Pressed => hotkey_manager
                                .inner()
                                .on_shortcut_pressed(app, &shortcut.to_string()),
                            ShortcutState::Released => hotkey_manager
                                .inner()
                                .on_shortcut_released(&shortcut.to_string()),
                        }
                    }
                })
                .build(),
        )
        .plugin(
            tauri_plugin_log::Builder::default()
                .level(log::LevelFilter::Info)
                .max_file_size(1_048_576)
                .rotation_strategy(tauri_plugin_log::RotationStrategy::KeepSome(3))
                .targets([
                    Target::new(TargetKind::Stdout),
                    Target::new(TargetKind::LogDir {
                        file_name: Some("emmm.log".into()),
                    }),
                    Target::new(TargetKind::Webview),
                ])
                .build(),
        )
        .manage(crate::modules::workspace::application::scanner::watcher::WatcherState::new())
        .manage(crate::modules::ingestion::application::import_batch::mod_inbox_watcher::ModInboxWatcherState::new())
        .manage(crate::modules::ingestion::application::import_batch::extraction_state::ImportExtractionState::default())
        .manage(crate::modules::ingestion::application::import_batch::target_manifest_index::TargetManifestIndexState::new())
        .manage(crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState::new())
        .manage(crate::modules::reconciliation::application::disk_reconcile::onboarding_session::OnboardingIndexingSessionStore::new())
        .manage(crate::modules::browser::application::browser::browser_service::BrowserAdblockState::default())
        .manage(crate::modules::workspace::application::scanner::master_db::CatalogUpdateState::default())
        .manage(crate::modules::workspace::application::scanner::master_db::CatalogImportState::default())
        .manage(crate::modules::catalog::application::objects::identity_suggestions::IdentitySuggestionState::default())
        .manage(crate::modules::mutation::coordinator::MutationCoordinator::unconfigured())
        .setup(move |app| {
            let app_handle = app.handle();
            crate::modules::system::application::app::readonly_audit::initialize_bootstrap_guards(
                &app.config().identifier,
                &app_handle.path().app_data_dir()?,
            )?;
            crate::modules::workspace::application::scanner::master_db::catalog_import::start_cleanup(app_handle);

            crate::modules::system::application::app::bootstrap::center_window_if_offscreen(app_handle);

            #[cfg(desktop)]
            app_handle.plugin(tauri_plugin_updater::Builder::new().build())?;

            let previous_session = if let Ok(app_data_dir) = app_handle.path().app_data_dir() {
                crate::platform::images::thumbnail_cache::ThumbnailCache::init(&app_data_dir);

                #[cfg(desktop)]
                app.manage(crate::modules::system::application::app::bootstrap::init_pool(&app_data_dir));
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
                        format!("{}:{}:{}", location.file(), location.line(), location.column())
                    });
                    let fingerprint = crate::modules::system::application::telemetry::ErrorFingerprint::from_stack_frame(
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
            } else {
                None
            };

            let pool_ref: tauri::State<'_, sqlx::SqlitePool> = app.state();
            let credential_store =
                crate::platform::security::credential_store::CredentialStore::for_app_identifier(
                    &app.config().identifier,
                );
            let has_ai_api_key = match credential_store.has_ai_api_key() {
                Ok(has_api_key) => has_api_key,
                Err(error) => {
                    log::warn!("Could not read AI API credential status: {error}");
                    false
                }
            };
            let config_service = crate::modules::settings::application::config::ConfigService::init(
                app_handle,
                pool_ref.inner().clone(),
            );
            config_service.set_ai_key_status(has_ai_api_key);
            app.manage(credential_store);
            app.manage(config_service);
            crate::modules::system::api::sync_asset_protocol_scope(app_handle);
            let recovery_app = app_handle.clone();
            crate::modules::system::api::file_lock::initialize_file_lock_contexts(move || {
                recovery_app.state::<crate::modules::settings::api::config::ConfigService>().with_settings(|settings| {
                    settings.active_game().map(|game| crate::modules::system::api::file_lock::FileLockGameSnapshot {
                        game_id: game.id.clone(), root: game.mod_path.clone(),
                    })
                })
            });
            let telemetry_store =
                crate::modules::system::application::telemetry::TelemetryStore::new(
                    pool_ref.inner().clone(),
                    app_handle.state::<crate::modules::settings::application::config::ConfigService>()
                        .with_settings(|settings| settings.diagnostics.telemetry_enabled),
                );
            app.manage(telemetry_store.clone());
            app.manage(crate::modules::system::application::telemetry::TelemetrySink::start(
                telemetry_store.clone(),
            ));
            if let Some(previous_session) = previous_session {
                let telemetry_store = telemetry_store.capture();
                let diagnostics_enabled = app_handle
                    .state::<crate::modules::settings::application::config::ConfigService>()
                    .get_settings()
                    .diagnostics
                    .telemetry_enabled;
                let was_panic = previous_session.panic_fingerprint.is_some();
                let crash_fingerprint = previous_session.panic_fingerprint.clone().map(|digest| {
                    crate::modules::system::application::telemetry::ErrorFingerprint {
                        release: previous_session.release.clone(),
                        operation: crate::modules::system::application::telemetry::TelemetryOperation::Error,
                        error_code: crate::modules::system::application::telemetry::TelemetryErrorCode::Panic,
                        digest,
                    }
                }).unwrap_or_else(|| {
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
                        .save_pending_crash(crate::modules::system::application::telemetry::PendingCrashReport {
                            fingerprint: crash_fingerprint,
                            source: if was_panic {
                                crate::modules::system::application::telemetry::CrashSource::RustPanic
                            } else {
                                crate::modules::system::application::telemetry::CrashSource::PreviousSession
                            },
                            created_at_utc: chrono::Utc::now().to_rfc3339(),
                        })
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

            let config_ref: tauri::State<'_, crate::modules::settings::application::config::ConfigService> = app.state();
            let hotkey_config = config_ref.get_settings().hotkeys;
            if crate::modules::system::application::app::readonly_audit::is_active() {
                crate::modules::system::application::app::readonly_audit::ensure_disabled_hotkeys(
                    hotkey_config.enabled,
                )?;
            }
            app.manage(crate::modules::automation::adapters::tauri::hotkey_notice::HotkeyNoticeController::default());
            app.manage(crate::modules::system::application::app::bootstrap::init_hotkey_manager(
                app_handle,
                &hotkey_config,
            ));

            {
                crate::modules::system::application::app::bootstrap::run_startup_reconcile(app.handle().clone());
            }

            Ok(())
        })
        .manage(crate::modules::duplicates::api::DupScanState::new())
        .manage(crate::modules::library::adapters::tauri::mod_bulk_cmds::BulkCancelState::new())
        .manage(crate::modules::workspace::application::scanner::master_db::MasterDbCache::default())
        .invoke_handler(move |invoke| {
            if crate::modules::system::application::app::readonly_audit::is_active()
                && !crate::modules::system::application::app::readonly_audit::command_allowed_during_audit(
                    invoke.message.command(),
                )
            {
                invoke.resolver.reject("Command blocked by read-only startup audit");
                return true;
            }
            application_handler(invoke)
        })
        .build(tauri::generate_context!())
        .expect("error while building application")
        .run(|app, event| {
            match event {
                tauri::RunEvent::Ready => {
                    crate::modules::system::application::app::bootstrap::run_deferred_staging_cleanup(app.clone());
                    // The native shortcut manager is ready when the event loop
                    // starts. Retry once here so a transient startup failure
                    // cannot leave global hotkeys permanently disabled.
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
                tauri::RunEvent::Exit | tauri::RunEvent::ExitRequested { .. } => {
                    if let Some(marker) = app.try_state::<crate::modules::system::application::telemetry::CrashMarker>() {
                        let _ = marker.clear();
                    }
                }
                _ => {}
            }
        });
}

#[cfg(test)]
pub fn run() {}

#[cfg(test)]
mod specta_tests {
    use super::*;

    #[test]
    fn every_registered_command_is_allowed_by_the_app_permission() {
        let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let command_source = std::fs::read_to_string(manifest_dir.join("src/lib.rs"))
            .expect("read command registry");
        let command_registry = command_source
            .split_once("macro_rules! emmm_collect_commands {")
            .and_then(|(_, source)| source.split_once("\n}\n\n#[cfg_attr(mobile"))
            .map(|(registry, _)| registry)
            .expect("command registry macro should be present");
        let permission_source =
            std::fs::read_to_string(manifest_dir.join("permissions/app-commands.toml"))
                .expect("read app command permission");
        let command_pattern =
            regex::Regex::new(r"(?:commands|modules)(?:::[A-Za-z0-9_]+)+::([A-Za-z0-9_]+),")
                .expect("valid command regex");
        let allowed_pattern =
            regex::Regex::new(r#"\"([A-Za-z0-9_]+)\""#).expect("valid allowlist regex");

        let registered = command_pattern
            .captures_iter(command_registry)
            .map(|capture| capture[1].to_string())
            .collect::<std::collections::BTreeSet<_>>();
        let allowed = allowed_pattern
            .captures_iter(&permission_source)
            .map(|capture| capture[1].to_string())
            .collect::<std::collections::BTreeSet<_>>();
        let missing = registered.difference(&allowed).cloned().collect::<Vec<_>>();

        assert!(
            missing.is_empty(),
            "commands missing from permissions/app-commands.toml (runtime `command not allowed`): {}",
            missing.join(", ")
        );
    }

    /// Regenerates the committed frontend type bindings from the Rust command/type
    /// definitions. CI runs `git diff --exit-code src/shared/api/tauri/bindings.gen.ts` after
    /// `cargo test`, so any Rust payload change that is not committed to the
    /// generated file fails the build (type-drift guard).
    #[test]
    fn export_bindings() {
        let output_path = std::path::Path::new("..").join("src/shared/api/tauri/bindings.gen.ts");
        tauri_specta::Builder::<tauri::Wry>::new()
            .commands(emmm_collect_commands!())
            .export(
                specta_typescript::Typescript::default()
                    .header("// @ts-nocheck\n/* eslint-disable */")
                    .bigint(specta_typescript::BigIntExportBehavior::Number),
                &output_path,
            )
            .expect("The types could not be exported");
        let generated = std::fs::read_to_string(&output_path).expect("read generated bindings");
        let normalized = generated
            .lines()
            .map(str::trim_end)
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        std::fs::write(output_path, normalized).expect("normalize generated bindings");
    }
}
