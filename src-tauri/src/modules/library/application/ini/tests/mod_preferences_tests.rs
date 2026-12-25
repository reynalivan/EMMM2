use super::{
    apply_mod_preference_updates, enable_all_mods_persist, enable_mod_ini_persist,
    inspect_mod_preferences, restore_mod_ini_orig_backups, save_mod_preferences_to_ini,
    scan_unpersisted_game_mods, ModPreferenceControlKind, ModPreferenceUpdateEntry,
};
use crate::modules::library::application::ini::persist_stash::{
    capture_mod_user_ini_stash, discover_non_persist_global_mirrors, ensure_live_state_helper,
    live_helper_path,
};
use std::fs;

#[test]
fn merges_ini_constants_cycles_and_live_user_ini_state() {
    let dir = tempfile::tempdir().unwrap();
    let inst = dir.path();
    let mods = inst.join("Mods");
    let mod_dir = mods.join("Raiden/CustomShogun");
    fs::create_dir_all(&mod_dir).unwrap();

    fs::write(
        mod_dir.join("mod.ini"),
        "[Constants]\nglobal persist $swapvar = 0\npersist global $glasses = 0\n\n[KeyOutfit]\nkey = K\ntype = cycle\n$swapvar = 0, 1, 2 ; Default, Jacket Off, Coat\n\n[KeyGlasses]\nkey = L\ncondition = $swapvar == 2\n$glasses = 0, 1\n",
    )
    .unwrap();
    fs::write(
        inst.join("d3dx_user.ini"),
        "[Constants]\n$\\mods\\Raiden\\CustomShogun\\mod.ini\\$swapvar = 2\n",
    )
    .unwrap();

    let prefs = inspect_mod_preferences(Some(inst), &mods, &mod_dir).unwrap();
    assert!(prefs.has_user_ini);
    assert_eq!(prefs.variables.len(), 2);

    let swap = prefs
        .variables
        .iter()
        .find(|v| v.var_name == "$swapvar")
        .unwrap();
    assert_eq!(swap.control_kind, ModPreferenceControlKind::Cycle);
    assert_eq!(swap.current_value, "2");
    assert!(swap.is_dirty_in_user_ini);
    assert_eq!(swap.allowed_options.len(), 3);
    assert_eq!(swap.allowed_options[2].label.as_deref(), Some("Coat"));

    let glasses = prefs
        .variables
        .iter()
        .find(|v| v.var_name == "$glasses")
        .unwrap();
    assert_eq!(glasses.control_kind, ModPreferenceControlKind::Toggle);
    assert!(glasses.is_persisted);

    let key_glasses = prefs
        .key_cycles
        .iter()
        .find(|k| k.section_name == "KeyGlasses")
        .unwrap();
    assert_eq!(key_glasses.is_condition_met, Some(true));

    let changed = apply_mod_preference_updates(
        inst,
        &mods,
        &mod_dir,
        &[ModPreferenceUpdateEntry {
            key: "$glasses".to_string(),
            value: "1".to_string(),
        }],
    )
    .unwrap();
    assert_eq!(changed, 1);

    let after = inspect_mod_preferences(Some(inst), &mods, &mod_dir).unwrap();
    let glasses_after = after
        .variables
        .iter()
        .find(|v| v.var_name == "$glasses")
        .unwrap();
    assert_eq!(glasses_after.current_value, "1");
    assert!(glasses_after.is_dirty_in_user_ini);
}

