use super::{
    apply_analysis_result, begin_batch_commit, create_batch, get_batch, mark_batch_review_started,
    recover_interrupted_batch_states, rename_planned_item, restore_item_after_rollback,
    store_decision, store_match_suggestions, transition_item_status, CreateImportBatchRecord,
    NewImportItemRecord,
};
use crate::modules::catalog::api::match_engine::types::SourceInspection;
use crate::modules::ingestion::application::import_batch::payload_manifest::{
    PayloadManifest, PayloadManifestFile,
};
use crate::modules::ingestion::application::import_batch::types::{
    AnalysisResult, CanonicalSuggestion, CategorySuggestion, ConfidenceTier, DestinationKind,
    DestinationMatchMethod, DestinationSuggestion, ImportContentKind, ImportDecision,
    ImportDiagnostic, ImportDiagnosticStage, ImportFlow, ImportItemStatus, ImportMatchStatus,
    ImportPackageShape, ImportSourceKind, MatchEvidence, ReviewGate, ReviewReason,
    ReviewReasonCode, SetImportItemDecisionInput, SourceFingerprint, StableCategory, TargetMode,
};
use crate::test_utils::{
    init_test_db, insert_test_game, insert_test_object, TestGameFixture, TestObjectFixture,
};

type ClearedPlanFields = (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

#[tokio::test]
async fn zero_score_specific_target_survives_analysis_and_refresh_without_auto_redirect() {
    let context = init_test_db().await;
    insert_test_game(
        &context.pool,
        &TestGameFixture {
            id: "specific-game",
            name: "Game",
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: "C:/Game",
            mods_path: Some("C:/Game/Mods"),
        },
    )
    .await
    .unwrap();
    for id in ["original-object", "object-ayaka"] {
        insert_test_object(
            &context.pool,
            &TestObjectFixture {
                id,
                game_id: "specific-game",
                name: id,
                folder_path: id,
                object_type: "Character",
            },
        )
        .await
        .unwrap();
    }
    create_batch(
        &context.pool,
        &CreateImportBatchRecord {
            id: "specific-batch".to_string(),
            game_id: "specific-game".to_string(),
            flow: ImportFlow::SpecificImport,
            target_mode: TargetMode::Specific,
            target_object_id: Some("original-object".to_string()),
            target_subpath: None,
            source_archive_path: None,
        },
        &[NewImportItemRecord {
            id: "specific-item".to_string(),
            source_kind: ImportSourceKind::Folder,
            source_path: "C:/Downloads/Skin".to_string(),
            staging_path: None,
            planned_name: "Skin".to_string(),
        }],
    )
    .await
    .unwrap();
    transition_item_status(
        &context.pool,
        "specific-item",
        ImportItemStatus::Discovered,
        ImportItemStatus::Staged,
    )
    .await
    .unwrap();
    let mut analysis = analysis_result_for_test();
    analysis.review_gate = ReviewGate::default();
    analysis.diagnostics.clear();
    analysis.canonical_suggestions[0].match_status = ImportMatchStatus::AutoMatched;
    let explicit = DestinationSuggestion {
        kind: DestinationKind::SpecificTarget,
        object_id: Some("original-object".to_string()),
        canonical_entry_key: None,
        folder_name: "Original".to_string(),
        target_path: "C:/Game/Mods/Original".to_string(),
        confidence_percentage: 0,
        confidence_tier: ConfidenceTier::NoMatch,
        match_method: DestinationMatchMethod::NoNameMatch,
        warning: None,
    };
    analysis.destination_suggestions.insert(0, explicit);
    assert!(
        apply_analysis_result(&context.pool, "specific-item", &analysis)
            .await
            .unwrap()
    );
    let initial = get_batch(&context.pool, "specific-batch")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        initial.items[0].destination_suggestions[0].kind,
        DestinationKind::SpecificTarget
    );
    assert_eq!(
        initial.items[0].status,
        ImportItemStatus::AwaitingDestination
    );
    assert!(store_match_suggestions(
        &context.pool,
        "specific-item",
        &analysis.canonical_suggestions,
        &analysis.destination_suggestions,
        &analysis.evidence,
        &ReviewGate::default()
    )
    .await
    .unwrap());
    let refreshed = get_batch(&context.pool, "specific-batch")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        refreshed.items[0].destination_suggestions[0].kind,
        DestinationKind::SpecificTarget
    );
    assert_eq!(
        refreshed.items[0].status,
        ImportItemStatus::AwaitingDestination
    );
    assert!(refreshed.items[0].destination_object_id.is_none());
}

#[tokio::test]
async fn batch_and_items_round_trip_without_frontend_owned_scoring() {
    let context = init_test_db().await;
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

    create_batch(
        &context.pool,
        &CreateImportBatchRecord {
            id: "batch-1".to_string(),
            game_id: "gimi".to_string(),
            flow: ImportFlow::AutoImport,
            target_mode: TargetMode::Auto,
            target_object_id: None,
            target_subpath: None,
            source_archive_path: None,
        },
        &[NewImportItemRecord {
            id: "item-1".to_string(),
            source_kind: ImportSourceKind::Folder,
            source_path: "C:/Downloads/DISABLED ayaka-12319mods".to_string(),
            staging_path: None,
            planned_name: "DISABLED ayaka-12319mods".to_string(),
        }],
    )
    .await
    .unwrap();

    let batch = get_batch(&context.pool, "batch-1").await.unwrap().unwrap();
    assert_eq!(batch.flow, ImportFlow::AutoImport);
    assert_eq!(batch.items.len(), 1);
    assert_eq!(batch.items[0].status, ImportItemStatus::Discovered);
    assert!(batch.items[0].category_suggestions.is_empty());
    assert!(batch.items[0].destination_suggestions.is_empty());
}

