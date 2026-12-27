use super::*;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tempfile::TempDir;

async fn file_backed_test_pool(database_path: &Path) -> SqlitePool {
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(database_path)
                .create_if_missing(true),
        )
        .await
        .expect("create file-backed test database");
    sqlx::migrate!("./migrations")
        .run(&pool)
        .await
        .expect("migrate file-backed test database");
    crate::modules::system::adapters::sqlite::utils::unicode_keys::ensure_unicode_keys(&pool)
        .await
        .expect("backfill unicode keys");
    pool
}

fn published_generation_dir(mods_path: &Path) -> PathBuf {
    let emmm_data = mods_path.join(".emmm_data");
    let manifest = read_manifest(&emmm_data).expect("published manifest");
    emmm_data
        .join(KEYVIEWER_RESOURCE_ROOT)
        .join(manifest.generation_id)
}

fn install_gimi_runtime_catalog(app_data_dir: &Path) {
    let catalog = r#"{
            "entries": [{
                "name": "Arlecchino",
                "object_type": "Character",
                "runtime_targets": [{
                    "variant": "Default",
                    "component": "Body",
                    "resource_kind": "position_vb",
                    "hash": "A1B2C3D4",
                    "provenance": {
                        "source_repo": "github.com/example/catalog",
                        "commit": "fixture",
                        "path": "gimi/arlecchino/hash.json"
                    }
                }]
            }]
        }"#;
    install_gimi_catalog_json(app_data_dir, catalog);
}

fn install_gimi_catalog_json(app_data_dir: &Path, catalog: &str) {
    let pack_dir = app_data_dir.join("asset-pack");
    std::fs::create_dir_all(&pack_dir).expect("create fixture catalog directory");
    std::fs::write(pack_dir.join("gimi.json"), catalog).expect("write fixture catalog");
    let checksum = format!("{:x}", sha2::Sha256::digest(catalog.as_bytes()));
    let manifest = serde_json::json!({
        "id": "fixture-catalog",
        "version": "2026.09.14",
        "author": "EMMM test",
        "source": "https://example.invalid/catalog",
        "catalogs": { "gimi": { "path": "gimi.json", "sha256": checksum } }
    });
    std::fs::write(
        pack_dir.join("manifest.json"),
        serde_json::to_vec(&manifest).expect("serialize fixture manifest"),
    )
    .expect("write fixture manifest");
}

struct CompositionFixture {
    _temp: TempDir,
    pool: SqlitePool,
    game_id: String,
    mods_root: PathBuf,
    first_mod_id: String,
    second_mod_id: String,
    third_mod_id: String,
    first_ini: PathBuf,
    second_ini: PathBuf,
    third_ini: PathBuf,
    capabilities: harvester::HarvestCapabilities,
}

impl CompositionFixture {
    fn change(
        &self,
        mod_id: &str,
        folder_path: &str,
        outcome: RuntimeModOutcome,
    ) -> RuntimeModChange {
        RuntimeModChange {
            mod_id: mod_id.to_string(),
            folder_path: ModFolderPath::from_stored(folder_path),
            outcome,
        }
    }
}

fn current_generation() -> Result<bool, AppError> {
    Ok(true)
}

async fn composition_fixture(game_id: &str) -> CompositionFixture {
    let temp = TempDir::new().unwrap();
    let pool = file_backed_test_pool(&temp.path().join("app.db")).await;
    let importer = temp.path().join("importer");
    let mods_root = importer.join("Mods");
    let first_dir = mods_root.join("Parent").join("Mod A");
    let second_dir = mods_root.join("Parent").join("Mod B");
    let third_dir = mods_root.join("Other").join("Mod C");
    std::fs::create_dir_all(&first_dir).unwrap();
    std::fs::create_dir_all(&second_dir).unwrap();
    std::fs::create_dir_all(&third_dir).unwrap();
    let first_ini = first_dir.join("mod.ini");
    let second_ini = second_dir.join("mod.ini");
    let third_ini = third_dir.join("mod.ini");
    std::fs::write(
        &first_ini,
        "[TextureOverrideFirstPosition]\nhash = 11111111\nvb0 = ResourceFirst\n",
    )
    .unwrap();
    std::fs::write(
        &second_ini,
        "[TextureOverrideSecondPosition]\nhash = 22222222\nvb0 = ResourceSecond\n",
    )
    .unwrap();
    std::fs::write(
        &third_ini,
        "[TextureOverrideThirdPosition]\nhash = 33333333\nvb0 = ResourceThird\n",
    )
    .unwrap();
    let importer_path = importer.to_string_lossy().into_owned();
    let mods_path = mods_root.to_string_lossy().into_owned();
    crate::test_utils::insert_test_game(
        &pool,
        &crate::test_utils::TestGameFixture {
            id: game_id,
            name: "GIMI",
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: &importer_path,
            mods_path: Some(&mods_path),
        },
    )
    .await
    .unwrap();
    let first_mod_id = format!("{game_id}-a");
    let second_mod_id = format!("{game_id}-b");
    let third_mod_id = format!("{game_id}-c");
    for (id, name, folder_path) in [
        (&first_mod_id, "Mod A", "Parent/Mod A"),
        (&second_mod_id, "Mod B", "Parent/Mod B"),
        (&third_mod_id, "Mod C", "Other/Mod C"),
    ] {
        crate::test_utils::insert_test_mod(
            &pool,
            &crate::test_utils::TestModFixture {
                id,
                game_id,
                object_id: None,
                actual_name: name,
                folder_path,
                status: crate::modules::games::api::domain::models::ItemStatus::Enabled,
                is_safe: true,
                object_type: Some("Other"),
                mods_path: Some(&mods_path),
            },
        )
        .await
        .unwrap();
    }
    CompositionFixture {
        _temp: temp,
        pool,
        game_id: game_id.to_string(),
        mods_root,
        first_mod_id,
        second_mod_id,
        third_mod_id,
        first_ini,
        second_ini,
        third_ini,
        capabilities: harvester::HarvestCapabilities::from_callback_slots(["vb0"]),
    }
}

async fn overlay_fixture(game_id: &str) -> CompositionFixture {
    let fixture = composition_fixture(game_id).await;
    let importer = fixture.mods_root.parent().unwrap();
    let core = importer.join("Core/GIMI");
    std::fs::create_dir_all(&core).unwrap();
    std::fs::write(
        importer.join("d3dx.ini"),
        "[Include]\ninclude_recursive = Mods\ninclude = Core/GIMI/main.ini\n",
    )
    .unwrap();
    std::fs::write(
            core.join("main.ini"),
            "namespace = GIMIv8\nResourceText = null\nResourceTextParams = null\n[CommandListPrintText]\nchecktextureoverride = vb0\nchecktextureoverride = ib\nchecktextureoverride = ps-t0\n",
        )
        .unwrap();
    fixture
}

fn overlay_context(fixture: &CompositionFixture) -> PostApplyContext {
    PostApplyContext {
        pool: fixture.pool.clone(),
        game_id: fixture.game_id.clone(),
        mods_path: fixture.mods_root.clone(),
        hotkeys: HotkeyConfig {
            preset_status_overlay_enabled: true,
            ..HotkeyConfig::default()
        },
        keyviewer: KeyViewerConfig::default(),
        safe_mode: false,
        status_fields: None,
    }
}

#[tokio::test]
async fn keyviewer_matches_only_the_observed_catalog_draw_context() {
    let fixture = overlay_fixture("kv-draw-context").await;
    std::fs::write(
            &fixture.first_ini,
            "[TextureOverrideFirst]\nhash = a1b2c3d4\nib = ResourceIndex\nmatch_first_index = 0\n[KeyGeneric]\nkey = F1\n",
        )
        .unwrap();
    let entries = [0, 100].into_iter().enumerate().map(|(index, first_index)| {
            serde_json::json!({
                "name": if index == 0 { "Character A" } else { "Character B" },
                "object_type": "Character",
                "runtime_targets": [{
                    "variant": "Default", "resource_kind": "index_buffer",
                    "hash": "a1b2c3d4", "slot": "ib", "match_first_index": first_index,
                    "provenance": { "source_repo": "fixture", "commit": "fixture", "path": "hash.json" }
                }]
            })
        }).collect::<Vec<_>>();
    install_gimi_catalog_json(
        fixture._temp.path(),
        &serde_json::json!({ "entries": entries }).to_string(),
    );
    run_post_apply_tasks(overlay_context(&fixture))
        .await
        .unwrap();
    let entrypoint =
        std::fs::read_to_string(fixture.mods_root.join(".emmm_data/KeyViewer.ini")).unwrap();
    assert!(entrypoint.contains("TextureOverride_EMMMv1_Character_A_"));
    assert!(!entrypoint.contains("TextureOverride_EMMMv1_Character_B_"));
    let text = std::fs::read_to_string(
        published_generation_dir(&fixture.mods_root).join("keybinds/active/character_000.txt"),
    )
    .unwrap();
    assert!(text.contains("F1"), "{text}");
    fixture.pool.close().await;
}

#[tokio::test]
async fn keyviewer_keeps_distinct_sources_for_duplicate_panel_names() {
    for catalog_collision in [false, true] {
        let fixture = overlay_fixture(&format!("kv-panel-names-{catalog_collision}")).await;
        let panel_name = if catalog_collision {
            "Arlecchino"
        } else {
            "SharedMod"
        };
        if catalog_collision {
            install_gimi_runtime_catalog(fixture._temp.path());
            std::fs::write(&fixture.first_ini,
                    "[TextureOverrideFirstPosition]\nhash = a1b2c3d4\nvb0 = ResourceFirst\n[KeyGeneric]\nkey = F1\n",
                ).unwrap();
        }
        for (index, parent) in ["First", "Second"].into_iter().enumerate() {
            if catalog_collision && index == 0 {
                continue;
            }
            let folder_path = format!("{parent}/{panel_name}");
            let directory = fixture.mods_root.join(&folder_path);
            std::fs::create_dir_all(&directory).unwrap();
            std::fs::write(directory.join("mod.ini"), format!(
                    "[TextureOverrideFixturePosition]\nhash = {:08x}\nvb0 = ResourcePosition\n[KeyGeneric]\nkey = F{}\n",
                    0x44444444 + index, index + 1,
                )).unwrap();
            crate::test_utils::insert_test_mod(
                &fixture.pool,
                &crate::test_utils::TestModFixture {
                    id: &format!("{}-shared-{index}", fixture.game_id),
                    game_id: &fixture.game_id,
                    object_id: None,
                    actual_name: panel_name,
                    folder_path: &folder_path,
                    status: crate::modules::games::api::domain::models::ItemStatus::Enabled,
                    is_safe: true,
                    object_type: Some("Other"),
                    mods_path: Some(&fixture.mods_root.to_string_lossy()),
                },
            )
            .await
            .unwrap();
        }
        run_post_apply_tasks(overlay_context(&fixture))
            .await
            .unwrap();
        let texts =
            std::fs::read_dir(published_generation_dir(&fixture.mods_root).join("keybinds/active"))
                .unwrap()
                .map(|entry| std::fs::read_to_string(entry.unwrap().path()).unwrap())
                .filter(|text| text.starts_with(&format!("{panel_name}\n")))
                .collect::<Vec<_>>();
        assert_eq!(texts.len(), 2);
        assert_eq!(texts.iter().filter(|text| text.contains("F1")).count(), 1);
        assert_eq!(texts.iter().filter(|text| text.contains("F2")).count(), 1);
        fixture.pool.close().await;
    }
}

#[tokio::test]
async fn keyviewer_repairs_missing_and_corrupt_resources_without_changing_inputs() {
    let fixture = overlay_fixture("kv-resource-repair").await;
    std::fs::write(
        &fixture.first_ini,
        "[TextureOverrideFirstPosition]\nhash = 11111111\nvb0 = ResourceFirst\n[KeyGeneric]\nkey = F1\n",
    )
    .unwrap();
    run_post_apply_tasks(overlay_context(&fixture))
        .await
        .unwrap();
    let entrypoint_path = fixture.mods_root.join(".emmm_data/KeyViewer.ini");
    let expected_ini = std::fs::read_to_string(&entrypoint_path).unwrap();
    let existing_generation = published_generation_dir(&fixture.mods_root);
    std::fs::write(&entrypoint_path, format!("{expected_ini}\n; corrupt\n")).unwrap();
    assert_eq!(
        run_post_apply_tasks_with_options(
            overlay_context(&fixture),
            false,
            None,
            None,
            RuntimeSyncRequest::Full,
        )
        .await
        .unwrap(),
        PostApplyPublication::Published
    );
    assert_eq!(
        std::fs::read_to_string(&entrypoint_path).unwrap(),
        expected_ini
    );
    assert_eq!(
        published_generation_dir(&fixture.mods_root),
        existing_generation
    );
    for force_publish in [false, true] {
        let previous = published_generation_dir(&fixture.mods_root);
        let manifest_before = read_manifest(&fixture.mods_root.join(".emmm_data")).unwrap();
        assert!(!previous.join("keybinds/active/character_001.txt").exists());
        std::fs::write(
            previous.join("keybinds/active/character_000.txt"),
            "corrupt",
        )
        .unwrap();
        std::fs::remove_file(previous.join("status/runtime_status.txt")).unwrap();
        let publication = run_post_apply_tasks_with_options(
            overlay_context(&fixture),
            force_publish,
            None,
            None,
            RuntimeSyncRequest::Full,
        )
        .await
        .unwrap();
        assert_eq!(publication, PostApplyPublication::Published);
        let repaired = published_generation_dir(&fixture.mods_root);
        assert_ne!(previous, repaired);
        assert!(repaired.join("keybinds/active/character_000.txt").is_file());
        assert!(!repaired.join("keybinds/active/character_001.txt").exists());
        assert!(repaired.join("status/runtime_status.txt").is_file());
        assert_eq!(
            std::fs::read_to_string(previous.join("keybinds/active/character_000.txt")).unwrap(),
            "corrupt"
        );
        let manifest_after = read_manifest(&fixture.mods_root.join(".emmm_data")).unwrap();
        assert_eq!(manifest_before.fingerprint, manifest_after.fingerprint);
        assert_eq!(
            run_post_apply_tasks_with_options(
                overlay_context(&fixture),
                false,
                None,
                None,
                RuntimeSyncRequest::Full,
            )
            .await
            .unwrap(),
            PostApplyPublication::Unchanged
        );
        assert_eq!(repaired, published_generation_dir(&fixture.mods_root));
    }
    fixture.pool.close().await;
}

