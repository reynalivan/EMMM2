use super::{
    find_gamebanana_provenance_for_source_path, insert_download, mark_downloaded_sources_imported,
    store_gamebanana_content_hash, update_status, NewDownloadRow,
};

#[tokio::test]
async fn provenance_requires_a_finished_download_with_matching_signature() {
    let context = crate::test_utils::init_test_db().await;
    let source_path = "C:/Games/Genshin/Mods/.mod-inbox/ayaka.zip";
    insert_download(
        &context.pool,
        NewDownloadRow {
            id: "gamebanana-download",
            game_id: "gimi",
            session_id: None,
            filename: "ayaka.zip",
            source_url: "https://cdn.gamebanana.com/ayaka.zip",
            file_path: source_path,
            queue_order: 1,
            started_at: "2026-09-14T00:00:00",
            tab_label: None,
            origin_page_url: Some("https://gamebanana.com/mods/528562"),
            gamebanana_item_type: Some("Mod"),
            gamebanana_item_id: Some(528562),
            discover_meta_json: None,
        },
    )
    .await
    .expect("insert browser download");

    assert!(find_gamebanana_provenance_for_source_path(
        &context.pool,
        "gimi",
        source_path,
        2048,
        "download-sha",
    )
    .await
    .expect("look up requested download")
    .is_none());

    update_status(
        &context.pool,
        "gamebanana-download",
        "finished",
        Some(2048),
        Some(2048),
        None,
        Some(source_path),
        Some("2026-09-14T00:00:01".to_string()),
    )
    .await
    .expect("finish browser download");
    store_gamebanana_content_hash(&context.pool, "gamebanana-download", "download-sha")
        .await
        .expect("store browser download hash");

    assert!(find_gamebanana_provenance_for_source_path(
        &context.pool,
        "gimi",
        source_path,
        1024,
        "download-sha",
    )
    .await
    .expect("look up mismatched file")
    .is_none());
    assert!(find_gamebanana_provenance_for_source_path(
        &context.pool,
        "gimi",
        source_path,
        2048,
        "wrong-sha",
    )
    .await
    .expect("look up mismatched content")
    .is_none());
    assert_eq!(
        find_gamebanana_provenance_for_source_path(
            &context.pool,
            "gimi",
            source_path,
            2048,
            "download-sha",
        )
        .await
        .expect("look up finished download")
        .map(|provenance| provenance.item_id),
        Some(528562)
    );

    let updated = mark_downloaded_sources_imported(
        &context.pool,
        &["C:\\Games\\Genshin\\Mods\\.mod-inbox\\ayaka.zip".to_string()],
    )
    .await
    .expect("mark finished download imported");
    assert_eq!(
        updated,
        vec![("gamebanana-download".to_string(), "gimi".to_string())]
    );
    let updated_again = mark_downloaded_sources_imported(&context.pool, &[source_path.to_string()])
        .await
        .expect("idempotent re-mark");
    assert!(updated_again.is_empty());
}
