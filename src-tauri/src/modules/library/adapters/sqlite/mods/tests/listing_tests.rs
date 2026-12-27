use super::*;
use crate::modules::games::api::domain::models::{GameType, ItemStatus};
use crate::modules::games::api::sqlite::game::{upsert_game, GameRow};

#[tokio::test]
async fn enabled_queries_exclude_rows_under_disabled_ancestors() {
    let context = crate::test_utils::init_test_db().await;
    let pool = context.pool;
    upsert_game(
        &pool,
        &GameRow {
            id: "g_effective".into(),
            name: "Effective".into(),
            game_type: GameType::Gimi,
            path: "C:/Game".into(),
            mods_path: Some("C:/Package/Mods".into()),
            ready_to_move_path: None,
            game_exe: Some("C:/Game/game.exe".into()),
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

    for (id, name, path, status) in [
        ("active", "Active", "Amber/BlueDress", ItemStatus::Enabled),
        (
            "ancestor_disabled",
            "Hidden",
            "DISABLEDAmber/RedDress",
            ItemStatus::Enabled,
        ),
        (
            "row_disabled",
            "Row Disabled",
            "Amber/GreenDress",
            ItemStatus::Disabled,
        ),
    ] {
        crate::test_utils::insert_test_mod(
            &pool,
            &crate::test_utils::TestModFixture {
                id,
                game_id: "g_effective",
                object_id: None,
                actual_name: name,
                folder_path: path,
                status,
                is_safe: true,
                object_type: None,
                mods_path: Some("C:/Package/Mods"),
            },
        )
        .await
        .unwrap();
    }

    let paths = get_enabled_mods_paths(&pool, "g_effective").await.unwrap();
    assert_eq!(
        paths
            .into_iter()
            .map(ModFolderPath::into_stored)
            .collect::<Vec<_>>(),
        vec!["Amber/BlueDress"]
    );

    let names = get_enabled_mods_names_and_paths(&pool, "g_effective")
        .await
        .unwrap();
    assert_eq!(names.len(), 1);
    assert_eq!(names[0].0, "Active");
}