async fn seed_composition_cache(fixture: &CompositionFixture) -> PreparedModComposition {
    let prepared = prepare_mod_composition(
        &fixture.pool,
        &fixture.game_id,
        &fixture.mods_root,
        &fixture.capabilities,
        RuntimeSyncRequest::Full,
        &current_generation,
    )
    .await
    .unwrap()
    .expect("full composition should remain current");
    store_mod_composition(&fixture.game_id, &prepared).unwrap();
    prepared
}

#[test]
fn composition_identity_change_evicts_the_old_harvest_root() {
    let temp = tempfile::tempdir().unwrap();
    let old_root = temp.path().join("OldMods");
    let new_root = temp.path().join("NewMods");
    let mod_path = old_root.join("Example");
    std::fs::create_dir_all(&mod_path).unwrap();
    std::fs::create_dir_all(&new_root).unwrap();
    std::fs::write(
        mod_path.join("mod.ini"),
        "[TextureOverrideBody]\nhash = df65bb00\nvb0 = ResourceBody\n",
    )
    .unwrap();
    let capabilities = harvester::HarvestCapabilities::from_callback_slots(["vb0"]);
    harvester::harvest_mod(&mod_path, &capabilities).unwrap();
    assert_eq!(harvester::cached_entry_count_for_root(&old_root), 1);

    let (mods_root, capability_slots) = composition_cache_identity(&old_root, &capabilities);
    let prepared = PreparedModComposition {
        cache: Arc::new(GameCompositionCache {
            mods_root,
            capability_slots,
            mods: BTreeMap::new(),
        }),
        mode: CompositionMode::Full,
        harvested_mods: 0,
    };
    let game_id = "composition-root-change";
    store_mod_composition(game_id, &prepared).unwrap();

    assert!(
        take_cached_mod_composition(game_id, &new_root, &capabilities)
            .unwrap()
            .is_none()
    );
    assert_eq!(harvester::cached_entry_count_for_root(&old_root), 0);
}

#[test]
fn large_game_composition_remains_incrementally_cacheable() {
    let temp = tempfile::tempdir().unwrap();
    let capabilities = harvester::HarvestCapabilities::default();
    let (mods_root, capability_slots) = composition_cache_identity(temp.path(), &capabilities);
    let mods = (0..5_000)
        .map(|index| {
            (
                format!("mod-{index}"),
                CachedModContribution {
                    folder_path: ModFolderPath::from_stored(format!("Object/Mod {index}")),
                    harvest: Arc::new(harvester::ModHarvest::default()),
                },
            )
        })
        .collect();
    let prepared = PreparedModComposition {
        cache: Arc::new(GameCompositionCache {
            mods_root,
            capability_slots,
            mods,
        }),
        mode: CompositionMode::Full,
        harvested_mods: 5_000,
    };

    store_mod_composition("large-cache-game", &prepared).unwrap();
    drop(prepared);
    let cached = take_cached_mod_composition("large-cache-game", temp.path(), &capabilities)
        .unwrap()
        .expect("large game cache should remain available");

    assert_eq!(cached.mods.len(), 5_000);
}

#[test]
fn scoped_cache_lease_restores_warm_state_on_early_exit() {
    let temp = tempfile::tempdir().unwrap();
    let capabilities = harvester::HarvestCapabilities::default();
    let (mods_root, capability_slots) = composition_cache_identity(temp.path(), &capabilities);
    let game_id = "scoped-cache-lease-restore";
    let cache = GameCompositionCache {
        mods_root,
        capability_slots,
        mods: BTreeMap::from([(
            "mod-a".to_string(),
            CachedModContribution {
                folder_path: ModFolderPath::from_stored("Object/Mod A"),
                harvest: Arc::new(harvester::ModHarvest::default()),
            },
        )]),
    };

    drop(CompositionCacheLease::new(game_id, cache));

    let restored = take_cached_mod_composition(game_id, temp.path(), &capabilities)
        .unwrap()
        .expect("lease drop should restore the warm cache");
    assert!(restored.mods.contains_key("mod-a"));
}

#[tokio::test]
async fn scoped_composition_stops_at_a_bounded_supersession_checkpoint() {
    let temp = tempfile::tempdir().unwrap();
    let capabilities = harvester::HarvestCapabilities::default();
    let (mods_root, capability_slots) = composition_cache_identity(temp.path(), &capabilities);
    let harvest = Arc::new(harvester::ModHarvest::default());
    let mods = (0..256)
        .map(|index| {
            (
                format!("mod-{index}"),
                CachedModContribution {
                    folder_path: ModFolderPath::from_stored(format!("Object/Mod {index}")),
                    harvest: Arc::clone(&harvest),
                },
            )
        })
        .collect();
    let prepared = PreparedModComposition {
        cache: Arc::new(GameCompositionCache {
            mods_root,
            capability_slots,
            mods,
        }),
        mode: CompositionMode::Full,
        harvested_mods: 256,
    };
    let game_id = "superseded-scoped-composition";
    store_mod_composition(game_id, &prepared).unwrap();
    drop(prepared);

    let checks = std::sync::atomic::AtomicUsize::new(0);
    let is_current = || Ok(checks.fetch_add(1, Ordering::Relaxed) < 2);
    let changes = (0..256)
        .map(|index| RuntimeModChange {
            mod_id: format!("mod-{index}"),
            folder_path: ModFolderPath::from_stored(format!("Object/Mod {index}")),
            outcome: RuntimeModOutcome::Disabled,
        })
        .collect();

    let prepared =
        prepare_scoped_mod_composition(game_id, temp.path(), &capabilities, changes, &is_current)
            .await
            .unwrap()
            .expect("superseded scoped work should retain a coherent warm cache");

    assert_eq!(prepared.cache.mods.len(), 256);
    assert_eq!(prepared.harvested_mods, 0);
    assert_eq!(checks.load(Ordering::Relaxed), 3);
}

#[test]
#[ignore = "manual 100k-entry composition cache benchmark"]
fn benchmark_100k_entry_composition_cache_update() {
    const ENTRY_COUNT: usize = 100_000;
    const SAMPLE_COUNT: usize = 31;

    let temp = tempfile::tempdir().unwrap();
    let capabilities = harvester::HarvestCapabilities::default();
    let (mods_root, capability_slots) = composition_cache_identity(temp.path(), &capabilities);
    let harvest = Arc::new(harvester::ModHarvest {
        targets: vec![harvester::HarvestedTarget {
            hash: "df65bb00".to_string(),
            resource_kind: RuntimeResourceKind::PositionVb,
            callback_slot: "vb0".to_string(),
            match_first_index: Some(0),
            section_name: "TextureOverrideBody".to_string(),
            file_path: PathBuf::from("mod.ini"),
        }],
        keybinds: vec![crate::modules::library::api::ini::document::KeyBinding {
            section_name: "KeyToggle".to_string(),
            key: Some("F1".to_string()),
            back: None,
            binding_type: Some("toggle".to_string()),
            condition: None,
            key_line_idx: Some(1),
            back_line_idx: None,
        }],
        ini_fingerprints: vec!["fixture-fingerprint".to_string()],
        cycle_summaries: BTreeMap::new(),
        control_labels: BTreeMap::new(),
        has_lock_guard: false,
        has_builtin_hud: false,
        help_key: None,
    });
    let mods = (0..ENTRY_COUNT)
        .map(|index| {
            (
                format!("mod-{index:06}"),
                CachedModContribution {
                    folder_path: ModFolderPath::from_stored(format!("Object/Mod {index}")),
                    harvest: Arc::clone(&harvest),
                },
            )
        })
        .collect();
    let game_id = "benchmark-100k-composition";
    let prepared = PreparedModComposition {
        cache: Arc::new(GameCompositionCache {
            mods_root,
            capability_slots,
            mods,
        }),
        mode: CompositionMode::Full,
        harvested_mods: ENTRY_COUNT,
    };
    let estimated_bytes = prepared.cache.mods.iter().fold(
        std::mem::size_of::<(String, CachedModContribution)>() * ENTRY_COUNT,
        |total, (mod_id, contribution)| {
            total
                .saturating_add(mod_id.capacity())
                .saturating_add(contribution.folder_path.as_stored().len())
        },
    );
    store_mod_composition(game_id, &prepared).unwrap();
    drop(prepared);

    let mut samples = Vec::with_capacity(SAMPLE_COUNT);
    for sample in 0..SAMPLE_COUNT {
        let started = std::time::Instant::now();
        let mut cache = take_cached_mod_composition(game_id, temp.path(), &capabilities)
            .unwrap()
            .expect("benchmark composition should remain cached");
        let contribution = cache
            .mods
            .get_mut("mod-050000")
            .expect("benchmark update target should exist");
        contribution.folder_path = ModFolderPath::from_stored(format!("Object/Updated {sample}"));
        assert_eq!(cache.mods.len(), ENTRY_COUNT);
        let prepared = PreparedModComposition {
            cache: Arc::new(cache),
            mode: CompositionMode::Scoped,
            harvested_mods: 1,
        };
        store_mod_composition(game_id, &prepared).unwrap();
        drop(prepared);
        samples.push(started.elapsed());
    }
    let cache = take_cached_mod_composition(game_id, temp.path(), &capabilities)
        .unwrap()
        .expect("benchmark composition should remain cached for aggregation");
    let mut aggregation_samples = Vec::with_capacity(7);
    for _ in 0..7 {
        let started = std::time::Instant::now();
        let mut target_to_mod_path = HashMap::new();
        let mut mod_harvests = HashMap::new();
        let mut fingerprints = Vec::new();
        for contribution in cache.mods.values() {
            let path = &contribution.folder_path;
            for fingerprint in &contribution.harvest.ini_fingerprints {
                fingerprints.push(format!("{}:{fingerprint}", path.as_stored()));
            }
            for target in &contribution.harvest.targets {
                target_to_mod_path
                    .entry(matcher::SentinelIdentity::from(target))
                    .or_insert_with(Vec::new)
                    .push(path.clone());
            }
            mod_harvests.insert(path.clone(), Arc::clone(&contribution.harvest));
        }
        std::hint::black_box((target_to_mod_path, mod_harvests, fingerprints));
        aggregation_samples.push(started.elapsed());
    }

    samples.sort_unstable();
    aggregation_samples.sort_unstable();
    let p50 = samples[(SAMPLE_COUNT * 50).div_ceil(100) - 1];
    let p95 = samples[(SAMPLE_COUNT * 95).div_ceil(100) - 1];
    let aggregation_p50 = aggregation_samples[3];
    let aggregation_p95 = aggregation_samples[6];
    eprintln!(
        "KeyViewer 100k-entry composition: samples={SAMPLE_COUNT} estimated_bytes={estimated_bytes} update_p50_us={} update_p95_us={} aggregate_p50_ms={} aggregate_p95_ms={}",
        p50.as_micros(),
        p95.as_micros(),
        aggregation_p50.as_millis(),
        aggregation_p95.as_millis(),
    );
}

#[tokio::test]
async fn scoped_sync_does_not_read_unchanged_mods() {
    let fixture = composition_fixture("keyviewer-scoped-unchanged").await;
    seed_composition_cache(&fixture).await;
    let first_reads = harvester::harvest_read_count(&fixture.first_ini);
    let second_reads = harvester::harvest_read_count(&fixture.second_ini);
    let third_reads = harvester::harvest_read_count(&fixture.third_ini);

    let prepared = prepare_mod_composition(
        &fixture.pool,
        &fixture.game_id,
        &fixture.mods_root,
        &fixture.capabilities,
        RuntimeSyncRequest::Scoped { changes: vec![] },
        &current_generation,
    )
    .await
    .unwrap()
    .expect("scoped composition should remain current");

    assert_eq!(prepared.mode, CompositionMode::Scoped);
    assert_eq!(prepared.harvested_mods, 0);
    assert_eq!(
        harvester::harvest_read_count(&fixture.first_ini),
        first_reads
    );
    assert_eq!(
        harvester::harvest_read_count(&fixture.second_ini),
        second_reads
    );
    assert_eq!(
        harvester::harvest_read_count(&fixture.third_ini),
        third_reads
    );
    assert_eq!(prepared.cache.mods.len(), 3);
}

#[tokio::test]
async fn composition_and_harvest_cache_share_the_same_allocation() {
    let fixture = composition_fixture("keyviewer-shared-harvest-allocation").await;
    let prepared = seed_composition_cache(&fixture).await;
    let first_mod = fixture
        .first_ini
        .parent()
        .expect("fixture INI should have a mod parent");
    let cached = harvester::harvest_mod(first_mod, &fixture.capabilities).unwrap();

    assert!(Arc::ptr_eq(
        &prepared.cache.mods[&fixture.first_mod_id].harvest,
        &cached,
    ));
}

#[tokio::test]
async fn scoped_disable_removes_only_that_mod_contribution() {
    let fixture = composition_fixture("keyviewer-scoped-disable").await;
    seed_composition_cache(&fixture).await;
    let first_reads = harvester::harvest_read_count(&fixture.first_ini);
    let second_reads = harvester::harvest_read_count(&fixture.second_ini);

    let prepared = prepare_mod_composition(
        &fixture.pool,
        &fixture.game_id,
        &fixture.mods_root,
        &fixture.capabilities,
        RuntimeSyncRequest::Scoped {
            changes: vec![fixture.change(
                &fixture.first_mod_id,
                "Parent/DISABLED Mod A",
                RuntimeModOutcome::Disabled,
            )],
        },
        &current_generation,
    )
    .await
    .unwrap()
    .expect("scoped composition should remain current");

    assert!(!prepared.cache.mods.contains_key(&fixture.first_mod_id));
    assert!(prepared.cache.mods.contains_key(&fixture.second_mod_id));
    assert!(prepared.cache.mods.contains_key(&fixture.third_mod_id));
    assert_eq!(
        harvester::harvest_read_count(&fixture.first_ini),
        first_reads
    );
    assert_eq!(
        harvester::harvest_read_count(&fixture.second_ini),
        second_reads
    );
}

