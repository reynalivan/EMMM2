use super::*;
use crate::modules::catalog::domain::objects::ObjectFilter;
use crate::modules::games::api::domain::models::{GameType, ItemStatus};
use crate::modules::games::api::sqlite::game::{upsert_game, GameRow};
use crate::test_utils::{
    insert_test_game, insert_test_mod, insert_test_object, TestGameFixture, TestModFixture,
    TestObjectFixture,
};

#[tokio::test]
async fn get_filtered_objects_matches_scalar_and_array_metadata_case_insensitively() {
    let pool = crate::test_utils::init_test_db().await.pool;

    let game = GameRow {
        id: "g_filters".into(),
        name: "Game Filters".into(),
        game_type: crate::modules::games::api::domain::models::GameType::Gimi,
        path: "C:\\GameFilters".into(),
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
    };
    upsert_game(&pool, &game).await.unwrap();

    create_object(
        &pool,
        "obj_pyro",
        "g_filters",
        "Pyro Sword",
        "Pyro Sword",
        "Character",
        None,
        None,
        r#"{"element":"Pyro","weapon":["Sword","Claymore"],"rarity":5}"#,
        None,
        None,
        None,
    )
    .await
    .unwrap();

    create_object(
        &pool,
        "obj_hydro",
        "g_filters",
        "Hydro Bow",
        "Hydro Bow",
        "Character",
        None,
        None,
        r#"{"element":"Hydro","weapon":["Bow"],"rarity":4}"#,
        None,
        None,
        None,
    )
    .await
    .unwrap();

    let filter = ObjectFilter {
        game_id: "g_filters".to_string(),
        object_type: Some("Character".to_string()),
        meta_filters: Some(std::collections::HashMap::from([
            ("element".to_string(), vec!["pyro".to_string()]),
            ("weapon".to_string(), vec!["sword".to_string()]),
        ])),
        ..Default::default()
    };

    let page = get_filtered_objects(&pool, &filter).await.unwrap();

    assert_eq!(page.objects.len(), 1);
    assert_eq!(page.objects[0].id, "obj_pyro");
}

#[tokio::test]
async fn deleting_object_treats_sql_like_wildcards_in_its_folder_as_literal() {
    let pool = crate::test_utils::init_test_db().await.pool;
    let mods_path = "C:/Mods";
    insert_test_game(
        &pool,
        &TestGameFixture {
            id: "game-like-delete",
            name: "LIKE delete",
            game_type: GameType::Gimi,
            path: "C:/Game",
            mods_path: Some(mods_path),
        },
    )
    .await
    .expect("seed game");
    for (id, folder_path) in [
        ("object-pattern-underscore", "A_B"),
        ("object-sibling-underscore", "AcB"),
        ("object-pattern-percent", "P%B"),
        ("object-sibling-percent", "PqB"),
    ] {
        insert_test_object(
            &pool,
            &TestObjectFixture {
                id,
                game_id: "game-like-delete",
                name: folder_path,
                folder_path,
                object_type: "Character",
            },
        )
        .await
        .expect("seed object");
    }
    for (id, object_id, folder_path) in [
        (
            "mod-pattern-underscore",
            "object-pattern-underscore",
            "A_B/Blue",
        ),
        (
            "mod-sibling-underscore",
            "object-sibling-underscore",
            "AcB/Red",
        ),
        ("mod-pattern-percent", "object-pattern-percent", "P%B/Blue"),
        ("mod-sibling-percent", "object-sibling-percent", "PqB/Red"),
    ] {
        insert_test_mod(
            &pool,
            &TestModFixture {
                id,
                game_id: "game-like-delete",
                object_id: Some(object_id),
                actual_name: id,
                folder_path,
                status: ItemStatus::Enabled,
                is_safe: true,
                object_type: Some("Character"),
                mods_path: Some(mods_path),
            },
        )
        .await
        .expect("seed mod");
    }

    let deleted = {
        let mut connection = pool.acquire().await.expect("acquire connection");
        delete_object_and_mods_by_folder(&mut connection, "game-like-delete", "A_B")
            .await
            .expect("delete object")
    };

    assert_eq!(deleted, 1, "underscore is a literal path character");
    let remaining_mod_ids: Vec<String> = sqlx::query_scalar("SELECT id FROM mods ORDER BY id")
        .fetch_all(&pool)
        .await
        .expect("read remaining mods");
    assert_eq!(
        remaining_mod_ids,
        vec![
            "mod-pattern-percent",
            "mod-sibling-percent",
            "mod-sibling-underscore"
        ]
    );
    let remaining_object_ids: Vec<String> =
        sqlx::query_scalar("SELECT id FROM objects ORDER BY id")
            .fetch_all(&pool)
            .await
            .expect("read remaining objects");
    assert_eq!(
        remaining_object_ids,
        vec![
            "object-pattern-percent",
            "object-sibling-percent",
            "object-sibling-underscore"
        ]
    );

    let deleted = {
        let mut connection = pool.acquire().await.expect("acquire connection");
        delete_object_and_mods_by_folder(&mut connection, "game-like-delete", "P%B")
            .await
            .expect("delete percent object")
    };

    assert_eq!(deleted, 1, "percent is a literal path character");
    let remaining_mod_ids: Vec<String> = sqlx::query_scalar("SELECT id FROM mods ORDER BY id")
        .fetch_all(&pool)
        .await
        .expect("read remaining mods");
    assert_eq!(
        remaining_mod_ids,
        vec!["mod-sibling-percent", "mod-sibling-underscore"]
    );
    let remaining_object_ids: Vec<String> =
        sqlx::query_scalar("SELECT id FROM objects ORDER BY id")
            .fetch_all(&pool)
            .await
            .expect("read remaining objects");
    assert_eq!(
        remaining_object_ids,
        vec!["object-sibling-percent", "object-sibling-underscore"]
    );
}

