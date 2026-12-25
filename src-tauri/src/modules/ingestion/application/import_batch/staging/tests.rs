mod copy_tests {
    use super::super::{copy_payload_bytes, FOLDER_COPY_BUFFER_BYTES};
    use crate::shared::errors::AppError;
    use std::io::Read;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn cancellation_during_a_file_read_stops_within_one_copy_chunk() {
        struct CancellingReader<'a> {
            remaining: usize,
            cancellation: &'a AtomicBool,
        }

        impl Read for CancellingReader<'_> {
            fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
                let read = self.remaining.min(buffer.len());
                buffer[..read].fill(7);
                self.remaining -= read;
                self.cancellation.store(true, Ordering::SeqCst);
                Ok(read)
            }
        }

        let cancellation = AtomicBool::new(false);
        let source_bytes = 3 * FOLDER_COPY_BUFFER_BYTES + 7;
        let mut input = CancellingReader {
            remaining: source_bytes,
            cancellation: &cancellation,
        };
        let mut output = Vec::new();

        let result = copy_payload_bytes(&mut input, &mut output, Some(&cancellation));

        assert!(matches!(result, Err(AppError::Cancelled)));
        assert_eq!(input.remaining, source_bytes - FOLDER_COPY_BUFFER_BYTES);
        assert!(output.is_empty(), "cancelled bytes must not be written");
    }
}

mod cleanup_tests {
    use std::path::Path;

    use super::super::{
        cleanup_batch_staging, cleanup_deferred_staging, group_mod_roots,
        prepare_startup_staging_cleanup,
    };

    #[test]
    fn startup_detaches_garbage_without_deleting_payloads_or_active_imports() {
        let root = tempfile::tempdir().unwrap();
        let terminal_id = uuid::Uuid::new_v4().to_string();
        let terminal = root.path().join(&terminal_id);
        std::fs::create_dir_all(&terminal).unwrap();
        std::fs::write(terminal.join("terminal.txt"), "terminal").unwrap();
        let item = root
            .path()
            .join(uuid::Uuid::new_v4().to_string())
            .join(uuid::Uuid::new_v4().to_string());
        let active = item
            .join(uuid::Uuid::new_v4().to_string())
            .join("roots/Mod");
        let orphan = item.join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir_all(&active).unwrap();
        std::fs::create_dir_all(&orphan).unwrap();
        std::fs::write(orphan.join("orphan.txt"), "orphan").unwrap();

        assert_eq!(
            prepare_startup_staging_cleanup(
                root.path(),
                &[terminal_id],
                &[active.to_string_lossy().into_owned()]
            )
            .unwrap(),
            2
        );
        assert!(active.exists());
        assert!(!terminal.exists());
        assert!(!orphan.exists());
        let payloads = std::fs::read_dir(root.path().join(".cleanup"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect::<Vec<_>>();
        assert_eq!(payloads.len(), 2);
        assert!(payloads
            .iter()
            .any(|path| path.join("terminal.txt").exists()));
        assert!(payloads.iter().any(|path| path.join("orphan.txt").exists()));

        let fresh = item
            .join(uuid::Uuid::new_v4().to_string())
            .join("extracted/New");
        std::fs::create_dir_all(&fresh).unwrap();
        assert_eq!(cleanup_deferred_staging(root.path()).unwrap(), 2);
        assert!(
            fresh.exists(),
            "new, not-yet-persisted extractions must survive"
        );
        assert!(active.exists());
    }

    #[test]
    fn deferred_staging_cleanup_retries_payloads_left_by_a_previous_shutdown() {
        let root = tempfile::tempdir().unwrap();
        let terminal_id = uuid::Uuid::new_v4().to_string();
        let terminal = root.path().join(&terminal_id);
        std::fs::create_dir_all(&terminal).unwrap();
        std::fs::write(terminal.join("payload.txt"), "payload").unwrap();
        prepare_startup_staging_cleanup(root.path(), &[terminal_id], &[]).unwrap();
        assert_eq!(
            prepare_startup_staging_cleanup(root.path(), &[], &[]).unwrap(),
            0
        );
        assert_eq!(cleanup_deferred_staging(root.path()).unwrap(), 1);
        assert_eq!(cleanup_deferred_staging(root.path()).unwrap(), 0);
    }

    #[test]
    #[ignore = "manual comparison of startup detach and recursive staging deletion"]
    fn benchmark_staging_detach_versus_recursive_cleanup() {
        fn payload(root: &Path) -> String {
            let batch_id = uuid::Uuid::new_v4().to_string();
            let batch = root.join(&batch_id);
            for directory in 0..50 {
                let path = batch.join(directory.to_string());
                std::fs::create_dir_all(&path).unwrap();
                for file in 0..20 {
                    std::fs::write(path.join(format!("{file}.buf")), [0_u8; 128]).unwrap();
                }
            }
            batch_id
        }
        let mut recursive_us = Vec::new();
        let mut detach_us = Vec::new();
        let mut deferred_us = Vec::new();
        for _ in 0..3 {
            let old_root = tempfile::tempdir().unwrap();
            let new_root = tempfile::tempdir().unwrap();
            let old_batch = payload(old_root.path());
            let new_batch = payload(new_root.path());
            let started = std::time::Instant::now();
            assert!(cleanup_batch_staging(old_root.path(), &old_batch).unwrap());
            recursive_us.push(started.elapsed().as_micros());
            let started = std::time::Instant::now();
            assert_eq!(
                prepare_startup_staging_cleanup(new_root.path(), &[new_batch], &[]).unwrap(),
                1
            );
            detach_us.push(started.elapsed().as_micros());
            let started = std::time::Instant::now();
            assert_eq!(cleanup_deferred_staging(new_root.path()).unwrap(), 1);
            deferred_us.push(started.elapsed().as_micros());
        }
        println!(
            "staging payload_files=1000 recursive_us={recursive_us:?} startup_detach_us={detach_us:?} deferred_delete_us={deferred_us:?}"
        );
    }

    #[test]
    fn startup_staging_cleanup_validates_references_before_detaching_anything() {
        let root = tempfile::tempdir().unwrap();
        let foreign = tempfile::tempdir().unwrap();
        let terminal_id = uuid::Uuid::new_v4().to_string();
        let terminal = root.path().join(&terminal_id);
        std::fs::create_dir_all(&terminal).unwrap();
        assert!(prepare_startup_staging_cleanup(
            root.path(),
            &[terminal_id],
            &[foreign.path().to_string_lossy().into_owned()]
        )
        .is_err());
        assert!(terminal.exists());
    }

    #[test]
    fn cleanup_removes_only_a_uuid_owned_batch_directory() {
        let root = tempfile::tempdir().unwrap();
        let batch_id = uuid::Uuid::new_v4().to_string();
        let owned = root.path().join(&batch_id);
        let sibling = root.path().join("keep-me");
        std::fs::create_dir_all(owned.join("item/extracted")).unwrap();
        std::fs::create_dir_all(&sibling).unwrap();

        assert!(cleanup_batch_staging(root.path(), &batch_id).unwrap());
        assert!(!owned.exists());
        assert!(sibling.exists());
        assert!(!cleanup_batch_staging(root.path(), "../keep-me").unwrap());
        assert!(sibling.exists());
    }

    #[test]
    fn startup_detach_preserves_referenced_attempts_even_with_a_stale_terminal_id() {
        let root = tempfile::tempdir().unwrap();
        let batch_id = uuid::Uuid::new_v4().to_string();
        let item_id = uuid::Uuid::new_v4().to_string();
        let retained_attempt = root
            .path()
            .join(&batch_id)
            .join(&item_id)
            .join(uuid::Uuid::new_v4().to_string());
        let orphaned_attempt = root
            .path()
            .join(&batch_id)
            .join(&item_id)
            .join(uuid::Uuid::new_v4().to_string());
        let retained_root = retained_attempt.join("extracted/Mod");
        std::fs::create_dir_all(&retained_root).unwrap();
        std::fs::create_dir_all(orphaned_attempt.join("extracted")).unwrap();

        let removed = prepare_startup_staging_cleanup(
            root.path(),
            &[batch_id],
            &[retained_root.to_string_lossy().into_owned()],
        )
        .unwrap();

        assert_eq!(removed, 1);
        assert!(retained_attempt.exists());
        assert!(!orphaned_attempt.exists());
    }

    #[test]
    fn dependent_roots_remain_in_one_bundle() {
        let root = tempfile::tempdir().unwrap();
        let left = root.path().join("body");
        let right = root.path().join("face");
        std::fs::create_dir_all(&left).unwrap();
        std::fs::create_dir_all(&right).unwrap();
        std::fs::write(
            left.join("merged.ini"),
            "include = ../face/merged.ini\n[TextureOverride]\nhash = abc\n",
        )
        .unwrap();
        std::fs::write(right.join("merged.ini"), "[TextureOverride]\nhash = def\n").unwrap();

        let groups = group_mod_roots(root.path(), &[left, right], None).unwrap();

        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].root, root.path());
        assert!(groups[0].is_bundle);
    }

