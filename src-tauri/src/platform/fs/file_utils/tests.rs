use super::{move_directory_across_volumes, move_file_across_volumes};

#[test]
fn owned_import_fallback_rejects_replacement_after_source_validation() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("selected");
    let parked = temp.path().join("parked");
    let parent_path = temp.path().join("destination");
    let target = parent_path.join("imported");
    std::fs::create_dir(&source).unwrap();
    std::fs::create_dir(&parent_path).unwrap();
    std::fs::write(source.join("asset.bin"), b"selected payload").unwrap();
    let expected = super::FilesystemIdentityProof::capture(&source).unwrap();
    let parent = super::super::rename::PinnedDirectory::open(&parent_path).unwrap();

    let error = super::rename_cross_drive_fallback_tracked_into_with_hook(
        &source,
        &target,
        &parent,
        Some(&expected),
        || {
            std::fs::rename(&source, &parked).unwrap();
            std::fs::create_dir(&source).unwrap();
            std::fs::write(source.join("asset.bin"), b"replacement payload").unwrap();
        },
        || {},
    )
    .unwrap_err();

    assert!(error.into_io_error().to_string().contains("changed"));
    assert!(!target.exists());
    assert_eq!(
        std::fs::read(source.join("asset.bin")).unwrap(),
        b"replacement payload"
    );
    assert_eq!(
        std::fs::read(parked.join("asset.bin")).unwrap(),
        b"selected payload"
    );
}

#[cfg(windows)]
#[test]
fn owned_import_copy_retains_source_handle_through_retirement() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("selected");
    let parked = temp.path().join("parked");
    let parent_path = temp.path().join("destination");
    let target = parent_path.join("imported");
    std::fs::create_dir_all(source.join("nested")).unwrap();
    std::fs::create_dir(&parent_path).unwrap();
    std::fs::write(source.join("nested/asset.bin"), b"selected payload").unwrap();
    let expected = super::FilesystemIdentityProof::capture(&source).unwrap();
    let source_parent = super::super::rename::PinnedDirectory::open(temp.path()).unwrap();
    let destination_parent = super::super::rename::PinnedDirectory::open(&parent_path).unwrap();
    let owned_source = super::OwnedDirectorySource {
        directory: super::super::rename::PinnedDirectory::open_for_rename(&source).unwrap(),
        parent: &source_parent,
        proof: expected.clone(),
    };

    let target_proof = super::rename_cross_drive_fallback_tracked_with_source(
        &source,
        &target,
        &parent_path,
        Some(owned_source),
        &|staging, original| {
            std::fs::rename(&source, &parked)
                .expect_err("copied import source must remain pinned until retirement");
            if original.is_some() {
                Err(std::io::Error::from_raw_os_error(17))
            } else {
                super::super::rename::rename_no_replace_into(
                    staging,
                    &destination_parent,
                    target.file_name().unwrap(),
                )
            }
        },
    )
    .unwrap();

    assert_ne!(expected.identity(), target_proof.identity());
    target_proof.validate(&target).unwrap();
    assert_eq!(
        std::fs::read(target.join("nested/asset.bin")).unwrap(),
        b"selected payload"
    );
    assert!(!source.exists());
    assert!(!parked.exists());
    assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 1);
    assert_eq!(std::fs::read_dir(&parent_path).unwrap().count(), 1);
}

#[cfg(target_os = "linux")]
#[test]
fn compensation_failure_retains_published_source_ownership() {
    let temp = tempfile::tempdir().unwrap();
    let source_parent_path = temp.path().join("source");
    let destination_parent_path = temp.path().join("destination");
    std::fs::create_dir(&source_parent_path).unwrap();
    std::fs::create_dir(&destination_parent_path).unwrap();
    let source_parent = super::super::rename::PinnedDirectory::open(&source_parent_path).unwrap();
    let destination_parent =
        super::super::rename::PinnedDirectory::open(&destination_parent_path).unwrap();
    let source_name = std::ffi::OsStr::new("restored");
    let destination_name = std::ffi::OsStr::new("published");
    let stable_source = source_parent.stable_path().join(source_name);
    let stable_target = destination_parent.stable_path().join(destination_name);
    std::fs::create_dir(&stable_target).unwrap();
    let original_target_proof = super::FilesystemIdentityProof::capture(&stable_target).unwrap();
    let retirement_residue = destination_parent.stable_path().join("retirement-residue");
    std::fs::rename(&stable_target, &retirement_residue).unwrap();
    std::fs::create_dir(&stable_source).unwrap();
    let restored_source_proof = super::FilesystemIdentityProof::capture(&stable_source).unwrap();
    let restoration_error = super::TrackedMoveError::target_owned(
        std::io::Error::other("injected cleanup failure after source publication"),
        &stable_source,
        &restored_source_proof,
    );

    let error = super::classify_compensation_failure(
        std::io::Error::other("destination namespace changed"),
        restoration_error,
        super::CompensationContext {
            original_target_proof: &original_target_proof,
            stable_target: &stable_target,
            destination_parent: &destination_parent,
            destination_name,
            stable_source: &stable_source,
            source_parent: &source_parent,
            source_name,
        },
    );

    assert!(error.target_is_owned());
    assert_eq!(
        error.target_path(),
        Some(source_parent_path.join(source_name).as_path())
    );
    error
        .target_proof()
        .unwrap()
        .validate(&source_parent_path.join(source_name))
        .unwrap();
    assert!(retirement_residue.exists());
}

