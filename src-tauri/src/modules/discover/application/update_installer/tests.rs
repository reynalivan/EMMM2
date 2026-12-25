use super::*;
use crate::modules::discover::domain::{ModUpdateFileChangeKind, ModUpdateFileEntryDto};

#[test]
fn rejects_invalid_backup_ids_and_deletes_valid_backups() {
    assert!(validate_backup_id("../evil").is_err());
    assert!(validate_backup_id("a/b").is_err());
    assert!(validate_backup_id("_tmp").is_err());
    assert!(validate_backup_id("CON").is_err());
    assert!(validate_backup_id("backup:ads").is_err());
    assert!(validate_backup_id("backup.").is_err());
    assert!(validate_backup_id("bad\0id").is_err());
    assert!(validate_backup_id("20261219T000000_Ayaka_12345678").is_ok());

    let dir = tempfile::tempdir().unwrap();
    let backup_root = dir.path().join(".backup");
    let b1 = backup_root.join("20261219T000000_Ayaka_aaaaaaaa");
    let b2 = backup_root.join("20261219T000100_Furina_bbbbbbbb");
    let tmp = backup_root.join("_tmp");
    fs::create_dir_all(&b1).unwrap();
    fs::create_dir_all(&b2).unwrap();
    fs::create_dir_all(&tmp).unwrap();

    let sidecar1 = BackupSidecar {
        backup_id: "20261219T000000_Ayaka_aaaaaaaa".to_string(),
        mod_id: "m1".to_string(),
        mod_name: "Ayaka".to_string(),
        original_folder_name: "Ayaka".to_string(),
        previous_version: Some("1.0".to_string()),
        gb_item_id: Some(100),
        size_bytes: 512,
        created_at: "2026-12-19T00:00:00Z".to_string(),
    };
    let sidecar2 = BackupSidecar {
        backup_id: "20261219T000100_Furina_bbbbbbbb".to_string(),
        mod_id: "m2".to_string(),
        mod_name: "Furina".to_string(),
        original_folder_name: "DISABLED Furina".to_string(),
        previous_version: Some("1.2".to_string()),
        gb_item_id: Some(200),
        size_bytes: 1024,
        created_at: "2026-12-19T00:01:00Z".to_string(),
    };
    fs::write(
        b1.join(BACKUP_METADATA_FILE),
        serde_json::to_vec(&sidecar1).unwrap(),
    )
    .unwrap();
    fs::write(
        b2.join(BACKUP_METADATA_FILE),
        serde_json::to_vec(&sidecar2).unwrap(),
    )
    .unwrap();

    let listed = list_mod_backups_in_dir(&backup_root).unwrap();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].mod_name, "Furina");

    let dest = dir.path().join("Ayaka");
    fs::create_dir_all(&dest).unwrap();
    fs::write(dest.join("new.txt"), b"v2").unwrap();
    fs::create_dir_all(b1.join("payload")).unwrap();
    fs::write(b1.join("payload").join("old.txt"), b"v1").unwrap();
    restore_mod_backup_payload_in_dir(&backup_root, "20261219T000000_Ayaka_aaaaaaaa", &dest)
        .unwrap();
    assert!(dest.join("old.txt").is_file());
    assert!(!dest.join("new.txt").exists());
    assert!(!b1.exists());
    assert_eq!(list_mod_backups_in_dir(&backup_root).unwrap().len(), 1);

    assert_eq!(delete_all_mod_backups_in_dir(&backup_root).unwrap(), 1);
    assert!(list_mod_backups_in_dir(&backup_root).unwrap().is_empty());
    assert!(tmp.exists());
}

#[test]
fn verifies_md5_before_archive_extract() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("sample.zip");
    fs::write(&file, b"hello").unwrap();
    assert!(verify_file_md5(&file, "5d41402abc4b2a76b9719d911017c592").is_ok());
    assert!(verify_file_md5(&file, "00000000000000000000000000000000").is_err());
    assert!(verify_file_md5(&file, "not-a-valid-md5").is_err());
}

