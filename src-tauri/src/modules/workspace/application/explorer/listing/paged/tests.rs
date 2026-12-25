use super::*;
use crate::modules::workspace::domain::workspace::WorkspaceExplorerSortOrder;
use rayon::slice::ParallelSliceMut;

fn query(sort_field: WorkspaceExplorerSortField) -> WorkspaceExplorerQuery {
    WorkspaceExplorerQuery {
        game_id: "game".to_string(),
        explorer_sub_path: None,
        search_query: None,
        sort_field,
        sort_order: WorkspaceExplorerSortOrder::Asc,
        safety_filter: WorkspaceExplorerSafetyFilter::All,
    }
}

fn candidate(name: &str, modified_at: u64, size_bytes: u64) -> ListingCandidate {
    ListingCandidate {
        path: PathBuf::from(name),
        filesystem_identity: Some(format!("fixture:{name}")),
        sort_key: CandidateSortKey {
            is_enabled: true,
            is_favorite: false,
            is_container: false,
            name_key: name.to_string(),
            modified_at,
            size_bytes,
            path_key: name.to_string(),
        },
        state: ChildListingState::default(),
    }
}

fn page_input(
    query: WorkspaceExplorerQuery,
    page_size: u32,
    cursor: Option<String>,
) -> WorkspaceExplorerPageInput {
    WorkspaceExplorerPageInput {
        query,
        cursor,
        page_size,
    }
}

fn create_folders(root: &Path, names: &[&str]) {
    for name in names {
        std::fs::create_dir(root.join(name)).expect("create test folder");
    }
}

fn test_page(
    mods_path: String,
    input: WorkspaceExplorerPageInput,
    index: PagedListingIndex,
) -> WorkspaceExplorerPage {
    let resolved = resolve_listing_target(&mods_path, input.query.explorer_sub_path.as_deref())
        .expect("resolve target");
    let fingerprint = query_fingerprint(&input.query).expect("query fingerprint");
    let cursor = input
        .cursor
        .as_deref()
        .map(|cursor| decode_cursor(cursor, &fingerprint).expect("decode cursor"));
    let page = if let Some(cursor) = cursor {
        build_cached_workspace_explorer_page(mods_path, input, resolved, cursor)
    } else {
        build_first_workspace_explorer_page(mods_path, input, resolved, index, fingerprint, None)
    };
    page.expect("build page").into_page()
}

#[test]
fn enabled_sorts_before_disabled_even_when_disabled_is_pinned() {
    let mut disabled_pinned = candidate("alpha_pinned_disabled", 0, 0);
    disabled_pinned.sort_key.is_enabled = false;
    disabled_pinned.sort_key.is_favorite = true;
    let mut enabled_regular = candidate("zeta_enabled", 0, 0);
    enabled_regular.sort_key.is_enabled = true;
    enabled_regular.sort_key.is_favorite = false;
    let q = query(WorkspaceExplorerSortField::Name);
    assert_eq!(
        compare_candidates(&enabled_regular, &disabled_pinned, &q),
        std::cmp::Ordering::Less,
    );
}

#[test]
fn cursor_round_trip_is_query_bound_and_stable() {
    let query = query(WorkspaceExplorerSortField::Name);
    let fingerprint = query_fingerprint(&query).expect("fingerprint");
    let cursor = encode_cursor(&fingerprint, "snapshot", 2).expect("cursor");

    let decoded = decode_cursor(&cursor, &fingerprint).expect("decode cursor");
    assert_eq!(decoded.snapshot_id, "snapshot");
    assert_eq!(decoded.offset, 2);

    let changed = query_fingerprint(&WorkspaceExplorerQuery {
        search_query: Some("other".to_string()),
        ..query
    })
    .expect("changed fingerprint");
    assert!(matches!(
        decode_cursor(&cursor, &changed),
        Err(AppError::ExplorerSnapshotExpired)
    ));
}

