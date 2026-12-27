#[cfg(test)]
#[allow(clippy::module_inception)]
mod tests {
    use crate::modules::mcp::adapters::bridge::client as bridge_client;
    use crate::modules::mcp::adapters::bridge::protocol::{
        constant_time_eq, discovery_file_path, read_live_discovery_file, BridgeDiscoveryFile,
        BridgeEnvelope, BridgeRequestPayload, BridgeResponse,
    };
    use crate::modules::mcp::adapters::stdio::server::handle_jsonrpc_line;
    use crate::modules::mcp::application::dispatcher::McpDispatcher;
    use crate::modules::mcp::application::registry;
    use crate::modules::mcp::domain::{
        negotiate_protocol_version, resolve_contained_ini_path, resolve_contained_mod_path,
        validate_safe_relative_path, McpAuditLog, McpAuditStatus, MutationScope, ToolSafety,
        MCP_PROTOCOL_VERSION, MCP_PROTOCOL_VERSION_LEGACY,
    };
    use crate::modules::settings::api::config::{ConfigService, GameConfig, McpSettings};
    use crate::test_utils::init_test_db;
    use serde_json::json;
    use std::fs;
    use std::sync::Arc;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    #[test]
    fn path_containment_rejects_traversal_and_non_ini() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mods_root = dir.path().join("Mods");
        let mod_dir = mods_root.join("CharA").join("Outfit1");
        let outside_dir = dir.path().join("Outside");
        fs::create_dir_all(&mod_dir).unwrap();
        fs::create_dir_all(&outside_dir).unwrap();
        fs::write(mod_dir.join("mod.ini"), "[KeyTest]\nkey = k\n").unwrap();
        fs::write(mod_dir.join("secret.txt"), "not ini").unwrap();
        fs::write(outside_dir.join("escape.ini"), "[Escape]").unwrap();

        assert!(validate_safe_relative_path("../Outside").is_err());
        assert!(validate_safe_relative_path("a\0b").is_err());
        assert!(resolve_contained_mod_path(&mods_root, "../Outside").is_err());

