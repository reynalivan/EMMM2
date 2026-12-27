use super::*;
use crate::modules::games::api::domain::models::GameType;
use crate::modules::settings::api::config::{AppSettings, GameConfig, SafetyConfig};
use crate::test_utils::{init_test_db, insert_test_game, TestGameFixture};
use std::collections::BTreeMap;

#[tokio::test]
async fn collect_overlay_keybinds_respects_safe_mode_unicode_and_cross_mod_conflicts() {
    let ctx = init_test_db().await;
    let temp = tempfile::tempdir().unwrap();
    let mods_dir = temp.path().join("Mods");
    let obj_dir = mods_dir.join("Raiden");
    let mod_a = obj_dir.join("ModA");
    let mod_b = obj_dir.join("ModB");
    let mod_unsafe = obj_dir.join("ModNSFW");
    std::fs::create_dir_all(&mod_a).unwrap();
    std::fs::create_dir_all(&mod_b).unwrap();
    std::fs::create_dir_all(&mod_unsafe).unwrap();

    std::fs::write(
        mod_a.join("mod.ini"),
        "[TextureOverrideA]\nhash = aaaa1111\n[KeyCoat_外套]\nkey = k\ntype = cycle\n$var = 0,1\n",
    )
    .unwrap();
    std::fs::write(
        mod_b.join("mod.ini"),
        "[TextureOverrideB]\nhash = bbbb2222\n[KeyHat]\nkey = VK_K\n",
    )
    .unwrap();
    std::fs::write(
        mod_unsafe.join("mod.ini"),
        "[TextureOverrideUnsafe]\nhash = cccc3333\n[KeyUnsafe]\nkey = l\n",
    )
    .unwrap();

    insert_test_game(
        &ctx.pool,
        &TestGameFixture {
            id: "g1",
            name: "GIMI",
            game_type: GameType::Gimi,
            path: temp.path().to_str().unwrap(),
            mods_path: Some(mods_dir.to_str().unwrap()),
        },
    )
    .await
    .unwrap();

    sqlx::query("INSERT INTO objects (id, game_id, name, folder_path, status) VALUES ('o1', 'g1', 'Raiden', 'Raiden', 1)")
        .execute(&ctx.pool)
        .await
        .unwrap();
    for (id, name, folder, safe, src) in [
        ("m1", "Mod A", "Raiden/ModA", 1, "manual"),
        ("m2", "Mod B", "Raiden/ModB", 1, "manual"),
        ("m3", "Mod NSFW", "Raiden/ModNSFW", 0, "manual"),
    ] {
        sqlx::query(
            "INSERT INTO mods (id, game_id, object_id, folder_path, folder_path_key, actual_name, status, is_safe, safety_source) VALUES (?, 'g1', 'o1', ?, ?, ?, 1, ?, ?)",
        )
        .bind(id)
        .bind(folder)
        .bind(folder.to_ascii_lowercase())
        .bind(name)
        .bind(safe)
        .bind(src)
        .execute(&ctx.pool)
        .await
        .unwrap();
    }

    let settings = AppSettings {
        games: vec![GameConfig {
            id: "g1".into(),
            name: "GIMI".into(),
            game_type: GameType::Gimi,
            instance_path: temp.path().to_path_buf(),
            mod_path: mods_dir.clone(),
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
        }],
        safety: SafetyConfig {
            runtime_safe_mode_by_game: BTreeMap::from([("g1".into(), true)]),
            ..Default::default()
        },
        ..Default::default()
    };

    let result = collect_overlay_keybinds(&ctx.pool, &settings, "g1")
        .await
        .unwrap();
    assert!(result.safe_mode_active);
    assert_eq!(result.objects.len(), 1);
    let obj = &result.objects[0];
    assert_eq!(obj.conflict_count, 1);
    assert_eq!(obj.entries.len(), 2);
    assert!(obj.entries.iter().all(|e| e.mod_name != "Mod NSFW"));
    assert!(obj.entries.iter().all(|e| e.is_conflict));
    assert!(obj.entries.iter().any(|e| e.control_label.contains("外套")));
}

struct FailingOverlaySink {
    fail_on: String,
}

impl ShortcutRegistrationSink for FailingOverlaySink {
    fn unregister_all(&mut self) -> Result<(), AppError> {
        Ok(())
    }

