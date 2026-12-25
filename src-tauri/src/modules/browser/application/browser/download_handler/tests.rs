use super::*;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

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
            pause_flag: Arc::new(AtomicBool::new(false)),
            can_resume: Arc::new(AtomicBool::new(false)),
            started: Arc::new(AtomicBool::new(false)),
            paused: false,
            suspended_by_global: false,
            pending_resume: false,
            paused_job: None,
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

#[test]
fn transient_download_error_classification() {
    assert!(is_transient_download_error("download.timeout"));
    assert!(is_transient_download_error("download.offline"));
    assert!(is_transient_download_error("download.server"));
    assert!(!is_transient_download_error("download.access_denied"));
    assert!(!is_transient_download_error("download.rate_limited"));
    assert!(!is_transient_download_error("download.not_found"));
    assert!(!is_transient_download_error("download.html_challenge"));
    assert!(!is_transient_download_error("download.too_large"));
    assert!(!is_transient_download_error("download.size_mismatch"));
}

#[test]
fn content_range_total_and_accept_ranges_parsing() {
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(reqwest::header::ACCEPT_RANGES, "bytes".parse().unwrap());
    headers.insert(
        reqwest::header::CONTENT_RANGE,
        "bytes 0-99/500".parse().unwrap(),
    );
    assert!(response_accepts_ranges(&headers));
    assert_eq!(parse_content_range_total(&headers), Some(500));

    headers.insert(reqwest::header::ACCEPT_RANGES, "none".parse().unwrap());
    headers.insert(
        reqwest::header::CONTENT_RANGE,
        "bytes 0-99/*".parse().unwrap(),
    );
    assert!(!response_accepts_ranges(&headers));
    assert_eq!(parse_content_range_total(&headers), None);
}

#[test]
fn part_file_path_uses_deterministic_name_in_parent_dir() {
    let dest = Path::new("E:/downloads/ayaka.zip");
    assert_eq!(
        part_file_path(dest, "dl-123"),
        PathBuf::from("E:/downloads/.emmm-download-dl-123.part")
    );
}

#[test]
fn persist_part_noclobber_preserves_existing_destination() {
    let dir = tempfile::tempdir().unwrap();
    let part = dir.path().join(".emmm-download-a.part");
    let dest = dir.path().join("mod.zip");
    std::fs::write(&part, b"new-content").unwrap();

    persist_part_noclobber(&part, &dest).unwrap();
    assert!(!part.exists());
    assert_eq!(std::fs::read(&dest).unwrap(), b"new-content");

    let part2 = dir.path().join(".emmm-download-b.part");
    std::fs::write(&part2, b"overwrite-attempt").unwrap();
    assert!(persist_part_noclobber(&part2, &dest).is_err());
    assert_eq!(std::fs::read(&dest).unwrap(), b"new-content");
}

#[test]
fn pause_and_resume_managed_download_checks_capability_and_state() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("paused.zip");
    let part = part_file_path(&dest, "dl-pause-check");
    std::fs::write(&part, b"partial").unwrap();

    assert!(!pause_download_if_managed("dl-missing-pause").unwrap());

    let _ = register_test_download("dl-pause-check", "https://example.test/pause-check");
    {
        let mut registry = lock(download_registry());
        let active = registry.downloads.get_mut("dl-pause-check").unwrap();
        active.destination = dest.clone();
    }

    assert!(pause_download_if_managed("dl-pause-check").is_err());

    {
        let registry = lock(download_registry());
        let active = registry.downloads.get("dl-pause-check").unwrap();
        active.started.store(true, Ordering::Relaxed);
    }
    assert!(pause_download_if_managed("dl-pause-check").is_err());

    {
        let registry = lock(download_registry());
        let active = registry.downloads.get("dl-pause-check").unwrap();
        active.can_resume.store(true, Ordering::Relaxed);
    }
    assert!(pause_download_if_managed("dl-pause-check").unwrap());

    {
        let mut registry = lock(download_registry());
        let active = registry.downloads.get_mut("dl-pause-check").unwrap();
        assert!(active.pause_flag.load(Ordering::Relaxed));
        active.started.store(false, Ordering::Relaxed);
        active.paused = true;
    }

    assert_eq!(
        request_cancel("dl-pause-check"),
        Some(CancelRequest::Queued)
    );
    assert!(!part.exists());
    remove_download("dl-pause-check", false);
}

#[test]
fn immediate_resume_during_pause_requeues_without_losing_resume_intent() {
    let cancel_flag = Arc::new(AtomicBool::new(false));
    let pause_flag = Arc::new(AtomicBool::new(false));
    let can_resume = Arc::new(AtomicBool::new(true));
    let started = Arc::new(AtomicBool::new(true));
    let id = "dl-pause-resume-race".to_string();
    let destination = PathBuf::from("test-pause-resume-race.zip");
    {
        let mut registry = lock(download_registry());
        registry.reserved_destinations.insert(destination.clone());
        registry.active_count += 1;
        registry.downloads.insert(
            id.clone(),
            ActiveDownload {
                cancel_flag: cancel_flag.clone(),
                pause_flag: pause_flag.clone(),
                can_resume: can_resume.clone(),
                started: started.clone(),
                paused: false,
                suspended_by_global: false,
                pending_resume: false,
                paused_job: None,
                source_url: "https://example.test/race.zip".to_string(),
                destination: destination.clone(),
                ready: true,
            },
        );
    }

    assert!(pause_download_if_managed(&id).unwrap());
    assert!(pause_flag.load(Ordering::Relaxed));

    // User clicks resume before the async worker unwinds and records paused_job.
    assert!(resume_download_if_managed(&id));
    {
        let registry = lock(download_registry());
        let active = registry.downloads.get(&id).unwrap();
        assert!(active.pending_resume);
        assert!(!active.pause_flag.load(Ordering::Relaxed));
    }

    // Cleanup registered entry without spawning a runtime worker.
    {
        let mut registry = lock(download_registry());
        if let Some(active) = registry.downloads.remove(&id) {
            registry.reserved_destinations.remove(&active.destination);
            registry.active_count = registry.active_count.saturating_sub(1);
        }
    }
}