#[test]
fn detects_unpersisted_toggles_safely_upgrades_bakes_defaults_and_restores_orig() {
    let dir = tempfile::tempdir().unwrap();
    let inst = dir.path();
    let mods = inst.join("Mods");
    let mod_dir = mods.join("Ayaka/Spring");
    fs::create_dir_all(&mod_dir).unwrap();
    let original = "[Constants]\r\nglobal $outfit = 0 ; keep comment\r\nglobal $helper = 1\r\nglobal $frame = 0\r\n\r\n[Present]\r\n$frame = 0\r\n\r\n[KeyOutfit]\r\nkey = K\r\n$outfit = 0, 1\r\n$frame = 0, 1\r\n";
    let ini_path = mod_dir.join("mod.ini");
    fs::write(&ini_path, original).unwrap();

    let prefs = inspect_mod_preferences(Some(inst), &mods, &mod_dir).unwrap();
    assert_eq!(prefs.unpersisted_count, 1);
    assert!(!prefs.has_orig_backup);
    assert!(!prefs.has_stash);
    assert!(!prefs.has_live_mirror);
    assert!(prefs.variables.iter().all(|v| v.var_name != "$helper"));

    let outfit = prefs
        .variables
        .iter()
        .find(|v| v.var_name == "$outfit")
        .unwrap();
    assert!(!outfit.is_persisted);
    assert!(outfit.can_auto_persist);
    assert!(!outfit.frame_reset_detected);

    let frame = prefs
        .variables
        .iter()
        .find(|v| v.var_name == "$frame")
        .unwrap();
    assert!(!frame.can_auto_persist);
    assert!(frame.frame_reset_detected);

    let (upgrade, touched) = enable_mod_ini_persist(&mod_dir).unwrap();
    assert_eq!(upgrade.updated_files, 1);
    assert_eq!(upgrade.updated_vars, 1);
    assert_eq!(upgrade.frame_reset_skipped, vec!["$frame".to_string()]);
    assert_eq!(touched.len(), 1);
    assert!(mod_dir.join("mod.ini.emmm.orig").exists());
    assert!(mod_dir.join("mod.ini.bak").exists());

    let after_upgrade = fs::read_to_string(&ini_path).unwrap();
    assert!(after_upgrade.contains("global persist $outfit = 0 ; keep comment"));
    assert!(after_upgrade.contains("global $helper = 1"));
    assert!(after_upgrade.contains("global $frame = 0"));

    let (baked, _) = save_mod_preferences_to_ini(
        Some(inst),
        &mods,
        &mod_dir,
        &[ModPreferenceUpdateEntry {
            key: "$outfit".to_string(),
            value: "1".to_string(),
        }],
    )
    .unwrap();
    assert_eq!(baked, 1);
    assert!(fs::read_to_string(&ini_path)
        .unwrap()
        .contains("global persist $outfit = 1 ; keep comment"));
    // Original snapshot stays untouched across multiple saves.
    assert_eq!(
        fs::read_to_string(mod_dir.join("mod.ini.emmm.orig")).unwrap(),
        original
    );

    let after_bake = inspect_mod_preferences(Some(inst), &mods, &mod_dir).unwrap();
    assert!(after_bake.has_orig_backup);
    assert_eq!(after_bake.unpersisted_count, 0);

    let (restored, _) = restore_mod_ini_orig_backups(&mod_dir).unwrap();
    assert_eq!(restored, 1);
    assert_eq!(fs::read_to_string(&ini_path).unwrap(), original);
}

#[test]
fn scans_and_fixes_all_unpersisted_mods_including_disabled_while_skipping_backups() {
    let dir = tempfile::tempdir().unwrap();
    let mods = dir.path().join("Mods");
    let active_mod = mods.join("Raiden/Active");
    let disabled_mod = mods.join("Ayaka/DISABLED DisabledMod");
    let backup_dir = active_mod.join("backup");
    let system_dir = mods.join(".emmm");
    fs::create_dir_all(&active_mod).unwrap();
    fs::create_dir_all(&disabled_mod).unwrap();
    fs::create_dir_all(&backup_dir).unwrap();
    fs::create_dir_all(&system_dir).unwrap();

    fs::write(
        active_mod.join("mod.ini"),
        "[Constants]\nglobal $v = 0\n[KeyToggle]\n$v = 0, 1\n",
    )
    .unwrap();
    fs::write(
        disabled_mod.join("mod.ini"),
        "[Constants]\nglobal $coat = 0\n[KeyCoat]\n$coat = 0, 1\n",
    )
    .unwrap();
    fs::write(
        backup_dir.join("old.ini"),
        "[Constants]\nglobal $ignored = 0\n[KeyOld]\n$ignored = 0, 1\n",
    )
    .unwrap();
    fs::write(
        system_dir.join("kv.ini"),
        "[Constants]\nglobal $sys = 0\n[KeySys]\n$sys = 0, 1\n",
    )
    .unwrap();

    let preview = scan_unpersisted_game_mods(&mods).unwrap();
    assert_eq!(preview.affected_mods, 2);
    assert_eq!(preview.unpersisted_vars, 2);

    let (applied, touched) = enable_all_mods_persist(&mods).unwrap();
    assert_eq!(applied.affected_mods, 2);
    assert_eq!(applied.updated_files, 2);
    assert_eq!(applied.updated_vars, 2);
    assert_eq!(touched.len(), 2);

    let rescan = scan_unpersisted_game_mods(&mods).unwrap();
    assert_eq!(rescan.affected_mods, 0);
    assert!(fs::read_to_string(backup_dir.join("old.ini"))
        .unwrap()
        .contains("global $ignored = 0"));
    assert!(fs::read_to_string(system_dir.join("kv.ini"))
        .unwrap()
        .contains("global $sys = 0"));
}

