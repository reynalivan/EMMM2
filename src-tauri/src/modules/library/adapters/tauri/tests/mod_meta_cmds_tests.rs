use crate::modules::library::application::mods::info_json;
use crate::test_utils::{
    insert_test_game, insert_test_mod, insert_test_object, TestGameFixture, TestModFixture,
    TestObjectFixture,
};
use std::fs;
use std::str::FromStr;
use tempfile::TempDir;

async fn setup_test_db() -> sqlx::SqlitePool {
    crate::test_utils::init_test_db().await.pool
}

async fn setup_object_mods_fixture() -> sqlx::SqlitePool {
    let pool = setup_test_db().await;
    insert_test_game(
        &pool,
        &TestGameFixture {
            id: "g_object_mods",
            name: "Genshin",
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: "/Mods",
            mods_path: Some("/Mods"),
        },
    )
    .await
    .unwrap();

    for (id, name, folder_path) in [
        ("obj1", "Hu Tao", "Hu Tao"),
        ("obj2", "Kazuha", "Kazuha"),
        ("obj3", "Raiden", "Raiden"),
    ] {
        insert_test_object(
            &pool,
            &TestObjectFixture {
                id,
                game_id: "g_object_mods",
                name,
                folder_path,
                object_type: "Character",
            },
        )
        .await
        .unwrap();
    }

    for (id, object_id, actual_name, folder_path) in [
        ("m1", Some("obj1"), "Hu Tao Skin 1", "/Mods/Hu Tao/Skin1"),
        ("m2", Some("obj1"), "Hu Tao Skin 2", "/Mods/Hu Tao/Skin2"),
        ("m3", Some("obj2"), "Kazuha Skin", "/Mods/Kazuha/Skin"),
        ("m4", Some("obj3"), "Raiden Skin", "/Mods/Raiden/Skin"),
        ("m5", None, "Loose Mod", "/Mods/Loose/Skin"),
    ] {
        insert_test_mod(
            &pool,
            &TestModFixture {
                id,
                game_id: "g_object_mods",
                object_id,
                actual_name,
                folder_path,
                status: crate::modules::games::api::domain::models::ItemStatus::Disabled,
                is_safe: true,
                object_type: Some("Other"),
                mods_path: Some("/Mods"),
            },
        )
        .await
        .unwrap();
    }

    pool
}