#[tokio::test]
async fn applying_analysis_result_is_atomic_and_invalidates_acknowledgment_once() {
    let context = init_test_db().await;
    insert_test_game(
        &context.pool,
        &TestGameFixture {
            id: "gimi-analysis",
            name: "Genshin",
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: "C:/Games/Genshin",
            mods_path: Some("C:/Games/Genshin/Mods/character"),
        },
    )
    .await
    .unwrap();
    create_batch(
        &context.pool,
        &CreateImportBatchRecord {
            id: "batch-analysis".to_string(),
            game_id: "gimi-analysis".to_string(),
            flow: ImportFlow::AutoImport,
            target_mode: TargetMode::Auto,
            target_object_id: None,
            target_subpath: None,
            source_archive_path: None,
        },
        &[NewImportItemRecord {
            id: "item-analysis".to_string(),
            source_kind: ImportSourceKind::Folder,
            source_path: "C:/Downloads/Ayaka".to_string(),
            staging_path: Some("C:/Staging/Ayaka".to_string()),
            planned_name: "Ayaka".to_string(),
        }],
    )
    .await
    .unwrap();
    sqlx::query(
        "UPDATE import_jobs SET status = 'staged', analysis_ack_revision = 99 WHERE id = 'item-analysis'",
    )
    .execute(&context.pool)
    .await
    .unwrap();

    let result = analysis_result_for_test();
    assert!(
        apply_analysis_result(&context.pool, "item-analysis", &result)
            .await
            .unwrap()
    );
    let batch = get_batch(&context.pool, "batch-analysis")
        .await
        .unwrap()
        .unwrap();
    let item = &batch.items[0];
    assert_eq!(item.analysis_revision, 1);
    assert_eq!(item.analysis_ack_revision, None);
    assert_eq!(
        item.fingerprint,
        Some(result.inspection.fingerprint.clone())
    );
    assert_eq!(
        item.payload_manifest
            .as_ref()
            .map(|manifest| manifest.file_count),
        Some(1)
    );
    assert_eq!(item.review_gate, result.review_gate);
    assert_eq!(item.diagnostics, result.diagnostics);
    assert_eq!(item.source_metadata, result.source_metadata);

    assert!(
        apply_analysis_result(&context.pool, "item-analysis", &result)
            .await
            .unwrap()
    );
    let refreshed = get_batch(&context.pool, "batch-analysis")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(refreshed.items[0].analysis_revision, 2);
    assert_eq!(refreshed.items[0].analysis_ack_revision, None);

    sqlx::query("UPDATE import_jobs SET status = 'committing' WHERE id = 'item-analysis'")
        .execute(&context.pool)
        .await
        .unwrap();
    assert!(
        !apply_analysis_result(&context.pool, "item-analysis", &result)
            .await
            .unwrap()
    );
    let unchanged = get_batch(&context.pool, "batch-analysis")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(unchanged.items[0].analysis_revision, 2);
    assert_eq!(unchanged.items[0].review_gate, result.review_gate);
}

fn analysis_result_for_test() -> AnalysisResult {
    let evidence = MatchEvidence {
        source: "test".to_string(),
        value: "Ayaka".to_string(),
        score: 1.0,
    };
    AnalysisResult {
        inspection: SourceInspection {
            source_path: "C:/Staging/Ayaka".to_string(),
            source_name: "Ayaka".to_string(),
            normalized_name: "ayaka".to_string(),
            nested_names: Vec::new(),
            matching_files: vec!["merged.ini".to_string()],
            ini_sections: vec!["TextureOverride".to_string()],
            evidence: vec![evidence.clone()],
            fingerprint: SourceFingerprint {
                path: "C:/Staging/Ayaka".to_string(),
                modified_unix_ms: "1".to_string(),
                size_bytes: "23".to_string(),
                file_count: 1,
            },
        },
        category_suggestions: vec![CategorySuggestion {
            category: StableCategory::Character,
            sub_category: None,
            confidence_percentage: 100,
            confidence_tier: ConfidenceTier::High,
            evidence: vec![evidence.clone()],
            metadata: serde_json::json!({"source": "test"}),
        }],
        selected_category: StableCategory::Character,
        selected_sub_category: None,
        classification_metadata: serde_json::json!({"source": "test"}),
        source_metadata: serde_json::json!({"gamebanana": {"itemId": 528562}}),
        payload_manifest: PayloadManifest {
            version: 1,
            file_count: 1,
            total_size_bytes: "23".to_string(),
            content_sha256: "source-sha".to_string(),
            files: vec![PayloadManifestFile {
                relative_path: "merged.ini".to_string(),
                size_bytes: "23".to_string(),
                sha256: "file-sha".to_string(),
            }],
        },
        canonical_suggestions: vec![CanonicalSuggestion {
            entry_key: "ayaka".to_string(),
            name: "Ayaka".to_string(),
            matched_alias: None,
            confidence_percentage: 98,
            confidence_tier: ConfidenceTier::High,
            match_status: ImportMatchStatus::NeedsReview,
            evidence: vec![evidence.clone()],
        }],
        destination_suggestions: vec![DestinationSuggestion {
            kind: DestinationKind::ExistingObject,
            object_id: Some("object-ayaka".to_string()),
            canonical_entry_key: Some("ayaka".to_string()),
            folder_name: "Ayaka".to_string(),
            target_path: "C:/Games/Genshin/Mods/character/Ayaka".to_string(),
            confidence_percentage: 100,
            confidence_tier: ConfidenceTier::High,
            match_method: DestinationMatchMethod::ExactName,
            warning: None,
        }],
        evidence: vec![evidence],
        content_kind: ImportContentKind::Skin,
        package_shape: ImportPackageShape::Single,
        diagnostics: vec![ImportDiagnostic {
            code: "decode_incomplete".to_string(),
            stage: ImportDiagnosticStage::Inspection,
            member_path: Some("merged.ini".to_string()),
            recovery: "Review the package manually.".to_string(),
        }],
        review_gate: ReviewGate {
            reasons: vec![ReviewReason {
                code: ReviewReasonCode::IncompleteInspection,
                diagnostic_code: Some("decode_incomplete".to_string()),
            }],
        },
        target_comparison: None,
    }
}