#[cfg(windows)]
#[test]
fn namespace_proof_rejects_same_identity_junction_alias() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Mods");
    let parent = root.join("Alice");
    let source = parent.join("Skin");
    std::fs::create_dir_all(&source).unwrap();
    let proof =
        super::FilesystemNamespaceProof::capture(&root, std::slice::from_ref(&source)).unwrap();
    let moved_parent = root.join("OriginalAlice");
    std::fs::rename(&parent, &moved_parent).unwrap();
    let output = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(&parent)
        .arg(&moved_parent)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "junction fixture creation failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        super::filesystem_identity(&source),
        super::filesystem_identity(&moved_parent.join("Skin"))
    );
    assert!(
        proof.validate_paths(&[source]).is_err(),
        "same native ID through a new junction must not rebind ancestry"
    );
}

#[test]
fn namespace_proof_keeps_prefix_aliases_but_rejects_replaced_ancestor_with_original_child() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Mods");
    let source = root.join("Alice/Skin");
    std::fs::create_dir_all(&source).unwrap();
    let proof =
        super::FilesystemNamespaceProof::capture(&root, std::slice::from_ref(&source)).unwrap();
    let disabled = root.join("Alice/DISABLED Skin");
    std::fs::rename(&source, &disabled).unwrap();
    proof
        .validate_paths(std::slice::from_ref(&disabled))
        .unwrap();
    std::fs::rename(root.join("Alice"), root.join("OriginalAlice")).unwrap();
    std::fs::create_dir(root.join("Alice")).unwrap();
    std::fs::rename(root.join("OriginalAlice/DISABLED Skin"), &disabled).unwrap();
    assert!(proof.validate_paths(&[disabled]).is_err());
    assert!(proof
        .validate_paths(&[root.join("Uncaptured/Skin")])
        .is_err());
    assert!(
        super::FilesystemNamespaceProof::capture(&root, &[temp.path().join("Outside")]).is_err()
    );
}

#[test]
fn copied_move_preserves_source_replaced_before_retirement() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    let target = root.path().join("target");
    std::fs::create_dir(&source).unwrap();
    std::fs::write(source.join("payload"), "original").unwrap();
    std::fs::create_dir(&target).unwrap();
    std::fs::write(target.join("payload"), "original").unwrap();
    let source_proof = super::FilesystemIdentityProof::capture(&source).unwrap();
    let target_proof = super::FilesystemIdentityProof::capture(&target).unwrap();
    std::fs::rename(&source, root.path().join("original-source")).unwrap();
    std::fs::create_dir(&source).unwrap();
    std::fs::write(source.join("foreign"), "must survive").unwrap();

    assert!(super::retire_source_or_remove_published_target(
        &source,
        &target,
        &source_proof,
        &target_proof,
        None,
    )
    .is_err());
    assert_eq!(
        std::fs::read_to_string(source.join("foreign")).unwrap(),
        "must survive"
    );
}

#[test]
fn copied_move_preserves_destination_replaced_before_cleanup() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    let target = root.path().join("target");
    std::fs::create_dir(&source).unwrap();
    std::fs::create_dir(&target).unwrap();
    let source_proof = super::FilesystemIdentityProof::capture(&source).unwrap();
    let target_proof = super::FilesystemIdentityProof::capture(&target).unwrap();
    std::fs::rename(&source, root.path().join("original-source")).unwrap();
    std::fs::rename(&target, root.path().join("published-target")).unwrap();
    std::fs::create_dir(&target).unwrap();
    std::fs::write(target.join("foreign"), "must survive").unwrap();

    assert!(super::retire_source_or_remove_published_target(
        &source,
        &target,
        &source_proof,
        &target_proof,
        None,
    )
    .is_err());
    assert_eq!(
        std::fs::read_to_string(target.join("foreign")).unwrap(),
        "must survive"
    );
}

