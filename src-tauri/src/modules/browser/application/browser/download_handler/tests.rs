use super::*;

#[test]
fn extended_content_disposition_is_decoded_and_preferred() {
    assert_eq!(
        content_disposition_filename("attachment; filename*=UTF-8''Ayaka%20mod.zip").as_deref(),
        Some("Ayaka mod.zip")
    );
    assert_eq!(
        content_disposition_filename(
            "attachment; filename=\"fallback.zip\"; FILENAME*=UTF-8''%E9%9B%AA.zip"
        )
        .as_deref(),
        Some("雪.zip")
    );
    assert_eq!(
        content_disposition_filename(
            "attachment; filename*=UTF-8''%FF.zip; filename=\"fallback.zip\""
        )
        .as_deref(),
        Some("fallback.zip")
    );
    assert_eq!(
        content_disposition_filename("attachment; filename=\"name;version.zip\"").as_deref(),
        Some("name;version.zip")
    );
    assert!(
        content_disposition_filename("attachment; filename*=UTF-8''setup.exe%00.zip").is_none()
    );
    assert_eq!(
        content_disposition_filename("attachment; filename*=ISO-8859-1''caf%E9.zip").as_deref(),
        Some("café.zip")
    );
    assert_eq!(
        content_disposition_filename(
            "attachment; filename*=UTF-8''bad%Q0.zip; filename=\"fallback.zip\""
        )
        .as_deref(),
        Some("fallback.zip")
    );
}

#[tokio::test]
async fn fallback_history_deletion_rejects_queued_and_running_jobs() {
    let db = crate::test_utils::init_test_db().await.pool;
    for started in [false, true] {
        let id = download_service::create_download(
            &db,
            "game-1",
            None,
            "pack.zip",
            "https://example.test/pack.zip",
            "C:/downloads/pack.zip",
        )
        .await
        .unwrap();
        register_test_download(&id, "https://example.test/pack.zip");
        lock(download_registry())
            .downloads
            .get(&id)
            .unwrap()
            .started
            .store(started, Ordering::Relaxed);
        let result = download_service::delete_download(&db, &id, false).await;
        remove_download(&id, false);
        assert!(result.is_err());
        assert!(download_service::list_downloads(&db, "game-1")
            .await
            .unwrap()
            .iter()
            .any(|row| row.id == id));
        download_service::delete_download(&db, &id, false)
            .await
            .unwrap();
    }
}

#[test]
fn identifies_only_gamebanana_download_urls() {
    assert!(is_gamebanana_download_url(
        "https://gamebanana.com/mods/download/716683#FileInfo_1"
    ));
    assert!(is_gamebanana_download_url(
        "https://cdn.gamebanana.com/mods/download/716683"
    ));
    assert!(!is_gamebanana_download_url(
        "https://gamebanana.com/mods/716683"
    ));
    assert!(!is_gamebanana_download_url(
        "https://not-gamebanana.com/mods/download/716683"
    ));
}

fn register_test_download(id: &str, source_url: &str) -> Arc<AtomicBool> {
    let cancel_flag = Arc::new(AtomicBool::new(false));
    let destination = PathBuf::from(format!("test-download-{id}"));
    let mut registry = lock(download_registry());
    registry.reserved_destinations.insert(destination.clone());
    registry.downloads.insert(
        id.to_string(),
        ActiveDownload {
            cancel_flag: cancel_flag.clone(),
            started: Arc::new(AtomicBool::new(false)),
            source_url: source_url.to_string(),
            destination,
            ready: false,
        },
    );
    cancel_flag
}

#[test]
fn cancel_registry_flags_only_inflight_downloads() {
    assert!(request_cancel("unknown-id").is_none());

    let control = register_test_download("dl-1", "https://example.test/one");
    assert!(!control.load(Ordering::Relaxed));
    assert_eq!(request_cancel("dl-1"), Some(CancelRequest::Queued));
    assert!(control.load(Ordering::Relaxed));

    remove_download("dl-1", false);
    assert!(request_cancel("dl-1").is_none());
}