#[tokio::test]
async fn review_defaults_follow_destination_confidence_on_analysis_and_refresh() {
    let context = init_test_db().await;
    insert_test_game(
        &context.pool,
        &TestGameFixture {
            id: "review-defaults",
            name: "Genshin",
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: "C:/Games/Genshin",
            mods_path: Some("C:/Games/Genshin/Mods"),
        },
    )
    .await
    .unwrap();
    insert_test_object(
        &context.pool,
        &TestObjectFixture {
            id: "object-ayaka",
            game_id: "review-defaults",
            name: "Ayaka",
            folder_path: "Ayaka",
            object_type: "Character",
        },
    )
    .await
    .unwrap();
    for (id, tier, expected_decision, expected_status) in [
        (
            "low-default",
            ConfidenceTier::Low,
            ImportDecision::Skip,
            ImportItemStatus::Skipped,
        ),
        (
            "medium-default",
            ConfidenceTier::Medium,
            ImportDecision::Pending,
            ImportItemStatus::AwaitingDestination,
        ),
        (
            "high-default",
            ConfidenceTier::High,
            ImportDecision::Reallocate,
            ImportItemStatus::Ready,
        ),
    ] {
        create_batch(
            &context.pool,
            &CreateImportBatchRecord {
                id: id.into(),
                game_id: "review-defaults".into(),
                flow: ImportFlow::AutoImport,
                target_mode: TargetMode::Auto,
                target_object_id: None,
                target_subpath: None,
                source_archive_path: None,
            },
            &[NewImportItemRecord {
                id: id.into(),
                source_kind: ImportSourceKind::Folder,
                source_path: "C:/Downloads/Ayaka".into(),
                staging_path: None,
                planned_name: "Ayaka".into(),
            }],
        )
        .await
        .unwrap();
        sqlx::query("UPDATE import_jobs SET status = 'staged' WHERE id = ?")
            .bind(id)
            .execute(&context.pool)
            .await
            .unwrap();
        let mut analysis = analysis_result_for_test();
        analysis.diagnostics.clear();
        analysis.review_gate = ReviewGate {
            reasons: vec![ReviewReason {
                code: ReviewReasonCode::IdentityNoMatch,
                diagnostic_code: None,
            }],
        };
        analysis.destination_suggestions[0].confidence_tier = tier;
        analysis.destination_suggestions[0].confidence_percentage = match tier {
            ConfidenceTier::High => 82,
            ConfidenceTier::Medium => 60,
            _ => 28,
        };
        assert!(apply_analysis_result(&context.pool, id, &analysis)
            .await
            .unwrap());
        let analyzed = get_batch(&context.pool, id).await.unwrap().unwrap();
        assert_eq!(
            analyzed.items[0].decision, expected_decision,
            "analysis {id}"
        );
        assert_eq!(analyzed.items[0].status, expected_status, "analysis {id}");
        assert!(store_match_suggestions(
            &context.pool,
            id,
            &analysis.canonical_suggestions,
            &analysis.destination_suggestions,
            &analysis.evidence,
            &analysis.review_gate
        )
        .await
        .unwrap());
        let refreshed = get_batch(&context.pool, id).await.unwrap().unwrap();
        assert_eq!(
            refreshed.items[0].decision, expected_decision,
            "refresh {id}"
        );
        assert_eq!(refreshed.items[0].status, expected_status, "refresh {id}");
        if tier == ConfidenceTier::High {
            assert_eq!(
                refreshed.items[0].analysis_ack_revision,
                Some(refreshed.items[0].analysis_revision)
            );
        }
    }
}

#[tokio::test]
async fn auto_matched_identity_uses_the_default_destination_without_overwriting_identity_score() {
    let context = init_test_db().await;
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
    insert_test_object(
        &context.pool,
        &TestObjectFixture {
            id: "object-ayaka",
            game_id: "gimi",
            name: "Ayaka",
            folder_path: "Ayaka",
            object_type: "Character",
        },
    )
    .await
    .unwrap();
    create_batch(
        &context.pool,
        &CreateImportBatchRecord {
            id: "batch-scores".to_string(),
            game_id: "gimi".to_string(),
            flow: ImportFlow::AutoImport,
            target_mode: TargetMode::Auto,
            target_object_id: None,
            target_subpath: None,
            source_archive_path: None,
        },
        &[NewImportItemRecord {
            id: "item-scores".to_string(),
            source_kind: ImportSourceKind::Folder,
            source_path: "C:/Downloads/Ayaka".to_string(),
            staging_path: None,
            planned_name: "Ayaka".to_string(),
        }],
    )
    .await
    .unwrap();
    sqlx::query("UPDATE import_jobs SET status = 'awaiting_destination' WHERE id = 'item-scores'")
        .execute(&context.pool)
        .await
        .unwrap();

    let canonical = [CanonicalSuggestion {
        entry_key: "ayaka".to_string(),
        name: "Ayaka".to_string(),
        matched_alias: None,
        confidence_percentage: 92,
        confidence_tier: ConfidenceTier::High,
        match_status: ImportMatchStatus::AutoMatched,
        evidence: Vec::new(),
    }];
    let destinations = [
        DestinationSuggestion {
            kind: DestinationKind::ExistingObject,
            object_id: Some("object-ayaka".to_string()),
            canonical_entry_key: Some("ayaka".to_string()),
            folder_name: "Ayaka".to_string(),
            target_path: "C:/Games/Genshin/Mods/Ayaka".to_string(),
            confidence_percentage: 75,
            confidence_tier: ConfidenceTier::High,
            match_method: DestinationMatchMethod::NameSubstring,
            warning: None,
        },
        DestinationSuggestion {
            kind: DestinationKind::ExistingObject,
            object_id: Some("object-zero".to_string()),
            canonical_entry_key: None,
            folder_name: "Unrelated".to_string(),
            target_path: "C:/Games/Genshin/Mods/Unrelated".to_string(),
            confidence_percentage: 0,
            confidence_tier: ConfidenceTier::NoMatch,
            match_method: DestinationMatchMethod::NoNameMatch,
            warning: None,
        },
    ];
    assert!(store_match_suggestions(
        &context.pool,
        "item-scores",
        &canonical,
        &destinations,
        &[],
        &ReviewGate::default(),
    )
    .await
    .unwrap());

    let batch = get_batch(&context.pool, "batch-scores")
        .await
        .unwrap()
        .unwrap();
    let item = &batch.items[0];
    assert_eq!(item.confidence_percentage, 92);
    assert_eq!(item.confidence_tier, ConfidenceTier::High);
    assert_eq!(item.destination_suggestions.len(), 1);
    assert_eq!(
        item.destination_suggestions[0].object_id.as_deref(),
        Some("object-ayaka")
    );
}

