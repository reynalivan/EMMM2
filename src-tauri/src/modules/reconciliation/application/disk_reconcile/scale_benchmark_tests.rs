use std::collections::HashMap;
use std::time::Instant;

use super::disk_snapshot::{
    filter_dirty_roots_by_fingerprint, stat_root_dir_fingerprint, DiskModEntry,
};
use super::projection_writer::observe_metadata_batch_cancellable_cached;

#[test]
#[ignore = "synthetic 2,000-mod benchmark; run with cargo test --release -- --ignored --nocapture"]
fn benchmark_2000_mods_info_json_mtime_cache_hit() {
    let temp = tempfile::tempdir().expect("tempdir");
    let mut disk_mods = Vec::with_capacity(2000);
    for i in 0..2000 {
        let dir = temp
            .path()
            .join(format!("Root{}", i / 40))
            .join(format!("Mod{i}"));
        std::fs::create_dir_all(&dir).expect("create mod dir");
        std::fs::write(
            dir.join("info.json"),
            format!(r#"{{"actual_name":"Mod {i}","is_safe":true}}"#),
        )
        .expect("write info.json");
        disk_mods.push(DiskModEntry {
            folder_path: format!("Root{}/Mod{i}", i / 40),
            folder_path_key: format!("root{}/mod{i}", i / 40),
            object_folder_path_key: format!("root{}", i / 40),
            raw_name: format!("Mod{i}"),
            absolute_path: dir,
            filesystem_identity: None,
        });
    }

    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let cold_started = Instant::now();
    let cold = rt
        .block_on(observe_metadata_batch_cancellable_cached(
            &disk_mods,
            &HashMap::new(),
            None,
        ))
        .expect("cold observe");
    let cold_ms = cold_started.elapsed().as_millis();
    assert_eq!(cold.len(), 2000);
    assert!(cold.iter().all(|m| !m.info_json_unchanged));

    let cached_mtimes: HashMap<String, i64> = disk_mods
        .iter()
        .zip(cold.iter())
        .map(|(m, obs)| {
            (
                m.folder_path_key.clone(),
                obs.info_json_mtime_ns.unwrap_or(0),
            )
        })
        .collect();

    let warm_started = Instant::now();
    let warm = rt
        .block_on(observe_metadata_batch_cancellable_cached(
            &disk_mods,
            &cached_mtimes,
            None,
        ))
        .expect("warm observe");
    let warm_ms = warm_started.elapsed().as_millis();
    assert_eq!(warm.len(), 2000);
    assert!(warm.iter().all(|m| m.info_json_unchanged));
    println!("benchmark_2000_mods_info_json_mtime_cache_hit: cold={cold_ms}ms warm={warm_ms}ms");
}

#[test]
#[ignore = "synthetic 2,000-mod benchmark; run with cargo test --release -- --ignored --nocapture"]
fn benchmark_2000_mods_root_fingerprint_scan() {
    let temp = tempfile::tempdir().expect("tempdir");
    let mut cached_roots = HashMap::new();
    for r in 0..50 {
        let root_name = format!("Root{r}");
        let root_dir = temp.path().join(&root_name);
        for m in 0..40 {
            std::fs::create_dir_all(root_dir.join(format!("Mod{m}"))).expect("create mod dir");
        }
        let fp = stat_root_dir_fingerprint(&root_dir).expect("root fingerprint");
        cached_roots.insert(root_name, fp);
    }

    let clean_started = Instant::now();
    let clean_dirty =
        filter_dirty_roots_by_fingerprint(temp.path(), &cached_roots).expect("clean scan");
    let clean_ms = clean_started.elapsed().as_millis();
    assert!(clean_dirty.is_empty());

    std::fs::create_dir_all(temp.path().join("Root7").join("NewMod")).expect("add mod");
    let one_started = Instant::now();
    let one_dirty =
        filter_dirty_roots_by_fingerprint(temp.path(), &cached_roots).expect("one dirty scan");
    let one_ms = one_started.elapsed().as_millis();
    assert_eq!(one_dirty, vec!["Root7".to_string()]);
    println!("benchmark_2000_mods_root_fingerprint_scan: clean={clean_ms}ms one_dirty={one_ms}ms");
}