#[test]
fn superseded_first_page_build_stops_before_snapshot_publication() {
    let temp = tempfile::tempdir().expect("temp directory");
    create_folders(temp.path(), &["alpha"]);
    let mods_path = temp.path().to_string_lossy().into_owned();
    let input = page_input(query(WorkspaceExplorerSortField::Name), 1, None);
    let resolved = resolve_listing_target(&mods_path, None).expect("resolve target");
    let fingerprint = query_fingerprint(&input.query).expect("query fingerprint");
    let token = Arc::new(AtomicBool::new(false));

    assert!(matches!(
        build_first_workspace_explorer_page(
            mods_path,
            input,
            resolved,
            PagedListingIndex::default(),
            fingerprint,
            Some(token),
        ),
        Err(AppError::ExplorerSnapshotExpired)
    ));
}

#[test]
fn sort_is_deterministic_for_equal_primary_values() {
    let query = query(WorkspaceExplorerSortField::SizeBytes);
    let mut candidates = [candidate("bravo", 1, 10), candidate("alpha", 2, 10)];
    candidates.sort_by(|left, right| compare_candidates(left, right, &query));

    assert_eq!(candidates[0].sort_key.name_key, "alpha");
    assert_eq!(candidates[1].sort_key.name_key, "bravo");
}

#[test]
fn cursor_reuses_a_stable_snapshot_when_directory_contents_change() {
    let temp = tempfile::tempdir().expect("temp directory");
    create_folders(temp.path(), &["alpha", "bravo", "charlie", "delta"]);
    let mods_path = temp.path().to_string_lossy().into_owned();
    let query = query(WorkspaceExplorerSortField::Name);
    let first = test_page(
        mods_path.clone(),
        page_input(query.clone(), 2, None),
        PagedListingIndex::default(),
    );
    assert_eq!(
        first
            .items
            .iter()
            .map(|item| item.name.as_str())
            .collect::<Vec<_>>(),
        vec!["alpha", "bravo"]
    );

    create_folders(temp.path(), &["baker"]);
    let second = test_page(
        mods_path,
        page_input(query, 2, first.next_cursor),
        PagedListingIndex::default(),
    );
    assert_eq!(second.listing_revision, first.listing_revision);
    assert_eq!(
        second
            .items
            .iter()
            .map(|item| item.name.as_str())
            .collect::<Vec<_>>(),
        vec!["charlie", "delta"]
    );
}

#[test]
fn page_size_is_bounded() {
    let temp = tempfile::tempdir().expect("temp directory");
    for index in 0..=MAX_EXPLORER_PAGE_SIZE {
        std::fs::create_dir(temp.path().join(format!("folder-{index:03}")))
            .expect("create test folder");
    }
    let page = test_page(
        temp.path().to_string_lossy().into_owned(),
        page_input(query(WorkspaceExplorerSortField::Name), u32::MAX, None),
        PagedListingIndex::default(),
    );

    assert_eq!(page.items.len(), MAX_EXPLORER_PAGE_SIZE as usize);
    assert!(page.next_cursor.is_some());
}

#[test]
fn search_sort_and_safety_filter_run_before_pagination() {
    let temp = tempfile::tempdir().expect("temp directory");
    create_folders(temp.path(), &["alpha", "beta", "gamma"]);
    let mods_path = temp.path().to_string_lossy().into_owned();
    let alpha_key = folder_path_key(
        &temp.path().join("alpha").to_string_lossy(),
        Some(&mods_path),
    );
    let beta_key = folder_path_key(
        &temp.path().join("beta").to_string_lossy(),
        Some(&mods_path),
    );
    let index = PagedListingIndex::from_states(vec![
        (alpha_key, false, true, false),
        (beta_key, false, false, true),
    ]);
    let page = test_page(
        mods_path,
        page_input(
            WorkspaceExplorerQuery {
                search_query: Some("a".to_string()),
                sort_order: WorkspaceExplorerSortOrder::Desc,
                safety_filter: WorkspaceExplorerSafetyFilter::Safe,
                ..query(WorkspaceExplorerSortField::Name)
            },
            1,
            None,
        ),
        index,
    );

    assert_eq!(page.total_matching, 2);
    assert_eq!(page.items[0].name, "gamma");
    assert!(page.next_cursor.is_some());
}

