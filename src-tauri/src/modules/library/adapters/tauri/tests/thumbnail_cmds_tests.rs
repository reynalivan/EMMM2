use crate::modules::games::api::domain::models::{GameType, LaunchMode};
use crate::modules::settings::api::config::{ConfigService, GameConfig};
use crate::platform::fs::guard::{validate_mod_target_path, validate_path};
use crate::platform::images::thumbnail_cache::ThumbnailCache;
use std::fs;
use tempfile::TempDir;

async fn setup_config_with_game(root: &std::path::Path) -> ConfigService {
    let pool = crate::test_utils::init_test_db().await.pool;
    let config = ConfigService::new_for_test_async(pool).await;
    let mut settings = config.get_settings();
    settings.games.push(GameConfig {
        id: "game-thumb".to_string(),
        name: "Test Game".to_string(),
        game_type: GameType::Gimi,
        instance_path: root.parent().unwrap_or(root).to_path_buf(),
        mod_path: root.to_path_buf(),
        ready_to_move_path: None,
        launch_mode: LaunchMode::Standalone,
        game_exe: Some(root.join("game.exe")),
        loader_exe: None,
        xxmi_launcher_exe: None,
        launch_args: None,
        warnings: Vec::new(),
        pre_launch: None,
        standalone_launch_target: Default::default(),
        official_launcher_exe: None,
    });
    config.save_settings(settings).unwrap();
    config
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn get_mod_thumbnail_resolves_cached_webp_within_game_root() {
    let tmp = TempDir::new().unwrap();
    let app_data = tmp.path().join("app_data");
    ThumbnailCache::init(&app_data);
    let mods_root = tmp.path().join("Mods");
    let mod_dir = mods_root.join("Raiden");
    fs::create_dir_all(&mod_dir).unwrap();

    let mut encoded = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgba8(8, 8)
        .write_to(&mut encoded, image::ImageFormat::Png)
        .unwrap();
    fs::write(mod_dir.join("preview.png"), encoded.into_inner()).unwrap();

    let config = setup_config_with_game(&mods_root).await;
    let validated = validate_path(&config, "game-thumb", &mod_dir.to_string_lossy()).unwrap();
    let resolved = ThumbnailCache::resolve(&validated.to_string_lossy())
        .await
        .expect("resolve thumbnail")
        .expect("webp thumbnail generated");

    assert!(resolved.ends_with(".webp"));
    assert!(std::path::Path::new(&resolved).is_file());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn delete_mod_thumbnail_rejects_mods_root_and_hides_mod_preview() {
    let tmp = TempDir::new().unwrap();
    let mods_root = tmp.path().join("Mods");
    let mod_dir = mods_root.join("Ayaka");
    fs::create_dir_all(&mod_dir).unwrap();
    fs::write(mod_dir.join("preview.png"), b"png").unwrap();

    let config = setup_config_with_game(&mods_root).await;
    assert!(
        validate_mod_target_path(&config, "game-thumb", &mods_root.to_string_lossy()).is_err(),
        "mutating thumbnail commands must never target the configured Mods root"
    );

    let validated =
        validate_mod_target_path(&config, "game-thumb", &mod_dir.to_string_lossy()).unwrap();
    let found =
        crate::modules::workspace::api::scanner::core::thumbnail::find_thumbnail(&validated)
            .expect("preview image discovered");
    crate::modules::library::application::mods::preview_image::remove_preview_image(
        &validated, &found,
    )
    .unwrap();
    assert!(
        crate::modules::workspace::api::scanner::core::thumbnail::find_thumbnail(&validated)
            .is_none()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn get_mod_thumbnail_falls_back_to_object_or_ini_hash_without_writing_to_mod_folder() {
    let tmp = TempDir::new().unwrap();
    let app_data = tmp.path().join("app_data");
    ThumbnailCache::init(&app_data);
    let mods_root = tmp.path().join("Mods");
    let mod_dir = mods_root.join("Amber").join("NoPreviewSkin");
    fs::create_dir_all(&mod_dir).unwrap();
    fs::write(
        mod_dir.join("amber.ini"),
        "[TextureOverrideBody]\nhash = deadbeef\n",
    )
    .unwrap();

    let catalog_portrait = tmp.path().join("pack").join("amber_portrait.png");
    fs::create_dir_all(catalog_portrait.parent().unwrap()).unwrap();
    let mut encoded = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgba8(8, 8)
        .write_to(&mut encoded, image::ImageFormat::Png)
        .unwrap();
    fs::write(&catalog_portrait, encoded.into_inner()).unwrap();

    let db_json = serde_json::json!({
        "entries": [
            {
                "name": "Amber",
                "object_type": "Character",
                "thumbnail_path": catalog_portrait.to_string_lossy(),
                "hash_db": { "Default": ["deadbeef"] }
            }
        ]
    })
    .to_string();
    let master_db =
        crate::modules::matching::api::deep_matcher::MasterDb::from_json(&db_json).unwrap();

    let hash_resolved = super::match_ini_hash_portrait(&mod_dir, &master_db)
        .expect("ini hash resolves catalog portrait");
    assert_eq!(hash_resolved, catalog_portrait.to_string_lossy());
    assert!(!mod_dir.join("preview.png").exists());
    assert!(!mod_dir.join("preview_custom.png").exists());

    // Now populate an explicit local preview and verify local file takes priority via ThumbnailCache
    let pool = crate::test_utils::init_test_db().await.pool;
    let config = ConfigService::new_for_test_async(pool.clone()).await;
    let mut settings = config.get_settings();
    settings.games.push(GameConfig {
        id: "game-thumb".to_string(),
        name: "Test Game".to_string(),
        game_type: GameType::Gimi,
        instance_path: tmp.path().to_path_buf(),
        mod_path: mods_root.clone(),
        ready_to_move_path: None,
        launch_mode: LaunchMode::Standalone,
        game_exe: Some(tmp.path().join("game.exe")),
        loader_exe: None,
        xxmi_launcher_exe: None,
        launch_args: None,
        warnings: Vec::new(),
        pre_launch: None,
        standalone_launch_target: Default::default(),
        official_launcher_exe: None,
    });
    config.save_settings(settings).unwrap();

    crate::test_utils::insert_test_game(
        &pool,
        &crate::test_utils::TestGameFixture {
            id: "game-thumb",
            name: "Test Game",
            game_type: GameType::Gimi,
            path: &tmp.path().to_string_lossy(),
            mods_path: Some(&mods_root.to_string_lossy()),
        },
    )
    .await
    .unwrap();
    let mods_root_str = mods_root.to_string_lossy().into_owned();
    let object_key = crate::shared::path_key::folder_path_key("Amber", Some(&mods_root_str));
    let mod_key =
        crate::shared::path_key::folder_path_key("Amber/NoPreviewSkin", Some(&mods_root_str));
    sqlx::query(
        "INSERT INTO objects (id, game_id, name, folder_path, folder_path_key, object_type, thumbnail_path) VALUES ('obj-amber', 'game-thumb', 'Amber', 'Amber', ?, 'Character', ?)",
    )
    .bind(&object_key)
    .bind(catalog_portrait.to_string_lossy().as_ref())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO mods (id, game_id, object_id, actual_name, folder_path, folder_path_key, status) VALUES ('m-1', 'game-thumb', 'obj-amber', 'NoPreviewSkin', 'Amber/NoPreviewSkin', ?, 1)",
    )
    .bind(&mod_key)
    .execute(&pool)
    .await
    .unwrap();

    let db_fallback = super::resolve_thumbnail_with_catalog_fallback(
        None,
        &pool,
        &config,
        "game-thumb",
        &mod_dir,
    )
    .await
    .unwrap()
    .expect("object portrait fallback returned");
    assert_eq!(db_fallback, catalog_portrait.to_string_lossy());

    fs::copy(&catalog_portrait, mod_dir.join("preview.png")).unwrap();
    ThumbnailCache::invalidate_folder(&mod_dir.to_string_lossy());
    let local_override = super::resolve_thumbnail_with_catalog_fallback(
        None,
        &pool,
        &config,
        "game-thumb",
        &mod_dir,
    )
    .await
    .unwrap()
    .expect("local preview overrides catalog fallback");
    assert!(local_override.ends_with(".webp"));
}