#[tokio::test]
async fn get_filtered_objects_handles_null_metadata() {
    let pool = crate::test_utils::init_test_db().await.pool;
    insert_test_game(
        &pool,
        &TestGameFixture {
            id: "g_bad_meta",
            name: "Bad Meta",
            game_type: GameType::Gimi,
            path: "C:/Game",
            mods_path: Some("C:/Mods"),
        },
    )
    .await
    .expect("seed game");

    sqlx::query(
        "INSERT INTO objects (id, game_id, name, name_key, folder_path, folder_path_key, status, object_type, tags, metadata)
         VALUES
           ('obj_null', 'g_bad_meta', 'NullMeta', 'nullmeta', 'NullMeta', 'nullmeta', 1, 'Character', '[]', NULL),
           ('obj_valid', 'g_bad_meta', 'ValidMeta', 'validmeta', 'ValidMeta', 'validmeta', 1, 'Character', '[]', '{\"element\":\"Pyro\",\"rarity\":5}')",
    )
    .execute(&pool)
    .await
    .expect("seed objects");

    let page = get_filtered_objects(
        &pool,
        &ObjectFilter {
            game_id: "g_bad_meta".to_string(),
            sort_by: Some("rarity".to_string()),
            ..Default::default()
        },
    )
    .await
    .expect("rarity sort succeeds with null metadata");
    assert_eq!(page.objects.len(), 2);
    assert_eq!(page.objects[0].id, "obj_valid");
    let null_obj = page
        .objects
        .iter()
        .find(|obj| obj.id == "obj_null")
        .expect("null object present");
    assert_eq!(null_obj.metadata, "{}");

    let filtered = get_filtered_objects(
        &pool,
        &ObjectFilter {
            game_id: "g_bad_meta".to_string(),
            meta_filters: Some(std::collections::HashMap::from([(
                "element".to_string(),
                vec!["pyro".to_string()],
            )])),
            ..Default::default()
        },
    )
    .await
    .expect("metadata filter succeeds with null metadata");
    assert_eq!(filtered.objects.len(), 1);
    assert_eq!(filtered.objects[0].id, "obj_valid");
}

#[tokio::test]
async fn get_filtered_objects_escapes_like_wildcards_in_search_query() {
    let pool = crate::test_utils::init_test_db().await.pool;
    insert_test_game(
        &pool,
        &TestGameFixture {
            id: "g_search_escape",
            name: "Search Escape",
            game_type: GameType::Gimi,
            path: "C:/Game",
            mods_path: Some("C:/Mods"),
        },
    )
    .await
    .expect("seed game");

    for (id, name, tags) in [
        ("obj_under", "a_b", r#"["tag_1"]"#),
        ("obj_under_miss", "axb", r#"["tagx1"]"#),
        ("obj_pct", "p%q", r#"["100%"]"#),
        ("obj_pct_miss", "pzzq", r#"["1000"]"#),
    ] {
        sqlx::query(
            "INSERT INTO objects (id, game_id, name, name_key, folder_path, folder_path_key, status, object_type, tags, metadata)
             VALUES (?, 'g_search_escape', ?, ?, ?, ?, 1, 'Character', ?, '{}')",
        )
        .bind(id)
        .bind(name)
        .bind(name.to_lowercase())
        .bind(name)
        .bind(name.to_lowercase())
        .bind(tags)
        .execute(&pool)
        .await
        .expect("seed object");
    }

    for (query, expected_id) in [
        ("a_b", "obj_under"),
        ("tag_1", "obj_under"),
        ("p%q", "obj_pct"),
        ("100%", "obj_pct"),
    ] {
        let page = get_filtered_objects(
            &pool,
            &ObjectFilter {
                game_id: "g_search_escape".to_string(),
                search_query: Some(query.to_string()),
                ..Default::default()
            },
        )
        .await
        .expect("search query succeeds");
        assert_eq!(
            page.objects
                .iter()
                .map(|o| o.id.as_str())
                .collect::<Vec<_>>(),
            vec![expected_id],
            "query {query:?} must match wildcard characters literally"
        );
    }
}