#[test]
fn all_matching_selection_resolves_exclusions_without_client_path_expansion() {
    let temp = tempfile::tempdir().expect("temp directory");
    create_folders(temp.path(), &["alpha", "bravo", "charlie"]);
    let mods_path = temp.path().to_string_lossy().into_owned();
    let excluded = temp.path().join("bravo").to_string_lossy().into_owned();
    let page = test_page(
        mods_path,
        page_input(query(WorkspaceExplorerSortField::Name), 2, None),
        PagedListingIndex::default(),
    );
    create_folders(temp.path(), &["delta"]);
    let input = WorkspaceExplorerSelectionInput {
        query: query(WorkspaceExplorerSortField::Name),
        listing_revision: page.listing_revision.clone(),
        selection: WorkspaceExplorerSelection::AllMatching {
            excluded_paths: vec![excluded],
        },
    };
    let snapshot = get_listing_snapshot(&page.listing_revision).expect("listing snapshot");
    let result = resolve_workspace_explorer_selection_blocking(input, snapshot).expect("selection");

    assert_eq!(result.paths.len(), 2);
    assert_eq!(result.expected_identities.len(), 2);
    assert_eq!(
        result
            .paths
            .iter()
            .filter_map(|path| Path::new(path).file_name()?.to_str())
            .collect::<Vec<_>>(),
        vec!["alpha", "charlie"]
    );
}

#[test]
fn snapshot_identity_rejects_a_replacement_at_the_same_path() {
    let temp = tempfile::tempdir().expect("temp directory");
    create_folders(temp.path(), &["alpha"]);
    let mods_path = temp.path().to_string_lossy().into_owned();
    let page = test_page(
        mods_path.clone(),
        page_input(query(WorkspaceExplorerSortField::Name), 1, None),
        PagedListingIndex::default(),
    );
    let input = WorkspaceExplorerSelectionInput {
        query: query(WorkspaceExplorerSortField::Name),
        listing_revision: page.listing_revision.clone(),
        selection: WorkspaceExplorerSelection::AllMatching {
            excluded_paths: Vec::new(),
        },
    };
    let snapshot = get_listing_snapshot(&page.listing_revision).expect("listing snapshot");
    let resolved =
        resolve_workspace_explorer_selection_blocking(input, snapshot).expect("selection");
    let selected_path = temp.path().join("alpha");
    std::fs::remove_dir(&selected_path).expect("remove original folder");
    std::fs::create_dir(&selected_path).expect("create replacement folder");

    assert!(matches!(
        validate_workspace_explorer_selection_identities(&resolved.expected_identities),
        Err(AppError::ExplorerSnapshotExpired)
    ));
}

#[test]
fn cached_page_rejects_a_replacement_at_the_same_path() {
    let temp = tempfile::tempdir().expect("temp directory");
    create_folders(temp.path(), &["alpha", "bravo"]);
    let mods_path = temp.path().to_string_lossy().into_owned();
    let query = query(WorkspaceExplorerSortField::Name);
    let first = test_page(
        mods_path.clone(),
        page_input(query.clone(), 1, None),
        PagedListingIndex::default(),
    );
    let cursor_value = first.next_cursor.expect("second page cursor");
    let fingerprint = query_fingerprint(&query).expect("fingerprint");
    let cursor = decode_cursor(&cursor_value, &fingerprint).expect("cursor");
    let replacement = temp.path().join("bravo");
    std::fs::remove_dir(&replacement).expect("remove original folder");
    std::fs::create_dir(&replacement).expect("create replacement folder");
    let resolved = resolve_listing_target(&mods_path, None).expect("resolve target");

    assert!(matches!(
        build_cached_workspace_explorer_page(
            mods_path,
            page_input(query, 1, Some(cursor_value)),
            resolved,
            cursor,
        ),
        Err(AppError::ExplorerSnapshotExpired)
    ));
}

