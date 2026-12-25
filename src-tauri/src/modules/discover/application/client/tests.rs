use super::cache::{
    disk_feed_snapshot_path, epoch_secs_now, read_disk_snapshot, DiskCacheEnvelope,
};
use super::endpoints::build_feed_url;
use super::rate_limit::{
    body_looks_like_html, extract_safe_gb_error_code, is_html_response, is_server_down_status,
    parse_retry_after, MAX_RATE_LIMIT_COOLDOWN,
};
use super::schema::{
    extract_alternate_sources, extract_credits, extract_license_checklist, extract_requirements,
    extract_tags, flatten_archive_file_tree, map_files, map_mod_summary, map_post_record,
    RawFeedResponse, RawGbRecord, RawPostRecord,
};
use std::time::Duration;

#[test]
fn parses_subfeed_and_maps_summary_and_nsfw() {
    let payload = r#"{
        "_aRecords": [
            {
                "_idRow": 528562,
                "_sName": "Ayaka Spring Skin",
                "_sProfileUrl": "https://gamebanana.com/mods/528562",
                "_aPreviewMedia": {
                    "_aImages": [
                        { "_sBaseUrl": "https://images.gamebanana.com/img/ss/mods", "_sFile530": "530_abc.jpg", "_sFile": "abc.jpg" }
                    ]
                },
                "_aSubmitter": { "_sName": "CreatorA" },
                "_aRootCategory": { "_sName": "Skins" },
                "_nLikeCount": 120,
                "_nViewCount": 3400,
                "_bIsNsfw": false,
                "_bHasContentRatings": true,
                "_bWasFeatured": true
            }
        ],
        "_aMetadata": { "_nRecordCount": 42, "_bIsComplete": false }
    }"#;

    let parsed: RawFeedResponse = serde_json::from_str(payload).expect("parse subfeed");
    let records = parsed.records.unwrap();
    let dto = map_mod_summary(&records[0], false);
    assert_eq!(dto.id, 528562);
    assert_eq!(dto.mapped_category, "Character");
    assert!(dto.is_nsfw);
    assert!(dto.was_featured);
    assert_eq!(
        dto.thumbnail_url.as_deref(),
        Some("https://images.gamebanana.com/img/ss/mods/530_abc.jpg")
    );
    assert_eq!(parsed.metadata.unwrap().is_complete, Some(false));
}

#[test]
fn parses_mod_detail_files_with_fallback_download_url() {
    let payload = r#"{
        "_idRow": 100,
        "_sName": "UI Overhaul",
        "_aRootCategory": { "_sName": "UI" },
        "_aFiles": [
            { "_idRow": 999, "_sFile": "ui_pack.zip", "_nFilesize": 2048, "_nDownloadCount": 15, "_sAvResult": "clean" }
        ]
    }"#;

    let raw: RawGbRecord = serde_json::from_str(payload).expect("parse detail");
    let summary = map_mod_summary(&raw, true);
    let files = map_files(100, raw.files.as_deref().unwrap());
    assert_eq!(summary.mapped_category, "UI");
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].download_url, "https://gamebanana.com/dl/999");
}

