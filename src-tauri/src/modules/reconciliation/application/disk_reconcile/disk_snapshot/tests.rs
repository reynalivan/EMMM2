use super::*;

#[test]
fn disk_snapshot_skips_container_only_folders_and_indexes_terminal_mod_roots() {
    let temp = tempfile::tempdir().expect("tempdir should be created");
    let object_root = temp.path().join("Alice");
    let container = object_root.join("Nested");
    let terminal = container.join("Blue Dress");
    let empty_container = object_root.join("Empty Container");

    std::fs::create_dir_all(&terminal).expect("terminal folder should be created");
    std::fs::create_dir_all(&empty_container).expect("empty container should be created");
    std::fs::write(
        terminal.join("mod.ini"),
        "[TextureOverrideAlice]\nhash = abc\n",
    )
    .expect("ini should be written");
    std::fs::write(terminal.join("mesh.buf"), "mesh").expect("asset should be written");

    let projection =
        collect_disk_projection(temp.path(), &[], false).expect("snapshot should succeed");

    assert_eq!(projection.objects.len(), 1);
    assert_eq!(projection.objects[0].folder_path, "Alice");
    assert_eq!(projection.mods.len(), 1);
    assert_eq!(
        projection.mods[0].folder_path,
        PathBuf::from("Alice")
            .join("Nested")
            .join("Blue Dress")
            .to_string_lossy()
            .to_string()
    );
}

#[test]
fn onboarding_discovery_classifies_mods_beside_root_files() {
    let temp = tempfile::tempdir().expect("tempdir should be created");
    let terminal = temp.path().join("Alice").join("Blue Dress");
    std::fs::create_dir_all(&terminal).expect("terminal folder should be created");
    std::fs::write(temp.path().join("d3dx.ini"), b"abc")
        .expect("direct root file should be written");
    let ini_bytes = b"[TextureOverrideTest]\nhash = abc\n";
    std::fs::write(terminal.join("mod.ini"), ini_bytes).expect("mod ini should be written");
    std::fs::write(terminal.join("mesh.buf"), b"mesh").expect("mod asset should be written");

    let onboarding = collect_onboarding_disk_discovery(temp.path())
        .expect("onboarding discovery should succeed");
    assert_eq!(onboarding.discovery.projection.mods.len(), 1);
}

#[test]
fn onboarding_discovery_ignores_direct_files_and_hidden_folders_without_sizing() {
    let temp = tempfile::tempdir().expect("tempdir should be created");
    let terminal = temp.path().join("Alice").join("Nested").join("Blue Dress");
    let hidden_terminal = temp.path().join(".cache").join("Ignored Mod");
    std::fs::create_dir_all(&terminal).expect("nested terminal folder should be created");
    std::fs::create_dir_all(&hidden_terminal).expect("hidden terminal folder should be created");
    std::fs::write(temp.path().join("d3dx.ini"), b"abc")
        .expect("direct root file should be written");
    let ini_bytes = b"[TextureOverrideTest]\nhash = abc\n";
    std::fs::write(terminal.join("mod.ini"), ini_bytes).expect("nested mod ini should be written");
    std::fs::write(terminal.join("mesh.buf"), b"asset").expect("nested asset should be written");
    std::fs::write(hidden_terminal.join("mod.ini"), b"hidden")
        .expect("hidden mod ini should be written");

    let census = collect_disk_identity_census(temp.path()).expect("identity census should succeed");
    assert!(census
        .entries
        .iter()
        .all(|entry| !entry.folder_path.starts_with(".cache")));

    let onboarding = collect_onboarding_disk_discovery(temp.path())
        .expect("onboarding discovery should succeed");
    assert_eq!(onboarding.discovery.projection.mods.len(), 1);
}