#[test]
fn handles_cross_file_toggles_bundle_scoped_saves_live_mirror_readback_and_stash_flag() {
    let dir = tempfile::tempdir().unwrap();
    let inst = dir.path();
    let mods = inst.join("Mods");
    let mod_dir = mods.join("BundleMod");
    let sub_a = mod_dir.join("a");
    let sub_b = mod_dir.join("b");
    fs::create_dir_all(&sub_a).unwrap();
    fs::create_dir_all(&sub_b).unwrap();

    // KeySwap lives in root merged.ini while constants live in sub_a/skin.ini and sub_b/skin.ini.
    fs::write(
        mod_dir.join("merged.ini"),
        "[KeySwap]\nkey = K\n$outfit = 0, 1\n[Present]\nif $guard == 1\n  $outfit = 0\nelse if $guard == 2\n  $outfit = 1\nendif\n",
    )
    .unwrap();
    fs::write(
        sub_a.join("skin.ini"),
        "[Constants]\nglobal $outfit = 0\nglobal $liveonly = 0\n[KeyLive]\nkey = L\n$liveonly = 0, 1\n",
    )
    .unwrap();
    fs::write(
        sub_b.join("skin.ini"),
        "[Constants]\nglobal persist $outfit = 0\n",
    )
    .unwrap();

    // Enable live mirror helper for non-persisted globals.
    let mirrors = discover_non_persist_global_mirrors(inst, &mod_dir).unwrap();
    assert!(ensure_live_state_helper(&mod_dir, &mirrors).unwrap());
    let helper_mirror = mirrors.iter().find(|m| m.var_name == "liveonly").unwrap();
    let mirror_const = helper_mirror.mirror_const_name();

    // Write both a mirrored helper value and a direct entry + stash capture.
    fs::write(
        inst.join("d3dx_user.ini"),
        format!(
            "[Constants]\n$\\Mods\\BundleMod\\.emmm_live_state.ini\\{mirror_const} = 1\n$\\Mods\\BundleMod\\b\\skin.ini\\$outfit = 1\n"
        ),
    )
    .unwrap();
    capture_mod_user_ini_stash(inst, &mods, &mod_dir, false)
        .unwrap()
        .unwrap();

    let prefs = inspect_mod_preferences(Some(inst), &mods, &mod_dir).unwrap();
    assert!(prefs.has_stash);
    assert!(prefs.has_live_mirror);
    assert!(live_helper_path(&mod_dir).exists());
    // Must not expose internal $emmm_m_* helper constants in variables.
    assert!(prefs
        .variables
        .iter()
        .all(|v| !v.var_name.contains("emmm_m_")));

    let live_var = prefs
        .variables
        .iter()
        .find(|v| v.var_name == "$liveonly")
        .unwrap();
    assert_eq!(live_var.current_value, "1");
    assert!(live_var.can_auto_persist);

    let sub_a_outfit = prefs
        .variables
        .iter()
        .find(|v| v.var_name == "$outfit" && v.ini_rel_path.as_deref() == Some("a/skin.ini"))
        .unwrap();
    assert!(sub_a_outfit.can_auto_persist);

    // Save default ONLY to a/skin.ini; b/skin.ini must remain untouched.
    let (saved, _) = save_mod_preferences_to_ini(
        Some(inst),
        &mods,
        &mod_dir,
        &[ModPreferenceUpdateEntry {
            key: "a/skin.ini::$outfit".to_string(),
            value: "1".to_string(),
        }],
    )
    .unwrap();
    assert_eq!(saved, 1);
    assert!(fs::read_to_string(sub_a.join("skin.ini"))
        .unwrap()
        .contains("global persist $outfit = 1"));
    assert!(fs::read_to_string(sub_b.join("skin.ini"))
        .unwrap()
        .contains("global persist $outfit = 0"));
}
