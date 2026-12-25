use crate::modules::catalog::application::objects::mutate::{
    create_object_cmd_inner, create_object_cmd_inner_with_outcome, prepare_object_delete,
    prepare_object_thumbnail, rollback_created_object_record, set_object_and_mods_category,
    toggle_pin_object, update_object,
};
use crate::modules::catalog::domain::objects::{
    CreateObjectInput, CreateObjectThumbnail, UpdateObjectInput,
};

#[tokio::test]
async fn object_and_child_category_roll_back_together_when_child_update_fails() {
    let pool = setup_test_db().await;
    crate::test_utils::insert_test_game(
        &pool,
        &crate::test_utils::TestGameFixture {
            id: "g1",
            name: "Game",
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: "/",
            mods_path: Some("/Mods"),
        },
    )
    .await
    .expect("game seed");
    crate::test_utils::insert_test_object(
        &pool,
        &crate::test_utils::TestObjectFixture {
            id: "o1",
            game_id: "g1",
            name: "Alice",
            folder_path: "Alice",
            object_type: "Character",
        },
    )
    .await
    .expect("object seed");
    crate::test_utils::insert_test_mod(
        &pool,
        &crate::test_utils::TestModFixture {
            id: "m1",
            game_id: "g1",
            object_id: Some("o1"),
            actual_name: "Blue",
            folder_path: "Alice/Blue",
            status: crate::modules::games::api::domain::models::ItemStatus::Enabled,
            is_safe: true,
            object_type: Some("Character"),
            mods_path: Some("/Mods"),
        },
    )
    .await
    .expect("mod seed");
    sqlx::query(
        "CREATE TRIGGER fail_mod_category BEFORE UPDATE OF object_type ON mods BEGIN SELECT RAISE(ABORT, 'injected category failure'); END",
    )
    .execute(&pool)
    .await
    .expect("failure trigger");

    let result = set_object_and_mods_category(&pool, "g1", "o1", "Weapon").await;

    assert!(result.is_err());
    let object_type: String = sqlx::query_scalar("SELECT object_type FROM objects WHERE id = 'o1'")
        .fetch_one(&pool)
        .await
        .expect("object category");
    let mod_type: String = sqlx::query_scalar("SELECT object_type FROM mods WHERE id = 'm1'")
        .fetch_one(&pool)
        .await
        .expect("mod category");
    assert_eq!(object_type, "Character");
    assert_eq!(mod_type, "Character");
}

#[tokio::test]
async fn object_update_rolls_back_when_runtime_projection_write_fails() {
    let pool = setup_test_db().await;
    crate::test_utils::insert_test_game(
        &pool,
        &crate::test_utils::TestGameFixture {
            id: "g1",
            name: "Game",
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: "/",
            mods_path: Some("/Mods"),
        },
    )
    .await
    .expect("game seed");
    crate::test_utils::insert_test_object(
        &pool,
        &crate::test_utils::TestObjectFixture {
            id: "o1",
            game_id: "g1",
            name: "Before",
            folder_path: "Before",
            object_type: "Character",
        },
    )
    .await
    .expect("object seed");
    sqlx::query(
        "CREATE TRIGGER fail_projection_insert BEFORE INSERT ON object_runtime_projection BEGIN SELECT RAISE(ABORT, 'injected projection failure'); END",
    )
    .execute(&pool)
    .await
    .expect("failure trigger");

    let result = update_object(
        &pool,
        "o1",
        &UpdateObjectInput {
            name: Some("After".to_string()),
            object_type: None,
            randomizer_mode: None,
            sub_category: None,
            metadata: None,
            hash_db: None,
            custom_skins: None,
            thumbnail_path: None,
            is_auto_sync: None,
            is_pinned: None,
            tags: None,
        },
    )
    .await;

    assert!(result.is_err());
    let name: String = sqlx::query_scalar("SELECT name FROM objects WHERE id = 'o1'")
        .fetch_one(&pool)
        .await
        .expect("object name");
    assert_eq!(name, "Before");
}