#[test]
fn fused_onboarding_discovery_matches_legacy_census_and_projection() {
    let temp = tempfile::tempdir().expect("tempdir should be created");
    let blue_dress = temp.path().join("Alice").join("Nested").join("Blue Dress");
    let red_dress = temp.path().join("Bob").join("Red Dress");
    let hidden = temp.path().join("Alice").join(".cache").join("Ignored Mod");
    let nested_asset = blue_dress.join("Assets").join("Textures");
    std::fs::create_dir_all(&nested_asset).expect("nested asset folder should be created");
    std::fs::create_dir_all(&red_dress).expect("second terminal folder should be created");
    std::fs::create_dir_all(&hidden).expect("hidden folder should be created");
    std::fs::create_dir_all(temp.path().join("Alice").join("Empty Container"))
        .expect("empty container should be created");
    std::fs::write(temp.path().join("d3dx.ini"), b"direct root file")
        .expect("direct file should be written");
    for terminal in [&blue_dress, &red_dress] {
        std::fs::write(
            terminal.join("mod.ini"),
            "[TextureOverrideTest]\nhash = abc\n",
        )
        .expect("mod ini should be written");
    }
    std::fs::write(nested_asset.join("diffuse.dds"), b"asset").expect("asset should be written");
    std::fs::write(hidden.join("mod.ini"), b"hidden").expect("hidden ini should be written");

    let legacy_census = collect_disk_identity_census(temp.path()).expect("legacy census");
    let (legacy_projection, legacy_classified_directories) =
        collect_disk_projection_with_progress_and_stats(temp.path(), &[], false, None)
            .expect("legacy projection");
    let fused = collect_onboarding_disk_discovery(temp.path())
        .expect("fused onboarding discovery")
        .discovery;

    let census_shape = |census: &DiskIdentityCensus| {
        census
            .entries
            .iter()
            .map(|entry| {
                (
                    entry.folder_path.clone(),
                    entry.folder_path_key.clone(),
                    entry.raw_name.clone(),
                )
            })
            .collect::<Vec<_>>()
    };
    let object_shape = |projection: &DiskProjection| {
        projection
            .objects
            .iter()
            .map(|entry| {
                (
                    entry.folder_path.clone(),
                    entry.folder_path_key.clone(),
                    entry.name.clone(),
                    entry.is_disabled,
                )
            })
            .collect::<Vec<_>>()
    };
    let mod_shape = |projection: &DiskProjection| {
        projection
            .mods
            .iter()
            .map(|entry| {
                (
                    entry.folder_path.clone(),
                    entry.folder_path_key.clone(),
                    entry.object_folder_path_key.clone(),
                    entry.raw_name.clone(),
                )
            })
            .collect::<Vec<_>>()
    };

    assert_eq!(census_shape(&fused.census), census_shape(&legacy_census));
    assert_eq!(
        object_shape(&fused.projection),
        object_shape(&legacy_projection)
    );
    assert_eq!(mod_shape(&fused.projection), mod_shape(&legacy_projection));
    assert_eq!(
        fused.scan_counts.census_directories,
        legacy_census.entries.len()
    );
    assert_eq!(
        fused.scan_counts.classified_directories,
        legacy_classified_directories
    );
    assert!(!fused.census.has_cross_root_ambiguity());
    assert!(fused.census.entries.iter().any(|entry| {
        entry.folder_path
            == PathBuf::from("Alice")
                .join("Nested")
                .join("Blue Dress")
                .join("Assets")
                .join("Textures")
                .to_string_lossy()
    }));
    assert!(fused
        .census
        .entries
        .iter()
        .all(|entry| !entry.folder_path.contains(".cache")));
}

#[test]
fn identity_census_detects_conflicting_normalized_names_across_roots() {
    let census = DiskIdentityCensus {
        entries: vec![
            DiskIdentityCensusEntry {
                folder_path: "Alice/Shared".to_string(),
                folder_path_key: "shared".to_string(),
                raw_name: "Shared".to_string(),
                absolute_path: PathBuf::from("Alice/Shared"),
            },
            DiskIdentityCensusEntry {
                folder_path: "Bob/shared".to_string(),
                folder_path_key: "shared".to_string(),
                raw_name: "shared".to_string(),
                absolute_path: PathBuf::from("Bob/shared"),
            },
        ],
        top_level_roots: 2,
    };

    assert!(census.has_cross_root_ambiguity());
}