#[test]
fn selects_changed_supported_archive_for_update() {
    let target = ModUpdateInstallTarget {
        mod_id: "m1".to_string(),
        game_id: "gimi".to_string(),
        mod_name: "Test".to_string(),
        folder_path: "C:/Mods/Test".to_string(),
        gb_item_id: 1,
        local_file_id: Some(10),
        local_version: Some("1.0".to_string()),
        diff: ModUpdateDiffDto {
            changed: vec![ModUpdateFileEntryDto {
                file_id: 11,
                file_name: "test_v2.7z".to_string(),
                filesize: 100,
                download_url: "https://gamebanana.com/dl/11".to_string(),
                md5: None,
                date_added: 123,
                change_kind: ModUpdateFileChangeKind::Changed,
            }],
            added: Vec::new(),
            removed: Vec::new(),
        },
    };
    let detail = DiscoverModDetailDto {
        id: 1,
        name: "Test".to_string(),
        profile_url: "https://gamebanana.com/mods/1".to_string(),
        thumbnail_url: None,
        images: Vec::new(),
        author_name: "A".to_string(),
        author_avatar: None,
        author_id: None,
        author_url: None,
        category_name: "Skins".to_string(),
        subcategory_name: None,
        mapped_category: "Character".to_string(),
        like_count: 0,
        view_count: 0,
        post_count: 0,
        download_count: None,
        date_added: 1,
        date_modified: 2,
        date_updated: 2,
        is_nsfw: false,
        is_obsolete: false,
        was_featured: false,
        has_files: true,
        version: None,
        description_lines: Vec::new(),
        description_html: None,
        tags: Vec::new(),
        alternate_sources: Vec::new(),
        requirements: Vec::new(),
        license_checklist: None,
        embed_urls: Vec::new(),
        subscriber_count: None,
        thanks_count: None,
        is_withheld: false,
        is_trashed: false,
        credits: Vec::new(),
        updates: Vec::new(),
        comments: Vec::new(),
        files: vec![DiscoverFileEntryDto {
            id: 11,
            file_name: "test_v2.7z".to_string(),
            filesize: 100,
            download_url: "https://gamebanana.com/dl/11".to_string(),
            download_count: 0,
            md5: None,
            av_result: None,
            date_added: 123,
            description: None,
            version: Some("2.0".to_string()),
            is_archived: false,
            has_contents: true,
            analysis_result: None,
            analysis_verbose: None,
            contains_exe: false,
            analysis_warnings: Vec::new(),
        }],
    };
    let picked = select_update_file(&target, &detail, None).unwrap();
    assert_eq!(picked.id, 11);
}

#[test]
fn rejects_traversal_archive_filenames() {
    for bad in [
        "../../evil.zip",
        "sub/mod.zip",
        "evil.zip:ads",
        "",
        "mod.exe",
    ] {
        assert!(sanitize_leaf_archive_filename(bad).is_err(), "{bad}");
    }
    assert_eq!(
        sanitize_leaf_archive_filename("good_mod_v2.7z").unwrap(),
        "good_mod_v2.7z"
    );
}

#[test]
fn swap_mod_with_backup_replaces_folder_and_rolls_back_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let mod_folder = dir.path().join("MyMod");
    let replacement = dir.path().join("staged");
    let backup_dir = dir.path().join(".backup/b1");
    fs::create_dir_all(&mod_folder).unwrap();
    fs::create_dir_all(&replacement).unwrap();
    fs::write(mod_folder.join("old.ini"), "[Old]\n").unwrap();
    fs::write(replacement.join("new.ini"), "[New]\n").unwrap();

    let target = ModUpdateInstallTarget {
        mod_id: "m1".to_string(),
        game_id: "gimi".to_string(),
        mod_name: "MyMod".to_string(),
        folder_path: mod_folder.to_string_lossy().to_string(),
        gb_item_id: 1,
        local_file_id: None,
        local_version: Some("1.0".to_string()),
        diff: ModUpdateDiffDto::default(),
    };

    swap_mod_with_backup(
        &mod_folder,
        &replacement,
        &backup_dir,
        "b1",
        target.mod_id.clone(),
        target.mod_name.clone(),
        target.local_version.clone(),
        target.gb_item_id,
        "MyMod".to_string(),
        Some("2.0"),
        &UpdateCarryoverOptions::default(),
    )
    .unwrap();
    assert!(mod_folder.join("new.ini").exists());
    assert!(backup_dir.join("payload/old.ini").exists());
    assert!(backup_dir.join(BACKUP_METADATA_FILE).exists());

    // Missing replacement triggers rollback and deletes empty backup dir cleanly.
    let missing_replacement = dir.path().join("missing-staged");
    let rollback_backup_dir = dir.path().join(".backup/b2");
    let err = swap_mod_with_backup(
        &mod_folder,
        &missing_replacement,
        &rollback_backup_dir,
        "b2",
        target.mod_id.clone(),
        target.mod_name.clone(),
        target.local_version.clone(),
        target.gb_item_id,
        "MyMod".to_string(),
        Some("3.0"),
        &UpdateCarryoverOptions::default(),
    )
    .unwrap_err();
    assert!(err.to_string().contains("restored original folder"));
    assert!(mod_folder.join("new.ini").exists());
    assert!(!rollback_backup_dir.exists());
}
