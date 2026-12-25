use crate::modules::dashboard::adapters::sqlite::dashboard;
use crate::modules::library::api::ini::cycles::{
    analyze_ini_key_controls, resolve_ini_control_label,
};
use crate::modules::library::api::ini::document::{
    list_ini_dirs_and_files, parse_key_bindings_from_lines, read_ini_document, KeyBinding,
};
use crate::modules::system::api::domain::mod_path::ModFolderPath;
use crate::shared::errors::AppError;

#[cfg(test)]
#[path = "tests/dashboard_benchmark.rs"]
mod benchmark;

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ActiveKeyControlKind {
    KeyBinding,
    KeyToggle,
}

/// A keybinding entry extracted from an enabled mod's INI file.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct ActiveKeyBinding {
    pub mod_name: String,
    pub folder_path: String,
    pub object_type: Option<String>,
    pub matched_alias_name: Option<String>,
    pub section_name: String,
    pub key: Option<String>,
    pub back: Option<String>,
    pub control_kind: ActiveKeyControlKind,
    pub value_summary: Option<String>,
    #[serde(default)]
    #[specta(optional)]
    pub control_label: Option<String>,
}

struct ActiveKeyBindingDetails {
    key_binding: KeyBinding,
    control_kind: ActiveKeyControlKind,
    value_summary: Option<String>,
    control_label: Option<String>,
}