#[test]
fn scoped_onboarding_discovery_scans_only_changed_roots_without_sizing() {
    let temp = tempfile::tempdir().expect("tempdir should be created");
    for root in ["Alice", "Bob"] {
        let terminal = temp.path().join(root).join("Blue Dress");
        std::fs::create_dir_all(&terminal).expect("terminal folder should be created");
        std::fs::write(
            terminal.join("mod.ini"),
            "[TextureOverrideTest]\nhash = abc\n",
        )
        .expect("mod ini should be written");
    }

    let onboarding = collect_scoped_onboarding_disk_discovery(temp.path(), &["Bob".to_string()])
        .expect("scoped onboarding discovery should succeed");

    assert!(onboarding.discovery.scoped);
    assert_eq!(onboarding.discovery.projection.objects.len(), 1);
    assert_eq!(
        onboarding.discovery.projection.objects[0].folder_path,
        "Bob"
    );
}

#[test]
fn scoped_projection_is_derived_from_the_same_full_snapshot() {
    let temp = tempfile::tempdir().expect("tempdir should be created");
    for object in ["Alice", "Bob"] {
        let terminal = temp.path().join(object).join("Blue Dress");
        std::fs::create_dir_all(&terminal).expect("terminal folder should be created");
        std::fs::write(
            terminal.join("mod.ini"),
            "[TextureOverrideTest]\nhash = abc\n",
        )
        .expect("ini should be written");
    }

    let full = collect_disk_projection(temp.path(), &[], false).expect("full snapshot");
    let scoped = full.scoped_to_roots(&["alice".to_string()]);

    assert_eq!(full.objects.len(), 2);
    assert_eq!(scoped.objects.len(), 1);
    assert_eq!(scoped.objects[0].folder_path, "Alice");
    assert_eq!(scoped.mods.len(), 1);
    assert_eq!(scoped.mods[0].object_folder_path_key, "alice");
}

#[test]
fn scoped_discovery_classifies_only_changed_root_after_global_name_census() {
    let temp = tempfile::tempdir().expect("tempdir should be created");
    for object in ["Alice", "Bob", "Carol"] {
        let terminal = temp.path().join(object).join("Blue Dress");
        std::fs::create_dir_all(&terminal).expect("terminal folder should be created");
        std::fs::write(
            terminal.join("mod.ini"),
            "[TextureOverrideTest]\nhash = abc\n",
        )
        .expect("ini should be written");
    }

    let discovery = collect_scoped_disk_discovery_with_progress(
        temp.path(),
        &["Alice".to_string()],
        true,
        None,
    )
    .expect("scoped discovery should succeed");

    assert!(discovery.scoped);
    assert_eq!(discovery.scan_counts.classified_roots, 1);
    assert_eq!(discovery.scan_counts.census_directories, 6);
    assert_eq!(discovery.scan_counts.classified_directories, 1);
    assert_eq!(discovery.projection.objects.len(), 1);
    assert_eq!(discovery.projection.mods.len(), 1);
}

#[test]
fn trusted_scoped_discovery_does_not_census_unrelated_roots() {
    let temp = tempfile::tempdir().expect("tempdir should be created");
    for object in ["Alice", "Bob", "Carol"] {
        let terminal = temp.path().join(object).join("Blue Dress");
        std::fs::create_dir_all(&terminal).expect("terminal folder should be created");
        std::fs::write(
            terminal.join("mod.ini"),
            "[TextureOverrideTest]\nhash = abc\n",
        )
        .expect("ini should be written");
    }

    let discovery = collect_trusted_scoped_disk_discovery_with_progress(
        temp.path(),
        &["Alice".to_string()],
        None,
    )
    .expect("trusted scoped discovery should succeed");

    assert!(discovery.scoped);
    assert_eq!(discovery.scan_counts.classified_roots, 1);
    assert_eq!(discovery.scan_counts.census_directories, 2);
    assert_eq!(discovery.scan_counts.classified_directories, 1);
    assert_eq!(discovery.projection.objects.len(), 1);
    assert_eq!(discovery.projection.objects[0].folder_path, "Alice");
}