#[test]
fn uses_global_mod_index_for_popularity_sorts_and_subfeed_for_default() {
    let popular = build_feed_url(
        8552,
        1,
        18,
        Some("Generic_MostDownloaded"),
        None,
        None,
        None,
        false,
    )
    .unwrap();
    assert_eq!(popular.path(), "/apiv11/Mod/Index");
    assert!(popular.as_str().contains("Generic_Game"));
    assert!(popular.as_str().contains("Generic_MostDownloaded"));

    let default_feed = build_feed_url(
        8552,
        2,
        18,
        Some("Generic_Default"),
        None,
        Some("a"),
        None,
        false,
    )
    .unwrap();
    assert_eq!(default_feed.path(), "/apiv11/Game/8552/Subfeed");
    assert!(default_feed.as_str().contains("_sSort=default"));

    let featured_feed = build_feed_url(8552, 1, 18, None, None, None, None, true).unwrap();
    assert_eq!(featured_feed.path(), "/apiv11/Util/List/Featured");
    assert!(featured_feed.as_str().contains("_idGameRow=8552"));

    let member_feed = build_feed_url(8552, 1, 18, None, None, None, Some(2884703), false).unwrap();
    assert_eq!(member_feed.path(), "/apiv11/Member/2884703/SubFeed");

    let cat_default = build_feed_url(
        8552,
        1,
        18,
        Some("Generic_Default"),
        Some(12345),
        None,
        None,
        false,
    )
    .unwrap();
    assert_eq!(cat_default.path(), "/apiv11/Mod/Index");
    assert!(cat_default.as_str().contains("Generic_Category"));
    assert!(cat_default.as_str().contains("12345"));
    assert!(!cat_default.as_str().contains("Generic_Default"));

    let cat_liked = build_feed_url(
        8552,
        1,
        18,
        Some("Generic_MostLiked"),
        Some(12345),
        None,
        None,
        false,
    )
    .unwrap();
    assert!(cat_liked.as_str().contains("Generic_MostLiked"));
}

#[test]
fn filters_and_sorts_category_search_items_locally() {
    use super::endpoints::filter_and_sort_category_items;
    let payload = r#"{
        "_aRecords": [
            { "_idRow": 1, "_sName": "Ayaka Winter", "_aSubmitter": { "_sName": "Alice" }, "_aRootCategory": { "_sName": "Skins" }, "_nLikeCount": 10, "_tsDateAdded": 100 },
            { "_idRow": 2, "_sName": "Ayaka Spring", "_aSubmitter": { "_sName": "Bob" }, "_aRootCategory": { "_sName": "Skins" }, "_nLikeCount": 50, "_tsDateAdded": 200 },
            { "_idRow": 3, "_sName": "Hu Tao Gothic", "_aSubmitter": { "_sName": "Alice" }, "_aRootCategory": { "_sName": "Skins" }, "_nLikeCount": 90, "_tsDateAdded": 300 }
        ]
    }"#;
    let parsed: RawFeedResponse = serde_json::from_str(payload).unwrap();
    let items: Vec<_> = parsed
        .records
        .unwrap()
        .iter()
        .map(|r| map_mod_summary(r, false))
        .collect();
    let res = filter_and_sort_category_items(items, "ayaka", Some("Generic_MostLiked"));
    assert_eq!(res.len(), 2);
    assert_eq!(res[0].id, 2);
    assert_eq!(res[1].id, 1);
}

#[test]
fn flattens_archive_file_tree_and_extracts_requirements_and_license() {
    let tree_val = serde_json::json!({
        "ModRoot": [
            "merged.ini",
            { "Textures": ["diffuse.dds"] }
        ],
        "README.txt": null
    });
    let flattened = flatten_archive_file_tree(Some(&tree_val));
    assert_eq!(
        flattened,
        vec![
            "ModRoot/merged.ini",
            "ModRoot/Textures/diffuse.dds",
            "README.txt"
        ]
    );

    let req_val = serde_json::json!([
        [
            "GIMI",
            "https://github.com/SilentNightSound/GI-Model-Importer"
        ],
        ["Base Framework", "https://gamebanana.com/mods/512345"]
    ]);
    let reqs = extract_requirements(Some(&req_val));
    assert_eq!(reqs.len(), 2);
    assert_eq!(reqs[0].name, "GIMI");
    assert_eq!(reqs[0].gb_item_id, None);
    assert_eq!(reqs[1].name, "Base Framework");
    assert_eq!(reqs[1].gb_item_id, Some(512345));

    let lic_val = serde_json::json!({
        "yes": ["Download"],
        "ask": ["Modify"],
        "no": ["Commercial"]
    });
    let lic = extract_license_checklist(Some(&lic_val)).unwrap();
    assert_eq!(lic.yes, vec!["Download"]);
    assert_eq!(lic.ask, vec!["Modify"]);
    assert_eq!(lic.no, vec!["Commercial"]);
}