#[tokio::test]
async fn category_update_rolls_back_when_runtime_projection_write_fails() {
    let pool = setup_test_db().await;
    crate::test_utils::insert_test_game(
        &pool,
        &crate::test_utils::TestGameFixture {
            id: "g1",
            name: "Game",
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: "/",
            mods_path: Some("/Mods"),
        },
    )
    .await
    .expect("game seed");
    crate::test_utils::insert_test_object(
        &pool,
        &crate::test_utils::TestObjectFixture {
            id: "o1",
            game_id: "g1",
            name: "Alice",
            folder_path: "Alice",
            object_type: "Character",
        },
    )
    .await
    .expect("object seed");
    sqlx::query(
        "CREATE TRIGGER fail_projection_insert BEFORE INSERT ON object_runtime_projection BEGIN SELECT RAISE(ABORT, 'injected projection failure'); END",
    )
    .execute(&pool)
    .await
    .expect("failure trigger");

    let result = set_object_and_mods_category(&pool, "g1", "o1", "Weapon").await;

    assert!(result.is_err());
    let object_type: String = sqlx::query_scalar("SELECT object_type FROM objects WHERE id = 'o1'")
        .fetch_one(&pool)
        .await
        .expect("object category");
    assert_eq!(object_type, "Character");
}

#[tokio::test]
async fn generic_object_category_update_keeps_child_mod_categories_in_sync() {
    let pool = setup_test_db().await;
    crate::test_utils::insert_test_game(
        &pool,
        &crate::test_utils::TestGameFixture {
            id: "g1",
            name: "Game",
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: "/",
            mods_path: Some("/Mods"),
        },
    )
    .await
    .expect("game seed");
    crate::test_utils::insert_test_object(
        &pool,
        &crate::test_utils::TestObjectFixture {
            id: "o1",
            game_id: "g1",
            name: "Alice",
            folder_path: "Alice",
            object_type: "Character",
        },
    )
    .await
    .expect("object seed");
    crate::test_utils::insert_test_mod(
        &pool,
        &crate::test_utils::TestModFixture {
            id: "m1",
            game_id: "g1",
            object_id: Some("o1"),
            actual_name: "Blue",
            folder_path: "Alice/Blue",
            status: crate::modules::games::api::domain::models::ItemStatus::Disabled,
            is_safe: true,
            object_type: Some("Character"),
            mods_path: Some("/Mods"),
        },
    )
    .await
    .expect("mod seed");

    update_object(
        &pool,
        "o1",
        &UpdateObjectInput {
            name: None,
            object_type: Some("Weapon".to_string()),
            randomizer_mode: None,
            sub_category: None,
            metadata: None,
            hash_db: None,
            custom_skins: None,
            thumbnail_path: None,
            is_auto_sync: None,
            is_pinned: None,
            tags: None,
        },
    )
    .await
    .expect("update category");

    let categories: (String, String) = sqlx::query_as(
        "SELECT o.object_type, m.object_type FROM objects o JOIN mods m ON m.object_id = o.id WHERE o.id = 'o1'",
    )
    .fetch_one(&pool)
    .await
    .expect("matching categories");
    assert_eq!(categories, ("Weapon".to_string(), "Weapon".to_string()));
}

#[tokio::test]
async fn generic_object_category_update_rejects_noncanonical_values() {
    let pool = setup_test_db().await;

    let error = update_object(
        &pool,
        "missing-object",
        &UpdateObjectInput {
            name: None,
            object_type: Some("Char".to_string()),
            randomizer_mode: None,
            sub_category: None,
            metadata: None,
            hash_db: None,
            custom_skins: None,
            thumbnail_path: None,
            is_auto_sync: None,
            is_pinned: None,
            tags: None,
        },
    )
    .await
    .expect_err("invalid category must fail before the object lookup");

    assert!(error
        .to_string()
        .contains("Character, Weapon, UI, or Other"));
}

async fn setup_test_db() -> sqlx::SqlitePool {
    crate::test_utils::init_test_db().await.pool
}