#[tokio::test]
async fn scoped_enabled_change_reharvests_only_that_mod() {
    let fixture = composition_fixture("keyviewer-scoped-change").await;
    seed_composition_cache(&fixture).await;
    let first_reads = harvester::harvest_read_count(&fixture.first_ini);
    let second_reads = harvester::harvest_read_count(&fixture.second_ini);
    std::fs::write(
        &fixture.first_ini,
        "[TextureOverrideFirstPosition]\nhash = a1b2c3d4\nvb0 = ResourceFirst\n",
    )
    .unwrap();

    let prepared = prepare_mod_composition(
        &fixture.pool,
        &fixture.game_id,
        &fixture.mods_root,
        &fixture.capabilities,
        RuntimeSyncRequest::Scoped {
            changes: vec![fixture.change(
                &fixture.first_mod_id,
                "Parent/Mod A",
                RuntimeModOutcome::Enabled,
            )],
        },
        &current_generation,
    )
    .await
    .unwrap()
    .expect("scoped composition should remain current");

    assert_eq!(prepared.harvested_mods, 1);
    assert_eq!(
        prepared.cache.mods[&fixture.first_mod_id].harvest.targets[0].hash,
        "a1b2c3d4"
    );
    assert_eq!(
        prepared.cache.mods[&fixture.second_mod_id].harvest.targets[0].hash,
        "22222222"
    );
    assert_eq!(
        harvester::harvest_read_count(&fixture.first_ini),
        first_reads + 1
    );
    assert_eq!(
        harvester::harvest_read_count(&fixture.second_ini),
        second_reads
    );
}

#[tokio::test]
async fn scoped_root_replaces_only_currently_enabled_descendants() {
    let fixture = composition_fixture("keyviewer-scoped-root").await;
    seed_composition_cache(&fixture).await;
    let first_reads = harvester::harvest_read_count(&fixture.first_ini);
    let second_reads = harvester::harvest_read_count(&fixture.second_ini);
    let third_reads = harvester::harvest_read_count(&fixture.third_ini);
    sqlx::query("UPDATE mods SET status = 0 WHERE id = ?")
        .bind(&fixture.first_mod_id)
        .execute(&fixture.pool)
        .await
        .unwrap();
    std::fs::write(
        &fixture.second_ini,
        "[TextureOverrideSecondPosition]\nhash = b1c2d3e4\nvb0 = ResourceSecond\n",
    )
    .unwrap();

    let prepared = prepare_mod_composition(
        &fixture.pool,
        &fixture.game_id,
        &fixture.mods_root,
        &fixture.capabilities,
        RuntimeSyncRequest::ScopedRoots {
            roots: vec![ModFolderPath::from_stored("Parent")],
        },
        &current_generation,
    )
    .await
    .unwrap()
    .expect("root-scoped composition should remain current");

    assert_eq!(prepared.mode, CompositionMode::ScopedRoots);
    assert_eq!(prepared.harvested_mods, 1);
    assert!(!prepared.cache.mods.contains_key(&fixture.first_mod_id));
    assert_eq!(
        prepared.cache.mods[&fixture.second_mod_id].harvest.targets[0].hash,
        "b1c2d3e4"
    );
    assert_eq!(
        prepared.cache.mods[&fixture.third_mod_id].harvest.targets[0].hash,
        "33333333"
    );
    assert_eq!(
        harvester::harvest_read_count(&fixture.first_ini),
        first_reads
    );
    assert_eq!(
        harvester::harvest_read_count(&fixture.second_ini),
        second_reads + 1
    );
    assert_eq!(
        harvester::harvest_read_count(&fixture.third_ini),
        third_reads
    );
}

#[tokio::test]
async fn cold_scoped_root_sync_falls_back_to_a_complete_rebuild() {
    let fixture = composition_fixture("keyviewer-scoped-cold-fallback").await;

    let prepared = prepare_mod_composition(
        &fixture.pool,
        &fixture.game_id,
        &fixture.mods_root,
        &fixture.capabilities,
        RuntimeSyncRequest::ScopedRoots {
            roots: vec![ModFolderPath::from_stored("Parent")],
        },
        &current_generation,
    )
    .await
    .unwrap()
    .expect("fallback composition should remain current");

    assert_eq!(prepared.mode, CompositionMode::FullFallback);
    assert_eq!(prepared.harvested_mods, 3);
    assert!(prepared.cache.mods.contains_key(&fixture.first_mod_id));
    assert!(prepared.cache.mods.contains_key(&fixture.second_mod_id));
    assert!(prepared.cache.mods.contains_key(&fixture.third_mod_id));
    assert_eq!(harvester::harvest_read_count(&fixture.first_ini), 1);
    assert_eq!(harvester::harvest_read_count(&fixture.second_ini), 1);
    assert_eq!(harvester::harvest_read_count(&fixture.third_ini), 1);
}

fn fallback_candidate(
    stored_path: &str,
    hash: &str,
    resource_kind: RuntimeResourceKind,
    match_first_index: Option<u32>,
) -> FallbackCandidate {
    FallbackCandidate {
        mod_path: ModFolderPath::from_stored(stored_path),
        sentinels: vec![matcher::RuntimeSentinel {
            hash: hash.to_string(),
            resource_kind,
            callback_slot: match resource_kind {
                RuntimeResourceKind::PositionVb => "vb0",
                RuntimeResourceKind::DrawVb | RuntimeResourceKind::VertexBuffer => "vb1",
                RuntimeResourceKind::IndexBuffer => "ib",
                RuntimeResourceKind::Texture => "ps-t0",
                RuntimeResourceKind::Shader => "",
            }
            .to_string(),
            match_first_index,
            source: matcher::RuntimeSentinelSource::Harvest {
                section_name: "TextureOverrideFixture".to_string(),
                file_path: PathBuf::from("fixture.ini"),
            },
        }],
        keybinds: vec![crate::modules::library::api::ini::document::KeyBinding {
            section_name: "KeyFixture".to_string(),
            key: Some("CTRL+[".to_string()),
            back: None,
            binding_type: None,
            condition: None,
            key_line_idx: None,
            back_line_idx: None,
        }],
        cycle_summaries: BTreeMap::new(),
        control_labels: BTreeMap::new(),
        has_lock_guard: false,
        has_builtin_hud: false,
        help_key: None,
    }
}

#[test]
fn fallback_groups_shared_geometry_into_one_folder_named_panel() {
    let (panels, diagnostics) = group_fallback_panels(
        vec![
            fallback_candidate(
                "Character/Mod B",
                "6895f405",
                RuntimeResourceKind::PositionVb,
                None,
            ),
            fallback_candidate(
                "Character/Mod A",
                "6895f405",
                RuntimeResourceKind::PositionVb,
                None,
            ),
        ],
        &|| Ok(true),
        "test-game",
    )
    .unwrap()
    .unwrap();

    assert_eq!(diagnostics, FallbackDiagnostics::default());
    assert_eq!(panels.len(), 1);
    assert_eq!(panels[0].name, "Mod A + 1");
    assert_eq!(panels[0].sentinels.len(), 1);
    assert_eq!(
        panels[0]
            .sources
            .iter()
            .map(|source| source.mod_name.as_str())
            .collect::<Vec<_>>(),
        vec!["Mod A", "Mod B"]
    );
}

#[test]
fn fallback_drops_shared_texture_without_inventing_a_panel_owner() {
    let (panels, diagnostics) = group_fallback_panels(
        vec![
            fallback_candidate(
                "Character/Face A",
                "a44625da",
                RuntimeResourceKind::Texture,
                None,
            ),
            fallback_candidate(
                "Character/Face B",
                "a44625da",
                RuntimeResourceKind::Texture,
                None,
            ),
        ],
        &|| Ok(true),
        "test-game",
    )
    .unwrap()
    .unwrap();

    assert!(panels.is_empty());
    assert_eq!(
        diagnostics,
        FallbackDiagnostics {
            ambiguous_hashes: true,
            ..FallbackDiagnostics::default()
        }
    );
}

#[test]
fn fallback_keeps_detectable_mod_without_keybinds() {
    let mut missing_sentinel = fallback_candidate(
        "Character/No Sentinel",
        "a44625da",
        RuntimeResourceKind::PositionVb,
        None,
    );
    missing_sentinel.sentinels.clear();
    let mut missing_keybind = fallback_candidate(
        "Character/No Keybind",
        "b44625da",
        RuntimeResourceKind::PositionVb,
        None,
    );
    missing_keybind.keybinds.clear();

    let (panels, diagnostics) = group_fallback_panels(
        vec![missing_sentinel, missing_keybind],
        &|| Ok(true),
        "test-game",
    )
    .unwrap()
    .unwrap();

    assert!(panels.is_empty());
    assert_eq!(
        diagnostics,
        FallbackDiagnostics {
            missing_sentinels: 1,
            missing_keybinds: 1,
            ..FallbackDiagnostics::default()
        }
    );
}

#[test]
fn fallback_grouping_stops_when_a_newer_generation_supersedes_it() {
    let checks = std::sync::atomic::AtomicUsize::new(0);
    let candidates = (0..128)
        .map(|index| {
            fallback_candidate(
                &format!("Character/Mod {index}"),
                &format!("{index:08x}"),
                RuntimeResourceKind::PositionVb,
                None,
            )
        })
        .collect();

    let grouped = group_fallback_panels(
        candidates,
        &|| Ok(checks.fetch_add(1, Ordering::Relaxed) == 0),
        "test-game",
    )
    .unwrap();

    assert!(grouped.is_none());
    assert!(checks.load(Ordering::Relaxed) >= 2);
}

/// Manual end-to-end fallback grouping benchmark. This includes sentinel
/// indexing, union-find grouping, panel materialization, and sorting.
#[test]
#[ignore = "manual 100k fallback grouping benchmark"]
fn benchmark_100k_fallback_grouping() {
    const COUNT: usize = 100_000;
    let candidates = (0..COUNT)
        .map(|index| {
            fallback_candidate(
                &format!("Character/Mod {index:06}"),
                &format!("{index:08x}"),
                RuntimeResourceKind::PositionVb,
                None,
            )
        })
        .collect();
    let started = std::time::Instant::now();
    let (panels, diagnostics) = group_fallback_panels(candidates, &|| Ok(true), "benchmark-game")
        .unwrap()
        .unwrap();
    eprintln!(
        "KeyViewer 100k fallback grouping: candidates={COUNT} panels={} missing_sentinels={} missing_keybinds={} ambiguous_hashes={} elapsed_ms={}",
        panels.len(),
        diagnostics.missing_sentinels,
        diagnostics.missing_keybinds,
        diagnostics.ambiguous_hashes,
        started.elapsed().as_millis(),
    );
    assert_eq!(panels.len(), COUNT);
}

#[test]
fn authority_boundary_causes_force_a_fresh_snapshot() {
    assert!(OverlaySyncCause::FirstIndex.forces_publish());
    assert!(OverlaySyncCause::ModsRootChanged.forces_publish());
    assert!(OverlaySyncCause::ImporterRootChanged.forces_publish());
    assert!(OverlaySyncCause::Recovery.forces_publish());
    assert!(!OverlaySyncCause::EffectiveIniChanged.forces_publish());
}

#[test]
fn newer_sync_revision_supersedes_queued_request() {
    let game_id = "keyviewer-revision-test";
    let older = request_sync_revision(game_id).unwrap();
    let newer = request_sync_revision(game_id).unwrap();

    assert!(!is_current_sync_revision(game_id, older).unwrap());
    assert!(is_current_sync_revision(game_id, newer).unwrap());
    assert!(!runtime_sync_request_is_current(game_id, Some(older), None).unwrap());
    assert!(runtime_sync_request_is_current(game_id, Some(newer), None).unwrap());
    assert!(matches!(
        superseded_sync_result(OverlaySyncCause::EffectiveIniChanged).publication,
        RuntimeSyncPublication::Superseded
    ));
}

#[test]
fn latest_scoped_revision_keeps_changes_from_superseded_generations() {
    let game_id = "keyviewer-scoped-revision-merge";
    let first = reserve_overlay_sync_revision_for_request(
        game_id,
        RuntimeSyncRequest::Scoped {
            changes: vec![RuntimeModChange {
                mod_id: "mod-a".to_string(),
                folder_path: ModFolderPath::from_stored("Mod A"),
                outcome: RuntimeModOutcome::Enabled,
            }],
        },
    )
    .unwrap();
    let latest = reserve_overlay_sync_revision_for_request(
        game_id,
        RuntimeSyncRequest::Scoped {
            changes: vec![RuntimeModChange {
                mod_id: "mod-b".to_string(),
                folder_path: ModFolderPath::from_stored("DISABLED Mod B"),
                outcome: RuntimeModOutcome::Disabled,
            }],
        },
    )
    .unwrap();

    assert!(!is_current_sync_revision(game_id, first).unwrap());
    let RuntimeSyncRequest::Scoped { changes } =
        sync_request_for_revision(game_id, latest).unwrap().unwrap()
    else {
        panic!("latest request should remain scoped");
    };
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[0].mod_id, "mod-a");
    assert_eq!(changes[1].mod_id, "mod-b");
    settle_sync_request(game_id, latest).unwrap();
}

#[test]
fn ambiguous_or_oversized_root_scope_requires_full_recovery() {
    let mixed = RuntimeSyncRequest::Scoped {
        changes: vec![RuntimeModChange {
            mod_id: "mod-a".to_string(),
            folder_path: ModFolderPath::from_stored("Parent/Mod A"),
            outcome: RuntimeModOutcome::Enabled,
        }],
    }
    .merge_pending(RuntimeSyncRequest::ScopedRoots {
        roots: vec![ModFolderPath::from_stored("Parent")],
    });
    assert_eq!(mixed, RuntimeSyncRequest::Full);

    let oversized = (0..=MAX_SCOPED_ROOTS)
        .map(|index| ModFolderPath::from_stored(format!("Root {index}")))
        .collect::<Vec<_>>();
    assert!(scoped_root_keys(Path::new("C:/Game/Mods"), &oversized).is_none());
    assert!(scoped_root_keys(
        Path::new("C:/Game/Mods"),
        &[ModFolderPath::from_stored("../Outside")]
    )
    .is_none());
}