#[test]
fn validates_mime_and_html_challenge_risk_levels() {
    assert_eq!(
        native_download_risk_level("mod.zip", Some("text/html; charset=utf-8")),
        Some("warning")
    );
    assert_eq!(
        native_download_risk_level("mod.zip", Some("application/x-msdownload")),
        Some("blocked")
    );
    assert_eq!(
        native_download_risk_level("mod.zip", Some("application/zip")),
        None
    );
    assert_eq!(
        native_download_risk_level("readme.html", Some("text/html")),
        None
    );
    assert!(!is_transient_download_error("download.blocked_payload"));
    assert_eq!(
        response_failure_code(StatusCode::GONE),
        "download.link_expired"
    );
}

#[test]
fn validates_archive_magic_bytes_and_rejects_corrupt_or_empty_files() {
    let dir = tempfile::tempdir().unwrap();

    let empty_zip = dir.path().join("empty.zip");
    std::fs::write(&empty_zip, b"").unwrap();
    assert!(matches!(
        validate_downloaded_archive_magic_for(&empty_zip, &empty_zip),
        Err(BrowserError::Download(code)) if code == "download.empty_file"
    ));

    let corrupt_zip = dir.path().join("corrupt.zip");
    std::fs::write(&corrupt_zip, b"{\"error\":\"expired\"}").unwrap();
    assert!(matches!(
        validate_downloaded_archive_magic_for(&corrupt_zip, &corrupt_zip),
        Err(BrowserError::Download(code)) if code == "download.corrupt_archive"
    ));

    let valid_zip = dir.path().join("valid.zip");
    std::fs::write(&valid_zip, b"PK\x03\x04demo").unwrap();
    assert!(validate_downloaded_archive_magic_for(&valid_zip, &valid_zip).is_ok());

    let missing_zip = dir.path().join("quarantined.zip");
    assert!(matches!(
        validate_downloaded_archive_magic_for(&missing_zip, &missing_zip),
        Err(BrowserError::Download(code)) if code == "download.missing_staged_file"
    ));
}

#[test]
fn verify_downloaded_file_md5_accepts_match_and_rejects_mismatch() {
    let dir = tempfile::tempdir().unwrap();
    let sample = dir.path().join("payload.zip");
    std::fs::write(&sample, b"hello").unwrap();
    // MD5("hello") == "5d41402abc4b2a76b9719d911017c592"
    assert!(verify_downloaded_file_md5(&sample, "5D41402ABC4B2A76B9719D911017C592").is_ok());
    assert!(matches!(
        verify_downloaded_file_md5(&sample, "00000000000000000000000000000000"),
        Err(BrowserError::Download(code)) if code == "download.md5_mismatch"
    ));
}

#[test]
fn pause_transition_when_cancel_flag_is_set_removes_entry_decrements_active_and_cleans_part() {
    let dir = tempfile::tempdir().unwrap();
    let id = "dl-pause-cancel-race";
    let dest = dir.path().join("raced.zip");
    let part = part_file_path(&dest, id);
    let seg0 = PathBuf::from(format!("{}.seg.0", part.display()));
    std::fs::write(&part, b"partial").unwrap();
    std::fs::write(&seg0, b"segment").unwrap();

    let cancel_flag = Arc::new(AtomicBool::new(true));
    let pause_flag = Arc::new(AtomicBool::new(true));
    let can_resume = Arc::new(AtomicBool::new(true));
    let started = Arc::new(AtomicBool::new(true));
    let baseline_active = {
        let mut registry = lock(download_registry());
        let before = registry.active_count;
        registry.reserved_destinations.insert(dest.clone());
        registry.active_count += 1;
        registry.downloads.insert(
            id.to_string(),
            ActiveDownload {
                cancel_flag: cancel_flag.clone(),
                pause_flag: pause_flag.clone(),
                can_resume: can_resume.clone(),
                started: started.clone(),
                paused: false,
                suspended_by_global: false,
                pending_resume: true,
                paused_job: None,
                source_url: "https://example.test/pause-cancel-race.zip".to_string(),
                destination: dest.clone(),
                ready: true,
            },
        );
        before
    };

    let (outcome, cleanup_part) = {
        let mut registry = lock(download_registry());
        let result = apply_pause_transition(
            &mut registry,
            id,
            &cancel_flag,
            (),
            |_, _| panic!("canceled download must not be re-queued"),
            |_, _| panic!("canceled download must not be stored as paused"),
        );
        assert!(!registry.downloads.contains_key(id));
        assert!(!registry.reserved_destinations.contains(&dest));
        assert_eq!(registry.active_count, baseline_active);
        result
    };
    assert_eq!(outcome, PauseOutcome::Canceled);
    assert!(cleanup_part);

    cleanup_paused_part_files(&dest, id);
    assert!(!part.exists());
    assert!(!seg0.exists());
}
