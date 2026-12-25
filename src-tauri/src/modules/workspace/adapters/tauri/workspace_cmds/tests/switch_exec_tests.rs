use super::*;

#[tokio::test]
async fn safe_mode_blocks_enabling_unsafe_mod_even_when_direct_prefix_fast_path_applies() {
    let context = crate::test_utils::init_test_db().await;
    let pool = &context.pool;
    let game_id = "g-safe";
    let mods_root = std::path::Path::new("E:/Mods");
    sqlx::query(
        "INSERT INTO games (id, name, game_type, path, mods_path) VALUES (?, 'Game', 1, 'E:/Game', ?)",
    )
    .bind(game_id)
    .bind(mods_root.to_string_lossy().as_ref())
    .execute(pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO objects (id, game_id, name, folder_path, object_type) VALUES ('obj-1', ?, 'Char', 'Char', 'Character')")
        .bind(game_id)
        .execute(pool)
        .await
        .unwrap();
    let old_path = mods_root.join("Char/DISABLED UnsafeMod");
    let new_path = mods_root.join("Char/UnsafeMod");
    let key =
        crate::shared::path_key::folder_path_key(&old_path.to_string_lossy(), Some("E:/Mods"));
    sqlx::query(
        "INSERT INTO mods (id, game_id, object_id, actual_name, folder_path, folder_path_key, status, is_safe) VALUES ('mod-1', ?, 'obj-1', 'UnsafeMod', 'Char/DISABLED UnsafeMod', ?, 0, 0)",
    )
    .bind(game_id)
    .bind(&key)
    .execute(pool)
    .await
    .unwrap();

    let mut settings = crate::modules::settings::api::config::AppSettings::default();
    settings
        .safety
        .runtime_safe_mode_by_game
        .insert(game_id.to_string(), true);

    let renames = vec![
        crate::modules::workspace::application::workspace::switch::WorkspaceMutationRename {
            sequence: 0,
            old_path,
            new_path,
            identity_path: std::path::PathBuf::new(),
            expected_identity: None,
        },
    ];

    let err = enforce_safe_mode_for_switch(pool, &settings, game_id, mods_root, &renames)
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::Validation(_)));
}

#[tokio::test]
async fn safe_mode_blocks_enabling_object_root_with_active_unsafe_descendant_only() {
    let context = crate::test_utils::init_test_db().await;
    let pool = &context.pool;
    let game_id = "g-safe-sub";
    let mods_root = std::path::Path::new("E:/Mods");
    sqlx::query(
        "INSERT INTO games (id, name, game_type, path, mods_path) VALUES (?, 'Game', 1, 'E:/Game', ?)",
    )
    .bind(game_id)
    .bind(mods_root.to_string_lossy().as_ref())
    .execute(pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO objects (id, game_id, name, folder_path, object_type) VALUES ('obj-1', ?, 'Alice', 'DISABLED Alice', 'Character')")
        .bind(game_id)
        .execute(pool)
        .await
        .unwrap();

    let child_disabled_key = crate::shared::path_key::folder_path_key(
        &mods_root
            .join("DISABLED Alice/DISABLED nsfw")
            .to_string_lossy(),
        Some("E:/Mods"),
    );
    sqlx::query(
        "INSERT INTO mods (id, game_id, object_id, actual_name, folder_path, folder_path_key, status, is_safe) VALUES ('mod-disabled', ?, 'obj-1', 'nsfw', 'DISABLED Alice/DISABLED nsfw', ?, 0, 0)",
    )
    .bind(game_id)
    .bind(&child_disabled_key)
    .execute(pool)
    .await
    .unwrap();

    let mut settings = crate::modules::settings::api::config::AppSettings::default();
    settings
        .safety
        .runtime_safe_mode_by_game
        .insert(game_id.to_string(), true);

    let renames = vec![
        crate::modules::workspace::application::workspace::switch::WorkspaceMutationRename {
            sequence: 0,
            old_path: mods_root.join("DISABLED Alice"),
            new_path: mods_root.join("Alice"),
            identity_path: std::path::PathBuf::new(),
            expected_identity: None,
        },
    ];

    // Child is itself DISABLED -> stays inactive when parent is enabled -> allowed
    enforce_safe_mode_for_switch(pool, &settings, game_id, mods_root, &renames)
        .await
        .expect("disabled unsafe child must remain allowed");

    // Now add an active-named unsafe child under DISABLED Alice -> must be blocked
    let child_active_key = crate::shared::path_key::folder_path_key(
        &mods_root
            .join("DISABLED Alice/nsfw_active")
            .to_string_lossy(),
        Some("E:/Mods"),
    );
    sqlx::query(
        "INSERT INTO mods (id, game_id, object_id, actual_name, folder_path, folder_path_key, status, is_safe) VALUES ('mod-active', ?, 'obj-1', 'nsfw_active', 'DISABLED Alice/nsfw_active', ?, 1, 0)",
    )
    .bind(game_id)
    .bind(&child_active_key)
    .execute(pool)
    .await
    .unwrap();

    let err = enforce_safe_mode_for_switch(pool, &settings, game_id, mods_root, &renames)
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::Validation(_)));
}