#[test]
fn snapshot_tolerates_lossy_ini_bytes_with_warning_instead_of_failing_snapshot() {
    let temp = tempfile::tempdir().expect("tempdir should be created");
    let terminal = temp.path().join("Alice").join("Blue Dress");
    std::fs::create_dir_all(&terminal).expect("terminal folder should be created");
    std::fs::write(terminal.join("mod.ini"), [0xFF, 0xFE, 0xFD])
        .expect("invalid ini bytes should be written");
    std::fs::write(
        terminal.join("active.ini"),
        "[TextureOverrideAlice]\nhash=abc\n",
    )
    .expect("valid sibling ini should be written");

    let discovery = collect_scoped_disk_discovery_with_progress(temp.path(), &[], false, None)
        .expect("reconcile snapshot should tolerate lossy INI bytes cleanly");

    assert_eq!(discovery.projection.mods.len(), 1);
    assert_eq!(discovery.projection.mods[0].raw_name, "Blue Dress");
    assert!(
        discovery
            .ini_warnings
            .iter()
            .any(|warning| warning.contains("Lossy INI encoding")),
        "expected lossy INI warning in {:?}",
        discovery.ini_warnings
    );
}

#[test]
fn snapshot_suppresses_corrupt_ini_warnings_only_while_disabled() {
    let temp = tempfile::tempdir().expect("tempdir should be created");
    let disabled_folder = temp.path().join("Alice").join("DISABLED Broken");
    let enabled_folder = temp.path().join("Alice").join("Active Broken");
    std::fs::create_dir_all(&disabled_folder).expect("disabled folder should be created");
    std::fs::create_dir_all(&enabled_folder).expect("enabled folder should be created");
    std::fs::write(disabled_folder.join("mod.ini"), []).expect("disabled ini should be written");
    std::fs::write(enabled_folder.join("mod.ini"), []).expect("enabled ini should be written");

    let discovery = collect_scoped_disk_discovery_with_progress(temp.path(), &[], false, None)
        .expect("reconcile snapshot should succeed");

    assert_eq!(
        discovery.ini_warnings.len(),
        1,
        "{:?}",
        discovery.ini_warnings
    );
    assert!(
        discovery.ini_warnings[0].contains("Active Broken"),
        "expected enabled mod warning, got {:?}",
        discovery.ini_warnings
    );
    assert!(
        discovery.ini_warnings[0].contains("[WARNING] Corrupt INI file: mod.ini (0 KB)"),
        "expected corrupt INI warning text, got {:?}",
        discovery.ini_warnings
    );

    let onboarding = collect_onboarding_disk_discovery_with_parallelism(
        temp.path(),
        None,
        None,
        None,
        std::num::NonZeroUsize::new(2).unwrap(),
    )
    .expect("onboarding snapshot should succeed");

    assert_eq!(
        onboarding.discovery.ini_warnings.len(),
        1,
        "{:?}",
        onboarding.discovery.ini_warnings
    );
    assert!(onboarding.discovery.ini_warnings[0].contains("Active Broken"));
}

