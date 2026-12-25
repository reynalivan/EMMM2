mod target_manifest_tests {
    use super::super::validation::inferred_source_kind_if_supported;
    use crate::modules::ingestion::application::import_batch::types::{
        CreateImportBatchInput, ImportFlow, ImportSourceInput, ImportSourceKind, TargetMode,
    };

    #[test]
    fn inferred_source_validation_keeps_dotted_folders_and_skips_unsupported_files() {
        let workspace = tempfile::tempdir().unwrap();
        let dotted_folder = workspace.path().join("Character.v1");
        let unsupported_file = workspace.path().join("readme.txt");
        std::fs::create_dir(&dotted_folder).unwrap();
        std::fs::write(&unsupported_file, "notes").unwrap();

        assert_eq!(
            inferred_source_kind_if_supported(&dotted_folder, ImportFlow::AutoImport),
            Some(ImportSourceKind::Folder)
        );
        assert_eq!(
            inferred_source_kind_if_supported(&unsupported_file, ImportFlow::AutoImport),
            None
        );
    }

    #[tokio::test]
    async fn readiness_preview_and_match_refresh_respect_review_started_guard() {
        let context = crate::test_utils::init_test_db().await;
        let temp = tempfile::tempdir().unwrap();
        let mods_root = temp.path().join("Mods");
        let object_dir = mods_root.join("Ayaka");
        let mod_folder = object_dir.join("Kamisato Mod");
        let staging = temp.path().join("Staged/AyakaPack");
        std::fs::create_dir_all(&mod_folder).unwrap();
        std::fs::create_dir_all(&staging).unwrap();
        std::fs::write(
            mod_folder.join("mod.ini"),
            "[TextureOverrideAyaka]\nhash = a\n",
        )
        .unwrap();
        std::fs::write(
            staging.join("mod.ini"),
            "[TextureOverrideAyaka]\nhash = a\n",
        )
        .unwrap();

        let game_root = temp.path().join("Game");
        std::fs::create_dir_all(&game_root).unwrap();
        crate::test_utils::insert_test_game(
            &context.pool,
            &crate::test_utils::TestGameFixture {
                id: "gimi",
                name: "Genshin",
                game_type: crate::modules::games::api::domain::models::GameType::Gimi,
                path: game_root.to_str().unwrap(),
                mods_path: Some(mods_root.to_str().unwrap()),
            },
        )
        .await
        .unwrap();
        crate::test_utils::insert_test_object(
            &context.pool,
            &crate::test_utils::TestObjectFixture {
                id: "obj-ayaka",
                game_id: "gimi",
                name: "Ayaka",
                folder_path: object_dir.to_str().unwrap(),
                object_type: "Character",
            },
        )
        .await
        .unwrap();
        crate::test_utils::insert_test_mod(
            &context.pool,
            &crate::test_utils::TestModFixture {
                id: "mod-1",
                game_id: "gimi",
                object_id: Some("obj-ayaka"),
                actual_name: "Kamisato Mod",
                folder_path: mod_folder.to_str().unwrap(),
                status: crate::modules::games::api::domain::models::ItemStatus::Enabled,
                is_safe: false,
                object_type: Some("Character"),
                mods_path: None,
            },
        )
        .await
        .unwrap();

        let source_path = temp.path().join("Inbox/Ayaka");
        std::fs::create_dir_all(&source_path).unwrap();
        std::fs::write(
            source_path.join("mod.ini"),
            "[TextureOverrideAyaka]\nhash = a\n",
        )
        .unwrap();
        let batch = super::super::create_import_batch(
            &context.pool,
            CreateImportBatchInput {
                game_id: "gimi".to_string(),
                flow: ImportFlow::AutoImport,
                target_mode: TargetMode::Auto,
                target_object_id: None,
                target_subpath: None,
                sources: vec![ImportSourceInput {
                    path: source_path.to_string_lossy().into_owned(),
                    source_kind: Some(ImportSourceKind::Folder),
                }],
            },
        )
        .await
        .unwrap();

        let staging_root = temp.path().join("app-staging");
        let master_db = crate::modules::matching::api::deep_matcher::MasterDb::from_json(
            r#"{"entries":[{"name":"Kamisato Ayaka","aliases":["Ayaka"],"object_type":"Character","custom_skins":[],"thumbnail_path":null,"metadata":null,"hash_db":{}}]}"#,
        )
        .unwrap();
        let filters = crate::modules::matching::api::deep_matcher::analysis::content::PreparedTokenFilters::default();
        let analyzed =
            crate::modules::ingestion::application::import_batch::analyze::analyze_import_batch(
                &context.pool,
                &batch.id,
                &staging_root,
                &master_db,
                &filters,
                &["ini".to_string()],
            )
            .await
            .unwrap();
        assert_eq!(analyzed.items.len(), 1);

        let target_index =
            crate::modules::ingestion::application::import_batch::target_manifest_index::TargetManifestIndexState::new();
        let refreshed = super::super::refresh_import_batch_matches_with_target_index(
            &context.pool,
            &target_index,
            &batch.id,
            &master_db,
            &filters,
        )
        .await
        .unwrap();
        assert_eq!(refreshed.id, batch.id);

        let readiness = super::super::preview_import_library_readiness(
            &context.pool,
            &batch.id,
            &master_db,
            &filters,
            &["ini".to_string()],
        )
        .await
        .unwrap();
        assert!(!readiness.review_started);
        assert_eq!(readiness.items.len(), 1);
        assert_eq!(readiness.items[0].object_id, "obj-ayaka");

        crate::modules::ingestion::adapters::sqlite::import_batch::mark_batch_review_started(
            &context.pool,
            &batch.id,
        )
        .await
        .unwrap();
        let post_review_readiness = super::super::preview_import_library_readiness(
            &context.pool,
            &batch.id,
            &master_db,
            &filters,
            &["ini".to_string()],
        )
        .await
        .unwrap();
        assert!(post_review_readiness.review_started);
        assert!(post_review_readiness.items.is_empty());
        assert!(
            super::super::refresh_import_batch_matches_with_target_index(
                &context.pool,
                &target_index,
                &batch.id,
                &master_db,
                &filters,
            )
            .await
            .is_err()
        );
    }

    #[tokio::test]
    async fn skip_decision_allows_failed_items_and_clears_error_state() {
        use crate::modules::ingestion::adapters::sqlite::import_batch;
        use crate::modules::ingestion::application::import_batch::types::{
            ImportDecision, ImportFlow, ImportItemStatus, ImportSourceKind,
            SetImportItemDecisionInput, TargetMode,
        };

        let context = crate::test_utils::init_test_db().await;
        let temp = tempfile::tempdir().unwrap();
        crate::test_utils::insert_test_game(
            &context.pool,
            &crate::test_utils::TestGameFixture {
                id: "gimi",
                name: "Genshin",
                game_type: crate::modules::games::api::domain::models::GameType::Gimi,
                path: temp.path().to_str().unwrap(),
                mods_path: Some(temp.path().to_str().unwrap()),
            },
        )
        .await
        .unwrap();
        let batch_id = "batch-skip-failed".to_string();
        let item_id = "item-skip-failed".to_string();
        import_batch::create_batch(
            &context.pool,
            &import_batch::CreateImportBatchRecord {
                id: batch_id.clone(),
                game_id: "gimi".to_string(),
                flow: ImportFlow::AutoImport,
                target_mode: TargetMode::Auto,
                target_object_id: None,
                target_subpath: None,
                source_archive_path: None,
            },
            &[import_batch::NewImportItemRecord {
                id: item_id.clone(),
                source_kind: ImportSourceKind::Folder,
                source_path: "C:/Missing".to_string(),
                staging_path: None,
                planned_name: "Missing".to_string(),
            }],
        )
        .await
        .unwrap();
        import_batch::set_commit_item_state(
            &context.pool,
            &item_id,
            ImportItemStatus::Failed,
            None,
            Some("recovery_requires_repair"),
            Some("Destination exists without ownership proof"),
        )
        .await
        .unwrap();

        let target_index =
            crate::modules::ingestion::application::import_batch::target_manifest_index::TargetManifestIndexState::default();
        let updated = super::super::set_import_item_decision_with_target_index(
            &context.pool,
            &target_index,
            SetImportItemDecisionInput {
                item_id: item_id.clone(),
                decision: ImportDecision::Skip,
                destination_object_id: None,
                destination_path: None,
                canonical_entry_key: None,
                matched_alias: None,
            },
        )
        .await
        .unwrap();

        assert_eq!(updated.status, ImportItemStatus::Skipped);
        assert_eq!(updated.decision, ImportDecision::Skip);
        assert_eq!(updated.error, None);
        assert_eq!(updated.result, None);
    }

    #[test]
    fn extract_gamebanana_result_reads_enriched_source_metadata() {
        let extracted =
            super::super::super::gamebanana::extract_gamebanana_result(&serde_json::json!({
                "gamebanana": {
                    "modName": "Ayaka Spring Outfit",
                    "rootCategory": "Skins",
                    "fileStems": ["ayaka_spring"],
                    "descriptionKeywords": ["ayaka", "dress"]
                }
            }))
            .expect("should extract verified GameBanana result");

        assert_eq!(extracted.mod_name.as_deref(), Some("Ayaka Spring Outfit"));
        assert_eq!(extracted.root_category.as_deref(), Some("Skins"));
        assert_eq!(extracted.file_stems, vec!["ayaka_spring"]);
        assert_eq!(extracted.description_keywords, vec!["ayaka", "dress"]);
    }

    #[tokio::test]
    async fn batch_decisions_update_multiple_items_and_reject_duplicate_ids() {
        use crate::modules::ingestion::adapters::sqlite::import_batch;
        use crate::modules::ingestion::application::import_batch::types::{
            ImportDecision, ImportFlow, ImportItemStatus, ImportSourceKind,
            SetImportBatchDecisionsInput, SetImportItemDecisionInput, TargetMode,
        };

        let context = crate::test_utils::init_test_db().await;
        let temp = tempfile::tempdir().unwrap();
        let mods_root = temp.path().join("Mods");
        let ayaka_dir = mods_root.join("Ayaka");
        let staging_one = temp.path().join("Staged/One");
        let staging_two = temp.path().join("Staged/Two");
        std::fs::create_dir_all(&ayaka_dir).unwrap();
        std::fs::create_dir_all(&staging_one).unwrap();
        std::fs::create_dir_all(&staging_two).unwrap();
        std::fs::write(
            staging_one.join("mod.ini"),
            "[TextureOverrideOne]\nhash = a\n",
        )
        .unwrap();
        std::fs::write(
            staging_two.join("mod.ini"),
            "[TextureOverrideTwo]\nhash = b\n",
        )
        .unwrap();

        let game_root = temp.path().join("Game");
        std::fs::create_dir_all(&game_root).unwrap();
        crate::test_utils::insert_test_game(
            &context.pool,
            &crate::test_utils::TestGameFixture {
                id: "gimi",
                name: "Genshin",
                game_type: crate::modules::games::api::domain::models::GameType::Gimi,
                path: game_root.to_str().unwrap(),
                mods_path: Some(mods_root.to_str().unwrap()),
            },
        )
        .await
        .unwrap();
        crate::test_utils::insert_test_object(
            &context.pool,
            &crate::test_utils::TestObjectFixture {
                id: "obj-ayaka",
                game_id: "gimi",
                name: "Ayaka",
                folder_path: "Ayaka",
                object_type: "Character",
            },
        )
        .await
        .unwrap();

        let batch_id = "batch-bulk-decisions".to_string();
        let manifest_json = serde_json::to_string(
            &crate::modules::ingestion::application::import_batch::payload_manifest::build_payload_manifest(
                &staging_one,
                None,
            )
            .unwrap(),
        )
        .unwrap();
        import_batch::create_batch(
            &context.pool,
            &import_batch::CreateImportBatchRecord {
                id: batch_id.clone(),
                game_id: "gimi".to_string(),
                flow: ImportFlow::AutoImport,
                target_mode: TargetMode::Auto,
                target_object_id: None,
                target_subpath: None,
                source_archive_path: None,
            },
            &[
                import_batch::NewImportItemRecord {
                    id: "item-1".to_string(),
                    source_kind: ImportSourceKind::Folder,
                    source_path: staging_one.to_string_lossy().into_owned(),
                    staging_path: None,
                    planned_name: "AyakaModOne".to_string(),
                },
                import_batch::NewImportItemRecord {
                    id: "item-2".to_string(),
                    source_kind: ImportSourceKind::Folder,
                    source_path: staging_two.to_string_lossy().into_owned(),
                    staging_path: None,
                    planned_name: "AyakaModTwo".to_string(),
                },
            ],
        )
        .await
        .unwrap();
        sqlx::query(
            "UPDATE import_jobs
             SET status = 'awaiting_destination', payload_manifest_json = ?
             WHERE id IN ('item-1', 'item-2')",
        )
        .bind(manifest_json)
        .execute(&context.pool)
        .await
        .unwrap();

        let target_index =
            crate::modules::ingestion::application::import_batch::target_manifest_index::TargetManifestIndexState::default();
        let duplicate_err = super::super::set_import_batch_decisions_with_target_index(
            &context.pool,
            &target_index,
            SetImportBatchDecisionsInput {
                batch_id: batch_id.clone(),
                decisions: vec![
                    SetImportItemDecisionInput {
                        item_id: "item-1".to_string(),
                        decision: ImportDecision::Skip,
                        destination_object_id: None,
                        destination_path: None,
                        canonical_entry_key: None,
                        matched_alias: None,
                    },
                    SetImportItemDecisionInput {
                        item_id: "item-1".to_string(),
                        decision: ImportDecision::Skip,
                        destination_object_id: None,
                        destination_path: None,
                        canonical_entry_key: None,
                        matched_alias: None,
                    },
                ],
            },
        )
        .await
        .expect_err("duplicate item IDs should fail validation");
        assert!(duplicate_err
            .to_string()
            .contains("Duplicate import item IDs"));

        let updated = super::super::set_import_batch_decisions_with_target_index(
            &context.pool,
            &target_index,
            SetImportBatchDecisionsInput {
                batch_id: batch_id.clone(),
                decisions: vec![
                    SetImportItemDecisionInput {
                        item_id: "item-1".to_string(),
                        decision: ImportDecision::Reallocate,
                        destination_object_id: Some("obj-ayaka".to_string()),
                        destination_path: None,
                        canonical_entry_key: None,
                        matched_alias: None,
                    },
                    SetImportItemDecisionInput {
                        item_id: "item-2".to_string(),
                        decision: ImportDecision::Skip,
                        destination_object_id: None,
                        destination_path: None,
                        canonical_entry_key: None,
                        matched_alias: None,
                    },
                ],
            },
        )
        .await
        .unwrap();

        let first = updated
            .items
            .iter()
            .find(|item| item.id == "item-1")
            .unwrap();
        let second = updated
            .items
            .iter()
            .find(|item| item.id == "item-2")
            .unwrap();
        assert_eq!(first.status, ImportItemStatus::Ready);
        assert_eq!(first.decision, ImportDecision::Reallocate);
        assert_eq!(second.status, ImportItemStatus::Skipped);
        assert_eq!(second.decision, ImportDecision::Skip);
    }
}