#[tokio::test]
async fn high_confidence_destination_defaults_to_proceed_when_identity_needs_review() {
    let context = init_test_db().await;
    insert_test_game(
        &context.pool,
        &TestGameFixture {
            id: "gimi-high-destination",
            name: "Genshin",
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: "C:/Games/Genshin",
            mods_path: Some("C:/Games/Genshin/Mods"),
        },
    )
    .await
    .unwrap();
    insert_test_object(
        &context.pool,
        &TestObjectFixture {
            id: "object-robin",
            game_id: "gimi-high-destination",
            name: "Robin",
            folder_path: "Robin",
            object_type: "Other",
        },
    )
    .await
    .unwrap();
    create_batch(
        &context.pool,
        &CreateImportBatchRecord {
            id: "batch-high-destination".to_string(),
            game_id: "gimi-high-destination".to_string(),
            flow: ImportFlow::AutoImport,
            target_mode: TargetMode::Auto,
            target_object_id: None,
            target_subpath: None,
            source_archive_path: None,
        },
        &[NewImportItemRecord {
            id: "item-high-destination".to_string(),
            source_kind: ImportSourceKind::Folder,
            source_path: "C:/Downloads/RobinSummertoEdits".to_string(),
            staging_path: Some("C:/Staging/RobinSummertoEdits".to_string()),
            planned_name: "RobinSummertoEdits".to_string(),
        }],
    )
    .await
    .unwrap();
    sqlx::query("UPDATE import_jobs SET status = 'staged' WHERE id = 'item-high-destination'")
        .execute(&context.pool)
        .await
        .unwrap();

    let mut result = analysis_result_for_test();
    result.canonical_suggestions = Vec::new();
    result.diagnostics = Vec::new();
    result.review_gate = ReviewGate {
        reasons: vec![ReviewReason {
            code: ReviewReasonCode::IdentityNoMatch,
            diagnostic_code: None,
        }],
    };
    result.destination_suggestions[0] = DestinationSuggestion {
        kind: DestinationKind::ExistingObject,
        object_id: Some("object-robin".to_string()),
        canonical_entry_key: None,
        folder_name: "Robin".to_string(),
        target_path: "C:/Games/Genshin/Mods/Robin".to_string(),
        confidence_percentage: 82,
        confidence_tier: ConfidenceTier::High,
        match_method: DestinationMatchMethod::NameSubstring,
        warning: None,
    };

    assert!(
        apply_analysis_result(&context.pool, "item-high-destination", &result,)
            .await
            .unwrap()
    );

    let batch = get_batch(&context.pool, "batch-high-destination")
        .await
        .unwrap()
        .unwrap();
    let item = &batch.items[0];
    assert_eq!(item.status, ImportItemStatus::Ready);
    assert_eq!(item.decision, ImportDecision::Reallocate);
    assert_eq!(item.analysis_ack_revision, Some(item.analysis_revision));
    assert_eq!(item.destination_object_id.as_deref(), Some("object-robin"));
    assert_eq!(
        item.destination_path.as_deref(),
        Some("C:/Games/Genshin/Mods/Robin")
    );
}

#[tokio::test]
async fn high_destination_defaults_on_refresh_but_package_review_remains_unselected() {
    let context = init_test_db().await;
    insert_test_game(
        &context.pool,
        &TestGameFixture {
            id: "gimi-review",
            name: "Genshin",
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: "C:/Games/Genshin",
            mods_path: Some("C:/Games/Genshin/Mods/character"),
        },
    )
    .await
    .unwrap();
    insert_test_object(
        &context.pool,
        &TestObjectFixture {
            id: "object-ayaka",
            game_id: "gimi-review",
            name: "Ayaka",
            folder_path: "Ayaka",
            object_type: "Character",
        },
    )
    .await
    .unwrap();
    create_batch(
        &context.pool,
        &CreateImportBatchRecord {
            id: "batch-review-match".to_string(),
            game_id: "gimi-review".to_string(),
            flow: ImportFlow::AutoImport,
            target_mode: TargetMode::Auto,
            target_object_id: None,
            target_subpath: None,
            source_archive_path: None,
        },
        &[NewImportItemRecord {
            id: "item-review-match".to_string(),
            source_kind: ImportSourceKind::Folder,
            source_path: "C:/Downloads/Ayaka alternative".to_string(),
            staging_path: None,
            planned_name: "Ayaka alternative".to_string(),
        }],
    )
    .await
    .unwrap();
    sqlx::query(
        "UPDATE import_jobs SET status = 'awaiting_destination' WHERE id = 'item-review-match'",
    )
    .execute(&context.pool)
    .await
    .unwrap();

    let canonical = [CanonicalSuggestion {
        entry_key: "ayaka".to_string(),
        name: "Ayaka".to_string(),
        matched_alias: None,
        confidence_percentage: 92,
        confidence_tier: ConfidenceTier::High,
        match_status: ImportMatchStatus::NeedsReview,
        evidence: Vec::new(),
    }];
    let destinations = [DestinationSuggestion {
        kind: DestinationKind::ExistingObject,
        object_id: Some("object-ayaka".to_string()),
        canonical_entry_key: Some("ayaka".to_string()),
        folder_name: "Ayaka".to_string(),
        target_path: "C:/Games/Genshin/Mods/character/Ayaka".to_string(),
        confidence_percentage: 100,
        confidence_tier: ConfidenceTier::High,
        match_method: DestinationMatchMethod::ExactName,
        warning: None,
    }];

    assert!(store_match_suggestions(
        &context.pool,
        "item-review-match",
        &canonical,
        &destinations,
        &[],
        &ReviewGate::default(),
    )
    .await
    .unwrap());

    let batch = get_batch(&context.pool, "batch-review-match")
        .await
        .unwrap()
        .unwrap();
    let item = &batch.items[0];
    assert_eq!(item.status, ImportItemStatus::Ready);
    assert_eq!(item.decision, ImportDecision::Reallocate);
    assert_eq!(item.destination_object_id.as_deref(), Some("object-ayaka"));
    assert_eq!(
        item.destination_path.as_deref(),
        Some("C:/Games/Genshin/Mods/character/Ayaka")
    );
    assert_eq!(item.analysis_ack_revision, Some(item.analysis_revision));
    assert_eq!(item.confidence_percentage, 92);
    assert_eq!(item.destination_suggestions.len(), 1);

    let forced_review = [CanonicalSuggestion {
        match_status: ImportMatchStatus::AutoMatched,
        ..canonical[0].clone()
    }];
    assert!(store_match_suggestions(
        &context.pool,
        "item-review-match",
        &forced_review,
        &destinations,
        &[],
        &ReviewGate {
            reasons: vec![
                crate::modules::ingestion::application::import_batch::types::ReviewReason {
                    code: ReviewReasonCode::PackageBundle,
                    diagnostic_code: None,
                }
            ],
        },
    )
    .await
    .unwrap());
    let refreshed = get_batch(&context.pool, "batch-review-match")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        refreshed.items[0].identity_match_status,
        ImportMatchStatus::NeedsReview
    );
    assert_eq!(
        refreshed.items[0].status,
        ImportItemStatus::AwaitingDestination
    );
    assert_eq!(refreshed.items[0].destination_path, None);
}