#[test]
fn superseded_sync_cannot_enter_the_publication_commit() {
    let game_id = "keyviewer-publication-authority-test";
    let older = request_sync_revision(game_id).unwrap();
    let newer = request_sync_revision(game_id).unwrap();
    let committed = std::sync::atomic::AtomicBool::new(false);

    let stale = commit_if_current_sync_revision(game_id, older, None, || {
        committed.store(true, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    })
    .unwrap();
    assert!(stale.is_none());
    assert!(!committed.load(std::sync::atomic::Ordering::SeqCst));

    let current = commit_if_current_sync_revision(game_id, newer, None, || {
        committed.store(true, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    })
    .unwrap();
    assert_eq!(current, Some(()));
    assert!(committed.load(std::sync::atomic::Ordering::SeqCst));
}

#[test]
fn superseded_unchanged_result_cannot_replace_runtime_diagnostics() {
    let game_id = "keyviewer-stale-unchanged-diagnostics";
    let older = request_sync_revision(game_id).unwrap();
    let newer = request_sync_revision(game_id).unwrap();
    let stale_result = RuntimeSyncResult {
        cause: OverlaySyncCause::EffectiveModsChanged,
        publication: RuntimeSyncPublication::Unchanged,
        reload: RuntimeReloadOutcome::NotRequired,
        failure: None,
    };

    let recorded = commit_if_current_sync_revision(game_id, older, None, || {
        record_runtime_sync_result(game_id, &stale_result);
        Ok(())
    })
    .unwrap();

    assert!(recorded.is_none());
    let snapshots = KEYVIEWER_RUNTIME_SYNC_SNAPSHOTS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap();
    assert!(!snapshots.contains_key(game_id));
    drop(snapshots);
    settle_sync_request(game_id, newer).unwrap();
}

#[test]
fn superseded_failure_cannot_replace_runtime_diagnostics_or_settle_current_work() {
    let game_id = "keyviewer-stale-failure-diagnostics";
    let older = request_sync_revision(game_id).unwrap();
    let newer = request_sync_revision(game_id).unwrap();
    let failed_result = RuntimeSyncResult {
        cause: OverlaySyncCause::EffectiveModsChanged,
        publication: RuntimeSyncPublication::FailedBeforePublish,
        reload: RuntimeReloadOutcome::NotRequired,
        failure: Some("stale failure".to_string()),
    };

    let recorded =
        record_runtime_sync_result_if_current(game_id, &failed_result, Some(older), None).unwrap();

    assert!(!recorded);
    assert!(sync_request_for_revision(game_id, newer).unwrap().is_some());
    let snapshots = KEYVIEWER_RUNTIME_SYNC_SNAPSHOTS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap();
    assert!(!snapshots.contains_key(game_id));
    drop(snapshots);
    settle_sync_request(game_id, newer).unwrap();
}

#[test]
fn current_failure_is_recorded_without_settling_retry_work() {
    let game_id = "keyviewer-current-failure-diagnostics";
    let revision = request_sync_revision(game_id).unwrap();
    let failed_result = RuntimeSyncResult {
        cause: OverlaySyncCause::EffectiveModsChanged,
        publication: RuntimeSyncPublication::FailedBeforePublish,
        reload: RuntimeReloadOutcome::NotRequired,
        failure: Some("current failure".to_string()),
    };

    let recorded =
        record_runtime_sync_result_if_current(game_id, &failed_result, Some(revision), None)
            .unwrap();

    assert!(recorded);
    assert!(sync_request_for_revision(game_id, revision)
        .unwrap()
        .is_some());
    settle_sync_request(game_id, revision).unwrap();
}

#[test]
fn game_switch_revokes_an_older_games_publication_commit() {
    let game_id = "keyviewer-activation-authority-test";
    let state =
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState::new(
        );
    state.begin_activation(Some(game_id.to_string()));
    let authority = state
        .activation_authority_for(game_id)
        .expect("active game authority");
    let revision = request_sync_revision(game_id).unwrap();
    state.begin_activation(Some("new-game".to_string()));
    let committed = std::sync::atomic::AtomicBool::new(false);

    let result = commit_if_current_sync_revision(game_id, revision, Some(&authority), || {
        committed.store(true, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    })
    .unwrap();

    assert!(result.is_none());
    assert!(!committed.load(std::sync::atomic::Ordering::SeqCst));
}

#[test]
fn runtime_sync_only_retries_failed_publication_and_reports_manual_reload() {
    let failed = RuntimeSyncResult {
        cause: OverlaySyncCause::SettingsChanged,
        publication: RuntimeSyncPublication::FailedBeforePublish,
        reload: RuntimeReloadOutcome::NotRequired,
        failure: Some("generation failed".to_string()),
    };
    assert!(failed.requires_retry());
    assert_eq!(
        failed.diagnostic_message().as_deref(),
        Some("generation failed")
    );

    let manual = RuntimeSyncResult {
        cause: OverlaySyncCause::SettingsChanged,
        publication: RuntimeSyncPublication::Published,
        reload: RuntimeReloadOutcome::NeedsManualReload {
            binding: Some("F10".to_string()),
            reason: "active game is not focused".to_string(),
        },
        failure: None,
    };
    assert!(!manual.requires_retry());
    assert!(manual.needs_manual_reload());
    assert_eq!(
        manual.diagnostic_message().as_deref(),
        Some(
            "Manual reload required: press F10 in the active game to reload its configuration. active game is not focused"
        )
    );
}

#[tokio::test]
async fn runtime_reload_distinguishes_noop_disabled_overlay_from_mod_changes() {
    let fixture = overlay_fixture("reload-disabled-overlay-noop").await;
    let settings = unknown_process_settings(&fixture);
    for cause in [OverlaySyncCause::Startup, OverlaySyncCause::SettingsChanged] {
        let mut context = overlay_context(&fixture);
        context.keyviewer.enabled = false;
        context.hotkeys.preset_status_overlay_enabled = false;
        let result = synchronize_overlay_context(
            context,
            cause,
            Some(settings.clone()),
            None,
            None,
            RuntimeSyncRequest::Full,
        )
        .await
        .unwrap();
        assert_eq!(result.publication, RuntimeSyncPublication::Unchanged);
        assert_eq!(result.reload, RuntimeReloadOutcome::NotRequired);
    }
    let mut context = overlay_context(&fixture);
    context.keyviewer.enabled = false;
    context.hotkeys.preset_status_overlay_enabled = false;
    let changed = synchronize_overlay_context(
        context,
        OverlaySyncCause::EffectiveModsChanged,
        Some(settings),
        None,
        None,
        RuntimeSyncRequest::Full,
    )
    .await
    .unwrap();
    assert_eq!(changed.publication, RuntimeSyncPublication::Unchanged);
    assert!(changed.needs_manual_reload());
    fixture.pool.close().await;
}

fn unknown_process_settings(
    fixture: &CompositionFixture,
) -> crate::modules::settings::api::config::AppSettings {
    crate::modules::settings::api::config::AppSettings {
        active_game_id: Some(fixture.game_id.clone()),
        games: vec![crate::modules::settings::api::config::GameConfig {
            id: fixture.game_id.clone(),
            name: "GIMI".into(),
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            instance_path: fixture.mods_root.parent().unwrap().to_path_buf(),
            mod_path: fixture.mods_root.clone(),
            ready_to_move_path: None,
            launch_mode: Default::default(),
            game_exe: None,
            loader_exe: None,
            xxmi_launcher_exe: None,
            launch_args: None,
            warnings: Vec::new(),
            pre_launch: None,
            standalone_launch_target: Default::default(),
            official_launcher_exe: None,
        }],
        ..Default::default()
    }
}

#[tokio::test]
async fn runtime_reload_unchanged_publication_preserves_pending_manual_reload() {
    let fixture = overlay_fixture("reload-unchanged-pending-manual").await;
    let settings = unknown_process_settings(&fixture);
    let first = synchronize_overlay_context(
        overlay_context(&fixture),
        OverlaySyncCause::Startup,
        Some(settings.clone()),
        None,
        None,
        RuntimeSyncRequest::Full,
    )
    .await
    .unwrap();
    assert_eq!(first.publication, RuntimeSyncPublication::Published);
    assert!(first.needs_manual_reload());
    record_runtime_sync_result(
        &fixture.game_id,
        &RuntimeSyncResult {
            cause: OverlaySyncCause::SettingsChanged,
            publication: RuntimeSyncPublication::FailedBeforePublish,
            reload: RuntimeReloadOutcome::NotRequired,
            failure: Some("owned publication failure".into()),
        },
    );
    assert!(runtime_reload_pending(&fixture.game_id).unwrap());
    let unchanged = synchronize_overlay_context(
        overlay_context(&fixture),
        OverlaySyncCause::GameActivated,
        Some(settings.clone()),
        None,
        None,
        RuntimeSyncRequest::Full,
    )
    .await
    .unwrap();
    assert_eq!(unchanged.publication, RuntimeSyncPublication::Unchanged);
    assert!(unchanged.needs_manual_reload());
    record_runtime_sync_result(
        &fixture.game_id,
        &RuntimeSyncResult {
            cause: OverlaySyncCause::Recovery,
            publication: RuntimeSyncPublication::Unchanged,
            reload: RuntimeReloadOutcome::ReloadSent {
                binding: "F10".into(),
            },
            failure: None,
        },
    );
    let settled = synchronize_overlay_context(
        overlay_context(&fixture),
        OverlaySyncCause::SettingsChanged,
        Some(settings),
        None,
        None,
        RuntimeSyncRequest::Full,
    )
    .await
    .unwrap();
    assert_eq!(settled.publication, RuntimeSyncPublication::Unchanged);
    assert_eq!(settled.reload, RuntimeReloadOutcome::NotRequired);
    fixture.pool.close().await;
}

#[tokio::test]
async fn runtime_reload_unchanged_artifacts_still_reload_effective_ini_changes() {
    let fixture = overlay_fixture("reload-unchanged-ini-changes").await;
    run_post_apply_tasks(overlay_context(&fixture))
        .await
        .unwrap();
    let changed = synchronize_overlay_context(
        overlay_context(&fixture),
        OverlaySyncCause::EffectiveIniChanged,
        Some(unknown_process_settings(&fixture)),
        None,
        None,
        RuntimeSyncRequest::Full,
    )
    .await
    .unwrap();
    assert_eq!(changed.publication, RuntimeSyncPublication::Unchanged);
    assert!(changed.needs_manual_reload());
    fixture.pool.close().await;
}

#[tokio::test]
async fn runtime_reload_disabling_owned_overlay_is_a_publication() {
    let fixture = overlay_fixture("reload-disable-owned-overlay").await;
    run_post_apply_tasks(overlay_context(&fixture))
        .await
        .unwrap();
    let mut context = overlay_context(&fixture);
    context.keyviewer.enabled = false;
    context.hotkeys.preset_status_overlay_enabled = false;
    let disabled = synchronize_overlay_context(
        context,
        OverlaySyncCause::SettingsChanged,
        Some(unknown_process_settings(&fixture)),
        None,
        None,
        RuntimeSyncRequest::Full,
    )
    .await
    .unwrap();
    assert_eq!(disabled.publication, RuntimeSyncPublication::Published);
    assert!(disabled.needs_manual_reload());
    assert!(!fixture.mods_root.join(".emmm_data/KeyViewer.ini").exists());
    assert!(fixture
        .mods_root
        .join(".emmm_data/KeyViewer.ini.emmm-disabled")
        .exists());
    fixture.pool.close().await;
}

#[tokio::test]
async fn runtime_reload_superseded_mod_intent_survives_noop_settings_sync() {
    for enabled in [false, true] {
        for (index, initial_request) in [
            RuntimeSyncRequest::Full,
            RuntimeSyncRequest::ScopedRoots {
                roots: vec![ModFolderPath::from_stored("Object")],
            },
        ]
        .into_iter()
        .enumerate()
        {
            let fixture =
                overlay_fixture(&format!("reload-merged-mod-intent-{enabled}-{index}")).await;
            let mut context = overlay_context(&fixture);
            context.keyviewer.enabled = enabled;
            context.hotkeys.preset_status_overlay_enabled = enabled;
            run_post_apply_tasks(context.clone()).await.unwrap();
            let older = reserve_overlay_sync_revision_for_cause(
                &fixture.game_id,
                initial_request,
                OverlaySyncCause::EffectiveModsChanged,
            )
            .unwrap();
            let latest = reserve_overlay_sync_revision_for_cause(
                &fixture.game_id,
                RuntimeSyncRequest::Full,
                OverlaySyncCause::SettingsChanged,
            )
            .unwrap();
            assert!(!is_current_sync_revision(&fixture.game_id, older).unwrap());
            let request = sync_request_for_revision(&fixture.game_id, latest)
                .unwrap()
                .unwrap();
            assert_eq!(request, RuntimeSyncRequest::Full);
            let result = synchronize_overlay_context(
                context,
                OverlaySyncCause::SettingsChanged,
                Some(unknown_process_settings(&fixture)),
                Some(latest),
                None,
                request,
            )
            .await
            .unwrap();
            assert_eq!(result.publication, RuntimeSyncPublication::Unchanged);
            assert!(result.needs_manual_reload());
            fixture.pool.close().await;
        }
    }
}

#[tokio::test]
async fn superseded_stopped_game_preserves_legacy_resources_without_a_manifest() {
    let fixture = overlay_fixture("stale-stopped-game-keeps-resources").await;
    let data = fixture.mods_root.join(".emmm_data");
    let legacy = data.join("keybinds/active/legacy.txt");
    std::fs::create_dir_all(legacy.parent().unwrap()).unwrap();
    std::fs::write(&legacy, "owned legacy resource").unwrap();
    let old_generation = data.join("generations/gen-123/keep.txt");
    std::fs::create_dir_all(old_generation.parent().unwrap()).unwrap();
    std::fs::write(&old_generation, "owned old generation").unwrap();
    let settings = crate::modules::settings::api::config::AppSettings {
        active_game_id: Some(fixture.game_id.clone()),
        games: vec![crate::modules::settings::api::config::GameConfig {
            id: fixture.game_id.clone(),
            name: "GIMI".into(),
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            instance_path: fixture.mods_root.parent().unwrap().to_path_buf(),
            mod_path: fixture.mods_root.clone(),
            ready_to_move_path: None,
            launch_mode: Default::default(),
            game_exe: Some(fixture._temp.path().join("never-running-owned-fixture.exe")),
            loader_exe: None,
            xxmi_launcher_exe: None,
            launch_args: None,
            warnings: Vec::new(),
            pre_launch: None,
            standalone_launch_target: Default::default(),
            official_launcher_exe: None,
        }],
        ..Default::default()
    };
    assert!(game_is_confirmed_stopped(&settings, &fixture.game_id));
    let older = reserve_overlay_sync_revision(&fixture.game_id).unwrap();
    reserve_overlay_sync_revision(&fixture.game_id).unwrap();
    let result = synchronize_overlay_context(
        overlay_context(&fixture),
        OverlaySyncCause::Startup,
        Some(settings),
        Some(older),
        None,
        RuntimeSyncRequest::Full,
    )
    .await
    .unwrap();
    assert!(result.is_superseded());
    assert_eq!(
        std::fs::read_to_string(&legacy).unwrap(),
        "owned legacy resource"
    );
    assert_eq!(
        std::fs::read_to_string(&old_generation).unwrap(),
        "owned old generation"
    );
    fixture.pool.close().await;
}

#[tokio::test]
async fn stopped_game_publication_does_not_require_a_manual_reload_binding() {
    let fixture = overlay_fixture("stopped-game-no-manual-reload").await;
    let mut settings = crate::modules::settings::api::config::AppSettings {
        active_game_id: Some(fixture.game_id.clone()),
        games: vec![crate::modules::settings::api::config::GameConfig {
            id: fixture.game_id.clone(),
            name: "GIMI".to_string(),
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            instance_path: fixture.mods_root.parent().unwrap().to_path_buf(),
            mod_path: fixture.mods_root.clone(),
            ready_to_move_path: None,
            launch_mode: Default::default(),
            game_exe: Some(fixture._temp.path().join(format!(
                "emmm-stopped-{}.exe",
                uuid::Uuid::new_v4().simple()
            ))),
            loader_exe: None,
            xxmi_launcher_exe: None,
            launch_args: None,
            warnings: Vec::new(),
            pre_launch: None,
            standalone_launch_target: Default::default(),
            official_launcher_exe: None,
        }],
        ..Default::default()
    };
    assert!(game_is_confirmed_stopped(&settings, &fixture.game_id));
    let result = synchronize_overlay_context(
        overlay_context(&fixture),
        OverlaySyncCause::Startup,
        Some(settings.clone()),
        None,
        None,
        RuntimeSyncRequest::Full,
    )
    .await
    .unwrap();
    assert_eq!(result.publication, RuntimeSyncPublication::Published);
    assert_eq!(result.reload, RuntimeReloadOutcome::NotRequired);
    assert!(!result.needs_manual_reload());
    assert!(result.diagnostic_message().is_none());
    assert!(fixture.mods_root.join(".emmm_data/KeyViewer.ini").is_file());
    settings.games[0].game_exe = None;
    assert!(!game_is_confirmed_stopped(&settings, &fixture.game_id));
    let unknown_game_result = synchronize_overlay_context(
        overlay_context(&fixture),
        OverlaySyncCause::Recovery,
        Some(settings),
        None,
        None,
        RuntimeSyncRequest::Full,
    )
    .await
    .unwrap();
    assert_eq!(
        unknown_game_result.publication,
        RuntimeSyncPublication::Published
    );
    assert!(unknown_game_result.needs_manual_reload());
    fixture.pool.close().await;
}

#[test]
fn runtime_diagnostics_explain_when_generation_cleanup_is_disabled() {
    let game_id = "runtime-diagnostics-without-executable";
    let settings = crate::modules::settings::api::config::AppSettings {
        games: vec![crate::modules::settings::api::config::GameConfig {
            id: game_id.to_string(),
            name: "GIMI".to_string(),
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            instance_path: PathBuf::from("C:/Game"),
            mod_path: PathBuf::from("C:/Game/Mods"),
            ready_to_move_path: None,
            launch_mode: Default::default(),
            game_exe: None,
            loader_exe: None,
            xxmi_launcher_exe: None,
            launch_args: None,
            warnings: Vec::new(),
            pre_launch: None,
            standalone_launch_target: Default::default(),
            official_launcher_exe: None,
        }],
        ..Default::default()
    };
    let result = RuntimeSyncResult {
        cause: OverlaySyncCause::Startup,
        publication: RuntimeSyncPublication::Unchanged,
        reload: RuntimeReloadOutcome::NotRequired,
        failure: None,
    };
    record_runtime_sync_result(game_id, &result);

    let diagnostics = keyviewer_runtime_diagnostics(&settings, game_id).unwrap();

    assert!(diagnostics.last_sync_unix_ms.is_some());
    assert_eq!(
        diagnostics.publication,
        Some(RuntimeSyncPublicationStatus::Unchanged)
    );
    assert_eq!(diagnostics.reload, Some(RuntimeReloadStatus::NotRequired));
    assert!(diagnostics.cleanup_automatic_disabled);
}

#[tokio::test]
async fn collection_context_uses_the_newest_persisted_runtime_settings() {
    let old_mods = PathBuf::from("C:/Old/Mods");
    let new_mods = PathBuf::from("C:/New/Mods");
    let context = PostApplyContext {
        pool: SqlitePool::connect_lazy("sqlite::memory:").expect("test pool"),
        game_id: "game".to_string(),
        mods_path: old_mods,
        hotkeys: HotkeyConfig::default(),
        keyviewer: KeyViewerConfig::default(),
        safe_mode: false,
        status_fields: Some(generator::StatusFields {
            preset_name: Some("Committed preset".to_string()),
            ..Default::default()
        }),
    };
    let settings = crate::modules::settings::api::config::AppSettings {
        games: vec![crate::modules::settings::api::config::GameConfig {
            id: "game".to_string(),
            name: "GIMI".to_string(),
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            instance_path: PathBuf::from("C:/New"),
            mod_path: new_mods.clone(),
            ready_to_move_path: None,
            launch_mode: Default::default(),
            game_exe: None,
            loader_exe: None,
            xxmi_launcher_exe: None,
            launch_args: None,
            warnings: Vec::new(),
            pre_launch: None,
            standalone_launch_target: Default::default(),
            official_launcher_exe: None,
        }],
        hotkeys: HotkeyConfig {
            toggle_overlay: "F8".to_string(),
            ..HotkeyConfig::default()
        },
        keyviewer: crate::modules::automation::api::hotkeys::KeyViewerConfig {
            enabled: false,
            ..Default::default()
        },
        safety: crate::modules::settings::api::config::SafetyConfig {
            runtime_safe_mode_by_game: std::collections::BTreeMap::from([(
                "game".to_string(),
                true,
            )]),
            ..Default::default()
        },
        ..Default::default()
    };

    let refreshed = refresh_context_from_persisted_settings(context, &settings)
        .expect("persisted game should refresh the context");

    assert_eq!(refreshed.mods_path, new_mods);
    assert_eq!(refreshed.hotkeys.toggle_overlay, "F8");
    assert!(!refreshed.keyviewer.enabled);
    assert!(refreshed.safe_mode);
    assert_eq!(
        refreshed
            .status_fields
            .and_then(|fields| fields.preset_name)
            .as_deref(),
        Some("Committed preset")
    );
}

#[test]
fn manifest_requires_the_entrypoint_to_reference_its_generation() {
    let temp = TempDir::new().unwrap();
    let emmm_data = temp.path().join(".emmm_data");
    let generation_id = format!("g{}", "a".repeat(64));
    let generation = emmm_data.join(KEYVIEWER_RESOURCE_ROOT).join(&generation_id);
    std::fs::create_dir_all(generation.join("status")).unwrap();
    std::fs::write(generation.join("status/runtime_status.txt"), "fixture").unwrap();
    let resources = ExpectedKeyViewerResources {
        panels: &[],
        toggle_key: "F7",
        keyviewer: KeyViewerConfig {
            enabled: false,
            ..KeyViewerConfig::default()
        },
        status_text: Some("fixture".to_string()),
        game_type: crate::modules::games::api::domain::models::GameType::Gimi,
        text_namespace: None,
    };
    let entrypoint = emmm_data.join("KeyViewer.ini");
    std::fs::write(
        &entrypoint,
        resources.entrypoint_text(&generation_id).unwrap(),
    )
    .unwrap();
    let manifest = KeyViewerManifest {
        version: KEYVIEWER_MANIFEST_VERSION,
        fingerprint: "abc".to_string(),
        generation_id,
    };
    std::fs::write(
        manifest_path(&emmm_data),
        serde_json::to_string(&manifest).unwrap(),
    )
    .unwrap();

    assert!(published_artifact_matches(
        &emmm_data,
        &entrypoint,
        "abc",
        &resources
    ));
    assert!(!published_artifact_matches(
        &emmm_data,
        &entrypoint,
        "different",
        &resources,
    ));
}

#[test]
fn generation_cleanup_keeps_only_the_manifest_generation() {
    let temp = TempDir::new().unwrap();
    let emmm_data = temp.path().join(".emmm_data");
    let generations = emmm_data.join("generations");
    let active_generation = format!("g{}", "a".repeat(64));
    std::fs::create_dir_all(generations.join(&active_generation).join("status")).unwrap();
    std::fs::create_dir_all(generations.join("g1726262400000-1234-0")).unwrap();
    std::fs::create_dir_all(emmm_data.join("generations.recover.123")).unwrap();
    std::fs::create_dir_all(emmm_data.join("generations.staging.456")).unwrap();
    std::fs::create_dir_all(emmm_data.join("keybinds")).unwrap();
    std::fs::create_dir_all(emmm_data.join("status")).unwrap();
    std::fs::write(
        manifest_path(&emmm_data),
        serde_json::to_string(&KeyViewerManifest {
            version: KEYVIEWER_MANIFEST_VERSION,
            fingerprint: "abc".to_string(),
            generation_id: active_generation.clone(),
        })
        .unwrap(),
    )
    .unwrap();

    cleanup_generation_siblings(&emmm_data).unwrap();

    assert!(generations.join(active_generation).join("status").is_dir());
    assert!(!generations.join("g1726262400000-1234-0").exists());
    assert!(!emmm_data.join("generations.recover.123").exists());
    assert!(!emmm_data.join("generations.staging.456").exists());
    assert!(!emmm_data.join("keybinds").exists());
    assert!(!emmm_data.join("status").exists());
}

#[test]
fn generation_cleanup_is_safe_after_a_confirmed_reload() {
    assert!(should_cleanup_generations(
        &RuntimeReloadOutcome::ReloadSent {
            binding: "F10".to_string()
        },
        false
    ));
    assert!(should_cleanup_generations(
        &RuntimeReloadOutcome::NotRequired,
        true
    ));
    assert!(!should_cleanup_generations(
        &RuntimeReloadOutcome::NeedsManualReload {
            binding: Some("F10".to_string()),
            reason: "game is not focused".to_string(),
        },
        false
    ));
}

#[tokio::test]
async fn readonly_audit_preserves_disabled_keyviewer_entrypoint_and_generations() {
    let ctx = crate::test_utils::init_test_db().await;
    let root = TempDir::new().unwrap();
    let mods = root.path().join("Mods");
    let data = mods.join(".emmm_data");
    let stale = data.join("generations.staging.audit/status");
    std::fs::create_dir_all(&stale).unwrap();
    let entrypoint = data.join("KeyViewer.ini");
    let manifest = manifest_path(&data);
    let entrypoint_bytes = b"; EMMM-Artifact: KeyViewer v1\nnamespace = EMMMv1\n";
    let manifest_bytes = b"existing manifest must remain unchanged";
    std::fs::write(&entrypoint, entrypoint_bytes).unwrap();
    std::fs::write(&manifest, manifest_bytes).unwrap();
    std::fs::write(stale.join("keep.txt"), b"keep").unwrap();
    crate::test_utils::insert_test_game(
        &ctx.pool,
        &crate::test_utils::TestGameFixture {
            id: "audit-game",
            name: "GIMI",
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: &root.path().to_string_lossy(),
            mods_path: Some(&mods.to_string_lossy()),
        },
    )
    .await
    .unwrap();
    let settings = crate::modules::settings::api::config::AppSettings {
        active_game_id: Some("audit-game".to_string()),
        games: vec![crate::modules::settings::api::config::GameConfig {
            id: "audit-game".to_string(),
            name: "GIMI".to_string(),
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            instance_path: root.path().to_path_buf(),
            mod_path: mods.clone(),
            ready_to_move_path: None,
            launch_mode: crate::modules::games::api::domain::models::LaunchMode::Standalone,
            game_exe: Some(root.path().join("missing-game.exe")),
            loader_exe: None,
            xxmi_launcher_exe: None,
            launch_args: None,
            warnings: Vec::new(),
            pre_launch: None,
            standalone_launch_target: Default::default(),
            official_launcher_exe: None,
        }],
        ..Default::default()
    };
    let context = PostApplyContext {
        pool: ctx.pool,
        game_id: "audit-game".to_string(),
        mods_path: mods,
        hotkeys: HotkeyConfig::default(),
        keyviewer: KeyViewerConfig {
            enabled: false,
            ..KeyViewerConfig::default()
        },
        safe_mode: false,
        status_fields: None,
    };
    let result = super::super::readonly_audit::with_test_audit(synchronize_overlay_context(
        context.clone(),
        OverlaySyncCause::Startup,
        Some(settings),
        None,
        None,
        RuntimeSyncRequest::Full,
    ))
    .await
    .unwrap();
    assert_eq!(result.publication, RuntimeSyncPublication::Skipped);
    assert_eq!(result.reload, RuntimeReloadOutcome::NotRequired);
    assert!(result.failure.is_none());
    super::super::readonly_audit::with_test_audit(run_post_apply_tasks(context))
        .await
        .unwrap();
    assert_eq!(std::fs::read(&entrypoint).unwrap(), entrypoint_bytes);
    assert_eq!(std::fs::read(&manifest).unwrap(), manifest_bytes);
    assert!(stale.join("keep.txt").is_file());
    assert!(!data.join("KeyViewer.ini.emmm-disabled").exists());
}

#[tokio::test]
async fn missing_mods_root_is_not_created_by_post_apply() {
    let ctx = crate::test_utils::init_test_db().await;
    let temp = TempDir::new().unwrap();
    let missing = temp.path().join("missing-mods");

    let result = run_post_apply_tasks(PostApplyContext {
        pool: ctx.pool,
        game_id: "missing-game".to_string(),
        mods_path: missing.clone(),
        hotkeys: HotkeyConfig::default(),
        keyviewer: KeyViewerConfig::default(),
        safe_mode: false,
        status_fields: None,
    })
    .await;

    assert!(matches!(result, Err(AppError::NotFound(_))));
    assert!(!missing.exists());
}

#[tokio::test]
async fn missing_catalog_publishes_a_status_only_overlay() {
    let ctx = crate::test_utils::init_test_db().await;
    let pool = ctx.pool;
    let temp = TempDir::new().unwrap();
    let mods = temp.path().join("Mods");
    std::fs::create_dir_all(&mods).unwrap();
    let legacy_entrypoint = mods.join(".emmm_data").join("KeyViewer.ini");
    let legacy_content = "; =================================================================\n;   KeyViewer.ini — Auto-generated by EMMM\n;   Do not edit manually.\n; =================================================================\n\n[KeyEMMM_Toggle]\nkey = F7\ntype = cycle\n$kv_active = 0, 1\n\n[CommandList_EMM_Render]\nif $kv_active == 1\nendif\n";
    std::fs::create_dir_all(legacy_entrypoint.parent().unwrap()).unwrap();
    std::fs::write(&legacy_entrypoint, legacy_content).unwrap();
    let game_path = temp.path().to_string_lossy().into_owned();
    let mods_path = mods.to_string_lossy().into_owned();
    crate::test_utils::insert_test_game(
        &pool,
        &crate::test_utils::TestGameFixture {
            id: "game-status-only",
            name: "GIMI",
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: &game_path,
            mods_path: Some(&mods_path),
        },
    )
    .await
    .unwrap();

    let hotkeys = HotkeyConfig {
        preset_status_overlay_enabled: true,
        ..HotkeyConfig::default()
    };

    run_post_apply_tasks(PostApplyContext {
        pool: pool.clone(),
        game_id: "game-status-only".to_string(),
        mods_path: mods.clone(),
        hotkeys: hotkeys.clone(),
        keyviewer: KeyViewerConfig {
            enabled: false,
            ..KeyViewerConfig::default()
        },
        safe_mode: false,
        status_fields: None,
    })
    .await
    .unwrap();

    let entrypoint =
        std::fs::read_to_string(mods.join(".emmm_data").join("KeyViewer.ini")).unwrap();
    assert!(entrypoint.contains("ResourceEMMM_Status"));
    assert!(!entrypoint.contains("[KeyEMMMv1_ToggleOverlay]"));
    assert!(!entrypoint.contains("[TextureOverride_EMMMv1_"));
    assert!(entrypoint.contains("generations/"));
    assert_eq!(
        std::fs::read_to_string(
            mods.join(".emmm_data")
                .join("KeyViewer.ini.emmm-legacy-backup"),
        )
        .unwrap(),
        legacy_content
    );

    run_post_apply_tasks(PostApplyContext {
        pool,
        game_id: "game-status-only".to_string(),
        mods_path: mods.clone(),
        hotkeys,
        keyviewer: KeyViewerConfig {
            enabled: false,
            ..KeyViewerConfig::default()
        },
        safe_mode: false,
        status_fields: None,
    })
    .await
    .unwrap();
    let generations = mods.join(".emmm_data").join("generations");
    let published_generation = published_generation_dir(&mods);
    assert!(published_generation.join("status").is_dir());
    let nested_generation_dirs = std::fs::read_dir(&generations)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter(|entry| entry.file_name().to_string_lossy().starts_with('g'))
        .count();
    assert_eq!(nested_generation_dirs, 1);
}

#[tokio::test]
async fn missing_catalog_generates_a_hash_based_mod_panel() {
    let ctx = crate::test_utils::init_test_db().await;
    let temp = TempDir::new().unwrap();
    let mods = temp.path().join("Mods");
    let core = temp.path().join("Core").join("GIMI");
    let mod_dir = mods.join("Unclassified Arlecchino");
    std::fs::create_dir_all(&core).unwrap();
    std::fs::create_dir_all(&mod_dir).unwrap();
    std::fs::write(
        temp.path().join("d3dx.ini"),
        "[Include]\ninclude_recursive = Mods\ninclude = Core/GIMI/main.ini\n",
    )
    .unwrap();
    std::fs::write(
            core.join("main.ini"),
            "namespace = GIMIv8\nResourceText = null\nResourceTextParams = null\n[CommandListPrintText]\nchecktextureoverride = vb0\n",
        )
        .unwrap();
    std::fs::write(
            mod_dir.join("Arlecchino.ini"),
            "[TextureOverrideArlecchinoPosition]\nhash = A1B2C3D4\n\n[KeyArlecchino]\nkey = CTRL+[\nback = NO_CTRL+ALT+]\n",
        )
        .unwrap();
    let game_path = temp.path().to_string_lossy().into_owned();
    let mods_path = mods.to_string_lossy().into_owned();
    crate::test_utils::insert_test_game(
        &ctx.pool,
        &crate::test_utils::TestGameFixture {
            id: "game-mod-fallback",
            name: "GIMI",
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: &game_path,
            mods_path: Some(&mods_path),
        },
    )
    .await
    .unwrap();
    crate::test_utils::insert_test_mod(
        &ctx.pool,
        &crate::test_utils::TestModFixture {
            id: "unclassified-mod-fallback",
            game_id: "game-mod-fallback",
            object_id: None,
            actual_name: "Unclassified Arlecchino",
            folder_path: "Unclassified Arlecchino",
            status: crate::modules::games::api::domain::models::ItemStatus::Enabled,
            is_safe: true,
            object_type: Some("Other"),
            mods_path: Some(&mods_path),
        },
    )
    .await
    .unwrap();

    run_post_apply_tasks(PostApplyContext {
        pool: ctx.pool,
        game_id: "game-mod-fallback".to_string(),
        mods_path: mods.clone(),
        hotkeys: HotkeyConfig::default(),
        keyviewer: KeyViewerConfig::default(),
        safe_mode: false,
        status_fields: None,
    })
    .await
    .expect("a catalog is not required for the hash-based mod fallback");

    let entrypoint =
        std::fs::read_to_string(mods.join(".emmm_data").join("KeyViewer.ini")).unwrap();
    assert!(entrypoint.contains("hash = a1b2c3d4"));
    assert!(entrypoint.contains("[TextureOverride_EMMMv1_Unclassified_Arlecchino"));

    let generation = published_generation_dir(&mods);
    let keybind_text = std::fs::read_to_string(
        generation
            .join("keybinds")
            .join("active")
            .join("character_000.txt"),
    )
    .unwrap();
    assert!(keybind_text.contains("Unclassified Arlecchino"));
    assert!(keybind_text.contains("Ctrl+[ | Alt+]"), "{keybind_text}");
    assert!(keybind_text.contains("[F7] Toggle Overlay"));
}

#[tokio::test]
async fn unclassified_enabled_mod_generates_keyviewer_from_catalog_and_ini() {
    let temp = TempDir::new().unwrap();
    let pool = file_backed_test_pool(&temp.path().join("app.db")).await;
    let importer = temp.path().join("importer");
    let mods = importer.join("Mods");
    let core = importer.join("Core").join("GIMI");
    let mod_dir = mods.join("Unclassified Arlecchino");
    std::fs::create_dir_all(&core).unwrap();
    std::fs::create_dir_all(&mod_dir).unwrap();
    std::fs::write(
        importer.join("d3dx.ini"),
        "[Include]\ninclude_recursive = Mods\ninclude = Core/GIMI/main.ini\n",
    )
    .unwrap();
    std::fs::write(
            core.join("main.ini"),
            "namespace = GIMIv8\nResourceText = null\nResourceTextParams = null\n[CommandListPrintText]\nchecktextureoverride = vb0\n",
        )
        .unwrap();
    std::fs::write(
            mod_dir.join("Arlecchino.ini"),
            "[TextureOverrideArlecchinoPosition]\nhash = A1B2C3D4\n\n[KeyArlecchino]\nkey = CTRL+[\nback = NO_CTRL+ALT+]\ntype = toggle\n",
        )
        .unwrap();
    let importer_path = importer.to_string_lossy().into_owned();
    let mods_path = mods.to_string_lossy().into_owned();
    crate::test_utils::insert_test_game(
        &pool,
        &crate::test_utils::TestGameFixture {
            id: "unclassified-keyviewer",
            name: "GIMI",
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            path: &importer_path,
            mods_path: Some(&mods_path),
        },
    )
    .await
    .unwrap();
    crate::test_utils::insert_test_mod(
        &pool,
        &crate::test_utils::TestModFixture {
            id: "unclassified-mod",
            game_id: "unclassified-keyviewer",
            object_id: None,
            actual_name: "Unclassified Arlecchino",
            folder_path: "Unclassified Arlecchino",
            status: crate::modules::games::api::domain::models::ItemStatus::Enabled,
            is_safe: true,
            object_type: Some("Other"),
            mods_path: Some(&mods_path),
        },
    )
    .await
    .unwrap();
    install_gimi_runtime_catalog(temp.path());
    let hotkeys = HotkeyConfig {
        safe_mode: "F8".to_string(),
        prev_preset: "Shift+F8".to_string(),
        next_preset: "Ctrl+F8".to_string(),
        toggle_overlay: "F9".to_string(),
        preset_status_overlay_enabled: true,
        ..HotkeyConfig::default()
    };

    run_post_apply_tasks(PostApplyContext {
        pool: pool.clone(),
        game_id: "unclassified-keyviewer".to_string(),
        mods_path: mods.clone(),
        hotkeys,
        keyviewer: KeyViewerConfig::default(),
        safe_mode: false,
        status_fields: None,
    })
    .await
    .expect("unclassified enabled mod must still generate a KeyViewer observer");

    let entrypoint =
        std::fs::read_to_string(mods.join(".emmm_data").join("KeyViewer.ini")).unwrap();
    assert!(entrypoint.contains("[TextureOverride_EMMMv1_Arlecchino_0_S0]"));
    assert!(!entrypoint.contains("[TextureOverride_EMMMv1_Unclassified_Arlecchino"));
    assert!(entrypoint.contains("hash = a1b2c3d4"));
    assert!(entrypoint.contains("key = F9"));
    assert!(entrypoint.contains("type = cycle"));

    let generation = published_generation_dir(&mods);
    let keybind_text = std::fs::read_to_string(
        generation
            .join("keybinds")
            .join("active")
            .join("character_000.txt"),
    )
    .unwrap();
    assert!(keybind_text.contains("Arlecchino"));
    assert!(keybind_text.contains("Ctrl+[ | Alt+]"), "{keybind_text}");
    assert!(keybind_text.contains("[F9] Toggle Overlay"));
    let status_text =
        std::fs::read_to_string(generation.join("status").join("runtime_status.txt")).unwrap();
    assert_eq!(
        status_text,
        "Safe Mode: OFF | Toggle: F8\nCollection: None\nPrevious: SHIFT+F8 | Next: CTRL+F8\nKeyViewer: ON | Toggle: F9\nReload config: manual reload required"
    );

    pool.close().await;
}

#[test]
fn repeated_overlay_disable_preserves_existing_backups() {
    let temp = TempDir::new().unwrap();
    let entrypoint = temp.path().join("KeyViewer.ini");
    let backup = temp.path().join("KeyViewer.ini.emmm-disabled");
    let first = "; EMMM-Artifact: KeyViewer v1\nnamespace = EMMMv1\n; first";
    let second = "; EMMM-Artifact: KeyViewer v1\nnamespace = EMMMv1\n; second";
    std::fs::write(&entrypoint, first).unwrap();
    assert!(disable_owned_entrypoint(temp.path()).unwrap());
    std::fs::write(&entrypoint, second).unwrap();
    assert!(disable_owned_entrypoint(temp.path()).unwrap());
    assert!(!entrypoint.exists());
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), first);
    let contents = std::fs::read_dir(temp.path())
        .unwrap()
        .map(|entry| std::fs::read_to_string(entry.unwrap().path()).unwrap())
        .collect::<Vec<_>>();
    assert!(contents.contains(&second.to_string()));
}

#[test]
fn duplicate_recovery_preserves_journal_when_original_conflicts() {
    let temp = TempDir::new().unwrap();
    let mods = temp.path().join("Mods");
    let emmm_data = mods.join(".emmm_data");
    let duplicate = mods.join("Legacy/KeyViewer.ini");
    std::fs::create_dir_all(duplicate.parent().unwrap()).unwrap();
    let owned = "; EMMM-Artifact: KeyViewer v1\nnamespace = EMMMv1";
    std::fs::write(&duplicate, owned).unwrap();
    let migrated = migrate_duplicate_keyviewer_entrypoints(
        std::slice::from_ref(&mods),
        &mods,
        &emmm_data,
        "g100-1-0",
    )
    .unwrap();
    std::fs::write(&duplicate, "user replacement").unwrap();
    assert!(recover_duplicate_migration(&emmm_data, &emmm_data.join("KeyViewer.ini")).is_err());
    assert!(duplicate_migration_journal_path(&emmm_data).exists());
    assert_eq!(
        std::fs::read_to_string(&duplicate).unwrap(),
        "user replacement"
    );
    assert_eq!(std::fs::read_to_string(&migrated[0].backup).unwrap(), owned);
    std::fs::remove_file(&duplicate).unwrap();
    recover_duplicate_migration(&emmm_data, &emmm_data.join("KeyViewer.ini")).unwrap();
    assert_eq!(std::fs::read_to_string(&duplicate).unwrap(), owned);
    assert!(!duplicate_migration_journal_path(&emmm_data).exists());
}

#[test]
fn overlay_disable_preserves_unknown_backup_and_uses_non_ini_name() {
    let temp = TempDir::new().unwrap();
    let entrypoint = temp.path().join("KeyViewer.ini");
    let backup = temp.path().join("KeyViewer.ini.emmm-disabled");
    std::fs::write(&backup, "unknown backup").unwrap();
    let owned = "; EMMM-Artifact: KeyViewer v1\nnamespace = EMMMv1";
    std::fs::write(&entrypoint, owned).unwrap();
    disable_owned_entrypoint(temp.path()).unwrap();
    assert!(!entrypoint.exists());
    assert_eq!(std::fs::read_to_string(backup).unwrap(), "unknown backup");
    let paths = std::fs::read_dir(temp.path())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect::<Vec<_>>();
    assert_eq!(paths.len(), 2);
    assert!(paths
        .iter()
        .all(|path| path.extension().is_none_or(|extension| extension != "ini")));
    assert!(paths
        .iter()
        .any(|path| std::fs::read_to_string(path).unwrap() == owned));
}

#[test]
fn duplicate_rollback_reports_original_failure_and_keeps_unsettled_journal() {
    let temp = TempDir::new().unwrap();
    let original = temp.path().join("Legacy/KeyViewer.ini");
    let migrations = vec![MigratedEntrypoint {
        backup: original.with_extension("ini.emmm-backup"),
        original,
    }];
    write_duplicate_migration_journal(temp.path(), "g100-1-0", &migrations).unwrap();
    let error = rollback_duplicate_migration_after_error(
        temp.path(),
        &migrations,
        AppError::Io("original publication failure".into()),
    );
    assert!(error.to_string().contains("original publication failure"));
    assert!(error.to_string().contains("rollback also failed"));
    assert!(duplicate_migration_journal_path(temp.path()).exists());
    assert!(recover_duplicate_migration(temp.path(), &temp.path().join("KeyViewer.ini")).is_err());
    assert!(duplicate_migration_journal_path(temp.path()).exists());
}

#[cfg(windows)]
#[test]
fn duplicate_recovery_preserves_journal_until_locked_backup_can_restore() {
    use std::os::windows::fs::OpenOptionsExt;
    let temp = TempDir::new().unwrap();
    let mods = temp.path().join("Mods");
    let emmm_data = mods.join(".emmm_data");
    let duplicate = mods.join("Legacy/KeyViewer.ini");
    let other_duplicate = mods.join("Other/KeyViewer.ini");
    std::fs::create_dir_all(duplicate.parent().unwrap()).unwrap();
    std::fs::create_dir_all(other_duplicate.parent().unwrap()).unwrap();
    let owned = "; EMMM-Artifact: KeyViewer v1\nnamespace = EMMMv1";
    std::fs::write(&duplicate, owned).unwrap();
    std::fs::write(&other_duplicate, owned).unwrap();
    let migrated = migrate_duplicate_keyviewer_entrypoints(
        std::slice::from_ref(&mods),
        &mods,
        &emmm_data,
        "g100-1-0",
    )
    .unwrap();
    let holder = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(3)
        .open(&migrated[0].backup)
        .unwrap();
    assert!(recover_duplicate_migration(&emmm_data, &emmm_data.join("KeyViewer.ini")).is_err());
    assert!(duplicate_migration_journal_path(&emmm_data).exists());
    assert!(!duplicate.exists());
    assert_eq!(std::fs::read_to_string(&other_duplicate).unwrap(), owned);
    drop(holder);
    recover_duplicate_migration(&emmm_data, &emmm_data.join("KeyViewer.ini")).unwrap();
    assert_eq!(std::fs::read_to_string(&duplicate).unwrap(), owned);
    assert!(!duplicate_migration_journal_path(&emmm_data).exists());
}

#[test]
fn disabling_only_touches_a_verified_emmm_entrypoint() {
    let temp = TempDir::new().unwrap();
    let emmm_data = temp.path().join(".emmm_data");
    std::fs::create_dir_all(&emmm_data).unwrap();
    let entrypoint = emmm_data.join("KeyViewer.ini");
    std::fs::write(
        &entrypoint,
        "; EMMM-Artifact: KeyViewer v1\nnamespace = EMMMv1",
    )
    .unwrap();

    disable_owned_entrypoint(&emmm_data).unwrap();
    assert!(!entrypoint.exists());
    assert!(emmm_data.join("KeyViewer.ini.emmm-disabled").exists());

    std::fs::write(&entrypoint, "; generated by EMMM").unwrap();
    assert!(disable_owned_entrypoint(&emmm_data).is_err());
    assert!(entrypoint.exists());
}

#[test]
fn legacy_migration_requires_the_generated_keyviewer_structure() {
    assert!(is_migratable_legacy_entrypoint(
        b"; KeyViewer.ini - Auto-generated by EMMM\n[KeyEMMM_Toggle]\n[CommandList_EMM_Render]"
    ));
    assert!(!is_migratable_legacy_entrypoint(
        b"; KeyViewer.ini - Auto-generated by EMMM\n[KeyEMMM_Toggle]"
    ));
    assert!(!is_migratable_legacy_entrypoint(
        b"[CommandList_EMM_Render]"
    ));
}

#[test]
fn duplicate_scan_only_returns_emmm_owned_entrypoints() {
    let temp = TempDir::new().unwrap();
    let mods = temp.path().join("Mods");
    let expected = mods.join(".emmm_data").join("KeyViewer.ini");
    std::fs::create_dir_all(expected.parent().unwrap()).unwrap();
    std::fs::write(&expected, "; KeyViewer.ini — generated by EMMM").unwrap();

    let user_sample = mods.join("_KeyViewer").join("KeyViewer.ini");
    std::fs::create_dir_all(user_sample.parent().unwrap()).unwrap();
    std::fs::write(&user_sample, "; user-owned sample").unwrap();
    assert!(duplicate_keyviewer_entrypoints(std::slice::from_ref(&mods), &mods).is_empty());

    let duplicate = mods.join("Legacy").join("KeyViewer.ini");
    std::fs::create_dir_all(duplicate.parent().unwrap()).unwrap();
    std::fs::write(&duplicate, "; KeyViewer.ini — generated by EMMM").unwrap();
    std::fs::write(
        &duplicate,
        "; EMMM-Artifact: KeyViewer v1\nnamespace = EMMMv1",
    )
    .unwrap();
    assert_eq!(
        duplicate_keyviewer_entrypoints(std::slice::from_ref(&mods), &mods),
        vec![duplicate]
    );
}

#[test]
fn duplicate_scan_covers_every_effective_include_root() {
    let temp = TempDir::new().unwrap();
    let primary = temp.path().join("Mods");
    let secondary = temp.path().join("SharedMods");
    let duplicate = secondary.join(".emmm_data").join("KeyViewer.ini");
    std::fs::create_dir_all(&primary).unwrap();
    std::fs::create_dir_all(duplicate.parent().unwrap()).unwrap();
    std::fs::write(
        &duplicate,
        "; EMMM-Artifact: KeyViewer v1\nnamespace = EMMMv1",
    )
    .unwrap();

    assert_eq!(
        duplicate_keyviewer_entrypoints(&[primary.clone(), secondary], &primary),
        vec![duplicate]
    );
}

#[test]
fn duplicate_migration_keeps_a_rollback_backup() {
    let temp = TempDir::new().unwrap();
    let mods = temp.path().join("Mods");
    let emmm_data = mods.join(".emmm_data");
    let duplicate = mods.join("Legacy").join("KeyViewer.ini");
    std::fs::create_dir_all(duplicate.parent().unwrap()).unwrap();
    std::fs::write(&duplicate, "; KeyViewer.ini — generated by EMMM").unwrap();

    std::fs::write(
        &duplicate,
        "; EMMM-Artifact: KeyViewer v1\nnamespace = EMMMv1",
    )
    .unwrap();
    let migrated = migrate_duplicate_keyviewer_entrypoints(
        std::slice::from_ref(&mods),
        &mods,
        &emmm_data,
        "g100-1-0",
    )
    .unwrap();
    assert!(!duplicate.exists());
    assert_eq!(migrated.len(), 1);
    assert!(migrated[0].backup.exists());
    assert!(duplicate_migration_journal_path(&emmm_data).exists());

    rollback_duplicate_keyviewer_migrations(&migrated).unwrap();
    clear_duplicate_migration_journal(&emmm_data).unwrap();
    assert!(duplicate.exists());
}

#[test]
fn incomplete_duplicate_migration_restores_legacy_entrypoints() {
    let temp = TempDir::new().unwrap();
    let mods = temp.path().join("Mods");
    let emmm_data = mods.join(".emmm_data");
    let entrypoint = emmm_data.join("KeyViewer.ini");
    let duplicate = mods.join("Legacy").join("KeyViewer.ini");
    std::fs::create_dir_all(duplicate.parent().unwrap()).unwrap();
    std::fs::write(
        &duplicate,
        "; EMMM-Artifact: KeyViewer v1\nnamespace = EMMMv1",
    )
    .unwrap();

    let migrated = migrate_duplicate_keyviewer_entrypoints(
        std::slice::from_ref(&mods),
        &mods,
        &emmm_data,
        "g100-1-0",
    )
    .unwrap();
    assert!(!duplicate.exists());

    recover_duplicate_migration(&emmm_data, &entrypoint).unwrap();

    assert!(duplicate.exists());
    assert!(!duplicate_migration_journal_path(&emmm_data).exists());
    assert!(!migrated[0].backup.exists());
}

#[test]
fn committed_duplicate_migration_keeps_legacy_backups_after_recovery() {
    let temp = TempDir::new().unwrap();
    let mods = temp.path().join("Mods");
    let emmm_data = mods.join(".emmm_data");
    let entrypoint = emmm_data.join("KeyViewer.ini");
    let duplicate = mods.join("Legacy").join("KeyViewer.ini");
    std::fs::create_dir_all(duplicate.parent().unwrap()).unwrap();
    std::fs::write(
        &duplicate,
        "; EMMM-Artifact: KeyViewer v1\nnamespace = EMMMv1",
    )
    .unwrap();

    let migrated = migrate_duplicate_keyviewer_entrypoints(
        std::slice::from_ref(&mods),
        &mods,
        &emmm_data,
        "g100-1-0",
    )
    .unwrap();
    std::fs::create_dir_all(
        emmm_data
            .join(KEYVIEWER_RESOURCE_ROOT)
            .join("g100-1-0")
            .join("status"),
    )
    .unwrap();
    std::fs::write(
            &entrypoint,
            "; EMMM-Artifact: KeyViewer v1\nnamespace = EMMMv1\nfilename = generations/g100-1-0/status/runtime_status.txt",
        )
        .unwrap();

    recover_duplicate_migration(&emmm_data, &entrypoint).unwrap();

    assert!(!duplicate.exists());
    assert!(migrated[0].backup.exists());
    assert!(!duplicate_migration_journal_path(&emmm_data).exists());
}

#[test]
fn multi_character_mod_requires_explicit_key_section_ownership() {
    assert!(section_mentions_object("KeyArlecchino", "Arlecchino"));
    assert!(section_mentions_object(
        "Key_Arlecchino_Skill",
        "Arlecchino"
    ));
    assert!(!section_mentions_object("KeyGeneric", "Arlecchino"));
    assert!(!section_mentions_object("KeyAmber", "Arlecchino"));
}

#[test]
fn preflight_uses_the_effective_include_root_and_installed_capabilities() {
    let temp = TempDir::new().unwrap();
    let mods = temp.path().join("Mods");
    let core = temp.path().join("Core").join("GIMI");
    std::fs::create_dir_all(&mods).unwrap();
    std::fs::create_dir_all(&core).unwrap();
    std::fs::write(
        temp.path().join("d3dx.ini"),
        "[Include]\ninclude_recursive = Mods\ninclude = Core/GIMI/main.ini\n",
    )
    .unwrap();
    std::fs::write(
            core.join("main.ini"),
            "namespace = GIMIv8\nResourceText = null\nResourceTextParams = null\n[CommandListPrintText]\nchecktextureoverride = vb0\nchecktextureoverride = ps-t1\n",
        )
        .unwrap();

    let preflight = read_runtime_preflight(
        temp.path(),
        &mods,
        crate::modules::games::api::domain::models::GameType::Gimi,
    )
    .unwrap();

    assert_eq!(preflight.runtime_mods_root, canonical_or_original(&mods));
    assert!(preflight.renderer_available);
    assert!(preflight.callback_slots.contains("vb0"));
    assert!(preflight.callback_slots.contains("ps-t1"));
}

#[test]
fn preflight_reads_ascii_directives_from_non_utf8_importer_ini() {
    let temp = TempDir::new().unwrap();
    let mods = temp.path().join("Mods");
    let core = temp.path().join("Core");
    std::fs::create_dir_all(&mods).unwrap();
    std::fs::create_dir_all(&core).unwrap();
    std::fs::write(
        temp.path().join("d3dx.ini"),
        "[Include]\ninclude_recursive = Mods\n",
    )
    .unwrap();
    std::fs::write(
            core.join("renderer.ini"),
            "namespace = GIMIv8\nResourceText = null\nResourceTextParams = null\n[CommandListPrintText]\nchecktextureoverride = vb0\n",
        )
        .unwrap();
    let user_ini = temp.path().join("d3dx_user.ini");
    let user_bytes =
        b"$\\mods\\rosaria\\imp\xEDa\\merged.ini\\swapvar = 1\nchecktextureoverride = ps-t1\n";
    std::fs::write(&user_ini, user_bytes).unwrap();

    let preflight = read_runtime_preflight(
        temp.path(),
        &mods,
        crate::modules::games::api::domain::models::GameType::Gimi,
    )
    .unwrap();

    assert!(preflight.renderer_available);
    assert!(preflight.callback_slots.contains("vb0"));
    assert!(preflight.callback_slots.contains("ps-t1"));
    assert_eq!(std::fs::read(user_ini).unwrap(), user_bytes);
}

#[test]
fn preflight_cache_invalidates_when_an_importer_ini_snapshot_changes() {
    let temp = TempDir::new().unwrap();
    let mods = temp.path().join("Mods");
    let core = temp.path().join("Core");
    std::fs::create_dir_all(&mods).unwrap();
    std::fs::create_dir_all(&core).unwrap();
    std::fs::write(
        temp.path().join("d3dx.ini"),
        "[Include]\ninclude_recursive = Mods\n",
    )
    .unwrap();
    let renderer = core.join("renderer.ini");
    std::fs::write(
            &renderer,
            "namespace = GIMIv8\nResourceText = null\nResourceTextParams = null\n[CommandListPrintText]\nchecktextureoverride = vb0\n",
        )
        .unwrap();

    let first = read_runtime_preflight(
        temp.path(),
        &mods,
        crate::modules::games::api::domain::models::GameType::Gimi,
    )
    .unwrap();
    let second = read_runtime_preflight(
        temp.path(),
        &mods,
        crate::modules::games::api::domain::models::GameType::Gimi,
    )
    .unwrap();
    assert_eq!(first, second);

    std::fs::write(
            renderer,
            "namespace = GIMIv8\nResourceText = null\nResourceTextParams = null\n[CommandListPrintText]\nchecktextureoverride = ib\nchecktextureoverride = ps-t1\n",
        )
        .unwrap();
    let changed = read_runtime_preflight(
        temp.path(),
        &mods,
        crate::modules::games::api::domain::models::GameType::Gimi,
    )
    .unwrap();
    assert!(!changed.callback_slots.contains("vb0"));
    assert!(changed.callback_slots.contains("ib"));
    assert!(changed.callback_slots.contains("ps-t1"));
}

#[test]
fn preflight_rejects_a_configured_root_outside_include_recursive() {
    let temp = TempDir::new().unwrap();
    let mods = temp.path().join("Mods");
    let wrong_mods = temp.path().join("OtherMods");
    std::fs::create_dir_all(&mods).unwrap();
    std::fs::create_dir_all(&wrong_mods).unwrap();
    std::fs::write(
        temp.path().join("d3dx.ini"),
        "[Include]\ninclude_recursive = Mods\n",
    )
    .unwrap();

    let error = read_runtime_preflight(
        temp.path(),
        &wrong_mods,
        crate::modules::games::api::domain::models::GameType::Gimi,
    )
    .unwrap_err();
    assert!(error.to_string().contains("RuntimeModsRootMismatch"));
}

#[test]
fn target_requires_an_active_callback_for_its_resource_slot() {
    let preflight = RuntimePreflight {
        runtime_mods_root: PathBuf::from("Mods"),
        runtime_include_roots: vec![PathBuf::from("Mods")],
        text_namespace: "GIMIv8".to_string(),
        renderer_available: true,
        callback_slots: HashSet::from(["vb0".to_string()]),
        diagnostics: Vec::new(),
    };
    let position_target = RuntimeTarget {
        variant: "Default".to_string(),
        component: None,
        resource_kind: RuntimeResourceKind::PositionVb,
        hash: "1234abcd".to_string(),
        slot: None,
        match_first_index: None,
        provenance:
            crate::modules::matching::api::deep_matcher::models::types::RuntimeTargetProvenance {
                source_repo: "fixture".to_string(),
                commit: "abc".to_string(),
                path: "hash.json".to_string(),
            },
    };
    let texture_target = RuntimeTarget {
        resource_kind: RuntimeResourceKind::Texture,
        slot: Some("ps-t1".to_string()),
        ..position_target.clone()
    };

    assert!(target_is_supported_by_runtime(&position_target, &preflight));
    assert!(!target_is_supported_by_runtime(&texture_target, &preflight));
}

#[test]
fn recover_duplicate_migration_rejects_traversal_and_non_keyviewer_entries() {
    let temp = TempDir::new().unwrap();
    let emmm_data = temp.path().join("emmm_data");
    let mods = temp.path().join("Mods");
    let entrypoint = mods.join("EMMMKeyViewer").join("KeyViewer.ini");
    std::fs::create_dir_all(&emmm_data).unwrap();
    std::fs::create_dir_all(entrypoint.parent().unwrap()).unwrap();
    std::fs::write(&entrypoint, "; entrypoint").unwrap();

    let outside = temp.path().join("outside").join("KeyViewer.ini");
    let outside_backup = temp
        .path()
        .join("outside")
        .join("KeyViewer.ini.emmm-backup");
    std::fs::create_dir_all(outside.parent().unwrap()).unwrap();
    std::fs::write(&outside_backup, "backup").unwrap();

    let traversal_backup = mods
        .join("..")
        .join("outside")
        .join("KeyViewer.ini.emmm-backup");
    let wrong_name = mods.join("SomeMod").join("mod.ini");
    let wrong_backup = mods.join("SomeMod").join("mod.ini.emmm-backup");

    for entry in [
        MigrationJournalEntry {
            original: outside.clone(),
            backup: outside_backup,
        },
        MigrationJournalEntry {
            original: outside,
            backup: traversal_backup,
        },
        MigrationJournalEntry {
            original: wrong_name,
            backup: wrong_backup,
        },
    ] {
        let journal = serde_json::to_string(&[entry]).unwrap();
        std::fs::write(duplicate_migration_journal_path(&emmm_data), journal).unwrap();
        assert!(recover_duplicate_migration(&emmm_data, &entrypoint).is_err());
    }
}

#[test]
fn preflight_warns_when_debugger_ini_is_included() {
    let temp = TempDir::new().unwrap();
    let mods = temp.path().join("Mods");
    let core = temp.path().join("Core");
    std::fs::create_dir_all(&mods).unwrap();
    std::fs::create_dir_all(&core).unwrap();
    std::fs::write(
        core.join("renderer.ini"),
        "namespace = GIMIv8\nResourceText = null\nResourceTextParams = null\n[CommandListPrintText]\nchecktextureoverride = vb0\n",
    )
    .unwrap();

    std::fs::write(
        temp.path().join("d3dx.ini"),
        "[Include]\n;include = Core\\Debugger\\Debugger.ini\ninclude_recursive = Mods\n",
    )
    .unwrap();
    let clean = read_runtime_preflight(
        temp.path(),
        &mods,
        crate::modules::games::api::domain::models::GameType::Gimi,
    )
    .unwrap();
    assert!(!clean
        .diagnostics
        .iter()
        .any(|diag| diag.starts_with("DebuggerActive:")));

    std::fs::write(
        temp.path().join("d3dx.ini"),
        "[Include]\ninclude = Core\\Debugger\\Debugger.ini\ninclude_recursive = Mods\n",
    )
    .unwrap();
    let active = read_runtime_preflight(
        temp.path(),
        &mods,
        crate::modules::games::api::domain::models::GameType::Gimi,
    )
    .unwrap();
    assert!(active
        .diagnostics
        .iter()
        .any(|diag| diag.starts_with("DebuggerActive:")));
}

#[test]
fn preflight_detects_nested_debugger_include_and_caches_diagnostics() {
    let temp = TempDir::new().unwrap();
    let mods = temp.path().join("Mods");
    let core = temp.path().join("Core").join("GIMI");
    std::fs::create_dir_all(&mods).unwrap();
    std::fs::create_dir_all(&core).unwrap();
    std::fs::write(
        temp.path().join("d3dx.ini"),
        "[Include]\ninclude_recursive = Mods\n",
    )
    .unwrap();
    std::fs::write(
        core.join("main.ini"),
        "namespace = GIMIv8\nResourceText = null\nResourceTextParams = null\n[CommandListPrintText]\nchecktextureoverride = vb0\n[Include]\ninclude = Debugger\\Debugger.ini\n",
    )
    .unwrap();

    let preflight = read_runtime_preflight(
        temp.path(),
        &mods,
        crate::modules::games::api::domain::models::GameType::Gimi,
    )
    .unwrap();
    assert_eq!(
        preflight
            .diagnostics
            .iter()
            .filter(|diag| diag.starts_with("DebuggerActive:"))
            .count(),
        1
    );
    let cached = cached_preflight_diagnostics(
        temp.path(),
        &mods,
        crate::modules::games::api::domain::models::GameType::Gimi,
    );
    assert!(cached
        .iter()
        .any(|diag| diag.starts_with("DebuggerActive:")));
}

#[test]
fn catalog_entries_include_non_character_runtime_targets() {
    use crate::modules::workspace::api::scanner::master_db::CatalogKeyviewerEntry;

    let preflight = RuntimePreflight {
        runtime_mods_root: PathBuf::from("Mods"),
        runtime_include_roots: vec![PathBuf::from("Mods")],
        text_namespace: "GIMIv8".to_string(),
        renderer_available: true,
        callback_slots: HashSet::from(["vb0".to_string(), "ib".to_string()]),
        diagnostics: Vec::new(),
    };
    let provenance =
        crate::modules::matching::api::deep_matcher::models::types::RuntimeTargetProvenance {
            source_repo: "fixture".to_string(),
            commit: "abc".to_string(),
            path: "hash.json".to_string(),
        };
    let entries = vec![
        CatalogKeyviewerEntry {
            name: "Mistsplitter".to_string(),
            object_type: "Weapon".to_string(),
            aliases: vec![],
            runtime_targets: vec![RuntimeTarget {
                variant: "Default".to_string(),
                component: None,
                resource_kind: RuntimeResourceKind::IndexBuffer,
                hash: "AAAA1111".to_string(),
                slot: Some("ib".to_string()),
                match_first_index: None,
                provenance: provenance.clone(),
            }],
            catalog_id: "test-cat".to_string(),
            catalog_version: "1.0.0".to_string(),
        },
        CatalogKeyviewerEntry {
            name: "IgnoredBucket".to_string(),
            object_type: "Other".to_string(),
            aliases: vec![],
            runtime_targets: vec![RuntimeTarget {
                variant: "Default".to_string(),
                component: None,
                resource_kind: RuntimeResourceKind::PositionVb,
                hash: "BBBB2222".to_string(),
                slot: None,
                match_first_index: None,
                provenance,
            }],
            catalog_id: "test-cat".to_string(),
            catalog_version: "1.0.0".to_string(),
        },
    ];

    let mapped = kv_entries_from_catalog(entries, &preflight);
    assert_eq!(mapped.len(), 1);
    assert_eq!(mapped[0].name, "Mistsplitter");
    assert_eq!(mapped[0].object_type, "Weapon");
    assert_eq!(mapped[0].code_hashes, vec!["aaaa1111".to_string()]);
}

#[test]
fn manifest_verifies_all_keybind_page_files_for_multipage_panels() {
    use crate::modules::automation::api::keyviewer::{
        generator,
        matcher::{MatchConfidence, MatchResult},
        models::{KeyViewerPanel, SourceKeyBinding},
    };
    use crate::modules::library::api::ini::document::KeyBinding;

    let temp = TempDir::new().unwrap();
    let emmm_data = temp.path().join(".emmm_data");
    let generation_id = format!("g{}", "b".repeat(64));
    let generation = emmm_data.join(KEYVIEWER_RESOURCE_ROOT).join(&generation_id);
    std::fs::create_dir_all(generation.join("keybinds/active")).unwrap();

    let keybinds = (1..=80)
        .map(|index| KeyBinding {
            section_name: format!("KeyToggle{index}"),
            key: Some(format!("F{index}")),
            back: None,
            binding_type: Some(format!("Toggle_{index}")),
            condition: None,
            key_line_idx: Some(index),
            back_line_idx: None,
        })
        .collect();
    let panel = KeyViewerPanel {
        match_result: MatchResult {
            object_name: "Furina".to_string(),
            object_type: "Character".to_string(),
            score: 1.0,
            matched_hashes: vec!["deadbeef".to_string()],
            matched_targets: Vec::new(),
            sentinels: Vec::new(),
            confidence: MatchConfidence::High,
        },
        sources: vec![SourceKeyBinding {
            mod_name: "FurinaMod".to_string(),
            keybinds,
            cycle_summaries: BTreeMap::new(),
            control_labels: BTreeMap::new(),
            ..Default::default()
        }],
    };
    let resources = ExpectedKeyViewerResources {
        panels: &[panel],
        toggle_key: "F7",
        keyviewer: KeyViewerConfig::default(),
        status_text: None,
        game_type: crate::modules::games::api::domain::models::GameType::Gimi,
        text_namespace: None,
    };

    let pages = resources.panel_pages();
    assert_eq!(pages.len(), 1);
    assert!(pages[0].len() > 1);
    for (page_index, body) in pages[0].iter().enumerate() {
        let page_file = generator::keybind_page_file_name(0, page_index);
        std::fs::write(generation.join("keybinds/active").join(page_file), body).unwrap();
    }

    let entrypoint = emmm_data.join("KeyViewer.ini");
    std::fs::write(
        &entrypoint,
        resources.entrypoint_text(&generation_id).unwrap(),
    )
    .unwrap();
    std::fs::write(
        manifest_path(&emmm_data),
        serde_json::to_string(&KeyViewerManifest {
            version: KEYVIEWER_MANIFEST_VERSION,
            fingerprint: "abc".to_string(),
            generation_id: generation_id.clone(),
        })
        .unwrap(),
    )
    .unwrap();

    assert!(published_artifact_matches(
        &emmm_data,
        &entrypoint,
        "abc",
        &resources
    ));
    std::fs::remove_file(
        generation
            .join("keybinds/active")
            .join(generator::keybind_page_file_name(0, 1)),
    )
    .unwrap();
    assert!(!published_artifact_matches(
        &emmm_data,
        &entrypoint,
        "abc",
        &resources
    ));
}

#[test]
fn runtime_preflight_flags_reshade_load_order_risk() {
    let temp = TempDir::new().unwrap();
    let mods = temp.path().join("Mods");
    let core = temp.path().join("Core");
    std::fs::create_dir_all(&mods).unwrap();
    std::fs::create_dir_all(&core).unwrap();
    std::fs::write(
        core.join("text.ini"),
        "namespace = GIMIv8\nResourceText = null\nResourceTextParams = null\n[CommandListPrintText]\nchecktextureoverride = vb0\n",
    )
    .unwrap();
    std::fs::write(
        temp.path().join("d3dx.ini"),
        "[Include]\ninclude_recursive = Mods\n",
    )
    .unwrap();

    let clean = read_runtime_preflight(
        temp.path(),
        &mods,
        crate::modules::games::api::domain::models::GameType::Gimi,
    )
    .unwrap();
    assert!(!clean
        .diagnostics
        .iter()
        .any(|diag| diag.starts_with("ReShadeLoadOrderRisk:")));

    std::fs::write(temp.path().join("ReShade.ini"), "[GENERAL]\n").unwrap();
    std::fs::write(temp.path().join("ReShade64.dll"), b"mz").unwrap();

    let risky = read_runtime_preflight(
        temp.path(),
        &mods,
        crate::modules::games::api::domain::models::GameType::Gimi,
    )
    .unwrap();
    assert!(risky
        .diagnostics
        .iter()
        .any(|diag| diag.starts_with("ReShadeLoadOrderRisk:")));
}
