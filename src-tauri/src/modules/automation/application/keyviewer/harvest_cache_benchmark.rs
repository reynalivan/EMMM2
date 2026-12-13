use super::harvester_cache::{
    cache_path_key, cached_entry_count_for_root, CachedModHarvest, HarvestCacheKey, HARVEST_CACHE,
};
use super::*;
use std::collections::HashMap;
use std::time::Instant;
use tempfile::TempDir;

fn fixture_cache(roots: &[PathBuf]) -> HashMap<HarvestCacheKey, CachedModHarvest> {
    let prefixes: Vec<_> = roots
        .iter()
        .map(|root| format!("{}/", cache_path_key(root)))
        .collect();
    HARVEST_CACHE
        .lock()
        .unwrap()
        .iter()
        .filter(|(key, _)| {
            prefixes
                .iter()
                .any(|prefix| key.mod_path.starts_with(prefix))
        })
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

fn assert_same_cache(
    left: &HashMap<HarvestCacheKey, CachedModHarvest>,
    right: &HashMap<HarvestCacheKey, CachedModHarvest>,
) {
    assert_eq!(left.len(), right.len());
    for (key, left_value) in left {
        let right_value = right.get(key).expect("identical cache key set");
        assert_eq!(left_value.files, right_value.files);
        assert!(Arc::ptr_eq(&left_value.harvest, &right_value.harvest));
    }
}

#[test]
#[ignore = "manual actual-cache two-game invalidation/harvest benchmark"]
fn benchmark_actual_cache_batch_invalidation() {
    const MODS_PER_GAME: usize = 2_048;
    const PAIRS: usize = 5;
    let fixture = TempDir::new().unwrap();
    let roots = [
        fixture.path().join("GameA/Mods"),
        fixture.path().join("GameB/Mods"),
    ];
    let capabilities = [
        HarvestCapabilities::from_callback_slots(["vb0"]),
        HarvestCapabilities::from_callback_slots(["ib"]),
    ];
    let mut paths = Vec::with_capacity(MODS_PER_GAME);
    let content = format!(
        "[TextureOverrideBody]\nhash = df65bb00\nvb0 = ResourceBody\nib = ResourceIndex\n[KeyBody]\nkey = CTRL+K\n{}",
        "; representative resource configuration padding\n".repeat(80)
    );
    for (game_index, root) in roots.iter().enumerate() {
        for mod_index in 0..MODS_PER_GAME {
            let path = root.join(format!(
                "Group{:02}/Nested/Mod{mod_index:04}",
                mod_index % 16
            ));
            fs::create_dir_all(&path).unwrap();
            fs::write(path.join("mod.ini"), &content).unwrap();
            for capability in &capabilities {
                harvest_mod(&path, capability).unwrap();
            }
            if game_index == 0 {
                paths.push(path);
            }
        }
    }
    let baseline = fixture_cache(&roots);
    assert_eq!(baseline.len(), MODS_PER_GAME * 4);
    let capacity = HARVEST_CACHE.lock().unwrap().capacity();
    for (case, scope) in [("one_mod", &paths[..1]), ("root", paths.as_slice())] {
        for pair in 0..PAIRS {
            let mut expected_cache = None;
            let mut expected_output: Option<Vec<Arc<ModHarvest>>> = None;
            let modes = if pair % 2 == 0 {
                [false, true]
            } else {
                [true, false]
            };
            for batch in modes {
                {
                    let mut cache = HARVEST_CACHE.lock().unwrap();
                    cache.extend(baseline.clone());
                }
                let started = Instant::now();
                if batch {
                    invalidate_cached_mods(scope.iter().chain(scope.iter()).map(PathBuf::as_path));
                } else {
                    for path in scope.iter().chain(scope.iter()) {
                        let key = cache_path_key(path);
                        HARVEST_CACHE
                            .lock()
                            .unwrap()
                            .retain(|entry, _| entry.mod_path != key);
                    }
                }
                let invalidation_us = started.elapsed().as_secs_f64() * 1_000_000.0;
                let remaining = fixture_cache(&roots);
                assert_eq!(
                    remaining.len(),
                    baseline.len() - scope.len() * capabilities.len()
                );
                assert_eq!(cached_entry_count_for_root(&roots[1]), MODS_PER_GAME * 2);
                for (key, value) in &remaining {
                    assert!(Arc::ptr_eq(&baseline[key].harvest, &value.harvest));
                }
                if let Some(expected) = &expected_cache {
                    assert_same_cache(expected, &remaining);
                } else {
                    expected_cache = Some(remaining);
                }
                let started = Instant::now();
                let output: Vec<_> = scope
                    .iter()
                    .map(|path| harvest_mod(path, &capabilities[0]).unwrap())
                    .collect();
                let harvest_us = started.elapsed().as_secs_f64() * 1_000_000.0;
                if let Some(expected) = &expected_output {
                    for (left, right) in expected.iter().zip(&output) {
                        assert_eq!(left.targets, right.targets);
                        assert_eq!(left.keybinds, right.keybinds);
                        assert_eq!(left.ini_fingerprints, right.ini_fingerprints);
                    }
                } else {
                    expected_output = Some(output);
                }
                println!(
                    "{}",
                    serde_json::json!({
                        "case": case, "pair": pair + 1, "batch": batch,
                        "fixture_entries": baseline.len(), "cache_capacity": capacity,
                        "ini_bytes_per_mod": content.len(), "scope_mods": scope.len(),
                        "input_paths": scope.len() * 2,
                        "retain_passes": if batch { 1 } else { scope.len() * 2 },
                        "invalidation_us": invalidation_us, "harvest_us": harvest_us,
                        "invalidation_and_harvest_us": invalidation_us + harvest_us,
                        "allocation_measurement": "not instrumented",
                        "exact_cache_and_harvest_parity": true
                    })
                );
            }
        }
    }
    evict_cached_root_by_key(&cache_path_key(fixture.path()));
}

#[test]
fn harvests_texture_override_sections_with_inline_comments() {
    let caps = HarvestCapabilities::from_callback_slots(["ps-t0"]);
    let text = "\
[TextureOverrideBody] ; body texture override\n\
hash = 01234567\n\
ps-t0 = ResourceBody\n\
[TextureOverrideFace] # face texture override\n\
hash = 89abcdef\n\
ps-t0 = ResourceFace\n";
    let targets = harvest_targets_from_text(text, Path::new("mod.ini"), &caps);
    assert_eq!(targets.len(), 2);
    assert_eq!(targets[0].section_name, "TextureOverrideBody");
    assert_eq!(targets[1].section_name, "TextureOverrideFace");
}
