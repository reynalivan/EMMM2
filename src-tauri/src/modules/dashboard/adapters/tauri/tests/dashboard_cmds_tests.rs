use crate::modules::dashboard::application::dashboard;
use crate::modules::games::api::sqlite::game::{upsert_game, GameRow};
use crate::test_utils;

#[tokio::test]
async fn test_dashboard_cmds_delegation() {
    let test_db = test_utils::init_test_db().await;
    let pool = &test_db.pool;

    // Simulate what the command does
    let payload = dashboard::get_dashboard_payload(pool, None).await.unwrap();

    // Asserts
    assert_eq!(payload.stats.total_games, 0);
    assert_eq!(payload.stats.total_mods, 0);

    // Add a game
    upsert_game(
        pool,
        &GameRow {
            id: "fake_game".into(),
            name: "Fake".into(),
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: "C:\\Fake".into(),
            mods_path: Some("C:\\Mods".into()),
            ready_to_move_path: None,
            game_exe: None,
            launcher_path: None,
            loader_exe: None,
            launch_mode: "standalone".into(),
            xxmi_launcher_exe: None,
            launch_args: None,
            pre_launch_json: None,
            standalone_launch_target: "direct_exe".to_string(),
            official_launcher_exe: None,
        },
    )
    .await
    .unwrap();

    let payload2 = dashboard::get_dashboard_payload(pool, None).await.unwrap();
    assert_eq!(payload2.stats.total_games, 1);
}

#[tokio::test]
async fn test_active_keybindings_delegation() {
    let test_db = test_utils::init_test_db().await;
    let pool = &test_db.pool;

    upsert_game(
        pool,
        &GameRow {
            id: "fake_gen".into(),
            name: "Genshin".into(),
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: "C:\\Genshin".into(),
            mods_path: Some("C:\\Mods".into()),
            ready_to_move_path: None,
            game_exe: None,
            launcher_path: None,
            loader_exe: None,
            launch_mode: "standalone".into(),
            xxmi_launcher_exe: None,
            launch_args: None,
            pre_launch_json: None,
            standalone_launch_target: "direct_exe".to_string(),
            official_launcher_exe: None,
        },
    )
    .await
    .unwrap();

    let bindings = dashboard::get_active_keybindings_service(pool, "fake_gen")
        .await
        .unwrap();
    assert_eq!(bindings.len(), 0);
}