#[test]
fn retry_after_header_parses_and_clamps() {
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(reqwest::header::RETRY_AFTER, "45".parse().unwrap());
    assert_eq!(parse_retry_after(&headers).as_secs(), 45);

    headers.insert(reqwest::header::RETRY_AFTER, "9999".parse().unwrap());
    assert_eq!(
        parse_retry_after(&headers).as_secs(),
        MAX_RATE_LIMIT_COOLDOWN.as_secs()
    );
}

#[tokio::test]
async fn disk_snapshot_distinguishes_fresh_and_stale() {
    let dir = tempfile::tempdir().unwrap();
    let path = disk_feed_snapshot_path(
        dir.path(),
        8552,
        1,
        18,
        Some("Generic_Default"),
        None,
        None,
        None,
        false,
    )
    .unwrap();
    assert!(
        disk_feed_snapshot_path(dir.path(), 8552, 2, 18, None, None, None, None, false).is_none()
    );
    assert!(disk_feed_snapshot_path(
        dir.path(),
        8552,
        1,
        18,
        None,
        None,
        Some("ayaka"),
        None,
        false,
    )
    .is_none());

    let env = DiskCacheEnvelope {
        saved_at_epoch_secs: epoch_secs_now(),
        data: vec![1u32, 2, 3],
    };
    tokio::fs::write(&path, serde_json::to_vec(&env).unwrap())
        .await
        .unwrap();
    let (fresh, stale) = read_disk_snapshot::<Vec<u32>>(&path, Duration::from_secs(60)).await;
    assert_eq!(fresh, Some(vec![1, 2, 3]));
    assert!(stale.is_none());

    let stale_env = DiskCacheEnvelope {
        saved_at_epoch_secs: epoch_secs_now().saturating_sub(120),
        data: vec![4u32, 5],
    };
    tokio::fs::write(&path, serde_json::to_vec(&stale_env).unwrap())
        .await
        .unwrap();
    let (fresh2, stale2) = read_disk_snapshot::<Vec<u32>>(&path, Duration::from_secs(60)).await;
    assert!(fresh2.is_none());
    assert_eq!(stale2, Some(vec![4, 5]));
}