#[cfg(windows)]
#[tokio::test]
async fn object_create_accepts_junction_root_and_rejects_retargeting() {
    use crate::modules::catalog::application::objects::mutate::prepare_object_create;
    use std::os::windows::process::CommandExt;
    let pool = setup_test_db().await;
    let fixture = tempfile::tempdir().unwrap();
    let physical = fixture.path().join("PhysicalMods");
    let replacement = fixture.path().join("ReplacementMods");
    let alias = fixture.path().join("ConfiguredMods");
    std::fs::create_dir(&physical).unwrap();
    std::fs::create_dir(&replacement).unwrap();
    let link = |target: &std::path::Path| {
        let output = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&alias)
            .arg(target)
            .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "owned junction fixture must create"
        );
    };
    link(&physical);
    crate::test_utils::insert_test_game(
        &pool,
        &crate::test_utils::TestGameFixture {
            id: "junction-create-game",
            name: "Game",
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: "/game",
            mods_path: Some(&alias.to_string_lossy()),
        },
    )
    .await
    .unwrap();
    let input = CreateObjectInput {
        game_id: "junction-create-game".to_string(),
        name: "Object".to_string(),
        folder_path: None,
        object_type: "Other".to_string(),
        sub_category: None,
        status: None,
        metadata: None,
        thumbnail: None,
        thumbnail_url: None,
        hash_db: None,
        custom_skins: None,
    };

    let prepared = prepare_object_create(&pool, &input)
        .await
        .expect("configured junction root remains supported");
    prepared.prepare().unwrap();
    prepared.promote().unwrap();
    let pins = prepared.pin_target().unwrap();
    assert!(physical.join("Object").is_dir());
    assert!(alias.join("Object").is_dir());
    super::super::mutate::create_object_cmd_inner_with_thumbnail(
        &pool,
        input.clone(),
        Some(super::super::mutate::PreparedObjectThumbnail {
            file_name: "preview_custom.png".to_string(),
            bytes: b"owned thumbnail fixture".to_vec(),
        }),
        Some(&prepared),
    )
    .await
    .unwrap();
    assert_eq!(
        std::fs::read(physical.join("Object/preview_custom.png")).unwrap(),
        b"owned thumbnail fixture"
    );
    std::fs::remove_file(physical.join("Object/preview_custom.png")).unwrap();
    drop(pins);
    prepared.rollback().unwrap();
    assert!(!physical.join("Object").exists());

    let prepared = prepare_object_create(&pool, &input).await.unwrap();
    std::fs::remove_dir(&alias).unwrap();
    link(&replacement);
    assert!(
        prepared.prepare().is_err(),
        "retargeted configured alias must revoke original ownership"
    );
    assert!(!physical.join("Object").exists());
    assert!(!replacement.join("Object").exists());
    assert_eq!(std::fs::read_dir(&physical).unwrap().count(), 0);
    assert_eq!(std::fs::read_dir(&replacement).unwrap().count(), 0);
    std::fs::remove_dir(&alias).unwrap();
    link(&physical);
    let prepared = prepare_object_create(&pool, &input).await.unwrap();
    prepared.prepare().unwrap();
    prepared.promote().unwrap();
    std::fs::remove_dir(&alias).unwrap();
    link(&replacement);
    assert!(
        super::super::mutate::create_object_cmd_inner_with_thumbnail(
            &pool,
            input,
            Some(super::super::mutate::PreparedObjectThumbnail {
                file_name: "preview_custom.png".to_string(),
                bytes: b"must not publish".to_vec(),
            }),
            Some(&prepared),
        )
        .await
        .is_err()
    );
    assert_eq!(
        std::fs::read_dir(physical.join("Object")).unwrap().count(),
        0
    );
    assert_eq!(std::fs::read_dir(&replacement).unwrap().count(), 0);
    std::fs::remove_dir(&alias).unwrap();
}

async fn reconcile_test_disk(pool: &sqlx::SqlitePool, mods_path: &std::path::Path) {
    crate::modules::reconciliation::api::disk_reconcile::reconcile::reconcile_disk_projection(
        crate::modules::reconciliation::api::disk_reconcile::reconcile::ReconcileDiskProjectionRequest {
            pool,
            game_id: "g1",
            mods_path,
            safe_mode_keywords: &[],
            reason: &crate::modules::reconciliation::api::disk_reconcile::types::DiskReconcileReason::InternalMutation,
            changed_paths: &[],
            force_full: true,
            watcher_events: None,
            path_hints: &[],
            trusted_mutation_scope: false,
            progress_reporter: None,
            precomputed_discovery: None,
        },
    )
    .await
    .expect("disk projection");
}

