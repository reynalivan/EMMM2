use sqlx::sqlite::SqlitePoolOptions;
use sqlx::{Pool, Sqlite};
use std::sync::Once;

use crate::modules::collections::domain::collection::ProjectedCollectionState;
use crate::modules::games::adapters::sqlite::game::{upsert_game, GameRow};
use crate::shared::path_key::{canonical_name_key, folder_path_key};

static INIT: Once = Once::new();

pub struct TestContext {
    pub pool: Pool<Sqlite>,
}

impl TestContext {
    pub async fn mod_count(&self, game_id: &str) -> Result<i64, sqlx::Error> {
        sqlx::query_scalar("SELECT COUNT(*) FROM mods WHERE game_id = ?")
            .bind(game_id)
            .fetch_one(&self.pool)
            .await
    }
}

pub struct TestGameFixture<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub game_type: crate::modules::games::domain::models::GameType,
    pub path: &'a str,
    pub mods_path: Option<&'a str>,
}

pub struct TestObjectFixture<'a> {
    pub id: &'a str,
    pub game_id: &'a str,
    pub name: &'a str,
    pub folder_path: &'a str,
    pub object_type: &'a str,
}

pub struct TestModFixture<'a> {
    pub id: &'a str,
    pub game_id: &'a str,
    pub object_id: Option<&'a str>,
    pub actual_name: &'a str,
    pub folder_path: &'a str,
    pub status: crate::modules::games::domain::models::ItemStatus,
    pub is_safe: bool,
    pub object_type: Option<&'a str>,
    pub mods_path: Option<&'a str>,
}

pub struct TestCollectionFixture<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub game_id: &'a str,
    pub is_safe: bool,
}

pub struct TestCollectionObjectStateFixture<'a> {
    pub collection_id: &'a str,
    pub object_id: &'a str,
    pub is_enabled: bool,
}

pub async fn init_test_db() -> TestContext {
    INIT.call_once(|| {
        // Initialize logger only once
        let _ = env_logger::builder().is_test(true).try_init();
    });

    // Create an in-memory database for each test
    // Shared cache allows multiple connections to the same in-memory DB
    let pool = SqlitePoolOptions::new()
        .max_connections(1) // Single connection to avoid locking issues in tests
        .connect("sqlite::memory:")
        .await
        .expect("Failed to create in-memory database");

    // The build script tracks the migration directory for this embedded migrator.
    let m = sqlx::migrate!("./migrations");
    m.run(&pool).await.expect("Failed to run migrations");
    crate::modules::system::adapters::sqlite::utils::unicode_keys::ensure_unicode_keys(&pool)
        .await
        .expect("Failed to backfill unicode keys");

    TestContext { pool }
}

pub async fn insert_test_game(
    pool: &Pool<Sqlite>,
    fixture: &TestGameFixture<'_>,
) -> Result<(), sqlx::Error> {
    let game = GameRow {
        id: fixture.id.to_string(),
        name: fixture.name.to_string(),
        game_type: fixture.game_type,
        path: fixture.path.to_string(),
        mods_path: fixture.mods_path.map(ToString::to_string),
        ready_to_move_path: None,
        game_exe: None,
        launcher_path: None,
        loader_exe: None,
        launch_mode: "standalone".to_string(),
        xxmi_launcher_exe: None,
        launch_args: None,
        pre_launch_json: None,
        standalone_launch_target: "direct_exe".to_string(),
        official_launcher_exe: None,
    };

    upsert_game(pool, &game).await
}

pub async fn insert_test_object(
    pool: &Pool<Sqlite>,
    fixture: &TestObjectFixture<'_>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO objects (id, game_id, name, name_key, folder_path, folder_path_key, object_type, tags, metadata)
         VALUES (?, ?, ?, ?, ?, ?, ?, '[]', '{}')",
    )
    .bind(fixture.id)
    .bind(fixture.game_id)
    .bind(fixture.name)
    .bind(canonical_name_key(fixture.name))
    .bind(fixture.folder_path)
    .bind(folder_path_key(fixture.folder_path, None))
    .bind(fixture.object_type)
    .execute(pool)
    .await?;

    Ok(())
}

pub async fn insert_test_mod(
    pool: &Pool<Sqlite>,
    fixture: &TestModFixture<'_>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO mods (id, game_id, object_id, actual_name, folder_path, folder_path_key, status, object_type, is_favorite, is_safe, safety_source, size_bytes)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 'unknown', 0)",
    )
    .bind(fixture.id)
    .bind(fixture.game_id)
    .bind(fixture.object_id)
    .bind(fixture.actual_name)
    .bind(fixture.folder_path)
    .bind(folder_path_key(fixture.folder_path, fixture.mods_path))
    .bind(fixture.status as i64)
    .bind(fixture.object_type.unwrap_or("Other"))
    .bind(0) // is_favorite
    .bind(fixture.is_safe)
    .execute(pool)
    .await?;

    Ok(())
}

pub async fn set_test_collection_snapshot(
    pool: &Pool<Sqlite>,
    collection_id: &str,
    state: &ProjectedCollectionState,
) -> Result<(), sqlx::Error> {
    let snapshot_json =
        crate::modules::workspace::application::projected_state::serialize_snapshot_json(state)
            .unwrap_or_default();
    let signature =
        crate::modules::workspace::application::projected_state::signature_for_projected_state(
            state,
        );
    let active_root_count = state.summary.active_root_count as i32;

    sqlx::query(
        "UPDATE collections SET snapshot_json = ?, signature = ?, display_mod_count = ?, updated_at = CURRENT_TIMESTAMP WHERE id = ?",
    )
    .bind(snapshot_json)
    .bind(signature)
    .bind(active_root_count)
    .bind(collection_id)
    .execute(pool)
    .await?;

    Ok(())
}

pub async fn update_test_mod_path_and_status(
    pool: &Pool<Sqlite>,
    mod_id: &str,
    folder_path: &str,
    mods_path: Option<&str>,
    status: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE mods SET folder_path = ?, folder_path_key = ?, status = ? WHERE id = ?")
        .bind(folder_path)
        .bind(folder_path_key(folder_path, mods_path))
        .bind(
            status
                .parse::<crate::modules::games::domain::models::ItemStatus>()
                .unwrap() as i64,
        )
        .bind(mod_id)
        .execute(pool)
        .await?;

    Ok(())
}

pub async fn insert_test_collection(
    pool: &Pool<Sqlite>,
    fixture: &TestCollectionFixture<'_>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO collections (id, name, name_key, game_id, is_safe)
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(fixture.id)
    .bind(fixture.name)
    .bind(canonical_name_key(fixture.name))
    .bind(fixture.game_id)
    .bind(fixture.is_safe)
    .execute(pool)
    .await?;

    Ok(())
}

pub async fn insert_test_collection_object_state(
    pool: &Pool<Sqlite>,
    fixture: &TestCollectionObjectStateFixture<'_>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO collection_objects (collection_id, object_id, is_enabled)
         VALUES (?, ?, ?)",
    )
    .bind(fixture.collection_id)
    .bind(fixture.object_id)
    .bind(fixture.is_enabled)
    .execute(pool)
    .await?;

    Ok(())
}