#[test]
fn cancel_flag_is_per_download_not_global() {
    let a = register_test_download("dl-a", "https://example.test/a");
    let b = register_test_download("dl-b", "https://example.test/b");

    assert_eq!(request_cancel("dl-a"), Some(CancelRequest::Queued));

    assert!(a.load(Ordering::Relaxed));
    assert!(!b.load(Ordering::Relaxed));

    remove_download("dl-a", false);
    remove_download("dl-b", false);
}

#[test]
fn queued_cancel_removes_the_registration_after_setting_its_flag() {
    let control = register_test_download("dl-repeat", "https://example.test/repeat");

    assert_eq!(request_cancel("dl-repeat"), Some(CancelRequest::Queued));
    assert!(request_cancel("dl-repeat").is_none());
    assert!(control.load(Ordering::Relaxed));

    remove_download("dl-repeat", false);
}

#[test]
fn re_registering_an_id_resets_its_cancel_flag() {
    let first = register_test_download("dl-reuse", "https://example.test/first");
    assert_eq!(request_cancel("dl-reuse"), Some(CancelRequest::Queued));
    assert!(first.load(Ordering::Relaxed));

    // A new transfer under the same id gets a fresh, un-canceled flag;
    // the old handle keeps its value (the running task still sees `true`).
    remove_download("dl-reuse", false);
    let second = register_test_download("dl-reuse", "https://example.test/second");
    assert!(!second.load(Ordering::Relaxed));
    assert!(first.load(Ordering::Relaxed));

    remove_download("dl-reuse", false);
}

#[test]
fn duplicate_source_url_is_rejected_before_a_second_job_is_queued() {
    let dir = tempfile::tempdir().unwrap();
    let _ = reserve_download_slot(
        "dl-first",
        "https://example.test/same",
        "a.zip",
        dir.path(),
        None,
    )
    .expect("first slot should be admitted");
    let second = reserve_download_slot(
        "dl-second",
        "https://example.test/same",
        "a.zip",
        dir.path(),
        None,
    );
    assert!(matches!(second, Err(BrowserError::DownloadAlreadyActive)));
    remove_download("dl-first", false);
}

#[test]
fn validate_http_url_rejects_non_http_and_hostless_urls() {
    use super::super::browser_service::validate_http_url;
    assert!(validate_http_url("https://gamebanana.com/mods/1").is_ok());
    assert!(validate_http_url("http://127.0.0.1:8080/file.zip").is_ok());
    assert!(validate_http_url("data:text/plain,hello").is_err());
    assert!(validate_http_url("blob:https://example.com/123").is_err());
    assert!(validate_http_url("javascript:alert(1)").is_err());
    assert!(validate_http_url("http://").is_err());
}

#[test]
fn confirmation_request_can_only_be_consumed_once() {
    let request_id = "request-once";
    lock(pending_downloads()).insert(
        request_id.to_string(),
        PendingDownload {
            game_id: "game-1".to_string(),
            source_url: "https://example.test/file.zip".to_string(),
            filename: "file.zip".to_string(),
            downloads_root: PathBuf::from("C:/downloads"),
            session_id: None,
            requested_at: Instant::now(),
        },
    );

    assert!(take_pending_download(request_id).is_ok());
    assert!(matches!(
        take_pending_download(request_id),
        Err(BrowserError::DownloadConfirmationUnavailable)
    ));
}

#[test]
fn response_failure_codes_preserve_actionable_causes() {
    assert_eq!(
        response_failure_code(StatusCode::REQUEST_TIMEOUT),
        "download.timeout"
    );
    assert_eq!(
        response_failure_code(StatusCode::FORBIDDEN),
        "download.access_denied"
    );
    assert_eq!(
        response_failure_code(StatusCode::NOT_FOUND),
        "download.not_found"
    );
    assert_eq!(
        response_failure_code(StatusCode::INTERNAL_SERVER_ERROR),
        "download.server"
    );
}

#[test]
fn executable_and_script_extensions_are_blocked() {
    assert!(blocked_download("mod-installer.exe"));
    assert!(blocked_download("setup.PS1"));
    assert!(!blocked_download("mod-pack.zip"));
    assert!(!blocked_download("readme"));
    assert!(blocked_download("mod.exe "));
    assert!(blocked_download("mod.e?xe"));
    assert!(blocked_download("setup.p<s1"));
}