#[tokio::test]
async fn batch_commit_requires_review_marker_and_current_item_acknowledgment() {
    let context = init_test_db().await;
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
    create_batch(
        &context.pool,
        &CreateImportBatchRecord {
            id: "batch-review".to_string(),
            game_id: "gimi".to_string(),
            flow: ImportFlow::AutoImport,
            target_mode: TargetMode::Auto,
            target_object_id: None,
            target_subpath: None,
            source_archive_path: None,
        },
        &[NewImportItemRecord {
            id: "item-review".to_string(),
            source_kind: ImportSourceKind::Folder,
            source_path: "C:/Downloads/Ayaka".to_string(),
            staging_path: None,
            planned_name: "Ayaka".to_string(),
        }],
    )
    .await
    .unwrap();
    sqlx::query("UPDATE import_batches SET status = 'awaiting_review' WHERE id = 'batch-review'")
        .execute(&context.pool)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE import_jobs
         SET status = 'ready', analysis_revision = 1, identity_match_status = 'auto_matched',
             review_gate_json = '{\"reasons\":[{\"code\":\"package_bundle\",\"diagnosticCode\":null}]}'
         WHERE id = 'item-review'",
    )
        .execute(&context.pool)
        .await
        .unwrap();

    let item_ids = vec!["item-review".to_string()];
    assert!(
        !begin_batch_commit(&context.pool, "batch-review", &item_ids)
            .await
            .unwrap()
    );
    assert!(mark_batch_review_started(&context.pool, "batch-review")
        .await
        .unwrap());
    assert!(
        !begin_batch_commit(&context.pool, "batch-review", &item_ids)
            .await
            .unwrap()
    );
    sqlx::query(
        "UPDATE import_jobs SET analysis_ack_revision = analysis_revision WHERE id = 'item-review'",
    )
    .execute(&context.pool)
    .await
    .unwrap();
    assert!(begin_batch_commit(&context.pool, "batch-review", &item_ids)
        .await
        .unwrap());
}

#[tokio::test]
async fn transition_is_compare_and_swap_and_rejects_stale_state() {
    let context = init_test_db().await;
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
    create_batch(
        &context.pool,
        &CreateImportBatchRecord {
            id: "batch-1".to_string(),
            game_id: "gimi".to_string(),
            flow: ImportFlow::ReadyToMove,
            target_mode: TargetMode::Auto,
            target_object_id: None,
            target_subpath: None,
            source_archive_path: None,
        },
        &[NewImportItemRecord {
            id: "item-1".to_string(),
            source_kind: ImportSourceKind::ReadyToMove,
            source_path: "C:/Downloads/mods/Genshin/Ayaka".to_string(),
            staging_path: None,
            planned_name: "Ayaka".to_string(),
        }],
    )
    .await
    .unwrap();

    assert!(transition_item_status(
        &context.pool,
        "item-1",
        ImportItemStatus::Discovered,
        ImportItemStatus::Staged,
    )
    .await
    .unwrap());
    assert!(!transition_item_status(
        &context.pool,
        "item-1",
        ImportItemStatus::Discovered,
        ImportItemStatus::Staged,
    )
    .await
    .unwrap());
}

#[tokio::test]
async fn replacing_a_decision_clears_stale_canonical_identity() {
    let context = init_test_db().await;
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
    insert_test_object(
        &context.pool,
        &TestObjectFixture {
            id: "object-ayaka",
            game_id: "gimi",
            name: "Ayaka",
            folder_path: "Ayaka",
            object_type: "Character",
        },
    )
    .await
    .unwrap();
    create_batch(
        &context.pool,
        &CreateImportBatchRecord {
            id: "batch-decision".to_string(),
            game_id: "gimi".to_string(),
            flow: ImportFlow::AutoImport,
            target_mode: TargetMode::Auto,
            target_object_id: None,
            target_subpath: None,
            source_archive_path: None,
        },
        &[NewImportItemRecord {
            id: "item-decision".to_string(),
            source_kind: ImportSourceKind::Folder,
            source_path: "C:/Downloads/Ayaka".to_string(),
            staging_path: None,
            planned_name: "Ayaka".to_string(),
        }],
    )
    .await
    .unwrap();
    sqlx::query("UPDATE import_jobs SET status = 'awaiting_destination' WHERE id = ?")
        .bind("item-decision")
        .execute(&context.pool)
        .await
        .unwrap();

    assert!(store_decision(
        &context.pool,
        &SetImportItemDecisionInput {
            item_id: "item-decision".to_string(),
            decision: ImportDecision::CreateCanonical,
            destination_object_id: None,
            destination_path: Some("C:/Games/Genshin/Mods/Ayaka".to_string()),
            canonical_entry_key: Some("ayaka".to_string()),
            matched_alias: Some("Kamisato Ayaka".to_string()),
        },
        75,
        ConfidenceTier::High,
        &ReviewGate::default(),
    )
    .await
    .unwrap());
    assert!(store_decision(
        &context.pool,
        &SetImportItemDecisionInput {
            item_id: "item-decision".to_string(),
            decision: ImportDecision::Skip,
            destination_object_id: None,
            destination_path: None,
            canonical_entry_key: None,
            matched_alias: None,
        },
        0,
        ConfidenceTier::NoMatch,
        &ReviewGate::default(),
    )
    .await
    .unwrap());

    let stored: (Option<String>, Option<String>) =
        sqlx::query_as("SELECT match_entry_key, match_alias_name FROM import_jobs WHERE id = ?")
            .bind("item-decision")
            .fetch_one(&context.pool)
            .await
            .unwrap();
    assert_eq!(stored, (None, None));

    sqlx::query(
        "UPDATE import_jobs
         SET status = 'failed', result = 'target_conflict', error_msg = 'previous boom'
         WHERE id = ?",
    )
    .bind("item-decision")
    .execute(&context.pool)
    .await
    .unwrap();
    assert!(store_decision(
        &context.pool,
        &SetImportItemDecisionInput {
            item_id: "item-decision".to_string(),
            decision: ImportDecision::Skip,
            destination_object_id: None,
            destination_path: None,
            canonical_entry_key: None,
            matched_alias: None,
        },
        0,
        ConfidenceTier::NoMatch,
        &ReviewGate::default(),
    )
    .await
    .unwrap());
    let skipped_state: (String, Option<String>, Option<String>) =
        sqlx::query_as("SELECT status, result, error_msg FROM import_jobs WHERE id = ?")
            .bind("item-decision")
            .fetch_one(&context.pool)
            .await
            .unwrap();
    assert_eq!(skipped_state, ("skipped".to_string(), None, None));

    sqlx::query(
        "UPDATE import_jobs SET match_entry_key = 'ayaka', match_alias_name = 'Ayaka',
         destination_object_id = 'object-ayaka', match_object_id = 'object-ayaka',
         destination_path = 'C:/Mods/Ayaka', placed_path = 'C:/Mods/Ayaka/old-name'
         WHERE id = ?",
    )
    .bind("item-decision")
    .execute(&context.pool)
    .await
    .unwrap();
    assert!(
        rename_planned_item(&context.pool, "item-decision", "new-name")
            .await
            .unwrap()
    );
    let renamed: ClearedPlanFields = sqlx::query_as(
        "SELECT match_entry_key, match_alias_name, destination_object_id, match_object_id,
                destination_path, placed_path FROM import_jobs WHERE id = ?",
    )
    .bind("item-decision")
    .fetch_one(&context.pool)
    .await
    .unwrap();
    assert_eq!(renamed, (None, None, None, None, None, None));
}