pub async fn get_active_keybindings_service(
    pool: &sqlx::SqlitePool,
    game_id: &str,
) -> Result<Vec<ActiveKeyBinding>, AppError> {
    let mods_root = crate::modules::games::api::sqlite::game::get_mod_path(pool, game_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Game {game_id} has no mods path")))?;
    let mods_root = std::path::PathBuf::from(mods_root);
    // Fetch enabled mod paths and cached keybinding payloads concurrently.
    let (raw_rows, cache_res) = tokio::join!(
        dashboard::fetch_enabled_mods_for_keybindings(pool, game_id),
        dashboard::fetch_keybindings_cache(pool, game_id),
    );
    let rows = raw_rows?
        .into_iter()
        .map(|(mod_name, folder_path, object_type, matched_alias_name)| {
            (
                mod_name,
                ModFolderPath::from_stored(folder_path),
                object_type,
                matched_alias_name,
            )
        })
        .collect();
    let cache = cache_res.unwrap_or_default();
    let owned_game_id = game_id.to_string();

    let (bindings, dirty_entries) = tokio::task::spawn_blocking(move || {
        harvest_active_keybindings_for_mods_cached(&owned_game_id, &mods_root, rows, &cache)
    })
    .await??;

    if !dirty_entries.is_empty() {
        if let Err(error) =
            dashboard::upsert_keybindings_cache_batch(pool, game_id, &dirty_entries).await
        {
            log::warn!("Could not persist dashboard keybindings cache for {game_id}: {error}");
        }
    }
    Ok(bindings)
}

const KEYBINDINGS_MANIFEST_PREFIX: &str = "v3|";

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct KeybindingsCacheManifest {
    mod_name: String,
    folder_path: String,
    object_type: Option<String>,
    matched_alias_name: Option<String>,
    manifest: crate::shared::fs_manifest::ModDirFileManifest,
}

fn build_keybindings_manifest(
    mod_path: &std::path::Path,
    mod_name: &str,
    folder_path: &str,
    object_type: Option<&str>,
    matched_alias_name: Option<&str>,
) -> Result<(String, Vec<std::path::PathBuf>), AppError> {
    let (dir_paths, ini_files) = list_ini_dirs_and_files(mod_path)?;
    let mut dirs = Vec::with_capacity(dir_paths.len());
    for dir_path in &dir_paths {
        let Ok(meta) = std::fs::metadata(dir_path) else {
            continue;
        };
        dirs.push((
            crate::shared::fs_manifest::relative_slash_path(mod_path, dir_path),
            crate::shared::fs_manifest::metadata_mtime_ns(&meta),
        ));
    }
    let mut files = Vec::with_capacity(ini_files.len());
    for ini_path in &ini_files {
        let Ok(meta) = std::fs::metadata(ini_path) else {
            continue;
        };
        files.push((
            crate::shared::fs_manifest::relative_slash_path(mod_path, ini_path),
            meta.len(),
            crate::shared::fs_manifest::metadata_mtime_ns(&meta),
        ));
    }
    dirs.sort_by(|left, right| left.0.cmp(&right.0));
    files.sort_by(|left, right| left.0.cmp(&right.0));

    let payload = KeybindingsCacheManifest {
        mod_name: mod_name.to_string(),
        folder_path: folder_path.to_string(),
        object_type: object_type.map(str::to_string),
        matched_alias_name: matched_alias_name.map(str::to_string),
        manifest: crate::shared::fs_manifest::ModDirFileManifest { dirs, files },
    };
    let encoded = serde_json::to_string(&payload).map_err(|error| {
        AppError::Internal(format!("Keybindings manifest encode error: {error}"))
    })?;
    Ok((format!("{KEYBINDINGS_MANIFEST_PREFIX}{encoded}"), ini_files))
}

fn try_hit_keybindings_cache(
    cached_fp: &str,
    mod_root: &std::path::Path,
    mod_name: &str,
    folder_path: &str,
    object_type: Option<&str>,
    matched_alias_name: Option<&str>,
) -> bool {
    let Some(json) = cached_fp.strip_prefix(KEYBINDINGS_MANIFEST_PREFIX) else {
        return false;
    };
    let Ok(parsed) = serde_json::from_str::<KeybindingsCacheManifest>(json) else {
        return false;
    };
    parsed.mod_name == mod_name
        && parsed.folder_path == folder_path
        && parsed.object_type.as_deref() == object_type
        && parsed.matched_alias_name.as_deref() == matched_alias_name
        && parsed.manifest.is_fresh(mod_root)
}

type KeybindingCacheUpdate = (String, String, String);
type HarvestModResult = (Vec<ActiveKeyBinding>, Option<KeybindingCacheUpdate>);

fn harvest_active_keybindings_for_mods_cached(
    game_id: &str,
    mods_root: &std::path::Path,
    rows: Vec<(String, ModFolderPath, Option<String>, Option<String>)>,
    cache: &std::collections::HashMap<String, (String, String)>,
) -> Result<(Vec<ActiveKeyBinding>, Vec<KeybindingCacheUpdate>), AppError> {
    use rayon::prelude::*;

    let results: Vec<HarvestModResult> = rows
        .into_par_iter()
        .map(|(mod_name, folder_path, object_type, matched_alias_name)| {
            let resolved_path = folder_path.resolve(mods_root);
            let resolved_str = resolved_path.to_string_lossy().to_string();
            let cache_key = format!(
                "{game_id}::{}",
                crate::shared::path_key::folder_path_key(folder_path.as_stored(), None)
            );
            if let Some((cached_fp, payload_json)) = cache.get(&cache_key) {
                if try_hit_keybindings_cache(
                    cached_fp,
                    &resolved_path,
                    &mod_name,
                    &resolved_str,
                    object_type.as_deref(),
                    matched_alias_name.as_deref(),
                ) {
                    if let Ok(cached_bindings) =
                        serde_json::from_str::<Vec<ActiveKeyBinding>>(payload_json)
                    {
                        return (cached_bindings, None);
                    }
                }
            }

            let Ok((fingerprint, ini_files)) = build_keybindings_manifest(
                &resolved_path,
                &mod_name,
                &resolved_str,
                object_type.as_deref(),
                matched_alias_name.as_deref(),
            ) else {
                return (Vec::new(), None);
            };
            let keybinds = harvest_active_keybindings_from_files(&ini_files);
            let bindings: Vec<ActiveKeyBinding> = keybinds
                .into_iter()
                .filter(|binding| {
                    binding
                        .key_binding
                        .key
                        .as_deref()
                        .is_some_and(|key| !key.trim().is_empty())
                        || binding
                            .key_binding
                            .back
                            .as_deref()
                            .is_some_and(|back| !back.trim().is_empty())
                })
                .map(|binding| ActiveKeyBinding {
                    mod_name: mod_name.clone(),
                    folder_path: resolved_str.clone(),
                    object_type: object_type.clone(),
                    matched_alias_name: matched_alias_name.clone(),
                    section_name: binding.key_binding.section_name,
                    key: binding.key_binding.key,
                    back: binding.key_binding.back,
                    control_kind: binding.control_kind,
                    value_summary: binding.value_summary,
                    control_label: binding.control_label,
                })
                .collect();
            let dirty_entry = serde_json::to_string(&bindings)
                .ok()
                .map(|json| (cache_key, fingerprint, json));
            (bindings, dirty_entry)
        })
        .collect();

    let mut all_bindings = Vec::new();
    let mut dirty_entries = Vec::new();
    for (bindings, dirty) in results {
        all_bindings.extend(bindings);
        if let Some(entry) = dirty {
            dirty_entries.push(entry);
        }
    }
    Ok((all_bindings, dirty_entries))
}

fn harvest_active_keybindings_from_files(
    ini_files: &[std::path::PathBuf],
) -> Vec<ActiveKeyBindingDetails> {
    let mut bindings = Vec::new();
    for ini_path in ini_files {
        let Ok(document) = read_ini_document(ini_path) else {
            continue;
        };
        let key_bindings = if document.key_bindings.is_empty() {
            parse_key_bindings_from_lines(&document.raw_lines)
        } else {
            document.key_bindings
        };
        if key_bindings.is_empty() {
            continue;
        }
        let controls = analyze_ini_key_controls(&document.raw_lines, &key_bindings);
        for key_binding in &key_bindings {
            let summary = controls.get(&key_binding.section_name.trim().to_ascii_lowercase());
            let (control_kind, value_summary) = match summary {
                Some(control) if control.is_cycle => (
                    ActiveKeyControlKind::KeyToggle,
                    control.value_summary.clone(),
                ),
                _ => (ActiveKeyControlKind::KeyBinding, None),
            };
            let inferred = summary.and_then(|control| control.inferred_var_label.as_deref());
            let resolved_label = resolve_ini_control_label(&key_binding.section_name, inferred);
            let control_label = (!resolved_label.trim().is_empty()).then_some(resolved_label);
            bindings.push(ActiveKeyBindingDetails {
                key_binding: key_binding.clone(),
                control_kind,
                value_summary,
                control_label,
            });
        }
    }
    bindings
}

/// Full dashboard payload struct (mirrors the command type).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct DashboardPayload {
    pub stats: crate::modules::dashboard::domain::dashboard::DashboardStats,
    #[specta(type = f64)]
    pub duplicate_waste_bytes: i64,
    pub category_distribution: Vec<crate::modules::dashboard::domain::dashboard::CategorySlice>,
    pub recent_mods: Vec<crate::modules::dashboard::domain::dashboard::RecentMod>,
    pub object_mod_counts: Vec<crate::modules::dashboard::domain::dashboard::ObjectModCount>,
}