#[tokio::test]
async fn test_create_object_cmd_inner_success() {
    let pool = setup_test_db().await;
    let tmp = tempfile::TempDir::new().unwrap();
    let mods_path = tmp.path().join("Mods");
    std::fs::create_dir(&mods_path).unwrap();
    let mods_path_str = mods_path.to_string_lossy().to_string();

    // Insert a game
    crate::test_utils::insert_test_game(
        &pool,
        &crate::test_utils::TestGameFixture {
            id: "g1",
            name: "Genshin",
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: "/",
            mods_path: Some(&mods_path_str),
        },
    )
    .await
    .unwrap();

    let input = CreateObjectInput {
        status: None,
        game_id: "g1".to_string(),
        name: "My Object".to_string(),
        folder_path: Some("my_folder".to_string()),
        object_type: "Character".to_string(),
        sub_category: None,
        metadata: None,
        thumbnail: None,
        thumbnail_url: None,
        hash_db: None,
        custom_skins: None,
    };

    let id = create_object_cmd_inner(&pool, None, input)
        .await
        .expect("Creation failed");

    // Check if it exists in DB
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM objects WHERE id = ?")
        .bind(&id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 1);
    assert!(mods_path.join("my_folder").is_dir());
}

#[tokio::test]
async fn create_object_writes_normalized_clipboard_thumbnail() {
    use image::ImageFormat;
    use std::io::Cursor;

    let pool = setup_test_db().await;
    let tmp = tempfile::TempDir::new().unwrap();
    let mods_path = tmp.path().join("Mods");
    std::fs::create_dir(&mods_path).unwrap();
    let mods_path_str = mods_path.to_string_lossy().to_string();
    crate::test_utils::insert_test_game(
        &pool,
        &crate::test_utils::TestGameFixture {
            id: "g_thumb",
            name: "Genshin",
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: "/",
            mods_path: Some(&mods_path_str),
        },
    )
    .await
    .unwrap();

    let mut image_data = Vec::new();
    image::DynamicImage::new_rgba8(2, 2)
        .write_to(&mut Cursor::new(&mut image_data), ImageFormat::Png)
        .unwrap();
    let id = create_object_cmd_inner(
        &pool,
        None,
        CreateObjectInput {
            status: None,
            game_id: "g_thumb".to_string(),
            name: "Thumbnail Object".to_string(),
            folder_path: Some("thumbnail_object".to_string()),
            object_type: "Character".to_string(),
            sub_category: None,
            metadata: None,
            thumbnail: Some(CreateObjectThumbnail::Clipboard { image_data }),
            thumbnail_url: None,
            hash_db: None,
            custom_skins: None,
        },
    )
    .await
    .expect("object creation with clipboard thumbnail");

    let thumbnail = mods_path
        .join("thumbnail_object")
        .join("preview_custom.png");
    assert!(thumbnail.is_file());
    assert!(image::open(&thumbnail).is_ok());
    let stored_path: Option<String> =
        sqlx::query_scalar("SELECT thumbnail_path FROM objects WHERE id = ?")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(stored_path.as_deref(), thumbnail.to_str());
}

#[tokio::test]
async fn test_create_object_cmd_inner_conflict() {
    let pool = setup_test_db().await;
    let tmp = tempfile::TempDir::new().unwrap();
    let mods_path = tmp.path().join("Mods");
    std::fs::create_dir(&mods_path).unwrap();
    let mods_path_str = mods_path.to_string_lossy().to_string();

    crate::test_utils::insert_test_game(
        &pool,
        &crate::test_utils::TestGameFixture {
            id: "g1",
            name: "Genshin",
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: "/",
            mods_path: Some(&mods_path_str),
        },
    )
    .await
    .unwrap();

    let input1 = CreateObjectInput {
        status: None,
        game_id: "g1".to_string(),
        name: "Duplicate".to_string(),
        folder_path: None,
        object_type: "Weapon".to_string(),
        sub_category: None,
        metadata: None,
        thumbnail: None,
        thumbnail_url: None,
        hash_db: None,
        custom_skins: None,
    };

    // First creation should succeed
    create_object_cmd_inner(&pool, None, input1.clone())
        .await
        .unwrap();

    // Second creation should fail due to unique constraint
    let err = create_object_cmd_inner(&pool, None, input1)
        .await
        .unwrap_err()
        .to_string();
    assert!(err.to_string().contains("already exists"));
}