#[tokio::test]
async fn refreshing_suggestions_invalidates_a_ready_decision() {
    let context = init_test_db().await;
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
    insert_test_object(
        &context.pool,
        &TestObjectFixture {
            id: "old-object",
            game_id: "gimi",
            name: "Old",
            folder_path: "Old",
            object_type: "Character",
        },
    )
    .await
    .unwrap();
    create_batch(
        &context.pool,
        &CreateImportBatchRecord {
            id: "batch-refresh".to_string(),
            game_id: "gimi".to_string(),
            flow: ImportFlow::AutoImport,
            target_mode: TargetMode::Auto,
            target_object_id: None,
            target_subpath: None,
            source_archive_path: None,
        },
        &[NewImportItemRecord {
            id: "item-refresh".to_string(),
            source_kind: ImportSourceKind::Folder,
            source_path: "C:/Downloads/Ayaka".to_string(),
            staging_path: None,
            planned_name: "DISABLED Ayaka".to_string(),
        }],
    )
    .await
    .unwrap();
    sqlx::query(
        "UPDATE import_jobs SET status = 'ready', decision = 'existing_target',
         destination_object_id = 'old-object', destination_path = 'C:/Mods/Old',
         match_entry_key = 'old-entry', match_alias_name = 'Old Alias',
         match_object_id = 'old-object', placed_path = 'C:/Mods/Old/DISABLED Ayaka',
         result = 'planned' WHERE id = 'item-refresh'",
    )
    .execute(&context.pool)
    .await
    .unwrap();

    assert!(store_match_suggestions(
        &context.pool,
        "item-refresh",
        &[],
        &[],
        &[],
        &ReviewGate::default(),
    )
    .await
    .unwrap());
    let refreshed = get_batch(&context.pool, "batch-refresh")
        .await
        .unwrap()
        .unwrap();
    let item = &refreshed.items[0];
    assert_eq!(item.status, ImportItemStatus::AwaitingDestination);
    assert_eq!(item.decision, ImportDecision::Pending);
    assert!(item.destination_object_id.is_none());
    assert!(item.destination_path.is_none());
    assert!(item.selected_entry_key.is_none());
    let placed_path: Option<String> =
        sqlx::query_scalar("SELECT placed_path FROM import_jobs WHERE id = 'item-refresh'")
            .fetch_one(&context.pool)
            .await
            .unwrap();
    assert!(placed_path.is_none());
}

#[tokio::test]
async fn successful_filesystem_rollback_restores_a_commit_item_to_ready() {
    let context = init_test_db().await;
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
    create_batch(
        &context.pool,
        &CreateImportBatchRecord {
            id: "batch-rollback".to_string(),
            game_id: "gimi".to_string(),
            flow: ImportFlow::AutoImport,
            target_mode: TargetMode::Auto,
            target_object_id: None,
            target_subpath: None,
            source_archive_path: None,
        },
        &[NewImportItemRecord {
            id: "item-rollback".to_string(),
            source_kind: ImportSourceKind::Folder,
            source_path: "C:/Downloads/Ayaka".to_string(),
            staging_path: None,
            planned_name: "DISABLED Ayaka".to_string(),
        }],
    )
    .await
    .unwrap();
    sqlx::query(
        "UPDATE import_jobs SET status = 'committing', decision = 'confirm',
         destination_path = 'C:/Mods/Ayaka', placed_path = 'C:/Mods/Ayaka/DISABLED Ayaka'
         WHERE id = 'item-rollback'",
    )
    .execute(&context.pool)
    .await
    .unwrap();

    restore_item_after_rollback(&context.pool, "item-rollback", "injected move failure")
        .await
        .unwrap();
    let item = get_batch(&context.pool, "batch-rollback")
        .await
        .unwrap()
        .unwrap()
        .items
        .remove(0);
    assert_eq!(item.status, ImportItemStatus::Ready);
    assert_eq!(item.destination_path.as_deref(), Some("C:/Mods/Ayaka"));
    assert_eq!(item.result.as_deref(), Some("rolled_back"));
    let placed_path: Option<String> =
        sqlx::query_scalar("SELECT placed_path FROM import_jobs WHERE id = 'item-rollback'")
            .fetch_one(&context.pool)
            .await
            .unwrap();
    assert!(placed_path.is_none());
}

#[tokio::test]
async fn interrupted_metadata_finalization_becomes_resumable_on_startup() {
    let context = init_test_db().await;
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
    create_batch(
        &context.pool,
        &CreateImportBatchRecord {
            id: "batch-recovery".to_string(),
            game_id: "gimi".to_string(),
            flow: ImportFlow::AutoImport,
            target_mode: TargetMode::Auto,
            target_object_id: None,
            target_subpath: None,
            source_archive_path: None,
        },
        &[NewImportItemRecord {
            id: "item-recovery".to_string(),
            source_kind: ImportSourceKind::Folder,
            source_path: "C:/Downloads/Ayaka".to_string(),
            staging_path: None,
            planned_name: "DISABLED Ayaka".to_string(),
        }],
    )
    .await
    .unwrap();
    sqlx::raw_sql(
        "UPDATE import_batches SET status = 'committing' WHERE id = 'batch-recovery';
         UPDATE import_jobs SET status = 'finalizing_metadata' WHERE id = 'item-recovery';",
    )
    .execute(&context.pool)
    .await
    .unwrap();

    assert!(
        recover_interrupted_batch_states(&context.pool)
            .await
            .unwrap()
            >= 1
    );
    let recovered = get_batch(&context.pool, "batch-recovery")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        recovered.status,
        crate::modules::ingestion::application::import_batch::types::ImportBatchStatus::Partial
    );
    assert_eq!(recovered.items[0].status, ImportItemStatus::MetadataPending);
}