#[test]
fn missing_listing_revision_is_a_typed_recoverable_error() {
    assert!(matches!(
        get_listing_snapshot("missing-listing-revision"),
        Err(AppError::ExplorerSnapshotExpired)
    ));
}

#[test]
fn oversized_listing_is_rejected_before_it_can_exceed_the_snapshot_bound() {
    assert!(matches!(
        ensure_listing_snapshot_capacity(MAX_CACHED_LISTING_CANDIDATES + 1),
        Err(AppError::Validation(message)) if message.contains("narrow the search")
    ));
}

/// Perf harness, not a CI timing gate. It exercises the 100k candidate
/// sort and memory estimator without creating 100k filesystem entries.
///
/// cargo test --lib benchmark_100k_listing_candidates -- --ignored --nocapture
#[test]
#[ignore = "manual 100k explorer benchmark"]
fn benchmark_100k_listing_candidates() {
    const COUNT: usize = 100_000;
    const SAMPLES: usize = 5;
    let query = query(WorkspaceExplorerSortField::Name);
    let base = (0..COUNT)
        .rev()
        .map(|index| candidate(&format!("mod-{index:06}"), index as u64, index as u64))
        .collect::<Vec<_>>();
    let estimated_bytes = estimate_listing_candidates_bytes(&base);
    let mut samples = Vec::with_capacity(SAMPLES);
    for _ in 0..SAMPLES {
        let mut candidates = base.clone();
        let started = std::time::Instant::now();
        candidates.par_sort_unstable_by(|left, right| compare_candidates(left, right, &query));
        samples.push(started.elapsed());
        assert_eq!(candidates.len(), COUNT);
    }
    samples.sort_unstable();
    let p50 = samples[SAMPLES / 2];
    let p95 = samples[SAMPLES - 1];
    println!(
            "workspace_explorer_100k: candidates={COUNT} estimated_bytes={estimated_bytes} p50={p50:?} p95={p95:?}"
        );
}

#[test]
fn disabled_ancestor_navigation_and_context_classify_unindexed_mod_folders() {
    let temp = tempfile::tempdir().expect("temp directory");
    let disabled_parent = temp.path().join("DISABLED PackParent");
    let variant_dir = disabled_parent.join("VariantRoot");
    let textures_dir = variant_dir.join("Textures");
    let free_child_dir = variant_dir.join("AltOption");
    std::fs::create_dir_all(&textures_dir).expect("create textures dir");
    std::fs::create_dir_all(&free_child_dir).expect("create alt dir");
    std::fs::write(
        variant_dir.join("variant.ini"),
        "[TextureOverrideBody]\nfilename = ./Textures/body.dds\n",
    )
    .expect("write variant ini");

    let resolved = resolve_listing_target(
        &temp.path().to_string_lossy(),
        Some("PackParent/VariantRoot"),
    )
    .expect("resolve multi-segment disabled ancestor target");
    assert_eq!(resolved.target, variant_dir);
    assert_eq!(
            crate::modules::workspace::application::workspace_read_model::selection::resolve_existing_dir_under(
                temp.path(),
                "PackParent/VariantRoot",
            ),
            Some(variant_dir.clone())
        );

    let context = build_workspace_explorer_context(
        &temp.path().to_string_lossy(),
        Some("PackParent/VariantRoot"),
        resolve_listing_target(
            &temp.path().to_string_lossy(),
            Some("PackParent/VariantRoot"),
        )
        .expect("resolve context target"),
    )
    .expect("build context");
    assert_eq!(context.self_node_type.as_deref(), Some("ModPackRoot"));
    assert!(context.self_is_mod);
    assert_eq!(context.ancestor_disabled_by.as_deref(), Some("PackParent"));
    assert_eq!(
        context.ancestor_disabled_path.as_deref(),
        Some(disabled_parent.to_string_lossy().as_ref())
    );

    let page = test_page(
        temp.path().to_string_lossy().into_owned(),
        page_input(
            WorkspaceExplorerQuery {
                game_id: "game".to_string(),
                explorer_sub_path: Some("PackParent/VariantRoot".to_string()),
                search_query: None,
                sort_field: WorkspaceExplorerSortField::Name,
                sort_order: WorkspaceExplorerSortOrder::Asc,
                safety_filter: WorkspaceExplorerSafetyFilter::All,
            },
            10,
            None,
        ),
        PagedListingIndex::default(),
    );

    let textures_node = page
        .items
        .iter()
        .find(|item| item.folder_name == "Textures")
        .expect("Textures child");
    assert_eq!(textures_node.node_type, "InternalAssets");
    assert!(!textures_node.can_navigate);

    let alt_node = page
        .items
        .iter()
        .find(|item| item.folder_name == "AltOption")
        .expect("AltOption child");
    assert_eq!(alt_node.node_type, "ContainerFolder");
    assert!(alt_node.can_navigate);
}