#[test]
#[ignore = "manual 100/1k/10k-folder performance fixtures"]
fn benchmark_disk_snapshot_fixtures() {
    fn percentile(samples: &mut [std::time::Duration], percentile: usize) -> std::time::Duration {
        samples.sort_unstable();
        let rank = (samples.len() * percentile).div_ceil(100).saturating_sub(1);
        samples[rank]
    }

    for total_mods in [100_usize, 1_000, 10_000] {
        let temp = tempfile::tempdir().expect("tempdir should be created");
        let mods_per_object = 100;
        let objects = total_mods.div_ceil(mods_per_object);
        for object_index in 0..objects {
            let count = (total_mods - object_index * mods_per_object).min(mods_per_object);
            for mod_index in 0..count {
                let terminal = temp
                    .path()
                    .join(format!("Object {object_index:03}"))
                    .join(format!("Mod {mod_index:03}"));
                std::fs::create_dir_all(&terminal).expect("benchmark folder");
                std::fs::write(
                    terminal.join("mod.ini"),
                    "[TextureOverrideBenchmark]\nhash = abc\n",
                )
                .expect("benchmark ini");
            }
        }

        let started = std::time::Instant::now();
        let cold_full = collect_scoped_disk_discovery_with_progress(temp.path(), &[], false, None)
            .expect("full snapshot should succeed");
        let cold_full_elapsed = started.elapsed();
        let started = std::time::Instant::now();
        let cold_onboarding = collect_onboarding_disk_discovery(temp.path())
            .expect("onboarding discovery should succeed");
        let cold_onboarding_elapsed = started.elapsed();
        let started = std::time::Instant::now();
        let cold_scoped = collect_trusted_scoped_disk_discovery_with_progress(
            temp.path(),
            &["Object 000".to_string()],
            None,
        )
        .expect("trusted scoped snapshot should succeed");
        let cold_scoped_elapsed = started.elapsed();

        let mut warm_full = Vec::new();
        let mut warm_onboarding = Vec::new();
        let mut warm_scoped = Vec::new();
        for _ in 0..5 {
            let started = std::time::Instant::now();
            collect_scoped_disk_discovery_with_progress(temp.path(), &[], false, None)
                .expect("warm full snapshot should succeed");
            warm_full.push(started.elapsed());
            let started = std::time::Instant::now();
            collect_onboarding_disk_discovery(temp.path())
                .expect("warm onboarding discovery should succeed");
            warm_onboarding.push(started.elapsed());
            let started = std::time::Instant::now();
            collect_trusted_scoped_disk_discovery_with_progress(
                temp.path(),
                &["Object 000".to_string()],
                None,
            )
            .expect("warm trusted scoped snapshot should succeed");
            warm_scoped.push(started.elapsed());
        }

        assert_eq!(cold_full.projection.mods.len(), total_mods);
        assert_eq!(cold_onboarding.discovery.projection.mods.len(), total_mods);
        assert_eq!(
            cold_onboarding.discovery.scan_counts.census_directories,
            cold_full.scan_counts.census_directories
        );
        assert_eq!(cold_full.scan_counts.classified_directories, total_mods);
        assert_eq!(
            cold_scoped.scan_counts.classified_directories,
            total_mods.min(mods_per_object)
        );
        assert!(cold_scoped.scoped);
        let full_p50 = percentile(&mut warm_full.clone(), 50);
        let full_p95 = percentile(&mut warm_full, 95);
        let onboarding_p50 = percentile(&mut warm_onboarding.clone(), 50);
        let onboarding_p95 = percentile(&mut warm_onboarding, 95);
        let scoped_p50 = percentile(&mut warm_scoped.clone(), 50);
        let scoped_p95 = percentile(&mut warm_scoped, 95);
        eprintln!(
            "disk_snapshot_{total_mods}: legacy_first_full={cold_full_elapsed:?} onboarding_first={cold_onboarding_elapsed:?} first_scoped={cold_scoped_elapsed:?} legacy_warm_full_p50={full_p50:?} legacy_warm_full_p95={full_p95:?} onboarding_warm_p50={onboarding_p50:?} onboarding_warm_p95={onboarding_p95:?} warm_scoped_p50={scoped_p50:?} warm_scoped_p95={scoped_p95:?} scoped_census={} scoped_classified={}",
            cold_scoped.scan_counts.census_directories,
            cold_scoped.scan_counts.classified_directories,
        );
    }
}
