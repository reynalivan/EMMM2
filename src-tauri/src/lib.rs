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
            crate::modules::system::adapters::tauri::app_cmds::get_elevation_status,
            crate::modules::system::adapters::tauri::app_cmds::relaunch_unelevated,
            crate::modules::system::adapters::tauri::app_cmds::check_config_status,
            crate::modules::system::adapters::tauri::app_cmds::get_pending_crash_report,
            crate::modules::system::adapters::tauri::app_cmds::discard_pending_crash_report,
            crate::modules::system::adapters::tauri::app_cmds::record_native_error_metric,
            crate::modules::system::adapters::tauri::app_cmds::take_pending_deep_link,
            crate::modules::system::adapters::tauri::backup_cmds::list_daily_snapshots_cmd,
            crate::modules::system::adapters::tauri::backup_cmds::capture_daily_snapshot_now_cmd,
            crate::modules::system::adapters::tauri::backup_cmds::restore_daily_snapshot_cmd,
            crate::modules::system::adapters::tauri::backup_cmds::schedule_daily_snapshot_restore_cmd,
            crate::modules::system::adapters::tauri::backup_cmds::get_pending_daily_snapshot_restore_cmd,
            crate::modules::system::adapters::tauri::backup_cmds::cancel_pending_daily_snapshot_restore_cmd,
            crate::modules::system::adapters::tauri::backup_cmds::export_profile_backup_cmd,
            crate::modules::system::adapters::tauri::backup_cmds::preview_profile_backup_cmd,
            crate::modules::system::adapters::tauri::backup_cmds::apply_profile_backup_cmd,
            crate::modules::system::adapters::tauri::backup_cmds::export_diagnostic_bundle_cmd,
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
            crate::modules::system::adapters::tauri::app_cmds::run_custom_external_tool,
            crate::modules::system::adapters::tauri::app_cmds::discover_in_mod_tools_cmd,
            crate::modules::system::adapters::tauri::app_cmds::set_in_mod_tool_blacklisted_cmd,
            crate::modules::system::adapters::tauri::app_cmds::resolve_one_click_link_cmd,
            crate::modules::games::adapters::tauri::game_cmds::auto_detect_games,
            crate::modules::games::adapters::tauri::executable_cmds::discover_game_executables,
            crate::modules::games::adapters::tauri::executable_cmds::cancel_game_executable_discovery,
            crate::modules::games::adapters::tauri::executable_cmds::validate_game_executable,
            crate::modules::games::adapters::tauri::executable_cmds::resolve_loader_root_cmd,
            crate::modules::games::adapters::tauri::xxmi_cmds::get_default_xxmi_install_dir,
            crate::modules::games::adapters::tauri::xxmi_cmds::install_portable_xxmi_cmd,
            crate::modules::games::adapters::tauri::xxmi_cmds::cancel_xxmi_install,
            crate::modules::games::adapters::tauri::game_cmds::resolve_game_folder,
            crate::modules::games::adapters::tauri::game_cmds::add_game_manual,
            crate::modules::games::adapters::tauri::game_cmds::save_onboarding_games,
            crate::modules::games::adapters::tauri::game_cmds::get_games,
            crate::modules::games::adapters::tauri::game_cmds::get_running_game_ids,
            crate::modules::games::adapters::tauri::game_cmds::launch_game,
            crate::modules::games::adapters::tauri::game_cmds::launch_game_with_mode,
            crate::modules::games::adapters::tauri::game_cmds::launch_game_vanilla,
            crate::modules::games::adapters::tauri::game_cmds::get_vanilla_launch_state,
            crate::modules::games::adapters::tauri::game_cmds::restore_vanilla_launch_state,
            crate::modules::games::adapters::tauri::xxmi_cmds::inspect_xxmi_runtime_status,
            crate::modules::games::adapters::tauri::xxmi_cmds::inspect_direct_loader_config,
            crate::modules::games::adapters::tauri::xxmi_cmds::patch_direct_loader_include_mods,
            crate::modules::games::adapters::tauri::xxmi_cmds::open_direct_loader_helpers_folder,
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
            crate::modules::workspace::adapters::tauri::scanner_conflict_cmds::detect_conflicts_in_folder_cmd,
            crate::modules::library::adapters::tauri::thumbnail_cmds::get_mod_thumbnail,
            crate::modules::library::adapters::tauri::thumbnail_cmds::get_mod_thumbnails,
            crate::modules::library::adapters::tauri::mod_core_cmds::open_in_explorer,
            crate::modules::library::adapters::tauri::mod_core_cmds::reveal_export_output,
            crate::modules::library::adapters::tauri::mod_core_cmds::detect_external_code_editors,
            crate::modules::library::adapters::tauri::mod_core_cmds::open_in_code_editor,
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
            crate::modules::library::adapters::tauri::mod_bulk_cmds::disable_object_mods,
            crate::modules::library::adapters::tauri::mod_bulk_cmds::bulk_set_mod_safety,
            crate::modules::library::adapters::tauri::mod_bulk_cmds::bulk_toggle_favorite,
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
            crate::modules::library::adapters::tauri::mod_meta_cmds::set_mod_target_skin,
            crate::modules::library::adapters::tauri::mod_meta_cmds::set_object_mods_category,
            crate::modules::library::adapters::tauri::mod_meta_cmds::list_move_targets_for_object,
            crate::modules::library::adapters::tauri::mod_meta_cmds::move_mods_to_object,
            crate::modules::library::adapters::tauri::mod_thumbnail_cmds::update_mod_thumbnail,
            crate::modules::library::adapters::tauri::mod_thumbnail_cmds::paste_thumbnail,
            crate::modules::library::adapters::tauri::thumbnail_cmds::delete_mod_thumbnail,
            crate::modules::library::adapters::tauri::trash_cmds::delete_mod,
            crate::modules::library::adapters::tauri::trash_cmds::scan_empty_mod_folders,
            crate::modules::library::adapters::tauri::trash_cmds::clean_empty_mod_folders,
            crate::modules::library::adapters::tauri::export_cmds::preview_modpack_export,
            crate::modules::library::adapters::tauri::export_cmds::execute_modpack_export,
            crate::modules::library::adapters::tauri::export_cmds::cancel_modpack_export,
            crate::modules::library::adapters::tauri::export_cmds::decode_modpack_share_code,
            crate::modules::library::adapters::tauri::preview_cmds::read_mod_ini_documents,
            crate::modules::library::adapters::tauri::preview_cmds::write_mod_ini,
            crate::modules::library::adapters::tauri::preview_cmds::list_ini_backups,
            crate::modules::library::adapters::tauri::preview_cmds::restore_ini_backup,
            crate::modules::library::adapters::tauri::preview_cmds::analyze_mod_components_cmd,
            crate::modules::library::adapters::tauri::preview_cmds::rekey_cycle_var_cmd,
            crate::modules::library::adapters::tauri::preview_cmds::apply_keybind_scope_cmd,
            crate::modules::library::adapters::tauri::preview_cmds::list_mod_preview_images_with_visibility,
            crate::modules::library::adapters::tauri::preview_cmds::set_mod_preview_image_hidden,
            crate::modules::library::adapters::tauri::preview_cmds::save_mod_preview_image,
            crate::modules::library::adapters::tauri::preview_cmds::import_mod_preview_from_url,
            crate::modules::library::adapters::tauri::preview_cmds::start_screenshot_capture,
            crate::modules::library::adapters::tauri::preview_cmds::import_staged_screenshot,
            crate::modules::library::adapters::tauri::preview_cmds::stop_screenshot_capture,
            crate::modules::library::adapters::tauri::preview_cmds::get_screenshot_capture_status,
            crate::modules::library::adapters::tauri::preview_cmds::preview_optimize_plan,
            crate::modules::library::adapters::tauri::preview_cmds::preview_optimize_run,
            crate::modules::library::adapters::tauri::preview_cmds::preview_optimize_cancel,
            crate::modules::discover::adapters::tauri::discover_backfill_linked_mods,
            crate::modules::discover::adapters::tauri::discover_cancel_backfill,
            crate::modules::system::adapters::tauri::backup_cmds::create_preview_metadata_backup,
            crate::modules::system::adapters::tauri::backup_cmds::list_preview_metadata_backups,
            crate::modules::system::adapters::tauri::backup_cmds::restore_preview_metadata_backup,
            crate::modules::library::adapters::tauri::preview_cmds::remove_mod_preview_image,
            crate::modules::library::adapters::tauri::preview_cmds::clear_mod_preview_images,
            crate::modules::library::adapters::tauri::preview_cmds::get_mod_preferences,
            crate::modules::library::adapters::tauri::preview_cmds::update_mod_preferences,
            crate::modules::library::adapters::tauri::preview_cmds::reset_mod_user_ini_vars_cmd,
            crate::modules::library::adapters::tauri::preview_cmds::purge_orphaned_user_ini_vars_cmd,
            crate::modules::library::adapters::tauri::preview_cmds::enable_mod_ini_persist_cmd,
            crate::modules::library::adapters::tauri::preview_cmds::save_mod_preferences_to_ini_cmd,
            crate::modules::library::adapters::tauri::preview_cmds::restore_mod_ini_orig_backups_cmd,
            crate::modules::library::adapters::tauri::preview_cmds::scan_unpersisted_game_mods_cmd,
            crate::modules::library::adapters::tauri::preview_cmds::enable_all_mods_persist_cmd,
            crate::modules::library::adapters::tauri::preview_cmds::scan_active_mods_save_diff_cmd,
            crate::modules::library::adapters::tauri::preview_cmds::save_all_active_mods_preferences_cmd,
            crate::modules::library::adapters::tauri::preview_cmds::get_swaplock_status_cmd,
            crate::modules::library::adapters::tauri::preview_cmds::apply_swaplock_cmd,
            crate::modules::library::adapters::tauri::preview_cmds::unlock_swaplock_cmd,
            crate::modules::library::adapters::tauri::preview_cmds::capture_mod_user_ini_stash_cmd,
            crate::modules::library::adapters::tauri::preview_cmds::restore_mod_user_ini_stash_cmd,
            crate::modules::library::adapters::tauri::preview_cmds::sync_mod_live_state_helper_cmd,
            crate::modules::library::adapters::tauri::preview_cmds::get_preview_variant_path,
            crate::modules::library::adapters::tauri::preview_cmds::clear_translation_cache_cmd,
            crate::modules::library::adapters::tauri::preview_cmds::get_mod_folder_size_bytes,
            crate::modules::library::adapters::tauri::preview_cmds::set_mod_nsfw_override_cmd,
            crate::modules::library::adapters::tauri::preview_cmds::get_mod_quick_meta_cmd,
            crate::modules::library::adapters::tauri::mod_health_cmds::analyze_mod_health,
            crate::modules::library::adapters::tauri::mod_health_cmds::audit_game_mod_diagnostics,
            crate::modules::library::adapters::tauri::mod_health_cmds::audit_game_heavy_mods,
            crate::modules::library::adapters::tauri::resource_dedupe_cmds::scan_mod_resource_dedupe,
            crate::modules::library::adapters::tauri::resource_dedupe_cmds::prune_mod_noop_switches,
            crate::modules::mcp::adapters::tauri::mcp_cmds::get_mcp_status,
            crate::modules::mcp::adapters::tauri::mcp_cmds::update_mcp_config,
            crate::modules::mcp::adapters::tauri::mcp_cmds::run_mcp_self_check,
            crate::modules::mcp::adapters::tauri::mcp_cmds::clear_mcp_audit_log,
            crate::modules::library::adapters::tauri::mod_health_cmds::classify_bundle_frameworks,
            crate::modules::library::adapters::tauri::mod_health_cmds::detect_pack_parts_cmd,
            crate::modules::library::adapters::tauri::mod_health_cmds::preview_rename_mod_namespace,
            crate::modules::library::adapters::tauri::mod_health_cmds::apply_rename_mod_namespace,
            crate::modules::library::adapters::tauri::mod_health_cmds::preview_safe_ini_repair,
            crate::modules::library::adapters::tauri::mod_health_cmds::apply_safe_ini_repair,
            crate::modules::library::adapters::tauri::mod_health_cmds::restore_safe_ini_repair,
            crate::modules::library::adapters::tauri::mod_health_cmds::preview_multi_ini_merge,
            crate::modules::library::adapters::tauri::mod_health_cmds::apply_multi_ini_merge,
            crate::modules::system::adapters::tauri::runtime_tools_cmds::get_runtime_library_status,
            crate::modules::system::adapters::tauri::runtime_tools_cmds::set_runtime_include_enabled,
            crate::modules::system::adapters::tauri::runtime_tools_cmds::check_managed_library_updates,
            crate::modules::system::adapters::tauri::runtime_tools_cmds::install_managed_runtime_library,
            crate::modules::system::adapters::tauri::runtime_tools_cmds::resolve_shadowing_library,
            crate::modules::system::adapters::tauri::runtime_tools_cmds::move_bundled_library_to_buffer_values,
            crate::modules::system::adapters::tauri::runtime_tools_cmds::list_frame_dumps,
            crate::modules::system::adapters::tauri::runtime_tools_cmds::inspect_frame_dump,
            crate::modules::system::adapters::tauri::runtime_tools_cmds::delete_frame_dumps,
            crate::modules::library::adapters::tauri::mod_tooling_cmds::preview_mod_merge,
            crate::modules::library::adapters::tauri::mod_tooling_cmds::execute_mod_merge,
            crate::modules::library::adapters::tauri::mod_tooling_cmds::rollback_mod_merge,
            crate::modules::library::adapters::tauri::mod_tooling_cmds::preview_auto_variant,
            crate::modules::library::adapters::tauri::mod_tooling_cmds::apply_auto_variant,
            crate::modules::library::adapters::tauri::mod_tooling_cmds::remove_auto_variant,
            crate::modules::library::adapters::tauri::mod_tooling_cmds::preview_quick_ini_patch,
            crate::modules::library::adapters::tauri::mod_tooling_cmds::apply_quick_ini_patch,
            crate::modules::library::adapters::tauri::mod_tooling_cmds::restore_quick_ini_patch,
            crate::modules::library::adapters::tauri::mod_tooling_cmds::preview_animation_controller,
            crate::modules::library::adapters::tauri::mod_tooling_cmds::apply_animation_controller,
            crate::modules::library::adapters::tauri::mod_tooling_cmds::preview_merged_asset_repair,
            crate::modules::library::adapters::tauri::mod_tooling_cmds::execute_merged_asset_repair,
            crate::modules::library::adapters::tauri::mod_tooling_cmds::get_ini_syntax_highlights,
            crate::modules::library::adapters::tauri::bisect_cmds::bisect_get_session,
            crate::modules::library::adapters::tauri::bisect_cmds::bisect_start,
            crate::modules::library::adapters::tauri::bisect_cmds::bisect_submit_verdict,
            crate::modules::library::adapters::tauri::bisect_cmds::bisect_undo_step,
            crate::modules::library::adapters::tauri::bisect_cmds::bisect_finalize,
            crate::modules::library::adapters::tauri::bisect_cmds::bisect_abort,
            crate::modules::library::adapters::tauri::texture_tools_cmds::texture_tools_preview_batch,
            crate::modules::library::adapters::tauri::texture_tools_cmds::texture_tools_execute_batch,
            crate::modules::library::adapters::tauri::texture_tools_cmds::texture_tools_cancel_batch,
            crate::modules::library::adapters::tauri::texture_tools_cmds::texture_tools_restore_backups,
            crate::modules::library::adapters::tauri::texture_tools_cmds::texture_tools_inspect_backups,
            crate::modules::library::adapters::tauri::texture_tools_cmds::texture_tools_delete_backups,
            crate::modules::library::adapters::tauri::glossy_skin_cmds::glossy_skin_status,
            crate::modules::library::adapters::tauri::glossy_skin_cmds::glossy_skin_preview,
            crate::modules::library::adapters::tauri::glossy_skin_cmds::glossy_skin_preview_lightmaps,
            crate::modules::library::adapters::tauri::glossy_skin_cmds::glossy_skin_apply,
            crate::modules::library::adapters::tauri::glossy_skin_cmds::glossy_detect_material_clusters,
            crate::modules::library::adapters::tauri::glossy_skin_cmds::glossy_pick_uv_cluster,
            crate::modules::library::adapters::tauri::glossy_skin_cmds::glossy_extract_hair_palette,
            crate::modules::library::adapters::tauri::glossy_skin_cmds::glossy_skin_revert,
            crate::modules::library::adapters::tauri::glossy_skin_cmds::studio_variants_list,
            crate::modules::library::adapters::tauri::glossy_skin_cmds::studio_variant_upsert,
            crate::modules::library::adapters::tauri::glossy_skin_cmds::studio_variant_delete,
            crate::modules::library::adapters::tauri::glossy_skin_cmds::studio_variant_set_hotkeys,
            crate::modules::library::adapters::tauri::glossy_skin_cmds::inspect_mod_profile_cmd,
            crate::modules::library::adapters::tauri::body_shape_cmds::body_shape_status,
            crate::modules::library::adapters::tauri::body_shape_cmds::body_shape_preview,
            crate::modules::library::adapters::tauri::body_shape_cmds::body_shape_preview_meshes,
            crate::modules::library::adapters::tauri::body_shape_cmds::body_shape_apply,
            crate::modules::library::adapters::tauri::body_shape_cmds::body_shape_revert,
            crate::modules::library::adapters::tauri::shaderfixes_cmds::detect_mod_shaderfixes_cmd,
            crate::modules::library::adapters::tauri::shaderfixes_cmds::install_mod_shaderfixes_cmd,
            crate::modules::library::adapters::tauri::shaderfixes_cmds::uninstall_mod_shaderfixes_cmd,
            crate::modules::library::adapters::tauri::mod3d_cmds::resolve_mod_3d_manifest_cmd,
            crate::modules::library::adapters::tauri::mod3d_cmds::read_mod_3d_buffer_base64_cmd,
            crate::modules::library::adapters::tauri::mod3d_cmds::resolve_mod_3d_texture_preview_cmd,
            crate::modules::library::adapters::tauri::mod3d_cmds::import_mod_3d_face_from_frame_dump_cmd,
            crate::modules::library::adapters::tauri::mod3d_cmds::download_mod_3d_face_assets_cmd,
            crate::modules::library::adapters::tauri::mod3d_cmds::get_mod_3d_base_assets_cache_stats_cmd,
            crate::modules::library::adapters::tauri::mod3d_cmds::clear_mod_3d_base_assets_cache_cmd,
            crate::modules::library::adapters::tauri::mod3d_cmds::get_mod_3d_snapshot_path_cmd,
            crate::modules::library::adapters::tauri::mod3d_cmds::save_mod_3d_snapshot_cmd,
            crate::modules::library::adapters::tauri::mod3d_cmds::detect_blender_path_cmd,
            crate::modules::library::adapters::tauri::mod3d_cmds::open_mod_in_blender_cmd,
            crate::modules::library::adapters::tauri::mod3d_cmds::save_studio_export_bytes_cmd,
            crate::modules::matching::adapters::tauri::learned_hash_cmds::get_learned_hash_stats_cmd,
            crate::modules::matching::adapters::tauri::learned_hash_cmds::clear_learned_object_hashes_cmd,
            modules::ingestion::adapters::tauri::tauri::create_import_batch,
            modules::ingestion::adapters::tauri::tauri::get_import_batch,
            modules::ingestion::adapters::tauri::tauri::list_import_batches,
            modules::ingestion::adapters::tauri::tauri::get_latest_resumable_import_batch,
            modules::ingestion::adapters::tauri::tauri::analyze_import_batch_with_options,
            modules::ingestion::adapters::tauri::tauri::set_import_item_classification,
            modules::ingestion::adapters::tauri::tauri::refresh_import_item_suggestions,
            modules::ingestion::adapters::tauri::tauri::preview_import_library_readiness,
            modules::ingestion::adapters::tauri::tauri::refresh_import_batch_matches,
            modules::ingestion::adapters::tauri::tauri::mark_import_batch_review_started,
            modules::ingestion::adapters::tauri::tauri::set_import_item_decision,
            modules::ingestion::adapters::tauri::tauri::set_import_batch_decisions,
            modules::ingestion::adapters::tauri::tauri::rename_import_item_plan,
            modules::ingestion::adapters::tauri::tauri::get_import_source_preview,
            modules::ingestion::adapters::tauri::tauri::reveal_import_source,
            modules::ingestion::adapters::tauri::tauri::reveal_import_destination,
            modules::ingestion::adapters::tauri::tauri::cancel_import_batch,
            modules::ingestion::adapters::tauri::tauri::commit_import_batch,
            modules::ingestion::adapters::tauri::tauri::get_mod_inbox,
            modules::ingestion::adapters::tauri::tauri::set_mod_inbox_path,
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
            crate::modules::settings::adapters::tauri::settings_cmds::get_keyviewer_preview,
            crate::modules::settings::adapters::tauri::settings_cmds::save_settings,
            crate::modules::settings::adapters::tauri::settings_cmds::set_ai_api_key,
            crate::modules::settings::adapters::tauri::settings_cmds::delete_ai_api_key,
            crate::modules::settings::adapters::tauri::settings_cmds::test_ai_connection,
            crate::modules::settings::adapters::tauri::settings_cmds::set_active_game,
            crate::modules::settings::adapters::tauri::settings_cmds::set_auto_close_launcher,
            crate::modules::settings::adapters::tauri::settings_cmds::set_theme,
            crate::modules::settings::adapters::tauri::settings_cmds::set_language,
            crate::modules::settings::adapters::tauri::settings_cmds::set_display_comfort,
            crate::modules::settings::adapters::tauri::settings_cmds::set_telemetry_enabled,
            crate::modules::settings::adapters::tauri::settings_cmds::set_mod_3d_base_assets_config,
            crate::modules::settings::adapters::tauri::settings_cmds::save_custom_tools,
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
            modules::collections::adapters::tauri::tauri::apply_collection,
            modules::collections::adapters::tauri::tauri::update_collection,
            modules::collections::adapters::tauri::tauri::replace_collection_with_current_state,
            modules::collections::adapters::tauri::tauri::set_collection_locked,
            modules::collections::adapters::tauri::tauri::replace_collection_mod_member,
            modules::collections::adapters::tauri::tauri::save_collection_changes,
            modules::collections::adapters::tauri::tauri::restore_last_changes,
            modules::collections::adapters::tauri::tauri::clear_last_changes,
            modules::collections::adapters::tauri::tauri::delete_collection,
            modules::collections::adapters::tauri::tauri::app_startup_check,
            modules::collections::adapters::tauri::tauri::resolve_recovery_task,
            modules::collections::adapters::tauri::tauri::get_collection_preview,
            modules::collections::adapters::tauri::tauri::preview_apply_collection,
            modules::collections::adapters::tauri::tauri::diff_collection_presets_cmd,
            crate::modules::workspace::adapters::tauri::folder_entries_cmds::list_folder_entries_cmd,
            crate::modules::reconciliation::adapters::tauri::disk_reconcile_cmds::source_recovery_cmds::apply_game_mods_directory,
            crate::modules::reconciliation::adapters::tauri::disk_reconcile_cmds::reconcile_disk_state_cmd,
            crate::modules::reconciliation::adapters::tauri::runtime_sync::retry_runtime_sync,
            crate::modules::reconciliation::adapters::tauri::disk_reconcile_cmds::begin_onboarding_indexing,
            crate::modules::reconciliation::adapters::tauri::disk_reconcile_cmds::reconcile_onboarding_indexing_game,
            crate::modules::reconciliation::adapters::tauri::disk_reconcile_cmds::continue_onboarding_indexing_in_background,
            crate::modules::reconciliation::adapters::tauri::disk_reconcile_cmds::get_onboarding_indexing_background_status,
            crate::modules::reconciliation::adapters::tauri::disk_reconcile_cmds::cancel_onboarding_indexing,
            crate::modules::reconciliation::adapters::tauri::disk_reconcile_cmds::source_recovery_cmds::inspect_game_mods_directory,
            crate::modules::reconciliation::adapters::tauri::disk_reconcile_cmds::rename_confirmation_cmds::resolve_rename_confirmations,
            crate::modules::duplicates::adapters::tauri::tauri::dup_scan_start,
            crate::modules::duplicates::adapters::tauri::tauri::dup_scan_cancel,
            crate::modules::duplicates::adapters::tauri::tauri::dup_scan_get_report,
            crate::modules::duplicates::adapters::tauri::tauri::dup_scan_get_member_contexts,
            crate::modules::duplicates::adapters::tauri::tauri::dup_inspect_group,
            crate::modules::duplicates::adapters::tauri::tauri::dup_scan_internal_assets,
            crate::modules::duplicates::adapters::tauri::tauri::dup_hardlink_internal_asset,
            crate::modules::duplicates::adapters::tauri::tauri::dup_preview_ini_dds_refs,
            crate::modules::duplicates::adapters::tauri::tauri::storage_get_space_explorer,
            crate::modules::duplicates::adapters::tauri::tauri::storage_scan_junk_orphans,
            crate::modules::duplicates::adapters::tauri::tauri::storage_trash_junk_orphans,
            crate::modules::duplicates::adapters::tauri::tauri::storage_set_ntfs_compression,
            crate::modules::duplicates::adapters::tauri::tauri::cold_storage_get_overview,
            crate::modules::duplicates::adapters::tauri::tauri::cold_storage_compress_mods,
            crate::modules::duplicates::adapters::tauri::tauri::cold_storage_restore_mod,
            crate::modules::duplicates::adapters::tauri::tauri::cold_storage_sweep_now,
            crate::modules::duplicates::adapters::tauri::tauri::dup_resolve_batch,
            crate::modules::duplicates::adapters::tauri::tauri::get_ignored_pairs,
            crate::modules::duplicates::adapters::tauri::tauri::remove_ignored_pair,
            crate::modules::updates::adapters::tauri::update_cmds::check_app_update,
            crate::modules::updates::adapters::tauri::update_cmds::install_app_update,
            crate::modules::updates::adapters::tauri::update_cmds::verify_app_integrity,
            crate::modules::automation::adapters::tauri::hotkey_cmds::save_hotkey_configuration,
            crate::modules::automation::adapters::tauri::hotkey_cmds::get_reload_key,
            crate::modules::automation::adapters::tauri::hotkey_cmds::toggle_safe_mode,
            crate::modules::automation::adapters::tauri::hotkey_cmds::trigger_mod_keybind,
            crate::modules::automation::adapters::tauri::hotkey_cmds::get_pending_game_reload,
            crate::modules::automation::adapters::tauri::hotkey_cmds::dismiss_pending_game_reload,
            crate::modules::automation::adapters::tauri::hotkey_cmds::reload_game_config_confirmed,
            crate::modules::automation::adapters::tauri::overlay_cmds::toggle_ingame_overlay,
            crate::modules::automation::adapters::tauri::overlay_cmds::hide_ingame_overlay,
            crate::modules::automation::adapters::tauri::overlay_cmds::save_overlay_bounds,
            crate::modules::automation::adapters::tauri::overlay_cmds::reset_overlay_position,
            crate::modules::automation::adapters::tauri::overlay_cmds::set_overlay_layout_mode,
            crate::modules::automation::adapters::tauri::overlay_cmds::select_overlay_game,
            crate::modules::automation::adapters::tauri::overlay_cmds::focus_main_window_from_overlay,
            crate::modules::automation::adapters::tauri::overlay_cmds::save_overlay_gamepad_config,
            crate::modules::automation::adapters::tauri::overlay_cmds::get_overlay_state,
            crate::modules::automation::adapters::tauri::overlay_cmds::get_overlay_keybinds,
            crate::modules::automation::adapters::tauri::overlay_cmds::overlay_press_mod_hotkey,
            crate::modules::automation::adapters::tauri::overlay_cmds::read_mod_readme_snippet,
            crate::modules::automation::adapters::tauri::hotkey_notice::get_hotkey_notice,
            crate::modules::automation::adapters::tauri::hotkey_notice::hotkey_notice_ready,
            modules::browser::adapters::tauri::tauri::browser_open_tab,
            modules::browser::adapters::tauri::tauri::browser_open_auth_tab,
            modules::browser::adapters::tauri::tauri::browser_navigate,
            modules::browser::adapters::tauri::tauri::browser_go_back,
            modules::browser::adapters::tauri::tauri::browser_go_forward,
            modules::browser::adapters::tauri::tauri::browser_reload_tab,
            modules::browser::adapters::tauri::tauri::browser_open_externally,
            modules::browser::adapters::tauri::tauri::browser_set_zoom,
            modules::browser::adapters::tauri::tauri::browser_find_in_page,
            modules::browser::adapters::tauri::tauri::browser_capture_tab_preview,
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
            modules::browser::adapters::tauri::tauri::browser_get_downloads_suspended,
            modules::browser::adapters::tauri::tauri::browser_set_downloads_suspended,
            modules::browser::adapters::tauri::tauri::browser_set_download_bandwidth_limit,
            modules::browser::adapters::tauri::tauri::browser_reorder_queued_download,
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
            modules::browser::adapters::tauri::tauri::browser_get_max_cache_size_gb,
            modules::browser::adapters::tauri::tauri::browser_set_max_cache_size_gb,
            modules::browser::adapters::tauri::tauri::browser_prune_download_cache,
            modules::discover::adapters::tauri::discover_get_categories,
            modules::discover::adapters::tauri::discover_get_subcategories,
            modules::discover::adapters::tauri::discover_get_search_suggestions,
            modules::discover::adapters::tauri::discover_get_file_contents,
            modules::discover::adapters::tauri::discover_get_feed,
            modules::discover::adapters::tauri::discover_get_mod_detail,
            modules::discover::adapters::tauri::discover_download_mod_file,
            modules::discover::adapters::tauri::discover_list_known_gb_ids,
            modules::discover::adapters::tauri::discover_check_mod_updates,
            modules::discover::adapters::tauri::discover_list_mod_updates,
            modules::discover::adapters::tauri::discover_dismiss_mod_update,
            modules::discover::adapters::tauri::discover_download_mod_update_file,
            modules::discover::adapters::tauri::discover_update_mod,
            modules::discover::adapters::tauri::discover_list_mod_backups,
            modules::discover::adapters::tauri::discover_delete_mod_backup,
            modules::discover::adapters::tauri::discover_delete_all_mod_backups,
            modules::discover::adapters::tauri::discover_restore_mod_backup,
            modules::discover::adapters::tauri::discover_get_post_replies,
            modules::discover::adapters::tauri::discover_resolve_author_id,
            modules::discover::adapters::tauri::discover_get_mod_link,
            modules::discover::adapters::tauri::discover_link_local_mod,
            modules::discover::adapters::tauri::discover_unlink_local_mod,
            modules::discover::adapters::tauri::discover_match_update_candidates,
            modules::discover::adapters::tauri::discover_list_pending_game_updates,
            modules::discover::adapters::tauri::discover_cancel_pending_game_update,
            modules::discover::adapters::tauri::discover_flush_ready_game_updates,
            modules::discover::adapters::tauri::discover_accept_local_changes,
            modules::discover::adapters::tauri::discover_set_prearmed_ignore,
            crate::modules::history::adapters::tauri::list_action_history,
            crate::modules::history::adapters::tauri::get_action_history_detail,
            crate::modules::history::adapters::tauri::preview_undo_history_action,
            crate::modules::history::adapters::tauri::undo_history_action,
            crate::modules::history::adapters::tauri::preview_redo_history_action,
            crate::modules::history::adapters::tauri::redo_history_action,
            crate::modules::history::adapters::tauri::list_action_checkpoints,
            crate::modules::history::adapters::tauri::create_manual_checkpoint,
            crate::modules::history::adapters::tauri::preview_checkpoint_restore,
            crate::modules::history::adapters::tauri::restore_action_checkpoint,
            crate::modules::history::adapters::tauri::delete_action_checkpoint,
            crate::modules::history::adapters::tauri::set_action_checkpoint_pinned,
            crate::modules::history::adapters::tauri::list_collection_revisions,
            crate::modules::history::adapters::tauri::restore_collection_revision,
            crate::modules::history::adapters::tauri::diff_ini_backup,
            crate::modules::history::adapters::tauri::restore_keyviewer_backup,
            crate::modules::history::adapters::tauri::open_recycle_bin,
        ]
    };
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
#[cfg(not(test))]
pub fn run() {
    let builder = tauri_specta::Builder::<tauri::Wry>::new().commands(emmm_collect_commands!());
    let application_handler = builder.invoke_handler();

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            crate::modules::system::application::app::bootstrap::lifecycle::handle_single_instance(
                app,
                &args,
            );
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_deep_link::init())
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
                .level(
                    crate::modules::system::application::app::cli_args::resolve_startup_log_level(
                        &std::env::args().collect::<Vec<_>>(),
                    ),
                )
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
        .manage(crate::modules::browser::api::BrowserAdblockState::default())
        .manage(crate::modules::workspace::application::scanner::master_db::CatalogUpdateState::default())
        .manage(crate::modules::workspace::application::scanner::master_db::CatalogImportState::default())
        .manage(crate::modules::catalog::application::objects::identity_suggestions::IdentitySuggestionState::default())
        .manage(crate::modules::mutation::coordinator::MutationCoordinator::unconfigured())
        .manage(std::sync::Arc::new(
            crate::modules::automation::application::hotkeys::deferred_reload::PendingReloadState::default(),
        ))
        .manage(crate::modules::system::adapters::tauri::app_cmds::PendingDeepLinkState::default())
        .manage(crate::modules::discover::application::update_wait_queue::UpdateWaitQueue::default())
        .manage(crate::modules::library::adapters::tauri::texture_tools_cmds::TextureToolsCancelState::default())
        .setup(move |app| {
            let setup_started = std::time::Instant::now();
            crate::modules::system::application::elevation::clear_relaunch_guard();
            let app_handle = app.handle();
            let app_data_dir = app_handle.path().app_data_dir()?;
            crate::modules::system::application::app::readonly_audit::initialize_bootstrap_guards(
                &app.config().identifier,
                &app_data_dir,
            )?;

            crate::modules::system::application::app::window_state::restore_and_track_main_window(app_handle);

            #[cfg(desktop)]
            app_handle.plugin(tauri_plugin_updater::Builder::new().build())?;

            crate::platform::images::thumbnail_cache::ThumbnailCache::init(&app_data_dir);
            let pending_restore = crate::modules::system::application::backup::scheduled_restore::prepare_pending_restore_if_present(&app_data_dir);

            #[cfg(desktop)]
            let db_ms: u128 = {
                let db_started = std::time::Instant::now();
                let pool = crate::modules::system::application::app::bootstrap::try_init_pool(&app_data_dir)
                    .map_err(|error| Box::<dyn std::error::Error>::from(error.to_string()))?;
                if let Some(plan) = pending_restore {
                    if let Err(err) = tauri::async_runtime::block_on(
                        crate::modules::system::application::backup::scheduled_restore::apply_pending_restore_plan(&pool, plan),
                    ) {
                        log::error!("Scheduled backup restore failed during startup: {err}");
                    }
                }
                app.manage(pool);
                db_started.elapsed().as_millis()
            };
            #[cfg(not(desktop))]
            let db_ms: u128 = 0;
            let previous_session =
                crate::modules::system::application::app::bootstrap::lifecycle::init_crash_marker(
                    app,
                    &app_data_dir,
                );

            let pool_ref: tauri::State<'_, sqlx::SqlitePool> = app.state();
            let config_started = std::time::Instant::now();
            let credential_store =
                crate::platform::security::credential_store::CredentialStore::for_app_identifier(
                    &app.config().identifier,
                );
            let config_service = crate::modules::settings::application::config::ConfigService::init(
                app_handle,
                pool_ref.inner().clone(),
            );
            crate::modules::browser::api::browser::download_handler::set_download_bandwidth_limit_bps(
                config_service.with_settings(|settings| settings.download_bandwidth_limit_bps),
            );
            app.manage(credential_store);
            app.manage(config_service);
            let config_ms = config_started.elapsed().as_millis();
            // Load AI API key status off the setup thread so OS keyring I/O never blocks first paint.
            let keyring_app = app_handle.clone();
            tauri::async_runtime::spawn_blocking(move || {
                let has_ai_api_key = match keyring_app
                    .state::<crate::platform::security::credential_store::CredentialStore>()
                    .has_ai_api_key()
                {
                    Ok(has_api_key) => has_api_key,
                    Err(error) => {
                        log::warn!("Could not read AI API credential status: {error}");
                        false
                    }
                };
                keyring_app
                    .state::<crate::modules::settings::application::config::ConfigService>()
                    .set_ai_key_status(has_ai_api_key);
            });
            crate::modules::system::api::sync_asset_protocol_scope(app_handle);
            let recovery_app = app_handle.clone();
            crate::modules::system::api::file_lock::initialize_file_lock_contexts(move || {
                recovery_app.state::<crate::modules::settings::api::config::ConfigService>().with_settings(|settings| {
                    settings.active_game().map(|game| crate::modules::system::api::file_lock::FileLockGameSnapshot {
                        game_id: game.id.clone(), root: game.mod_path.clone(),
                    })
                })
            });
            crate::modules::system::application::app::bootstrap::lifecycle::init_telemetry_services(
                app,
                pool_ref.inner(),
                previous_session,
            );

            let config_ref: tauri::State<'_, crate::modules::settings::application::config::ConfigService> = app.state();
            let hotkey_config = config_ref.get_settings().hotkeys;
            if crate::modules::system::application::app::readonly_audit::is_active() {
                crate::modules::system::application::app::readonly_audit::ensure_disabled_hotkeys(
                    hotkey_config.enabled,
                )?;
            }
            app.manage(crate::modules::automation::adapters::tauri::hotkey_notice::HotkeyNoticeController::default());
            app.manage(crate::modules::system::application::app::bootstrap::lifecycle::AppShutdownFlag::default());
            app.manage(crate::modules::automation::application::gamepad::GamepadRuntimeState::default());
            app.manage(crate::modules::library::application::mods::screenshot_capture::ScreenshotCaptureState::default());
            app.manage(crate::modules::library::application::mods::preview_optimizer::PreviewOptimizerState::default());
            app.manage(crate::modules::discover::application::backfill::DiscoverBackfillState::default());
            app.manage(crate::modules::system::application::tray::TrayRuntimeState::default());
            app.manage(crate::modules::games::application::xxmi_installer::XxmiInstallerState::default());
            app.manage(crate::modules::mcp::api::McpBridgeState::new());
            if !crate::modules::system::application::app::readonly_audit::is_active() {
                let mcp_enabled = config_ref.with_settings(|s| s.mcp.enabled);
                crate::modules::mcp::api::start_or_sync_bridge(app_handle, mcp_enabled);
            }
            if !crate::modules::system::application::app::readonly_audit::is_active() {
                let startup_args: Vec<String> = std::env::args().collect();
                crate::modules::system::application::app::cli_args::apply_startup_cli_game_override(
                    &startup_args,
                    config_ref.inner(),
                );
            }
            // Hotkey bindings are registered once in RunEvent::Ready when the event loop starts.
            app.manage(crate::modules::automation::application::hotkeys::manager::HotkeyManager::new());

            if !crate::modules::system::application::app::readonly_audit::is_active() {
                crate::modules::system::application::app::bootstrap::lifecycle::init_deep_link_and_daily_snapshot(
                    app_handle,
                );
            }

            let reconcile_started = std::time::Instant::now();
            crate::modules::system::application::app::bootstrap::run_startup_reconcile(app.handle().clone());
            let reconcile_sync_ms = reconcile_started.elapsed().as_millis();
            log::info!(
                "startup: setup completed in {}ms (db={}ms, config={}ms, reconcile_sync={}ms)",
                setup_started.elapsed().as_millis(),
                db_ms,
                config_ms,
                reconcile_sync_ms
            );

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
            crate::modules::system::application::app::bootstrap::lifecycle::handle_run_event(
                app,
                event,
            );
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
        let stale = allowed.difference(&registered).cloned().collect::<Vec<_>>();

        assert!(
            missing.is_empty(),
            "commands missing from permissions/app-commands.toml (runtime `command not allowed`): {}",
            missing.join(", ")
        );
        assert!(
            stale.is_empty(),
            "stale commands in permissions/app-commands.toml not registered in lib.rs: {}",
            stale.join(", ")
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