#[test]
fn cursor_rejects_version_mismatch_fingerprint_mismatch_and_invalid_encoding() {
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use base64::Engine;

    let q = query(WorkspaceExplorerSortField::Name);
    let fp = query_fingerprint(&q).expect("fingerprint");

    let wrong_version = ExplorerCursor {
        version: CURSOR_VERSION.wrapping_add(1),
        query_fingerprint: fp.clone(),
        snapshot_id: "snap".to_string(),
        offset: 10,
    };
    let wrong_version_encoded =
        URL_SAFE_NO_PAD.encode(serde_json::to_vec(&wrong_version).expect("serialize"));
    assert!(matches!(
        decode_cursor(&wrong_version_encoded, &fp),
        Err(AppError::ExplorerSnapshotExpired)
    ));

    let valid_cursor = encode_cursor(&fp, "snap", 10).expect("encode");
    assert!(matches!(
        decode_cursor(&valid_cursor, "different-fingerprint"),
        Err(AppError::ExplorerSnapshotExpired)
    ));
    assert!(matches!(
        decode_cursor("not-valid-base64!!!", &fp),
        Err(AppError::ExplorerSnapshotExpired)
    ));
}

#[test]
fn desc_sort_reverses_primary_and_name_tie_while_keeping_enabled_first() {
    let q_desc = WorkspaceExplorerQuery {
        sort_order: WorkspaceExplorerSortOrder::Desc,
        ..query(WorkspaceExplorerSortField::SizeBytes)
    };
    let mut small_enabled = candidate("alpha", 0, 100);
    small_enabled.sort_key.is_enabled = true;
    let mut large_enabled_a = candidate("alpha_tie", 0, 500);
    large_enabled_a.sort_key.is_enabled = true;
    let mut large_enabled_z = candidate("zeta_tie", 0, 500);
    large_enabled_z.sort_key.is_enabled = true;
    let mut huge_disabled = candidate("omega", 0, 9999);
    huge_disabled.sort_key.is_enabled = false;

    let mut list = [
        huge_disabled,
        small_enabled,
        large_enabled_a,
        large_enabled_z,
    ];
    list.sort_by(|l, r| compare_candidates(l, r, &q_desc));

    let names: Vec<&str> = list.iter().map(|c| c.sort_key.name_key.as_str()).collect();
    assert_eq!(names, vec!["zeta_tie", "alpha_tie", "alpha", "omega"]);
}

#[test]
fn physical_path_key_normalizes_windows_separators_and_casing() {
    let win = Path::new(r"E:\Games\Mods\Raiden\CoolSkin");
    let posix = Path::new("e:/games/mods/raiden/coolskin");
    assert_eq!(physical_path_key(win), "e:/games/mods/raiden/coolskin");
    assert_eq!(physical_path_key(win), physical_path_key(posix));
}