#[tokio::test]
async fn startup_recovers_analysis_completed_commits_and_pending_ready_to_move_archives() {
    let context = init_test_db().await;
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
    for (batch_id, item_id, flow, staging_path) in [
        (
            "batch-analyzing",
            "item-analyzing",
            ImportFlow::AutoImport,
            None,
        ),
        (
            "batch-complete",
            "item-complete",
            ImportFlow::AutoImport,
            None,
        ),
        (
            "batch-archive",
            "item-archive",
            ImportFlow::ReadyToMove,
            Some("C:/App/import-staging/batch-archive/item-archive/extracted".to_string()),
        ),
        (
            "batch-direct-inbox",
            "item-direct-inbox",
            ImportFlow::ReadyToMove,
            None,
        ),
    ] {
        create_batch(
            &context.pool,
            &CreateImportBatchRecord {
                id: batch_id.to_string(),
                game_id: "gimi".to_string(),
                flow,
                target_mode: TargetMode::Auto,
                target_object_id: None,
                target_subpath: None,
                source_archive_path: None,
            },
            &[NewImportItemRecord {
                id: item_id.to_string(),
                source_kind: if flow == ImportFlow::ReadyToMove {
                    ImportSourceKind::ReadyToMove
                } else {
                    ImportSourceKind::Folder
                },
                source_path: format!("C:/Downloads/{item_id}.zip"),
                staging_path,
                planned_name: "DISABLED Ayaka".to_string(),
            }],
        )
        .await
        .unwrap();
    }
    sqlx::raw_sql(
        "UPDATE import_batches SET status = 'analyzing' WHERE id = 'batch-analyzing';
         UPDATE import_batches SET status = 'committing'
             WHERE id IN ('batch-complete', 'batch-archive', 'batch-direct-inbox');
         UPDATE import_jobs SET status = 'done'
             WHERE id IN ('item-complete', 'item-archive', 'item-direct-inbox');",
    )
    .execute(&context.pool)
    .await
    .unwrap();

    assert!(
        recover_interrupted_batch_states(&context.pool)
            .await
            .unwrap()
            >= 3
    );
    let analyzing = get_batch(&context.pool, "batch-analyzing")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        analyzing.status,
        crate::modules::ingestion::application::import_batch::types::ImportBatchStatus::Partial
    );
    let complete = get_batch(&context.pool, "batch-complete")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        complete.status,
        crate::modules::ingestion::application::import_batch::types::ImportBatchStatus::Done
    );
    let archive = get_batch(&context.pool, "batch-archive")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        archive.status,
        crate::modules::ingestion::application::import_batch::types::ImportBatchStatus::Partial
    );
    assert_eq!(archive.items[0].status, ImportItemStatus::Partial);
    assert_eq!(archive.items[0].result.as_deref(), Some("archive_pending"));
    let direct = get_batch(&context.pool, "batch-direct-inbox")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        direct.status,
        crate::modules::ingestion::application::import_batch::types::ImportBatchStatus::Partial
    );
    assert_eq!(direct.items[0].status, ImportItemStatus::Partial);
    assert_eq!(direct.items[0].result.as_deref(), Some("archive_pending"));
}

#[tokio::test]
async fn finish_batch_from_items_transitions_terminal_skipped_and_cancelled_batches() {
    let context = init_test_db().await;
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

    for (batch_id, statuses) in [
        ("batch-done-skip", vec![("i1", "done"), ("i2", "skipped")]),
        ("batch-all-skip", vec![("i3", "skipped")]),
        (
            "batch-all-cancel",
            vec![("i4", "cancelled"), ("i5", "cancelled")],
        ),
        ("batch-partial", vec![("i6", "done"), ("i7", "failed")]),
    ] {
        let items = statuses
            .iter()
            .map(|(id, _)| NewImportItemRecord {
                id: (*id).to_string(),
                source_kind: ImportSourceKind::ReadyToMove,
                source_path: format!("C:/Inbox/{id}"),
                staging_path: None,
                planned_name: format!("DISABLED {id}"),
            })
            .collect::<Vec<_>>();
        create_batch(
            &context.pool,
            &CreateImportBatchRecord {
                id: batch_id.to_string(),
                game_id: "gimi".to_string(),
                flow: ImportFlow::ReadyToMove,
                target_mode: TargetMode::Auto,
                target_object_id: None,
                target_subpath: None,
                source_archive_path: None,
            },
            &items,
        )
        .await
        .unwrap();
        for (item_id, status) in statuses {
            sqlx::query("UPDATE import_jobs SET status = ? WHERE id = ?")
                .bind(status)
                .bind(item_id)
                .execute(&context.pool)
                .await
                .unwrap();
        }
        super::finish_batch_from_items(&context.pool, batch_id)
            .await
            .unwrap();
    }

    assert_eq!(
        get_batch(&context.pool, "batch-done-skip")
            .await
            .unwrap()
            .unwrap()
            .status,
        crate::modules::ingestion::application::import_batch::types::ImportBatchStatus::Done
    );
    assert_eq!(
        get_batch(&context.pool, "batch-all-skip")
            .await
            .unwrap()
            .unwrap()
            .status,
        crate::modules::ingestion::application::import_batch::types::ImportBatchStatus::Done
    );
    assert_eq!(
        get_batch(&context.pool, "batch-all-cancel")
            .await
            .unwrap()
            .unwrap()
            .status,
        crate::modules::ingestion::application::import_batch::types::ImportBatchStatus::Cancelled
    );
    assert_eq!(
        get_batch(&context.pool, "batch-partial")
            .await
            .unwrap()
            .unwrap()
            .status,
        crate::modules::ingestion::application::import_batch::types::ImportBatchStatus::Partial
    );
}