    #[test]
    fn grouping_rejects_roots_outside_the_selected_package() {
        let package = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let error =
            group_mod_roots(package.path(), &[outside.path().to_path_buf()], None).unwrap_err();
        assert!(matches!(
            error,
            crate::shared::errors::AppError::Security(_)
        ));
    }

    #[test]
    fn dynamic_single_root_preserves_package_without_following_external_references() {
        let root = tempfile::tempdir().unwrap();
        let package = root.path().join("package");
        let body = package.join("Body");
        let outside = root.path().join("outside.dds");
        std::fs::create_dir_all(&body).unwrap();
        std::fs::write(&outside, "outside").unwrap();
        std::fs::write(
            body.join("merged.ini"),
            "filename = $texture\ninclude = ../../outside.dds\n",
        )
        .unwrap();

        let groups = group_mod_roots(&package, &[body], None).unwrap();

        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].root, package);
        assert!(groups[0].is_bundle);
        assert!(!groups[0].root.join("outside.dds").exists());
        assert!(outside.exists());
    }

    #[test]
    fn single_wrapper_companion_preview_is_copied_only_when_inner_mod_has_no_preview() {
        let root = tempfile::tempdir().unwrap();
        let package = root.path().join("package");
        let wrapper = package.join("Wrapper");
        let inner = wrapper.join("MySkin");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::write(
            inner.join("skin.ini"),
            "[TextureOverride]\nhash = deadbeef\n",
        )
        .unwrap();
        std::fs::write(wrapper.join("readme.txt"), "install notes").unwrap();
        std::fs::write(wrapper.join("preview.png"), "companion-preview").unwrap();

        super::super::preserve_single_wrapper_companion_preview(&package, &inner);
        assert_eq!(
            std::fs::read_to_string(inner.join("preview.png")).unwrap(),
            "companion-preview"
        );
        assert!(!inner.join("readme.txt").exists());

        // Existing inner preview is never overwritten by wrapper cover images.
        let inner_custom = inner.join("preview.png");
        std::fs::write(&inner_custom, "inner-wins").unwrap();
        super::super::preserve_single_wrapper_companion_preview(&package, &inner);
        assert_eq!(
            std::fs::read_to_string(&inner_custom).unwrap(),
            "inner-wins"
        );
    }
}