/// Fetch all dashboard data in a single service call.
pub async fn get_dashboard_payload(
    pool: &sqlx::SqlitePool,
    game_id: Option<&str>,
) -> Result<DashboardPayload, AppError> {
    let stats = dashboard::fetch_game_stats(pool, game_id).await?;

    // Independent reads. Serially they cost four extra round trips; WAL
    // readers do not block each other, so the pool can serve them at once.
    let (duplicate_waste_bytes, category_distribution, recent_mods, object_mod_counts) = tokio::try_join!(
        async { dashboard::fetch_duplicate_waste(pool, game_id).await },
        async { dashboard::fetch_category_distribution(pool, game_id).await },
        async { dashboard::fetch_recent_mods(pool, game_id, 20).await },
        async { dashboard::fetch_object_mod_counts(pool, game_id).await },
    )?;

    Ok(DashboardPayload {
        stats,
        duplicate_waste_bytes,
        category_distribution,
        recent_mods,
        object_mod_counts,
    })
}

#[cfg(test)]
mod keybindings_cache_tests {
    use super::*;

    #[test]
    fn keybindings_cache_reuses_parsed_entries_and_invalidates_on_ini_change() {
        let temp = tempfile::tempdir().expect("tempdir");
        let mod_dir = temp.path().join("Alice").join("Dress");
        std::fs::create_dir_all(&mod_dir).expect("create mod dir");
        let ini_path = mod_dir.join("mod.ini");
        std::fs::write(&ini_path, "[KeySwap]\nkey = k\ntype = cycle\n$var = 0,1\n")
            .expect("write ini");

        let rows = vec![(
            "Dress".to_string(),
            ModFolderPath::from_stored("Alice/Dress"),
            Some("Character".to_string()),
            Some("Alice".to_string()),
        )];

        // Cold pass: produces dirty cache entry.
        let empty = std::collections::HashMap::new();
        let (cold_bindings, dirty) =
            harvest_active_keybindings_for_mods_cached("g1", temp.path(), rows.clone(), &empty)
                .expect("cold harvest");
        assert_eq!(cold_bindings.len(), 1);
        assert_eq!(dirty.len(), 1);

        let (cache_key, fingerprint, payload_json) = &dirty[0];
        let mut cache = std::collections::HashMap::new();
        cache.insert(
            cache_key.clone(),
            (fingerprint.clone(), payload_json.clone()),
        );

        // Warm pass: hits cache with zero dirty entries.
        let (warm_bindings, warm_dirty) =
            harvest_active_keybindings_for_mods_cached("g1", temp.path(), rows.clone(), &cache)
                .expect("warm harvest");
        assert_eq!(warm_bindings.len(), 1);
        assert!(warm_dirty.is_empty());

        // Modify INI: fingerprint changes, cache invalidates and emits dirty entry.
        std::fs::write(
            &ini_path,
            "[KeySwap]\nkey = j\ntype = cycle\n$var = 0,1,2\n",
        )
        .expect("rewrite ini");
        let (reloaded_bindings, reloaded_dirty) =
            harvest_active_keybindings_for_mods_cached("g1", temp.path(), rows, &cache)
                .expect("reloaded harvest");
        assert_eq!(reloaded_bindings.len(), 1);
        assert_eq!(reloaded_bindings[0].key.as_deref(), Some("j"));
        assert_eq!(reloaded_dirty.len(), 1);

        // Metadata change (object_type) must also invalidate the cached payload.
        let (key, fp, json) = &reloaded_dirty[0];
        let mut updated_cache = std::collections::HashMap::new();
        updated_cache.insert(key.clone(), (fp.clone(), json.clone()));
        let reclassified_rows = vec![(
            "Dress".to_string(),
            ModFolderPath::from_stored("Alice/Dress"),
            Some("Weapon".to_string()),
            Some("Alice".to_string()),
        )];
        let (meta_bindings, meta_dirty) = harvest_active_keybindings_for_mods_cached(
            "g1",
            temp.path(),
            reclassified_rows,
            &updated_cache,
        )
        .expect("reclassified harvest");
        assert_eq!(meta_bindings[0].object_type.as_deref(), Some("Weapon"));
        assert_eq!(meta_dirty.len(), 1);
    }
}