#[tokio::test]
async fn create_object_rejects_disabled_prefix_identity_collision() {
    let pool = setup_test_db().await;
    let tmp = tempfile::TempDir::new().unwrap();
    let mods_path = tmp.path().join("Mods");
    std::fs::create_dir(&mods_path).unwrap();
    std::fs::create_dir(mods_path.join("DISABLED Alice")).unwrap();
    let mods_path_str = mods_path.to_string_lossy().to_string();

    crate::test_utils::insert_test_game(
        &pool,
        &crate::test_utils::TestGameFixture {
            id: "g1",
            name: "Genshin",
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: "/",
            mods_path: Some(&mods_path_str),
        },
    )
    .await
    .unwrap();

    let result = create_object_cmd_inner(
        &pool,
        None,
        CreateObjectInput {
            status: None,
            game_id: "g1".to_string(),
            name: "Alice".to_string(),
            folder_path: Some("Alice".to_string()),
            object_type: "Character".to_string(),
            sub_category: None,
            metadata: None,
            thumbnail: None,
            thumbnail_url: None,
            hash_db: None,
            custom_skins: None,
        },
    )
    .await;

    assert!(result.is_err());
    assert!(!mods_path.join("Alice").exists());
}

#[tokio::test]
async fn create_nested_object_rejects_conflicting_parent_identity() {
    let pool = setup_test_db().await;
    let tmp = tempfile::TempDir::new().unwrap();
    let mods_path = tmp.path().join("Mods");
    std::fs::create_dir_all(mods_path.join("DISABLED Alice")).unwrap();
    let mods_path_str = mods_path.to_string_lossy().to_string();
    crate::test_utils::insert_test_game(
        &pool,
        &crate::test_utils::TestGameFixture {
            id: "g1",
            name: "Genshin",
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: "/",
            mods_path: Some(&mods_path_str),
        },
    )
    .await
    .unwrap();

    let result = create_object_cmd_inner(
        &pool,
        None,
        CreateObjectInput {
            status: None,
            game_id: "g1".to_string(),
            name: "Alice Variant".to_string(),
            folder_path: Some("Alice/Variants".to_string()),
            object_type: "Character".to_string(),
            sub_category: None,
            metadata: None,
            thumbnail: None,
            thumbnail_url: None,
            hash_db: None,
            custom_skins: None,
        },
    )
    .await;

    assert!(result.is_err());
    assert!(!mods_path.join("Alice").exists());
}