    fn register(
        &mut self,
        shortcut: tauri_plugin_global_shortcut::Shortcut,
    ) -> Result<(), AppError> {
        if shortcut.to_string().eq_ignore_ascii_case(&self.fail_on) {
            return Err(AppError::Internal("HotKey already registered".into()));
        }
        Ok(())
    }

    fn unregister(
        &mut self,
        _shortcut: tauri_plugin_global_shortcut::Shortcut,
    ) -> Result<(), AppError> {
        Ok(())
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn commit_overlay_gamepad_config_does_not_bump_revision_when_os_registration_fails() {
    let ctx = init_test_db().await;
    let config_service = ConfigService::new_for_test(ctx.pool);
    let manager = HotkeyManager::new();
    let before = config_service.get_settings();
    let mut failing_sink = FailingOverlaySink {
        fail_on: "alt+KeyW".into(),
    };
    let next_overlay = OverlayConfig {
        enabled: true,
        shortcut: "Alt+W".into(),
        ..Default::default()
    };

    let err = commit_overlay_gamepad_config_with_sink(
        before.revision as f64,
        next_overlay.clone(),
        GamepadConfig::default(),
        &config_service,
        Some(&manager),
        Some(&mut failing_sink),
    )
    .expect_err("failed OS registration must abort save");

    let after = config_service.get_settings();
    assert_eq!(after.revision, before.revision);
    assert!(!after.overlay.enabled);
    assert!(
        err.to_string().contains("In-Game Overlay"),
        "expected actionable overlay error, got: {err}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn commit_overlay_gamepad_config_rejects_non_finite_and_negative_revision() {
    let ctx = init_test_db().await;
    let config_service = ConfigService::new_for_test(ctx.pool);
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0, 1.5] {
        let err = commit_overlay_gamepad_config_with_sink(
            bad,
            OverlayConfig::default(),
            GamepadConfig::default(),
            &config_service,
            None,
            None::<&mut FailingOverlaySink>,
        )
        .expect_err("invalid revision must fail closed");
        assert!(err.to_string().contains("Invalid settings revision"));
    }
}

#[test]
fn select_target_monitor_follows_foreground_then_saved_then_primary() {
    let primary = MonitorWorkArea {
        x: 0,
        y: 0,
        width: 1920,
        height: 1040,
        scale_factor_milli: 1000,
    };
    let left_secondary = MonitorWorkArea {
        x: -1920,
        y: 0,
        width: 1920,
        height: 1040,
        scale_factor_milli: 1000,
    };
    let right_4k = MonitorWorkArea {
        x: 1920,
        y: 0,
        width: 3840,
        height: 2100,
        scale_factor_milli: 1500,
    };
    let available = [left_secondary, primary, right_4k];

    // External foreground game on right 4K wins over saved left monitor.
    let fg = MonitorWorkArea {
        x: 1920,
        y: 0,
        width: 3840,
        height: 2100,
        scale_factor_milli: 1000,
    };
    let picked = select_target_monitor(&available, Some(primary), Some(fg), Some((-1500, 100)));
    assert_eq!(picked, Some(right_4k));

    // No external foreground window keeps saved left secondary monitor.
    let picked_saved = select_target_monitor(&available, Some(primary), None, Some((-1500, 100)));
    assert_eq!(picked_saved, Some(left_secondary));

    // Disconnected saved monitor falls back to primary.
    let picked_fallback = select_target_monitor(&available, Some(primary), None, Some((9000, 200)));
    assert_eq!(picked_fallback, Some(primary));
}

#[test]
fn clamp_overlay_to_work_area_handles_negative_coords_and_dpi_minimums() {
    let left = MonitorWorkArea {
        x: -1920,
        y: 0,
        width: 1920,
        height: 1040,
        scale_factor_milli: 1000,
    };
    let (w, h, (x, y)) = clamp_overlay_to_work_area(1120, 680, Some((-100, 900)), left);
    assert_eq!((w, h), (1120, 680));
    assert_eq!((x, y), (-1120, 360));

    // Saved point on another monitor centers on target high-DPI monitor with scaled min size.
    let hidpi = MonitorWorkArea {
        x: 1920,
        y: 0,
        width: 3840,
        height: 2100,
        scale_factor_milli: 1500,
    };
    let (dw, dh, (dx, dy)) = clamp_overlay_to_work_area(560, 380, Some((-500, 100)), hidpi);
    assert_eq!((dw, dh), (840, 570));
    assert_eq!((dx, dy), (1920 + (3840 - 840) / 2, (2100 - 570) / 2));
}