        let valid_mod = resolve_contained_mod_path(&mods_root, "CharA/Outfit1").expect("valid mod");
        assert!(resolve_contained_ini_path(&valid_mod, "mod.ini").is_ok());
        assert!(resolve_contained_ini_path(&valid_mod, "secret.txt").is_err());
        assert!(resolve_contained_ini_path(&valid_mod, "../../Outside/escape.ini").is_err());
    }

    #[test]
    fn registry_enforces_granular_mutation_scopes() {
        let ro_tools = registry::visible_tools(false, false);
        assert_eq!(ro_tools.len(), 68);
        assert!(ro_tools.iter().all(|t| t.safety == ToolSafety::ReadOnly));

        let ws_only = registry::visible_tools(true, false);
        assert_eq!(ws_only.len(), 152);
        assert!(ws_only
            .iter()
            .any(|t| t.name == "capture_daily_snapshot_now"));
        assert!(ws_only.iter().any(|t| t.name == "restore_daily_snapshot"));
        assert!(ws_only.iter().any(|t| t.name == "rollback_mod_merge"));
        assert!(ws_only.iter().any(|t| t.name == "reconcile_disk_state"));
        assert!(ws_only.iter().any(|t| t.name == "clean_empty_mod_folders"));
        assert!(!ws_only.iter().any(|t| t.name == "prune_noop_switches"));
        assert!(!ws_only.iter().any(|t| t.name == "restore_safe_ini_repair"));

        let ini_only = registry::visible_tools(false, true);
        assert_eq!(ini_only.len(), 75);
        assert!(ini_only.iter().any(|t| t.name == "prune_noop_switches"));
        assert!(ini_only.iter().any(|t| t.name == "write_mod_ini"));
        assert!(ini_only.iter().any(|t| t.name == "rekey_cycle_var"));
        assert!(ini_only.iter().any(|t| t.name == "apply_keybind_scope"));
        assert!(ini_only.iter().any(|t| t.name == "restore_safe_ini_repair"));
        assert!(!ini_only.iter().any(|t| t.name == "toggle_mod"));

        let all = registry::visible_tools(true, true);
        assert_eq!(all.len(), 159);
        assert_eq!(
            all.iter()
                .find(|t| t.name == "prune_noop_switches")
                .map(|t| t.scope),
            Some(MutationScope::IniCleanup)
        );
    }

    #[test]
    fn protocol_negotiation_and_constant_time_token() {
        assert_eq!(negotiate_protocol_version(None), MCP_PROTOCOL_VERSION);
        assert_eq!(
            negotiate_protocol_version(Some("2025-03-26")),
            MCP_PROTOCOL_VERSION
        );
        assert_eq!(
            negotiate_protocol_version(Some("2024-11-05")),
            MCP_PROTOCOL_VERSION_LEGACY
        );
        assert!(constant_time_eq("abc123", "abc123"));
        assert!(!constant_time_eq("abc123", "abc124"));
        assert!(!constant_time_eq("abc", "abcd"));
    }

    #[test]
    fn audit_log_persists_unified_jsonl_and_clears() {
        let temp = tempfile::tempdir().expect("tempdir");
        let writer = McpAuditLog::with_persist_dir(temp.path().to_path_buf());
        writer.record(
            "list_games",
            ToolSafety::ReadOnly,
            None,
            McpAuditStatus::Ok,
            "Completed",
            4,
        );
        writer.record(
            "toggle_mod",
            ToolSafety::Mutating,
            Some("Raiden/Skin".to_string()),
            McpAuditStatus::Denied,
            "Denied",
            1,
        );

        let reader = McpAuditLog::with_persist_dir(temp.path().to_path_buf());
        let snapshot = reader.snapshot();
        assert_eq!(snapshot.len(), 2);
        assert_eq!(snapshot[0].tool_name, "toggle_mod");
        assert_eq!(snapshot[1].tool_name, "list_games");

        reader.clear();
        assert!(reader.snapshot().is_empty());
    }

    #[test]
    fn stale_discovery_pid_is_rejected() {
        let temp = tempfile::tempdir().expect("tempdir");
        let stale = BridgeDiscoveryFile {
            endpoint: r"\\.\pipe\emmm-mcp-stale-test".to_string(),
            token: "tok".to_string(),
            pid: 999_999_999,
            started_at_utc: "2026-01-01T00:00:00Z".to_string(),
        };
        fs::write(
            discovery_file_path(temp.path()),
            serde_json::to_string(&stale).unwrap(),
        )
        .unwrap();
        assert!(read_live_discovery_file(temp.path()).is_none());

        let live = BridgeDiscoveryFile {
            pid: std::process::id(),
            ..stale
        };
        fs::write(
            discovery_file_path(temp.path()),
            serde_json::to_string(&live).unwrap(),
        )
        .unwrap();
        assert!(read_live_discovery_file(temp.path()).is_some());
    }

    #[cfg(target_os = "windows")]
    #[tokio::test]
    async fn named_pipe_bridge_roundtrip_and_auth_check() {
        use tokio::net::windows::named_pipe::ServerOptions;

        let pipe_name = format!(
            r"\\.\pipe\emmm-mcp-unit-test-{}",
            uuid::Uuid::new_v4().simple()
        );
        let expected_token = "secret-session-token-1234";
        let server_pipe = ServerOptions::new()
            .first_pipe_instance(true)
            .reject_remote_clients(true)
            .create(&pipe_name)
            .expect("create test pipe");

        let server_task = tokio::spawn(async move {
            server_pipe.connect().await.expect("accept pipe client");
            let (reader_half, mut writer_half) = tokio::io::split(server_pipe);
            let mut reader = BufReader::new(reader_half);
            let mut line = String::new();
            reader.read_line(&mut line).await.expect("read line");
            let env: BridgeEnvelope = serde_json::from_str(line.trim()).expect("parse envelope");
            let resp = if constant_time_eq(&env.token, expected_token) {
                BridgeResponse::success(json!({ "pong": true }))
            } else {
                BridgeResponse::failure("Unauthorized")
            };
            let mut encoded = serde_json::to_string(&resp).unwrap();
            encoded.push('\n');
            writer_half.write_all(encoded.as_bytes()).await.unwrap();
            writer_half.flush().await.unwrap();
        });

        let payload = BridgeEnvelope {
            token: expected_token.to_string(),
            payload: BridgeRequestPayload::Ping,
        };
        let mut line = serde_json::to_string(&payload).unwrap();
        line.push('\n');
        let resp = bridge_client::send_raw(&pipe_name, &line)
            .await
            .expect("bridge ping");
        assert!(resp.ok);
        assert_eq!(resp.data.unwrap()["pong"], true);
        server_task.await.expect("server task");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn stdio_jsonrpc_v2_annotations_wave_tools_and_dry_run() {
        let ctx = init_test_db().await;
        let pool = ctx.pool.clone();
        let temp = tempfile::tempdir().expect("tempdir");
        let mods_root = temp.path().join("Mods");
        let mod_folder = mods_root.join("Raiden").join("SummerSkin");
        fs::create_dir_all(&mod_folder).unwrap();
        fs::write(
            mod_folder.join("mod.ini"),
            "[KeyEmpty]\n\n[KeyToggle]\nkey = k\ntype = cycle\n$swap = 0, 1\n",
        )
        .unwrap();

        let config = ConfigService::new_for_test_async(pool.clone()).await;
        config
            .update_settings(|s| {
                s.mcp = McpSettings {
                    enabled: true,
                    allow_mutations: false,
                    allow_ini_mutations: false,
                    ..McpSettings::default()
                };
                s.games.push(GameConfig {
                    id: "gimi-1".to_string(),
                    name: "Genshin Impact".to_string(),
                    game_type: crate::modules::games::api::domain::models::GameType::Gimi,
                    instance_path: temp.path().to_path_buf(),
                    mod_path: mods_root.clone(),
                    ready_to_move_path: None,
                    launch_mode: Default::default(),
                    game_exe: None,
                    loader_exe: None,
                    xxmi_launcher_exe: None,
                    launch_args: None,
                    pre_launch: None,
                    standalone_launch_target: Default::default(),
                    official_launcher_exe: None,
                    warnings: Vec::new(),
                });
                s.active_game_id = Some("gimi-1".to_string());
                Ok(())
            })
            .expect("seed settings");

        let audit = Arc::new(McpAuditLog::with_persist_dir(temp.path().to_path_buf()));
        let dispatcher = McpDispatcher::new(
            pool.clone(),
            temp.path().to_path_buf(),
            false,
            audit.clone(),
        );

        // 1. Initialize negotiates 2025-03-26
        let init_resp = handle_jsonrpc_line(
            &dispatcher,
            &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}).to_string(),
        )
        .await
        .expect("init response");
        assert_eq!(init_resp["result"]["protocolVersion"], MCP_PROTOCOL_VERSION);

        // 2. tools/list includes annotations with readOnlyHint
        let list_resp = handle_jsonrpc_line(
            &dispatcher,
            &json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}).to_string(),
        )
        .await
        .expect("list response");
        let tools = list_resp["result"]["tools"]
            .as_array()
            .expect("tools array");
        assert_eq!(tools.len(), 68);
        assert_eq!(tools[0]["annotations"]["readOnlyHint"], true);

        // 3. Wave A/B/C/D read-only tools execute cleanly
        for tool in [
            "list_objects",
            "get_collection_runtime_state",
            "list_action_history",
            "list_action_checkpoints",
            "list_mod_updates",
            "get_recent_app_logs",
            "list_themes",
            "get_runtime_status",
            "get_duplicate_report",
            "list_import_batches",
            "get_learned_hash_stats",
            "browser_list_downloads",
        ] {
            let resp = handle_jsonrpc_line(
                &dispatcher,
                &json!({
                    "jsonrpc":"2.0",
                    "id":10,
                    "method":"tools/call",
                    "params":{"name":tool,"arguments":{}}
                })
                .to_string(),
            )
            .await
            .expect("tool response");
            assert_eq!(
                resp["result"]["isError"], false,
                "tool {tool} failed: {resp}"
            );
        }

        // 4. dry_run=true works on toggle_mod and prune_noop_switches even when mutations disabled
        let dry_toggle = handle_jsonrpc_line(
            &dispatcher,
            &json!({
                "jsonrpc":"2.0",
                "id":20,
                "method":"tools/call",
                "params":{
                    "name":"toggle_mod",
                    "arguments":{"folder_path":"Raiden/SummerSkin","enable":false,"dry_run":true}
                }
            })
            .to_string(),
        )
        .await
        .expect("dry_toggle");
        assert_eq!(dry_toggle["result"]["isError"], false);
        assert_eq!(dry_toggle["result"]["structuredContent"]["dry_run"], true);
        assert_eq!(
            dry_toggle["result"]["structuredContent"]["would_change"],
            true
        );

        let dry_prune = handle_jsonrpc_line(
            &dispatcher,
            &json!({
                "jsonrpc":"2.0",
                "id":21,
                "method":"tools/call",
                "params":{
                    "name":"prune_noop_switches",
                    "arguments":{"folder_path":"Raiden/SummerSkin","dry_run":true}
                }
            })
            .to_string(),
        )
        .await
        .expect("dry_prune");
        assert_eq!(dry_prune["result"]["isError"], false);
        assert_eq!(
            dry_prune["result"]["structuredContent"]["noop_switch_count"],
            1
        );

        // 5. Self-correcting error message lists valid game_id values
        let bad_game = handle_jsonrpc_line(
            &dispatcher,
            &json!({
                "jsonrpc":"2.0",
                "id":22,
                "method":"tools/call",
                "params":{"name":"list_mods","arguments":{"game_id":"wrong-id"}}
            })
            .to_string(),
        )
        .await
        .expect("bad_game");
        assert_eq!(bad_game["result"]["isError"], true);
        assert!(bad_game["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("gimi-1"));

        // 6. Unified JSONL audit log recorded the read-only & dry-run calls
        assert!(!audit.snapshot().is_empty());

        // 7. import_theme_json dry_run validates valid theme and rejects builtin ID
        let valid_theme_json = json!({
            "id": "neon-slate",
            "label": "Neon Slate",
            "config": {
                "colors": { "primary": "#38bdf8" },
                "glass": {},
                "liquid": {},
                "background": { "kind": "solid", "value": "#0f172a", "dim_opacity": 0.4 }
            }
        })
        .to_string();
        let theme_dry = handle_jsonrpc_line(
            &dispatcher,
            &json!({
                "jsonrpc":"2.0",
                "id":30,
                "method":"tools/call",
                "params":{
                    "name":"import_theme_json",
                    "arguments":{"theme_json":valid_theme_json,"apply":true,"dry_run":true}
                }
            })
            .to_string(),
        )
        .await
        .expect("theme dry run");
        assert_eq!(theme_dry["result"]["isError"], false, "{theme_dry}");
        assert_eq!(theme_dry["result"]["structuredContent"]["valid"], true);
        assert_eq!(theme_dry["result"]["structuredContent"]["id"], "neon-slate");

        let builtin_theme_json = json!({
            "id": "onyx",
            "label": "Override Onyx",
            "config": {
                "colors": {},
                "glass": {},
                "liquid": {},
                "background": { "kind": "solid", "value": "#000000", "dim_opacity": 0.0 }
            }
        })
        .to_string();
        let builtin_err = handle_jsonrpc_line(
            &dispatcher,
            &json!({
                "jsonrpc":"2.0",
                "id":31,
                "method":"tools/call",
                "params":{
                    "name":"import_theme_json",
                    "arguments":{"theme_json":builtin_theme_json,"dry_run":true}
                }
            })
            .to_string(),
        )
        .await
        .expect("builtin theme rejection");
        assert_eq!(builtin_err["result"]["isError"], true);

        // 8. write_mod_ini supports dry_run with byte/line delta and blocks NUL bytes
        let write_dry = handle_jsonrpc_line(
            &dispatcher,
            &json!({
                "jsonrpc":"2.0",
                "id":32,
                "method":"tools/call",
                "params":{
                    "name":"write_mod_ini",
                    "arguments":{
                        "folder_path":"Raiden/SummerSkin",
                        "ini_path":"mod.ini",
                        "content":"[KeyToggle]\nkey = h\n$swap = 0, 1\n",
                        "dry_run":true
                    }
                }
            })
            .to_string(),
        )
        .await
        .expect("write_mod_ini dry run");
        assert_eq!(write_dry["result"]["isError"], false, "{write_dry}");
        assert_eq!(write_dry["result"]["structuredContent"]["dry_run"], true);

        let nul_err = handle_jsonrpc_line(
            &dispatcher,
            &json!({
                "jsonrpc":"2.0",
                "id":33,
                "method":"tools/call",
                "params":{
                    "name":"write_mod_ini",
                    "arguments":{
                        "folder_path":"Raiden/SummerSkin",
                        "ini_path":"mod.ini",
                        "content":"bad\0ini",
                        "dry_run":true
                    }
                }
            })
            .to_string(),
        )
        .await
        .expect("write_mod_ini NUL rejection");
        assert_eq!(nul_err["result"]["isError"], true);
    }

    #[test]
    fn redact_log_line_catches_case_insensitive_secrets() {
        use crate::modules::mcp::application::dispatcher::redact_log_line;

        for sensitive in [
            "Authorization: Bearer abc123",
            "header bearer xyz",
            "x-api-key: secret",
            "query?token=supersecret",
            "password=hunter2",
            "Set-Cookie: sid=123",
        ] {
            assert_eq!(
                redact_log_line(sensitive),
                "[redacted sensitive log line]",
                "failed to redact: {sensitive}"
            );
        }
        assert_eq!(
            redact_log_line("INFO mod toggled ok"),
            "INFO mod toggled ok"
        );
    }

    #[test]
    fn is_disabled_folder_path_matches_prefix_case_insensitively() {
        use crate::modules::mcp::domain::is_disabled_folder_path;
        use std::path::Path;

        assert!(is_disabled_folder_path(Path::new("Mods/DISABLED Raiden")));
        assert!(is_disabled_folder_path(Path::new("Mods/disabled Raiden")));
        assert!(!is_disabled_folder_path(Path::new("Mods/DisabledNoSpace")));
        assert!(!is_disabled_folder_path(Path::new("Mods/Raiden")));
    }

    #[test]
    fn audit_snapshot_merges_in_memory_entries_missing_from_file() {
        let temp = tempfile::tempdir().expect("tempdir");
        let log = McpAuditLog::with_persist_dir(temp.path().to_path_buf());
        log.record(
            "list_games",
            ToolSafety::ReadOnly,
            None,
            McpAuditStatus::Ok,
            "first",
            1,
        );
        // Simulate an append that never reached disk by clearing the file only.
        let file = temp.path().join("mcp-audit.jsonl");
        fs::write(&file, "").unwrap();
        let snap = log.snapshot();
        assert_eq!(snap.len(), 1);
        assert_eq!(snap[0].tool_name, "list_games");
    }

    #[test]
    fn destructive_hint_is_set_on_destructive_tools_only() {
        let all = registry::all_tools();
        for name in [
            "delete_object",
            "delete_collection",
            "restore_collection_revision",
            "restore_checkpoint",
            "delete_checkpoint",
            "dup_hardlink_internal_asset",
            "cold_storage_compress_mods",
            "dup_resolve_batch",
            "execute_mod_merge",
            "uninstall_mod_shaderfixes",
            "discover_unlink_local_mod",
            "discover_restore_mod_backup",
            "remove_mod_preview_image",
            "restore_daily_snapshot",
            "rollback_mod_merge",
            "remove_auto_variant",
            "glossy_skin_revert",
            "body_shape_revert",
            "texture_tools_restore_backups",
            "clear_old_thumbnails",
            "clean_empty_mod_folders",
            "write_mod_ini",
            "restore_safe_ini_repair",
        ] {
            let tool = all
                .iter()
                .find(|t| t.name == name)
                .unwrap_or_else(|| panic!("missing tool {name}"));
            assert!(
                tool.annotations.destructive_hint,
                "expected destructive_hint=true for {name}"
            );
        }
        for ro in all.iter().filter(|t| t.safety == ToolSafety::ReadOnly) {
            assert!(
                !ro.annotations.destructive_hint,
                "read-only tool {} must not be destructive",
                ro.name
            );
        }
    }

    #[test]
    fn file_containment_and_bridge_guards_enforce_boundaries() {
        use crate::modules::mcp::adapters::bridge::guards::{
            req_bool, req_non_empty_str, require_confirm, require_safe_relative_filename,
        };
        use crate::modules::mcp::domain::resolve_contained_file_path;

        let dir = tempfile::tempdir().expect("tempdir");
        let mods_root = dir.path().join("Mods");
        let mod_dir = mods_root.join("CharA");
        let outside = dir.path().join("Outside");
        fs::create_dir_all(&mod_dir).unwrap();
        fs::create_dir_all(&outside).unwrap();
        let file_inside = mod_dir.join("tex.dds");
        let file_outside = outside.join("secret.dds");
        fs::write(&file_inside, b"dds").unwrap();
        fs::write(&file_outside, b"sec").unwrap();

        assert!(resolve_contained_file_path(&mods_root, "CharA/tex.dds").is_ok());
        assert!(resolve_contained_file_path(&mods_root, "CharA").is_err()); // directory rejected
        assert!(resolve_contained_file_path(&mods_root, "../Outside/secret.dds").is_err());
        assert!(resolve_contained_file_path(&mods_root, "CharA/missing.dds").is_err());

        assert!(require_confirm(&json!({}), "delete_object").is_err());
        assert!(require_confirm(&json!({ "confirm": false }), "delete_object").is_err());
        assert!(require_confirm(&json!({ "confirm": true }), "delete_object").is_ok());
        assert!(req_non_empty_str(&json!({ "label": "   " }), "label").is_err());
        assert_eq!(
            req_non_empty_str(&json!({ "label": " ok " }), "label").unwrap(),
            "ok"
        );
        assert!(req_bool(&json!({ "enabled": "true" }), "enabled").is_err());
        assert!(require_safe_relative_filename("../mod.ini").is_err());
        assert_eq!(
            require_safe_relative_filename("sub\\mod.ini").unwrap(),
            "sub/mod.ini"
        );
    }

    #[test]
    fn audit_log_handles_concurrent_appends_safely() {
        let temp = tempfile::tempdir().expect("tempdir");
        let shared_dir = temp.path().to_path_buf();
        let handles: Vec<_> = (0..4)
            .map(|worker| {
                let dir = shared_dir.clone();
                std::thread::spawn(move || {
                    let log = McpAuditLog::with_persist_dir(dir);
                    for idx in 0..20 {
                        log.record(
                            "list_mods",
                            ToolSafety::ReadOnly,
                            Some(format!("worker-{worker}-{idx}")),
                            McpAuditStatus::Ok,
                            "concurrent test",
                            1,
                        );
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().expect("thread join");
        }
        let reader = McpAuditLog::with_persist_dir(shared_dir);
        assert_eq!(reader.snapshot().len(), 80);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn jsonrpc_rejects_unconfirmed_destructive_and_ini_writes() {
        let temp = tempfile::tempdir().expect("tempdir");
        let ctx = init_test_db().await;
        let pool = ctx.pool.clone();
        let config = ConfigService::new_for_test_async(pool.clone()).await;
        let mods_root = temp.path().join("Mods");
        fs::create_dir_all(&mods_root).unwrap();
        config
            .update_settings(|s| {
                s.mcp = McpSettings {
                    enabled: true,
                    allow_mutations: true,
                    allow_ini_mutations: true,
                    ..Default::default()
                };
                s.active_game_id = Some("gi".to_string());
                s.games.push(GameConfig {
                    id: "gi".to_string(),
                    name: "Genshin".to_string(),
                    game_type: crate::modules::games::api::domain::models::GameType::Gimi,
                    instance_path: temp.path().to_path_buf(),
                    mod_path: mods_root.clone(),
                    ready_to_move_path: None,
                    launch_mode: Default::default(),
                    game_exe: None,
                    loader_exe: None,
                    xxmi_launcher_exe: None,
                    launch_args: None,
                    pre_launch: None,
                    standalone_launch_target: Default::default(),
                    official_launcher_exe: None,
                    warnings: Vec::new(),
                });
                Ok(())
            })
            .unwrap();
        // Flush async ConfigService persistence before dispatcher reads from SQLite.
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;

        let dispatcher = McpDispatcher::new(
            pool,
            temp.path().to_path_buf(),
            true,
            Arc::new(McpAuditLog::with_persist_dir(temp.path().to_path_buf())),
        );

        let delete_req = json!({
            "jsonrpc": "2.0",
            "id": 10,
            "method": "tools/call",
            "params": {
                "name": "delete_object",
                "arguments": { "object_id": "obj-1" }
            }
        });
        let delete_res = handle_jsonrpc_line(&dispatcher, &delete_req.to_string())
            .await
            .expect("response");
        assert_eq!(delete_res["result"]["isError"], true);
        let delete_msg = delete_res["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_default();
        assert!(
            delete_msg.contains("confirm=true"),
            "unexpected error: {delete_msg}"
        );

        let ini_req = json!({
            "jsonrpc": "2.0",
            "id": 11,
            "method": "tools/call",
            "params": {
                "name": "write_mod_ini",
                "arguments": {
                    "folder_path": "CharA",
                    "ini_path": "mod.ini",
                    "content": "[KeyTest]\nkey = k\n"
                }
            }
        });
        let ini_res = handle_jsonrpc_line(&dispatcher, &ini_req.to_string())
            .await
            .expect("response");
        assert_eq!(ini_res["result"]["isError"], true);
        let ini_msg = ini_res["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_default();
        assert!(
            ini_msg.contains("confirm=true"),
            "unexpected error: {ini_msg}"
        );
    }
}