#[tokio::test]
async fn restore_item_after_rollback_handles_reconciling_and_rejects_done() {
    let context = init_test_db().await;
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
    create_batch(
        &context.pool,
        &CreateImportBatchRecord {
            id: "batch-rb".to_string(),
            game_id: "gimi".to_string(),
            flow: ImportFlow::AutoImport,
            target_mode: TargetMode::Auto,
            target_object_id: None,
            target_subpath: None,
            source_archive_path: None,
        },
        &[
            NewImportItemRecord {
                id: "item-rec".to_string(),
                source_kind: ImportSourceKind::Folder,
                source_path: "C:/Inbox/ModA".to_string(),
                staging_path: None,
                planned_name: "DISABLED ModA".to_string(),
            },
            NewImportItemRecord {
                id: "item-done".to_string(),
                source_kind: ImportSourceKind::Folder,
                source_path: "C:/Inbox/ModB".to_string(),
                staging_path: None,
                planned_name: "DISABLED ModB".to_string(),
            },
        ],
    )
    .await
    .unwrap();
    sqlx::query("UPDATE import_jobs SET status = 'reconciling', placed_path = 'C:/Placed' WHERE id = 'item-rec'")
        .execute(&context.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE import_jobs SET status = 'done' WHERE id = 'item-done'")
        .execute(&context.pool)
        .await
        .unwrap();

    restore_item_after_rollback(&context.pool, "item-rec", "reconcile failed")
        .await
        .unwrap();
    let batch = get_batch(&context.pool, "batch-rb").await.unwrap().unwrap();
    assert_eq!(batch.items[0].status, ImportItemStatus::Ready);
    assert_eq!(batch.items[0].error.as_deref(), Some("reconcile failed"));
    let placed_path: Option<String> =
        sqlx::query_scalar("SELECT placed_path FROM import_jobs WHERE id = 'item-rec'")
            .fetch_one(&context.pool)
            .await
            .unwrap();
    assert!(placed_path.is_none());

    let missing = restore_item_after_rollback(&context.pool, "item-done", "should fail")
        .await
        .unwrap_err();
    assert!(matches!(missing, sqlx::Error::RowNotFound));
}

#[tokio::test]
async fn mod_inbox_queries_scope_game_handle_null_group_id_and_fetch_resumable() {
    let context = init_test_db().await;
    for id in ["gimi", "hsr"] {
        insert_test_game(
            &context.pool,
            &TestGameFixture {
                id,
                name: id,
                game_type: crate::modules::games::api::domain::models::GameType::Gimi,
                path: &format!("C:/Games/{id}"),
                mods_path: Some(&format!("C:/Games/{id}/Mods")),
            },
        )
        .await
        .unwrap();
    }
    create_batch(
        &context.pool,
        &CreateImportBatchRecord {
            id: "b-gimi-old".to_string(),
            game_id: "gimi".to_string(),
            flow: ImportFlow::ReadyToMove,
            target_mode: TargetMode::Auto,
            target_object_id: None,
            target_subpath: None,
            source_archive_path: None,
        },
        &[NewImportItemRecord {
            id: "j-gimi".to_string(),
            source_kind: ImportSourceKind::ReadyToMove,
            source_path: "C:/Inbox/Pack.zip".to_string(),
            staging_path: None,
            planned_name: "DISABLED Pack".to_string(),
        }],
    )
    .await
    .unwrap();
    sqlx::query(
        "UPDATE import_jobs
         SET source_group_id = NULL, status = 'done', placed_path = 'C:/Games/gimi/Mods/Pack',
             processed_source_path = 'C:/Inbox/Processed/Pack.zip', source_processed_at = CURRENT_TIMESTAMP
         WHERE id = 'j-gimi'",
    )
    .execute(&context.pool)
    .await
    .unwrap();
    sqlx::query("UPDATE import_batches SET status = 'done' WHERE id = 'b-gimi-old'")
        .execute(&context.pool)
        .await
        .unwrap();

    // Active HSR batch using same-case/mixed-case source path checks NOCASE & latest resumable
    create_batch(
        &context.pool,
        &CreateImportBatchRecord {
            id: "b-hsr-active".to_string(),
            game_id: "hsr".to_string(),
            flow: ImportFlow::ReadyToMove,
            target_mode: TargetMode::Auto,
            target_object_id: None,
            target_subpath: None,
            source_archive_path: None,
        },
        &[NewImportItemRecord {
            id: "j-hsr".to_string(),
            source_kind: ImportSourceKind::ReadyToMove,
            source_path: "C:/Inbox/ActiveMod.zip".to_string(),
            staging_path: None,
            planned_name: "DISABLED ActiveMod".to_string(),
        }],
    )
    .await
    .unwrap();

    assert!(super::get_latest_resumable_batch(&context.pool, "gimi")
        .await
        .unwrap()
        .is_none());
    let hsr_resumable = super::get_latest_resumable_batch(&context.pool, "hsr")
        .await
        .unwrap()
        .expect("hsr should have active resumable batch");
    assert_eq!(hsr_resumable.id, "b-hsr-active");

    let active_matches = super::list_active_mod_inbox_sources_for_paths(
        &context.pool,
        "hsr",
        &["c:/inbox/activemod.zip".to_string()],
    )
    .await
    .unwrap();
    assert_eq!(active_matches.len(), 1);
    assert_eq!(active_matches[0].batch_id, "b-hsr-active");

    // Cross-game delete does NOT affect gimi's row, while gimi delete marks NULL source_group_id row.
    assert_eq!(
        super::mark_mod_inbox_source_deleted(&context.pool, "hsr", "j-gimi")
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        super::mark_mod_inbox_source_deleted(&context.pool, "gimi", "j-gimi")
            .await
            .unwrap(),
        1
    );

    let hsr_history = super::list_mod_inbox_history_rows(&context.pool, "hsr")
        .await
        .unwrap();
    assert!(hsr_history.is_empty());
    let gimi_history = super::list_mod_inbox_history_rows(&context.pool, "gimi")
        .await
        .unwrap();
    assert_eq!(gimi_history.len(), 1);
    assert_eq!(gimi_history[0].source_group_id, "j-gimi");
    assert!(gimi_history[0].source_deleted_at.is_some());
}

#[tokio::test]
async fn cancel_batch_rejects_partial_or_done_items_and_cancels_pending_batch() {
    let context = init_test_db().await;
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

    for (batch_id, item_id, status) in [
        ("batch-with-partial", "job-partial", "partial"),
        ("batch-with-done", "job-done", "done"),
    ] {
        create_batch(
            &context.pool,
            &CreateImportBatchRecord {
                id: batch_id.to_string(),
                game_id: "gimi".to_string(),
                flow: ImportFlow::AutoImport,
                target_mode: TargetMode::Auto,
                target_object_id: None,
                target_subpath: None,
                source_archive_path: None,
            },
            &[NewImportItemRecord {
                id: item_id.to_string(),
                source_kind: ImportSourceKind::Folder,
                source_path: format!("C:/Inbox/{item_id}"),
                staging_path: None,
                planned_name: item_id.to_string(),
            }],
        )
        .await
        .unwrap();
        sqlx::query("UPDATE import_jobs SET status = ? WHERE id = ?")
            .bind(status)
            .bind(item_id)
            .execute(&context.pool)
            .await
            .unwrap();
        assert!(!super::cancel_batch(&context.pool, batch_id).await.unwrap());
        let batch = get_batch(&context.pool, batch_id).await.unwrap().unwrap();
        assert_ne!(
            batch.status,
            crate::modules::ingestion::application::import_batch::types::ImportBatchStatus::Cancelled
        );
    }

    create_batch(
        &context.pool,
        &CreateImportBatchRecord {
            id: "batch-cancellable".to_string(),
            game_id: "gimi".to_string(),
            flow: ImportFlow::AutoImport,
            target_mode: TargetMode::Auto,
            target_object_id: None,
            target_subpath: None,
            source_archive_path: None,
        },
        &[NewImportItemRecord {
            id: "job-cancellable".to_string(),
            source_kind: ImportSourceKind::Folder,
            source_path: "C:/Inbox/job-cancellable".to_string(),
            staging_path: None,
            planned_name: "job-cancellable".to_string(),
        }],
    )
    .await
    .unwrap();
    assert!(super::cancel_batch(&context.pool, "batch-cancellable")
        .await
        .unwrap());
    let cancelled = get_batch(&context.pool, "batch-cancellable")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        cancelled.status,
        crate::modules::ingestion::application::import_batch::types::ImportBatchStatus::Cancelled
    );
}