#[test]
fn owned_cleanup_rejects_a_foreign_replacement_without_removing_it() {
    let root = tempfile::tempdir().unwrap();
    let target = root.path().join("target");
    std::fs::create_dir(&target).unwrap();
    let proof = super::FilesystemIdentityProof::capture(&target).unwrap();
    std::fs::rename(&target, root.path().join("owned-published-target")).unwrap();
    std::fs::create_dir(&target).unwrap();
    std::fs::write(target.join("foreign"), "must survive").unwrap();
    let error = super::remove_owned_path(&target, &proof).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    assert_eq!(
        std::fs::read_to_string(target.join("foreign")).unwrap(),
        "must survive"
    );
}

#[test]
fn identity_proof_rejects_replacement_and_missing_source() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("Skin");
    let moved = root.path().join("DISABLED Skin");
    std::fs::create_dir(&source).unwrap();
    let proof = super::FilesystemIdentityProof::capture(&source).unwrap();
    proof.validate(&source).unwrap();
    std::fs::rename(&source, &moved).unwrap();
    assert!(proof.validate(&source).is_err());
    proof.validate(&moved).unwrap();
    std::fs::create_dir(&source).unwrap();
    assert!(proof.validate(&source).is_err());
}

#[test]
fn fallback_rename_does_not_replace_an_existing_file_or_empty_directory() {
    let root = tempfile::tempdir().unwrap();
    for is_directory in [false, true] {
        let (source, target) = if is_directory {
            let source = root.path().join("source-dir");
            let target = root.path().join("target-dir");
            std::fs::create_dir(&source).unwrap();
            std::fs::create_dir(&target).unwrap();
            (source, target)
        } else {
            let source = root.path().join("source.ini");
            let target = root.path().join("target.ini");
            std::fs::write(&source, "source").unwrap();
            std::fs::write(&target, "destination").unwrap();
            (source, target)
        };
        let identity = super::filesystem_identity(&target).unwrap();
        let error = super::rename_cross_drive_fallback_tracked(&source, &target)
            .expect_err("existing destination must never be replaced");
        assert!(!error.target_is_owned());
        assert!(source.exists());
        assert_eq!(
            super::filesystem_identity(&target).as_deref(),
            Some(identity.as_str())
        );
    }
}

#[test]
fn directory_fallback_publishes_the_exact_requested_shape() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("archive-root");
    let target_parent = root.path().join("Ayaka");
    let target = target_parent.join("DISABLED Skin");
    std::fs::create_dir_all(source.join("nested")).unwrap();
    std::fs::create_dir_all(&target_parent).unwrap();
    std::fs::write(source.join("nested/mod.ini"), "[TextureOverride]").unwrap();

    let source_proof = super::FilesystemIdentityProof::capture(&source).unwrap();
    let target_proof = move_directory_across_volumes(
        &source,
        &target,
        &target_parent,
        &source_proof,
        &|staging| super::super::rename::rename_no_replace(staging, &target),
        None,
    )
    .unwrap();
    target_proof.validate(&target).unwrap();
    assert_ne!(source_proof.identity(), target_proof.identity());

    assert!(target.join("nested/mod.ini").is_file());
    assert!(!target.join("archive-root").exists());
    assert!(!source.exists());
}

#[test]
fn file_fallback_publishes_the_exact_requested_path() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source.zip");
    let target_parent = root.path().join("Processed");
    let target = target_parent.join("source.zip");
    std::fs::create_dir(&target_parent).unwrap();
    std::fs::write(&source, "archive").unwrap();

    let source_proof = super::FilesystemIdentityProof::capture(&source).unwrap();
    let target_proof = move_file_across_volumes(
        &source,
        &target,
        &target_parent,
        &source_proof,
        &|staging| super::super::rename::rename_no_replace(staging, &target),
    )
    .unwrap();
    target_proof.validate(&target).unwrap();
    assert_ne!(source_proof.identity(), target_proof.identity());

    assert_eq!(std::fs::read_to_string(&target).unwrap(), "archive");
    assert!(!source.exists());
}

#[cfg(windows)]
#[test]
fn directory_fallback_rejects_symlinks_without_following_targets() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    let outside = root.path().join("outside");
    let target_parent = root.path().join("Mods");
    let target = target_parent.join("Char");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::create_dir_all(&target_parent).unwrap();
    std::fs::write(outside.join("secret.txt"), "secret").unwrap();

    let link_path = source.join("linked");
    if std::os::windows::fs::symlink_dir(&outside, &link_path).is_err() {
        // Skip gracefully on unprivileged Windows hosts without Developer Mode.
        return;
    }
    let source_proof = super::FilesystemIdentityProof::capture(&source).unwrap();
    let err = move_directory_across_volumes(
        &source,
        &target,
        &target_parent,
        &source_proof,
        &|staging| super::super::rename::rename_no_replace(staging, &target),
        None,
    )
    .unwrap_err();
    assert_eq!(err.into_io_error().kind(), std::io::ErrorKind::InvalidInput);
    assert!(!target.exists());
}