#[tokio::test]
async fn test_set_object_type_for_object_updates_only_target_object_mods() {
    let pool = setup_object_mods_fixture().await;

    let updated = crate::modules::library::adapters::sqlite::mods::set_object_type_for_object(
        &pool,
        "g_object_mods",
        "obj1",
        "Weapon",
    )
    .await
    .unwrap();

    assert_eq!(updated, 2);

    let categories: Vec<(String, String)> =
        sqlx::query_as("SELECT id, object_type FROM mods ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap();

    assert_eq!(
        categories,
        vec![
            ("m1".to_string(), "Weapon".to_string()),
            ("m2".to_string(), "Weapon".to_string()),
            ("m3".to_string(), "Other".to_string()),
            ("m4".to_string(), "Other".to_string()),
            ("m5".to_string(), "Other".to_string()),
        ]
    );
}

// ── TC-40: mod pin flag updates DB ──────────────────────────────────────────

#[tokio::test]
async fn test_mod_pin_flag_updates_db() {
    let pool = setup_test_db().await;

    insert_test_game(
        &pool,
        &TestGameFixture {
            id: "g1",
            name: "Genshin",
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: "/Mods",
            mods_path: Some("/Mods"),
        },
    )
    .await
    .unwrap();
    insert_test_mod(
        &pool,
        &TestModFixture {
            id: "mod1",
            game_id: "g1",
            object_id: None,
            actual_name: "TestMod",
            folder_path: "/Mods/TestMod",
            status: crate::modules::games::api::domain::models::ItemStatus::Disabled,
            is_safe: true,
            object_type: Some("Other"),
            mods_path: Some("/Mods"),
        },
    )
    .await
    .unwrap();

    // Navigate direct DB rather than Tauri State — test the raw DB logic
    sqlx::query("UPDATE mods SET is_pinned = ? WHERE folder_path_key = ?")
        .bind(true)
        .bind(crate::shared::path_key::folder_path_key(
            "/Mods/TestMod",
            Some("/Mods"),
        ))
        .execute(&pool)
        .await
        .unwrap();

    let row: (bool,) = sqlx::query_as("SELECT is_pinned FROM mods WHERE id = 'mod1'")
        .fetch_one(&pool)
        .await
        .unwrap();

    assert!(row.0, "Expected is_pinned to be TRUE after pin");
}

// ── TC-40: info.json favorite flag writes ──────────────────────────────────

#[tokio::test]
async fn test_info_json_favorite_flag_writes() {
    let tmp = TempDir::new().unwrap();
    let mod_dir = tmp.path().join("TestMod");
    fs::create_dir(&mod_dir).unwrap();

    // Pre-create info.json
    let update = info_json::ModInfoUpdate {
        is_favorite: Some(false),
        ..Default::default()
    };
    let _ = info_json::update_info_json(&mod_dir, &update);

    // Now toggle to true
    let update2 = info_json::ModInfoUpdate {
        is_favorite: Some(true),
        ..Default::default()
    };
    let result = info_json::update_info_json(&mod_dir, &update2);
    assert!(result.is_ok(), "Expected info_json update to succeed");

    let info = result.unwrap();
    assert!(
        info.is_favorite,
        "Expected is_favorite to be true after update"
    );
}

// ── TC-35: suggest_random_mods ──────────────────────────────────────────────

#[tokio::test]
async fn test_suggest_random_mods() {
    use crate::modules::ingestion::api::import_batch::types::StableCategory;
    use crate::modules::library::application::mods::metadata::{
        suggest_random_mods, RandomizerSafetyFilter, RandomizerScope, SuggestRandomModsInput,
    };

    let pool = setup_test_db().await;

    // Insert Game
    insert_test_game(
        &pool,
        &TestGameFixture {
            id: "g1",
            name: "Genshin",
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: "/Mods",
            mods_path: Some("/Mods"),
        },
    )
    .await
    .unwrap();

    // Insert Objects
    for (id, name, folder_path, object_type) in [
        ("obj1", "Hu Tao", "Hu Tao", "Character"),
        ("obj2", "Kazuha", "Kazuha", "Character"),
        ("obj3", "Weapon", "Weapon", "Weapon"),
        ("obj4", "Menu", "Menu", "UI"),
        ("obj5", "Legacy", "Legacy", "Legacy"),
    ] {
        insert_test_object(
            &pool,
            &TestObjectFixture {
                id,
                game_id: "g1",
                name,
                folder_path,
                object_type,
            },
        )
        .await
        .unwrap();
    }

    // Insert Mods
    for (id, object_id, actual_name, folder_path, status, is_safe) in [
        (
            "m1",
            Some("obj1"),
            "Hu Tao Skin 1",
            "/Mods/Hu Tao/Skin1",
            "DISABLED",
            true,
        ),
        (
            "m2",
            Some("obj1"),
            "Hu Tao Skin 2",
            "/Mods/Hu Tao/Skin2",
            "ENABLED",
            true,
        ),
        (
            "m3",
            Some("obj1"),
            "Hu Tao NSFW",
            "/Mods/Hu Tao/NSFWSkin",
            "DISABLED",
            false,
        ),
        (
            "m4",
            Some("obj2"),
            "Kazuha Mod",
            "/Mods/Kazuha/Mod",
            "DISABLED",
            true,
        ),
        (
            "m5",
            Some("obj2"),
            "Kazuha Dot",
            "/Mods/Kazuha/.HiddenMod",
            "DISABLED",
            true,
        ),
        (
            "m6",
            Some("obj3"),
            "Weapon Mod",
            "/Mods/Weapon/Mod",
            "DISABLED",
            true,
        ),
        (
            "m7",
            Some("obj1"),
            "Hu Tao Skin 3",
            "/Mods/Hu Tao/Skin3",
            "DISABLED",
            true,
        ),
        (
            "m9",
            Some("obj4"),
            "Menu Mod",
            "/Mods/Menu/Mod",
            "DISABLED",
            true,
        ),
        (
            "m10",
            Some("obj5"),
            "Legacy Mod",
            "/Mods/Legacy/Mod",
            "DISABLED",
            true,
        ),
    ] {
        insert_test_mod(
            &pool,
            &TestModFixture {
                id,
                game_id: "g1",
                object_id,
                actual_name,
                folder_path,
                status: crate::modules::games::api::domain::models::ItemStatus::from_str(status)
                    .unwrap(),
                is_safe,
                object_type: Some("Other"),
                mods_path: Some("/Mods"),
            },
        )
        .await
        .unwrap();
    }

    let input = |safety_filter, recent_mod_ids_by_object| SuggestRandomModsInput {
        game_id: "g1".to_string(),
        safety_filter,
        scope: RandomizerScope {
            categories: vec![StableCategory::Character],
            include_unclassified: false,
        },
        recent_mod_ids_by_object,
        excluded_object_ids: Vec::new(),
        include_vanilla_chance: false,
    };

    let proposals = suggest_random_mods(
        &pool,
        &input(RandomizerSafetyFilter::All, Default::default()),
    )
    .await
    .unwrap();

    assert_eq!(
        proposals.len(),
        2,
        "Should return 1 mod per character object"
    );
    let obj1_prop = proposals.iter().find(|p| p.object_id == "obj1").unwrap();
    assert_eq!(
        obj1_prop.mode,
        crate::modules::library::application::mods::metadata::RandomizerLoadoutMode::Exclusive
    );
    assert!(
        ["m1", "m3", "m7"].contains(&obj1_prop.mod_id.as_str()),
        "All filter should accept both safe and unsafe candidates"
    );

    let obj2_prop = proposals.iter().find(|p| p.object_id == "obj2").unwrap();
    assert_eq!(
        obj2_prop.mod_id, "m4",
        "Obj2 should get m4, skipping dot prefix"
    );

    let safe = suggest_random_mods(
        &pool,
        &input(RandomizerSafetyFilter::Safe, Default::default()),
    )
    .await
    .unwrap();
    assert!(safe.iter().all(|proposal| proposal.mod_id != "m3"));

    let unsafe_only = suggest_random_mods(
        &pool,
        &input(RandomizerSafetyFilter::Unsafe, Default::default()),
    )
    .await
    .unwrap();
    assert_eq!(unsafe_only.len(), 1);
    assert_eq!(unsafe_only[0].mod_id, "m3");

    let multi_scope = suggest_random_mods(
        &pool,
        &SuggestRandomModsInput {
            game_id: "g1".to_string(),
            safety_filter: RandomizerSafetyFilter::All,
            scope: RandomizerScope {
                categories: vec![StableCategory::Weapon, StableCategory::UI],
                include_unclassified: false,
            },
            recent_mod_ids_by_object: Default::default(),
            excluded_object_ids: Vec::new(),
            include_vanilla_chance: false,
        },
    )
    .await
    .unwrap();
    assert_eq!(multi_scope.len(), 2);
    assert!(multi_scope
        .iter()
        .all(|proposal| matches!(proposal.object_type.as_deref(), Some("Weapon" | "UI"))));
    assert!(multi_scope.iter().any(|proposal| proposal.object_type.as_deref() == Some("Weapon")
        && proposal.mode == crate::modules::library::application::mods::metadata::RandomizerLoadoutMode::Exclusive));
    assert!(multi_scope.iter().any(|proposal| proposal.object_type.as_deref() == Some("UI")
        && proposal.mode == crate::modules::library::application::mods::metadata::RandomizerLoadoutMode::Additive));

    sqlx::query("UPDATE objects SET object_type = NULL WHERE id = 'obj5'")
        .execute(&pool)
        .await
        .unwrap();

    let unclassified = suggest_random_mods(
        &pool,
        &SuggestRandomModsInput {
            game_id: "g1".to_string(),
            safety_filter: RandomizerSafetyFilter::All,
            scope: RandomizerScope {
                categories: vec![],
                include_unclassified: true,
            },
            recent_mod_ids_by_object: Default::default(),
            excluded_object_ids: Vec::new(),
            include_vanilla_chance: false,
        },
    )
    .await
    .unwrap();
    assert_eq!(unclassified.len(), 1);
    assert_eq!(unclassified[0].mod_id, "m10");
    assert_eq!(
        unclassified[0].mode,
        crate::modules::library::application::mods::metadata::RandomizerLoadoutMode::Additive
    );

    let locked = suggest_random_mods(
        &pool,
        &SuggestRandomModsInput {
            game_id: "g1".to_string(),
            safety_filter: RandomizerSafetyFilter::All,
            scope: RandomizerScope {
                categories: vec![StableCategory::Character],
                include_unclassified: false,
            },
            recent_mod_ids_by_object: Default::default(),
            excluded_object_ids: vec!["obj1".to_string()],
            include_vanilla_chance: false,
        },
    )
    .await
    .unwrap();
    assert!(locked.iter().all(|proposal| proposal.object_id != "obj1"));

    let reroll = suggest_random_mods(
        &pool,
        &input(
            RandomizerSafetyFilter::All,
            [("obj1".to_string(), vec!["m1".to_string(), "m3".to_string()])]
                .into_iter()
                .collect(),
        ),
    )
    .await
    .unwrap();
    assert_eq!(
        reroll
            .iter()
            .find(|proposal| proposal.object_id == "obj1")
            .unwrap()
            .mod_id,
        "m7",
        "Reroll should avoid recent candidates while an alternative exists"
    );
}

#[tokio::test]
async fn test_suggest_random_mods_uses_effectively_disabled_paths() {
    use crate::modules::ingestion::api::import_batch::types::StableCategory;
    use crate::modules::library::application::mods::metadata::{
        suggest_random_mods, RandomizerSafetyFilter, RandomizerScope, SuggestRandomModsInput,
    };

    let pool = setup_test_db().await;

    insert_test_game(
        &pool,
        &TestGameFixture {
            id: "g_effective_disabled",
            name: "Genshin",
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: "/Mods",
            mods_path: Some("/Mods"),
        },
    )
    .await
    .unwrap();

    insert_test_object(
        &pool,
        &TestObjectFixture {
            id: "obj_effective",
            game_id: "g_effective_disabled",
            name: "Amber",
            folder_path: "DISABLED Amber",
            object_type: "Character",
        },
    )
    .await
    .unwrap();

    insert_test_mod(
        &pool,
        &TestModFixture {
            id: "m_effective",
            game_id: "g_effective_disabled",
            object_id: Some("obj_effective"),
            actual_name: "Amber Skin",
            folder_path: "/Mods/DISABLED Amber/Amber Skin",
            status: crate::modules::games::api::domain::models::ItemStatus::Enabled,
            is_safe: true,
            object_type: Some("Character"),
            mods_path: Some("/Mods"),
        },
    )
    .await
    .unwrap();

    let proposals = suggest_random_mods(
        &pool,
        &SuggestRandomModsInput {
            game_id: "g_effective_disabled".to_string(),
            safety_filter: RandomizerSafetyFilter::All,
            scope: RandomizerScope {
                categories: vec![StableCategory::Character],
                include_unclassified: false,
            },
            recent_mod_ids_by_object: Default::default(),
            excluded_object_ids: Vec::new(),
            include_vanilla_chance: false,
        },
    )
    .await
    .unwrap();

    assert_eq!(proposals.len(), 1);
    assert_eq!(proposals[0].mod_id, "m_effective");
}

#[tokio::test]
async fn randomized_loadout_rejects_a_mod_outside_the_rolled_scope() {
    use crate::modules::ingestion::api::import_batch::types::StableCategory;
    use crate::modules::library::application::mods::metadata::{
        validate_randomized_loadout, ApplyRandomizedLoadoutInput, RandomizerSafetyFilter,
        RandomizerScope,
    };

    let pool = setup_object_mods_fixture().await;
    sqlx::query("UPDATE objects SET object_type = 'Weapon' WHERE id = 'obj3'")
        .execute(&pool)
        .await
        .unwrap();

    let error = validate_randomized_loadout(
        &pool,
        &ApplyRandomizedLoadoutInput {
            game_id: "g_object_mods".to_string(),
            mod_ids: vec!["m4".to_string()],
            safety_filter: RandomizerSafetyFilter::All,
            scope: RandomizerScope {
                categories: vec![StableCategory::Character],
                include_unclassified: false,
            },
            backup: None,
            preview_fingerprint: String::new(),
            vanilla_object_ids: Vec::new(),
        },
    )
    .await
    .expect_err("a Weapon proposal must not apply in a Character-only scope");

    assert!(error.to_string().contains("no longer eligible"));
}

#[tokio::test]
async fn committed_metadata_mutation_stages_runtime_effects_when_finalization_fails() {
    let pool = setup_object_mods_fixture().await;
    let state =
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState::new(
        );

    sqlx::query("UPDATE mods SET object_type = 'Weapon' WHERE id = 'm1'")
        .execute(&pool)
        .await
        .expect("metadata mutation commits before runtime effects");

    let settlement =
        crate::modules::system::api::app::runtime_effects::settle_committed_runtime_effects_with(
            &state,
            "g_object_mods",
            crate::modules::reconciliation::api::disk_reconcile::types::PendingRuntimeEffects {
                collections_dirty: false,
                overlay_refresh: true,
            },
            || async {
                Err(crate::shared::errors::AppError::Io(
                    "injected effect failure".to_string(),
                ))
            },
        )
        .await;

    let category: String = sqlx::query_scalar("SELECT object_type FROM mods WHERE id = 'm1'")
        .fetch_one(&pool)
        .await
        .expect("committed metadata remains visible");
    assert_eq!(category, "Weapon");
    assert!(settlement.pending_runtime_effects.overlay_refresh);
    assert!(settlement.warning.is_some());
    assert_eq!(settlement.effect_attempts, 2);
    assert_eq!(
        state.stage_runtime_effects(
            "g_object_mods",
            crate::modules::reconciliation::api::disk_reconcile::types::PendingRuntimeEffects::default(),
        ),
        settlement.pending_runtime_effects,
        "the existing reconcile state retains the failed post-commit intent"
    );
}

#[tokio::test]
async fn any_unsafe_mod_for_keys_detects_unsafe_mods_only() {
    let pool = setup_object_mods_fixture().await;
    sqlx::query("UPDATE mods SET safety_source = 'manual' WHERE id = 'm1'")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE mods SET is_safe = 0, safety_source = 'manual' WHERE id = 'm2'")
        .execute(&pool)
        .await
        .unwrap();
    let safe_key: String = sqlx::query_scalar("SELECT folder_path_key FROM mods WHERE id = 'm1'")
        .fetch_one(&pool)
        .await
        .unwrap();
    let unsafe_key: String = sqlx::query_scalar("SELECT folder_path_key FROM mods WHERE id = 'm2'")
        .fetch_one(&pool)
        .await
        .unwrap();
    let unknown_key: String =
        sqlx::query_scalar("SELECT folder_path_key FROM mods WHERE id = 'm3'")
            .fetch_one(&pool)
            .await
            .unwrap();

    assert!(
        !crate::modules::library::adapters::sqlite::mods::any_unsafe_mod_for_keys(
            &pool,
            "g_object_mods",
            std::slice::from_ref(&safe_key),
        )
        .await
        .unwrap()
    );
    assert!(
        crate::modules::library::adapters::sqlite::mods::any_unsafe_mod_for_keys(
            &pool,
            "g_object_mods",
            &[safe_key.clone(), unsafe_key],
        )
        .await
        .unwrap()
    );
    assert!(
        crate::modules::library::adapters::sqlite::mods::any_unsafe_mod_for_keys(
            &pool,
            "g_object_mods",
            &[safe_key, unknown_key],
        )
        .await
        .unwrap(),
        "unclassified mods must remain ineligible for Safe Mode"
    );
}

#[tokio::test]
async fn subtree_safety_checks_detect_enabled_and_ineligible_descendants() {
    let pool = setup_object_mods_fixture().await;
    sqlx::query(
        "UPDATE mods SET status = 1, is_safe = 1, safety_source = 'manual' WHERE id = 'm1'",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "UPDATE mods SET folder_path = '/Mods/Hu Tao/DISABLED Skin2', is_safe = 0, safety_source = 'manual' WHERE id = 'm2'",
    )
    .execute(&pool)
    .await
    .unwrap();

    let (object_path,): (String,) = sqlx::query_as(
        "SELECT o.folder_path FROM objects o JOIN mods m ON m.object_id = o.id WHERE m.id = 'm1'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let object_key = crate::shared::path_key::folder_path_key(&object_path, Some("/Mods"));

    assert!(
        !crate::modules::library::adapters::sqlite::mods::any_unsafe_mod_in_subtrees(
            &pool,
            "g_object_mods",
            std::slice::from_ref(&object_key),
        )
        .await
        .unwrap(),
        "disabled leaf unsafe mod stays disabled when parent object toggles"
    );

    sqlx::query(
        "UPDATE mods SET folder_path = REPLACE(folder_path, 'DISABLED ', '') WHERE id = 'm2'",
    )
    .execute(&pool)
    .await
    .unwrap();

    assert!(
        crate::modules::library::adapters::sqlite::mods::any_unsafe_mod_in_subtrees(
            &pool,
            "g_object_mods",
            std::slice::from_ref(&object_key),
        )
        .await
        .unwrap()
    );
    assert!(
        crate::modules::library::adapters::sqlite::mods::any_enabled_mod_in_subtrees(
            &pool,
            "g_object_mods",
            std::slice::from_ref(&object_key),
        )
        .await
        .unwrap()
    );
    assert!(
        !crate::modules::library::adapters::sqlite::mods::any_enabled_safe_mode_ineligible_mod(
            &pool,
            "g_object_mods",
        )
        .await
        .unwrap(),
        "disabled unsafe mod must not trigger SafeModeBreach"
    );

    sqlx::query("UPDATE mods SET status = 1 WHERE id = 'm2'")
        .execute(&pool)
        .await
        .unwrap();
    assert!(
        crate::modules::library::adapters::sqlite::mods::any_enabled_safe_mode_ineligible_mod(
            &pool,
            "g_object_mods",
        )
        .await
        .unwrap(),
        "enabled unsafe mod without disabled ancestor must trigger SafeModeBreach"
    );
}

#[tokio::test]
async fn randomizer_vanilla_chance_omits_already_vanilla_and_previews_vanilla_only() {
    use crate::modules::ingestion::api::import_batch::types::StableCategory;
    use crate::modules::library::application::mods::metadata::{
        preview_randomized_loadout, suggest_random_mods, validate_randomized_loadout,
        ApplyRandomizedLoadoutInput, PreviewRandomizedLoadoutInput, RandomizerSafetyFilter,
        RandomizerScope, SuggestRandomModsInput,
    };

    let pool = setup_object_mods_fixture().await;
    let config =
        crate::modules::settings::api::config::ConfigService::new_for_test_async(pool.clone())
            .await;

    // Make m1 enabled under obj1, and ensure obj2 has ONLY disabled mods (already vanilla).
    sqlx::query("UPDATE mods SET status = 1 WHERE id = 'm1'")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE mods SET status = 0 WHERE object_id = 'obj2'")
        .execute(&pool)
        .await
        .unwrap();

    for _ in 0..25 {
        let proposals = suggest_random_mods(
            &pool,
            &SuggestRandomModsInput {
                game_id: "g_object_mods".to_string(),
                safety_filter: RandomizerSafetyFilter::All,
                scope: RandomizerScope {
                    categories: vec![StableCategory::Character],
                    include_unclassified: false,
                },
                recent_mod_ids_by_object: Default::default(),
                excluded_object_ids: Vec::new(),
                include_vanilla_chance: true,
            },
        )
        .await
        .unwrap();
        // obj2 has 0 active mods, so even if it rolls Vanilla, it is never proposed as a redundant Vanilla change.
        assert!(
            !proposals
                .iter()
                .any(|p| p.object_id == "obj2" && p.is_vanilla),
            "already-vanilla object must not emit a vanilla proposal"
        );
    }

    // Preview & validate a vanilla-only switch for obj1 (currently has enabled mod m1).
    let scope = RandomizerScope {
        categories: vec![StableCategory::Character],
        include_unclassified: false,
    };
    let preview = preview_randomized_loadout(
        &config,
        &pool,
        &PreviewRandomizedLoadoutInput {
            game_id: "g_object_mods".to_string(),
            mod_ids: Vec::new(),
            safety_filter: RandomizerSafetyFilter::All,
            scope: scope.clone(),
            vanilla_object_ids: vec!["obj1".to_string()],
        },
    )
    .await
    .unwrap();
    assert_eq!(preview.enable_count, 0);
    assert_eq!(preview.items.len(), 1);
    assert!(preview.items[0].is_vanilla);
    assert_eq!(preview.items[0].object_id, "obj1");
    assert_eq!(preview.disable_count, 1);

    let validated_paths = validate_randomized_loadout(
        &pool,
        &ApplyRandomizedLoadoutInput {
            game_id: "g_object_mods".to_string(),
            mod_ids: Vec::new(),
            safety_filter: RandomizerSafetyFilter::All,
            scope: scope.clone(),
            backup: None,
            preview_fingerprint: preview.fingerprint.clone(),
            vanilla_object_ids: vec!["obj1".to_string()],
        },
    )
    .await
    .unwrap();
    assert!(validated_paths.is_empty());

    // Selecting both a mod and Vanilla for the same object must be rejected.
    let conflict = preview_randomized_loadout(
        &config,
        &pool,
        &PreviewRandomizedLoadoutInput {
            game_id: "g_object_mods".to_string(),
            mod_ids: vec!["m2".to_string()],
            safety_filter: RandomizerSafetyFilter::All,
            scope,
            vanilla_object_ids: vec!["obj1".to_string()],
        },
    )
    .await
    .expect_err("same object cannot select both mod and vanilla");
    assert!(conflict.to_string().contains("Vanilla"));
}

#[tokio::test]
async fn exclusive_multi_skin_object_never_mixes_vanilla_and_mod_proposals() {
    use crate::modules::ingestion::api::import_batch::types::StableCategory;
    use crate::modules::library::application::mods::metadata::{
        preview_randomized_loadout, suggest_random_mods, PreviewRandomizedLoadoutInput,
        RandomizerSafetyFilter, RandomizerScope, SuggestRandomModsInput,
    };

    let pool = setup_object_mods_fixture().await;
    let temp = tempfile::tempdir().unwrap();
    let mods_root = temp.path().join("Mods");
    for rel in [
        "Hu Tao/Active",
        "Hu Tao/Skin1",
        "Hu Tao/Skin2",
        "Kazuha/Skin",
        "Raiden/Skin",
        "Loose/Skin",
    ] {
        std::fs::create_dir_all(mods_root.join(rel)).unwrap();
    }
    let mods_root_str = mods_root.to_string_lossy().to_string();
    sqlx::query("UPDATE games SET path = ?, mods_path = ? WHERE id = 'g_object_mods'")
        .bind(&mods_root_str)
        .bind(&mods_root_str)
        .execute(&pool)
        .await
        .unwrap();
    let config =
        crate::modules::settings::api::config::ConfigService::new_for_test_async(pool.clone())
            .await;

    sqlx::query("UPDATE mods SET target_skin = 'Default' WHERE id = 'm1'")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE mods SET target_skin = 'Cherry' WHERE id = 'm2'")
        .execute(&pool)
        .await
        .unwrap();
    for (id, rel) in [
        ("m1", "Hu Tao/Skin1"),
        ("m2", "Hu Tao/Skin2"),
        ("m3", "Kazuha/Skin"),
        ("m4", "Raiden/Skin"),
        ("m5", "Loose/Skin"),
    ] {
        let abs = mods_root.join(rel).to_string_lossy().to_string();
        let key = crate::shared::path_key::folder_path_key(&abs, Some(&mods_root_str));
        sqlx::query("UPDATE mods SET folder_path = ?, folder_path_key = ? WHERE id = ?")
            .bind(&abs)
            .bind(&key)
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
    }
    let active_abs = mods_root
        .join("Hu Tao/Active")
        .to_string_lossy()
        .to_string();
    insert_test_mod(
        &pool,
        &TestModFixture {
            id: "m1_active",
            game_id: "g_object_mods",
            object_id: Some("obj1"),
            actual_name: "Hu Tao Active",
            folder_path: &active_abs,
            status: crate::modules::games::api::domain::models::ItemStatus::Enabled,
            is_safe: true,
            object_type: Some("Character"),
            mods_path: Some(&mods_root_str),
        },
    )
    .await
    .unwrap();

    let scope = RandomizerScope {
        categories: vec![StableCategory::Character],
        include_unclassified: false,
    };

    for _ in 0..40 {
        let proposals = suggest_random_mods(
            &pool,
            &SuggestRandomModsInput {
                game_id: "g_object_mods".to_string(),
                safety_filter: RandomizerSafetyFilter::All,
                scope: scope.clone(),
                recent_mod_ids_by_object: Default::default(),
                excluded_object_ids: Vec::new(),
                include_vanilla_chance: true,
            },
        )
        .await
        .unwrap();

        let obj1_proposals: Vec<_> = proposals
            .iter()
            .filter(|item| item.object_id == "obj1")
            .collect();
        let vanilla_count = obj1_proposals.iter().filter(|item| item.is_vanilla).count();
        let mod_count = obj1_proposals
            .iter()
            .filter(|item| !item.is_vanilla)
            .count();
        assert!(
            vanilla_count == 0 || mod_count == 0,
            "multi-skin Exclusive object must never emit both Vanilla and Mod proposals: {obj1_proposals:?}"
        );
        assert!(vanilla_count <= 1);

        let mod_ids: Vec<String> = proposals
            .iter()
            .filter(|item| !item.is_vanilla)
            .map(|item| item.mod_id.clone())
            .collect();
        let vanilla_object_ids: Vec<String> = proposals
            .iter()
            .filter(|item| item.is_vanilla)
            .map(|item| item.object_id.clone())
            .collect();
        if mod_ids.is_empty() {
            continue;
        }
        preview_randomized_loadout(
            &config,
            &pool,
            &PreviewRandomizedLoadoutInput {
                game_id: "g_object_mods".to_string(),
                mod_ids,
                safety_filter: RandomizerSafetyFilter::All,
                scope: scope.clone(),
                vanilla_object_ids,
            },
        )
        .await
        .expect("rolled loadout must pass validation without mixed vanilla/mod conflict");
    }
}