#[tokio::test]
async fn test_create_object_cmd_inner_does_not_leave_db_row_when_folder_creation_fails() {
    let pool = setup_test_db().await;
    let tmp = tempfile::TempDir::new().unwrap();
    let mods_path_file = tmp.path().join("ModsAsFile");
    std::fs::write(&mods_path_file, "not a directory").unwrap();
    let mods_path_str = mods_path_file.to_string_lossy().to_string();

    crate::test_utils::insert_test_game(
        &pool,
        &crate::test_utils::TestGameFixture {
            id: "g_fs_fail",
            name: "Genshin",
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: "/",
            mods_path: Some(&mods_path_str),
        },
    )
    .await
    .unwrap();

    let input = CreateObjectInput {
        status: None,
        game_id: "g_fs_fail".to_string(),
        name: "Broken Object".to_string(),
        folder_path: Some("broken_folder".to_string()),
        object_type: "Character".to_string(),
        sub_category: None,
        metadata: None,
        thumbnail: None,
        thumbnail_url: None,
        hash_db: None,
        custom_skins: None,
    };

    let err = create_object_cmd_inner(&pool, None, input)
        .await
        .unwrap_err()
        .to_string();
    assert!(err.to_string().contains("Failed to create object folder"));

    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM objects WHERE game_id = ?")
        .bind("g_fs_fail")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
async fn test_toggle_pin_object() {
    let pool = setup_test_db().await;

    crate::test_utils::insert_test_game(
        &pool,
        &crate::test_utils::TestGameFixture {
            id: "g1",
            name: "Genshin",
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: "/",
            mods_path: Some("/Mods"),
        },
    )
    .await
    .unwrap();

    crate::test_utils::insert_test_object(
        &pool,
        &crate::test_utils::TestObjectFixture {
            id: "o1",
            game_id: "g1",
            name: "Obj1",
            folder_path: "path",
            object_type: "Char",
        },
    )
    .await
    .unwrap();

    toggle_pin_object(&pool, "o1", true).await.unwrap();

    let is_pinned: i32 = sqlx::query_scalar("SELECT is_pinned FROM objects WHERE id = 'o1'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(is_pinned, 1);

    toggle_pin_object(&pool, "o1", false).await.unwrap();

    let is_pinned: i32 = sqlx::query_scalar("SELECT is_pinned FROM objects WHERE id = 'o1'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(is_pinned, 0);
}

#[tokio::test]
async fn test_update_object() {
    let pool = setup_test_db().await;

    crate::test_utils::insert_test_game(
        &pool,
        &crate::test_utils::TestGameFixture {
            id: "g1",
            name: "Genshin",
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: "/",
            mods_path: Some("/Mods"),
        },
    )
    .await
    .unwrap();

    crate::test_utils::insert_test_object(
        &pool,
        &crate::test_utils::TestObjectFixture {
            id: "o1",
            game_id: "g1",
            name: "Obj1",
            folder_path: "path",
            object_type: "Char",
        },
    )
    .await
    .unwrap();

    let updates = UpdateObjectInput {
        name: Some("RenamedObj".to_string()),
        object_type: None,
        randomizer_mode: Some(crate::modules::catalog::domain::objects::RandomizerMode::Additive),
        sub_category: None,
        metadata: None,
        thumbnail_path: None,
        is_auto_sync: None,
        is_pinned: None,
        tags: None,
        hash_db: None,
        custom_skins: None,
    };

    update_object(&pool, "o1", &updates).await.unwrap();

    let name: String = sqlx::query_scalar("SELECT name FROM objects WHERE id = 'o1'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(name, "RenamedObj");
    let mode: Option<String> =
        sqlx::query_scalar("SELECT randomizer_mode FROM objects WHERE id = 'o1'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(mode.as_deref(), Some("additive"));

    update_object(
        &pool,
        "o1",
        &UpdateObjectInput {
            name: None,
            object_type: None,
            randomizer_mode: Some(
                crate::modules::catalog::domain::objects::RandomizerMode::Default,
            ),
            sub_category: None,
            metadata: None,
            thumbnail_path: None,
            is_auto_sync: None,
            is_pinned: None,
            tags: None,
            hash_db: None,
            custom_skins: None,
        },
    )
    .await
    .unwrap();
    let cleared: Option<String> =
        sqlx::query_scalar("SELECT randomizer_mode FROM objects WHERE id = 'o1'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(cleared.is_none());
}

#[tokio::test]
async fn test_delete_object_empty() {
    let pool = setup_test_db().await;
    let tmp = tempfile::TempDir::new().unwrap();
    let mods_path = tmp.path().join("Mods");
    std::fs::create_dir(&mods_path).unwrap();
    let mods_path_string = mods_path.to_string_lossy().to_string();

    crate::test_utils::insert_test_game(
        &pool,
        &crate::test_utils::TestGameFixture {
            id: "g1",
            name: "Genshin",
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: "/",
            mods_path: Some(&mods_path_string),
        },
    )
    .await
    .unwrap();

    crate::test_utils::insert_test_object(
        &pool,
        &crate::test_utils::TestObjectFixture {
            id: "o1",
            game_id: "g1",
            name: "Obj1",
            folder_path: "path",
            object_type: "Char",
        },
    )
    .await
    .unwrap();

    assert!(prepare_object_delete(&pool, "o1", false)
        .await
        .unwrap()
        .is_none());
    reconcile_test_disk(&pool, &mods_path).await;

    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM objects WHERE id = 'o1'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
async fn test_delete_object_cascade_mods() {
    let pool = setup_test_db().await;
    let tmp = tempfile::TempDir::new().unwrap();
    let mods_path = tmp.path().join("Mods");
    std::fs::create_dir(&mods_path).unwrap();
    let mods_path_string = mods_path.to_string_lossy().to_string();

    crate::test_utils::insert_test_game(
        &pool,
        &crate::test_utils::TestGameFixture {
            id: "g1",
            name: "Genshin",
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: "/",
            mods_path: Some(&mods_path_string),
        },
    )
    .await
    .unwrap();

    crate::test_utils::insert_test_object(
        &pool,
        &crate::test_utils::TestObjectFixture {
            id: "o1",
            game_id: "g1",
            name: "Obj1",
            folder_path: "path",
            object_type: "Char",
        },
    )
    .await
    .unwrap();

    crate::test_utils::insert_test_mod(
        &pool,
        &crate::test_utils::TestModFixture {
            id: "m1",
            game_id: "g1",
            object_id: Some("o1"),
            actual_name: "Mod1",
            folder_path: "p1",
            status: crate::modules::games::api::domain::models::ItemStatus::Enabled,
            is_safe: true,
            object_type: Some("Char"),
            mods_path: Some(&mods_path_string),
        },
    )
    .await
    .unwrap();

    crate::test_utils::insert_test_mod(
        &pool,
        &crate::test_utils::TestModFixture {
            id: "m2",
            game_id: "g1",
            object_id: Some("o1"),
            actual_name: "Mod2",
            folder_path: "p2",
            status: crate::modules::games::api::domain::models::ItemStatus::Enabled,
            is_safe: true,
            object_type: Some("Char"),
            mods_path: Some(&mods_path_string),
        },
    )
    .await
    .unwrap();

    // Deletion should cascade — remove mods + object
    assert!(matches!(
        prepare_object_delete(&pool, "o1", false).await,
        Err(crate::shared::errors::AppError::ObjectHasMods(2))
    ));
    assert!(prepare_object_delete(&pool, "o1", true)
        .await
        .unwrap()
        .is_none());
    reconcile_test_disk(&pool, &mods_path).await;

    let obj_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM objects WHERE id = 'o1'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(obj_count, 0, "Object should be deleted");

    let mod_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM mods WHERE object_id = 'o1'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(mod_count, 0, "Child mods should be cascade-deleted");
}

#[tokio::test]
async fn object_thumbnail_security_and_rollback_invariants() {
    use image::ImageFormat;
    use std::io::Cursor;

    let pool = setup_test_db().await;
    let tmp = tempfile::TempDir::new().unwrap();
    let mods_path = tmp.path().join("Mods");
    let asset_pack = tmp.path().join("asset-pack");
    std::fs::create_dir_all(&mods_path).unwrap();
    std::fs::create_dir_all(&asset_pack).unwrap();
    let mods_path_str = mods_path.to_string_lossy().to_string();

    crate::test_utils::insert_test_game(
        &pool,
        &crate::test_utils::TestGameFixture {
            id: "g_sec",
            name: "Genshin",
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: "/",
            mods_path: Some(&mods_path_str),
        },
    )
    .await
    .unwrap();

    // 1. CreateObjectThumbnail::File rejects UNC paths and oversized files.
    let unc_err = create_object_cmd_inner(
        &pool,
        None,
        CreateObjectInput {
            status: None,
            game_id: "g_sec".to_string(),
            name: "UncObject".to_string(),
            folder_path: Some("unc_object".to_string()),
            object_type: "Character".to_string(),
            sub_category: None,
            metadata: None,
            thumbnail: Some(CreateObjectThumbnail::File {
                source_path: r"\\127.0.0.1\share\thumb.png".to_string(),
            }),
            thumbnail_url: None,
            hash_db: None,
            custom_skins: None,
        },
    )
    .await
    .expect_err("UNC source_path must be rejected");
    assert!(unc_err.to_string().contains("Network and device paths"));

    // 2. prepare_object_thumbnail rejects `..` escape outside asset-pack and accepts normalized asset-pack PNG.
    let outside = tmp.path().join("secret.png");
    let mut png_bytes = Vec::new();
    image::DynamicImage::new_rgba8(2, 2)
        .write_to(&mut Cursor::new(&mut png_bytes), ImageFormat::Png)
        .unwrap();
    std::fs::write(&outside, &png_bytes).unwrap();
    let escaped = asset_pack.join("..").join("secret.png");
    let escaped_result = prepare_object_thumbnail(
        &CreateObjectInput {
            status: None,
            game_id: "g_sec".to_string(),
            name: "Escaped".to_string(),
            folder_path: None,
            object_type: "Character".to_string(),
            sub_category: None,
            metadata: None,
            thumbnail: None,
            thumbnail_url: Some(escaped.to_string_lossy().to_string()),
            hash_db: None,
            custom_skins: None,
        },
        Some(&asset_pack),
    )
    .await
    .unwrap();
    assert!(escaped_result.is_none());

    let inside = asset_pack.join("char.webp");
    image::DynamicImage::new_rgba8(2, 2)
        .write_to(&mut Cursor::new(&mut png_bytes), ImageFormat::WebP)
        .unwrap();
    let inside_result = prepare_object_thumbnail(
        &CreateObjectInput {
            status: None,
            game_id: "g_sec".to_string(),
            name: "ValidPack".to_string(),
            folder_path: Some("valid_pack".to_string()),
            object_type: "Character".to_string(),
            sub_category: None,
            metadata: None,
            thumbnail: Some(CreateObjectThumbnail::Clipboard {
                image_data: png_bytes.clone(),
            }),
            thumbnail_url: None,
            hash_db: None,
            custom_skins: None,
        },
        Some(&asset_pack),
    )
    .await
    .unwrap()
    .expect("prepared thumbnail");
    std::fs::write(&inside, &inside_result.bytes).unwrap();
    let pack_prepared = prepare_object_thumbnail(
        &CreateObjectInput {
            status: None,
            game_id: "g_sec".to_string(),
            name: "FromPack".to_string(),
            folder_path: None,
            object_type: "Character".to_string(),
            sub_category: None,
            metadata: None,
            thumbnail: None,
            thumbnail_url: Some(inside.to_string_lossy().to_string()),
            hash_db: None,
            custom_skins: None,
        },
        Some(&asset_pack),
    )
    .await
    .unwrap()
    .expect("asset pack thumbnail normalized");
    assert_eq!(pack_prepared.file_name, "preview.png");

    // 3. rollback_created_object_record removes owned thumbnail and DB row before PreparedFolderCreate::rollback.
    let outcome = create_object_cmd_inner_with_outcome(
        &pool,
        CreateObjectInput {
            status: None,
            game_id: "g_sec".to_string(),
            name: "RollbackObj".to_string(),
            folder_path: Some("rollback_obj".to_string()),
            object_type: "Character".to_string(),
            sub_category: None,
            metadata: None,
            thumbnail: Some(CreateObjectThumbnail::Clipboard {
                image_data: png_bytes,
            }),
            thumbnail_url: None,
            hash_db: None,
            custom_skins: None,
        },
        Some(pack_prepared),
        None,
    )
    .await
    .unwrap();
    assert!(mods_path.join("rollback_obj").join("preview.png").is_file());
    rollback_created_object_record(&pool, &outcome)
        .await
        .unwrap();
    assert!(!mods_path.join("rollback_obj").join("preview.png").exists());
    let obj_exists: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM objects WHERE id = ?")
        .bind(&outcome.id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(obj_exists, 0);

    // 4. update_object validates thumbnail_path and clears thumbnail_source.
    crate::test_utils::insert_test_object(
        &pool,
        &crate::test_utils::TestObjectFixture {
            id: "obj_upd",
            game_id: "g_sec",
            name: "ObjUpd",
            folder_path: "obj_upd",
            object_type: "Character",
        },
    )
    .await
    .unwrap();
    sqlx::query("UPDATE objects SET thumbnail_source = 'asset_pack' WHERE id = 'obj_upd'")
        .execute(&pool)
        .await
        .unwrap();
    let bad_upd = update_object(
        &pool,
        "obj_upd",
        &UpdateObjectInput {
            thumbnail_path: Some(r"\\127.0.0.1\share\x.png".to_string()),
            ..Default::default()
        },
    )
    .await;
    assert!(bad_upd.is_err());

    update_object(
        &pool,
        "obj_upd",
        &UpdateObjectInput {
            thumbnail_path: Some("https://example.com/thumb.png".to_string()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let cleared_source: Option<String> =
        sqlx::query_scalar("SELECT thumbnail_source FROM objects WHERE id = 'obj_upd'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(cleared_source.is_none());
}
