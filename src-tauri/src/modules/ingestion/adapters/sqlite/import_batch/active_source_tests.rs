use super::*;
use crate::test_utils::{insert_test_game, TestGameFixture};

#[tokio::test]
async fn selected_source_queries_are_chunked_below_the_sqlite_parameter_limit() {
    let context = crate::test_utils::init_test_db().await;
    let source_paths = (0..901)
        .map(|index| format!("C:/Inbox/Mod {index}"))
        .collect::<Vec<_>>();

    let sources = list_active_mod_inbox_sources_for_paths(
        &context.pool,
        "game-without-sources",
        &source_paths,
    )
    .await
    .unwrap();

    assert!(sources.is_empty());
}

#[tokio::test]
async fn mod_inbox_batch_inserts_and_checks_more_than_500_sources() {
    let context = crate::test_utils::init_test_db().await;
    insert_test_game(
        &context.pool,
        &TestGameFixture {
            id: "gimi",
            name: "Genshin",
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: "C:/Games/Genshin",
            mods_path: Some("C:/Games/Genshin/Mods"),
        },
    )
    .await
    .unwrap();
    let batch = CreateImportBatchRecord {
        id: uuid::Uuid::new_v4().to_string(),
        game_id: "gimi".to_string(),
        flow: ImportFlow::ReadyToMove,
        target_mode: TargetMode::Auto,
        target_object_id: None,
        target_subpath: None,
        source_archive_path: None,
    };
    let items = (0..1_001)
        .map(|index| NewImportItemRecord {
            id: uuid::Uuid::new_v4().to_string(),
            source_kind: ImportSourceKind::ReadyToMove,
            source_path: format!("C:/Inbox/Mod {index}"),
            staging_path: None,
            planned_name: format!("Mod {index}"),
        })
        .collect::<Vec<_>>();

    assert!(
        create_mod_inbox_batch_if_sources_available(&context.pool, &batch, &items)
            .await
            .unwrap()
            .is_none()
    );

    let duplicate_batch = CreateImportBatchRecord {
        id: uuid::Uuid::new_v4().to_string(),
        ..batch
    };
    let conflict = create_mod_inbox_batch_if_sources_available(
        &context.pool,
        &duplicate_batch,
        &items[900..901],
    )
    .await
    .unwrap()
    .expect("existing source should block another active batch");

    assert_eq!(conflict.source_path, "C:/Inbox/Mod 900");
}