#[test]
fn detects_server_down_statuses_and_html_maintenance_headers() {
    use reqwest::StatusCode;
    assert!(is_server_down_status(StatusCode::INTERNAL_SERVER_ERROR));
    assert!(is_server_down_status(StatusCode::BAD_GATEWAY));
    assert!(is_server_down_status(StatusCode::SERVICE_UNAVAILABLE));
    assert!(is_server_down_status(StatusCode::GATEWAY_TIMEOUT));
    assert!(is_server_down_status(StatusCode::from_u16(522).unwrap()));
    assert!(!is_server_down_status(StatusCode::TOO_MANY_REQUESTS));
    assert!(!is_server_down_status(StatusCode::NOT_FOUND));

    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(
        reqwest::header::CONTENT_TYPE,
        "text/html; charset=utf-8".parse().unwrap(),
    );
    assert!(is_html_response(&headers));

    headers.insert(
        reqwest::header::CONTENT_TYPE,
        "application/json".parse().unwrap(),
    );
    assert!(!is_html_response(&headers));

    assert!(body_looks_like_html(b"<!DOCTYPE html><html>down</html>"));
    assert!(body_looks_like_html(b"  \n<html>maintenance</html>"));
    assert!(body_looks_like_html(b"\xef\xbb\xbf<html>cf</html>"));
    assert!(!body_looks_like_html(br#"[{"_idRow":48896}]"#));
    assert!(!body_looks_like_html(br#"  {"_aRecords":[]}"#));
    assert!(!body_looks_like_html(b"   "));
}

#[test]
fn extracts_extended_gamebanana_profile_metadata() {
    let payload = r#"{
        "_idRow": 777,
        "_sName": "Raiden Glow",
        "_aRootCategory": { "_sName": "Skins" },
        "_aCategory": { "_sName": "Raiden Shogun" },
        "_nDownloadCount": 4200,
        "_tsDateAdded": 1700000000,
        "_tsDateModified": 1700000100,
        "_tsDateUpdated": 1700000500,
        "_bIsObsolete": true,
        "_aTags": ["XXMI", { "_sTitle": "No Outline" }],
        "_aCredits": [{ "_sGroupName": "Author", "_aAuthors": [{ "_sName": "CreatorX" }] }],
        "_aAlternateFileSources": [{ "url": "https://drive.google.com/file/d/1", "description": "Mirror" }],
        "_aFiles": [
            {
                "_idRow": 12,
                "_sFile": "raiden.zip",
                "_nFilesize": 2048,
                "_sDescription": "Standard Edition",
                "_sVersion": "2.0",
                "_bIsArchived": true
            }
        ]
    }"#;

    let raw: RawGbRecord = serde_json::from_str(payload).unwrap();
    let summary = map_mod_summary(&raw, true);
    let files = map_files(777, raw.files.as_deref().unwrap());

    assert_eq!(summary.subcategory_name.as_deref(), Some("Raiden Shogun"));
    assert_eq!(summary.download_count, Some(4200));
    assert_eq!(summary.date_updated, 1700000500);
    assert!(summary.is_obsolete);
    assert_eq!(extract_tags(raw.tags.as_ref()), vec!["XXMI", "No Outline"]);
    assert_eq!(
        extract_credits(raw.credits.as_ref())[0].authors,
        vec!["CreatorX"]
    );
    assert_eq!(
        extract_alternate_sources(raw.alternate_file_sources.as_ref())[0]
            .description
            .as_deref(),
        Some("Mirror")
    );
    assert_eq!(files[0].description.as_deref(), Some("Standard Edition"));
    assert_eq!(files[0].version.as_deref(), Some("2.0"));
    assert!(files[0].is_archived);
}

#[test]
fn sanitizes_gamebanana_error_codes_strictly() {
    assert_eq!(
        extract_safe_gb_error_code(br#"{"_sErrorCode":"RATE_LIMITED_429"}"#).as_deref(),
        Some("RATE_LIMITED_429")
    );
    assert_eq!(
        extract_safe_gb_error_code(br#"{"_sErrorCode":"bad <script> code"}"#),
        None
    );
    assert_eq!(
        extract_safe_gb_error_code(br#"{"_sErrorMessage":"secret leak"}"#),
        None
    );
    let too_long = format!(r#"{{"_sErrorCode":"{}"}}"#, "A".repeat(81));
    assert_eq!(extract_safe_gb_error_code(too_long.as_bytes()), None);
}

#[test]
fn filters_out_trashed_comments_in_map_post_record() {
    let trashed_text: RawPostRecord = serde_json::from_str(
        r#"{"_idRow":1,"_sText":"<p>[trashed]</p>","_aPoster":{"_sName":"Bot"}}"#,
    )
    .expect("parse trashed text post");
    assert!(map_post_record(trashed_text).is_none());

    let trashed_label: RawPostRecord = serde_json::from_str(
        r#"{"_idRow":2,"_sText":"<p>removed</p>","_aLabels":["Trashed"],"_aPoster":{"_sName":"Mod"}}"#,
    )
    .expect("parse trashed label post");
    assert!(map_post_record(trashed_label).is_none());

    let valid: RawPostRecord = serde_json::from_str(
        r#"{"_idRow":3,"_sText":"<p>Great mod, works well!</p>","_aPoster":{"_sName":"Alice"}}"#,
    )
    .expect("parse valid post");
    let mapped = map_post_record(valid).expect("valid post kept");
    assert_eq!(mapped.id, 3);
}
