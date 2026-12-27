use std::collections::HashMap;
use std::path::{Path, PathBuf};

use sqlx::SqlitePool;

use crate::modules::collections::domain::collection::CollectionSwapLockMode;
use crate::modules::library::api::ini::document::LIVE_STATE_HELPER_INI;
use crate::modules::library::api::ini::mod_preferences::inspect_mod_preferences_with_index;
use crate::modules::library::api::ini::persist_stash::{
    capture_mod_user_ini_stash_with_index, live_helper_path, mod_stash_path,
    sync_existing_live_state_helper,
};
use crate::modules::library::api::ini::swaplock::{
    apply_swaplock_for_scope, read_swaplock_helper_metadata, unlock_swaplock_for_scope,
    SwapLockApplyInput, SwapLockKeyFilter,
};
use crate::modules::library::api::ini::user_ini::{
    read_mod_user_ini_vars_with_index, write_mod_user_ini_vars_with_index, NamespaceIndex,
};
use crate::modules::settings::api::config::ConfigService;
use crate::modules::workspace::api::scanner::watcher::WatcherState;
use crate::shared::errors::CollectionError;

fn resolve_game_ini_paths(
    config: &ConfigService,
    game_id: &str,
) -> Option<(
    PathBuf,
    PathBuf,
    crate::modules::games::api::domain::models::GameType,
)> {
    let settings = config.get_settings();
    let game = settings.games.iter().find(|g| g.id == game_id)?;
    if game.mod_path.as_os_str().is_empty() {
        return None;
    }
    Some((
        game.instance_path.clone(),
        game.mod_path.clone(),
        game.game_type,
    ))
}

fn has_safe_member_path_components(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    let raw = path.to_string_lossy();
    let lower = raw.to_ascii_lowercase();
    if lower.starts_with(r"\\?\unc\") || lower.starts_with(r"\\.\") {
        return false;
    }
    for component in path.components() {
        match component {
            Component::ParentDir => return false,
            Component::Prefix(prefix) => match prefix.kind() {
                Prefix::UNC(..) | Prefix::VerbatimUNC(..) | Prefix::DeviceNS(..) => return false,
                Prefix::Disk(_) | Prefix::VerbatimDisk(_) | Prefix::Verbatim(_) => {}
            },
            _ => {}
        }
    }
    true
}

fn canonical_contained_member_dir(
    candidate: &Path,
    mods_path: &Path,
    canonical_root: &Path,
) -> Option<PathBuf> {
    if !has_safe_member_path_components(candidate) {
        return None;
    }
    let canonical_candidate = std::fs::canonicalize(candidate).ok()?;
    let rel = canonical_candidate.strip_prefix(canonical_root).ok()?;
    Some(mods_path.join(rel))
}

fn resolve_member_mod_dir(
    mods_path: &Path,
    canonical_root: &Path,
    mod_path: &str,
    live_folder_path: Option<&str>,
) -> Option<PathBuf> {
    let candidate = PathBuf::from(mod_path);
    if !has_safe_member_path_components(&candidate) {
        return None;
    }
    let direct = if candidate.is_absolute() {
        candidate
    } else {
        mods_path.join(&candidate)
    };
    if let Some(resolved) = canonical_contained_member_dir(&direct, mods_path, canonical_root) {
        return Some(resolved);
    }
    live_folder_path.and_then(|raw| {
        let path = PathBuf::from(raw);
        if !has_safe_member_path_components(&path) {
            return None;
        }
        let target = if path.is_absolute() {
            path
        } else {
            mods_path.join(path)
        };
        canonical_contained_member_dir(&target, mods_path, canonical_root)
    })
}

/// Resolves a batch of `CollectionMemberIniSyncRow` entries to existing mod directories
/// using at most one batched fallback SQL lookup for any unresolved members (zero N+1).
async fn resolve_member_mod_dirs_batch(
    pool: &SqlitePool,
    game_id: &str,
    mods_path: &Path,
    canonical_root: &Path,
    rows: &[crate::modules::collections::adapters::sqlite::CollectionMemberIniSyncRow],
) -> Result<Vec<(usize, PathBuf)>, CollectionError> {
    let mut resolved = Vec::with_capacity(rows.len());
    let mut fallback_indices = Vec::new();
    let mut fallback_keys = Vec::new();
    let mods_path_str = mods_path.to_string_lossy().to_string();

    for (idx, row) in rows.iter().enumerate() {
        if let Some(dir) = resolve_member_mod_dir(
            mods_path,
            canonical_root,
            &row.mod_path,
            row.live_folder_path.as_deref(),
        ) {
            resolved.push((idx, dir));
        } else {
            let key = crate::shared::path_key::folder_path_key(&row.mod_path, Some(&mods_path_str));
            fallback_indices.push((idx, key.clone()));
            fallback_keys.push(key);
        }
    }

    if !fallback_keys.is_empty() {
        let by_key =
            crate::modules::collections::adapters::sqlite::lookup_live_folder_paths_by_keys(
                pool,
                game_id,
                &fallback_keys,
            )
            .await?;
        for (idx, key) in fallback_indices {
            if let Some(live_path) = by_key.get(&key) {
                if let Some(dir) = resolve_member_mod_dir(
                    mods_path,
                    canonical_root,
                    &rows[idx].mod_path,
                    Some(live_path.as_str()),
                ) {
                    resolved.push((idx, dir));
                }
            }
        }
    }

    Ok(resolved)
}

/// Resolve all existing mod folders on disk belonging to `collection_id` (scoped to `game_id`).
pub async fn resolve_collection_member_roots(
    pool: &SqlitePool,
    config: &ConfigService,
    game_id: &str,
    collection_id: &str,
) -> Result<Vec<PathBuf>, CollectionError> {
    let Some((_, mods_path, _)) = resolve_game_ini_paths(config, game_id) else {
        return Ok(Vec::new());
    };
    let Ok(canonical_root) = std::fs::canonicalize(&mods_path) else {
        return Ok(Vec::new());
    };
    let rows = crate::modules::collections::adapters::sqlite::get_collection_ini_sync_members(
        pool,
        game_id,
        collection_id,
        false,
    )
    .await?;

    let resolved =
        resolve_member_mod_dirs_batch(pool, game_id, &mods_path, &canonical_root, &rows).await?;
    Ok(resolved
        .into_iter()
        .map(|(_, dir)| dir)
        .filter(|dir| dir.starts_with(&mods_path))
        .collect())
}

/// Capture current `d3dx_user.ini` `[Constants]` overrides for enabled mods in `collection_id`
/// whenever `collections.sync_ini_preferences` is enabled.
pub async fn capture_live_ini_preferences_for_collection(
    pool: &SqlitePool,
    config: &ConfigService,
    game_id: &str,
    collection_id: &str,
) -> Result<(), CollectionError> {
    let settings = crate::modules::collections::adapters::sqlite::get_collection_sync_settings(
        pool,
        game_id,
        collection_id,
    )
    .await?;
    if !settings.sync_ini_preferences {
        return Ok(());
    }

    let Some((instance_path, mods_path, _)) = resolve_game_ini_paths(config, game_id) else {
        return Ok(());
    };
    if instance_path.as_os_str().is_empty() || !instance_path.join("d3dx_user.ini").exists() {
        return Ok(());
    }
    let Ok(canonical_root) = std::fs::canonicalize(&mods_path) else {
        return Ok(());
    };

    let rows = crate::modules::collections::adapters::sqlite::get_collection_ini_sync_members(
        pool,
        game_id,
        collection_id,
        false,
    )
    .await?;

    let resolved =
        resolve_member_mod_dirs_batch(pool, game_id, &mods_path, &canonical_root, &rows).await?;
    let targets: Vec<(String, PathBuf)> = resolved
        .into_iter()
        .map(|(idx, mod_dir)| (rows[idx].mod_path.clone(), mod_dir))
        .collect();
    if targets.is_empty() {
        return Ok(());
    }

    let inst = instance_path.clone();
    let mods = mods_path.clone();
    let updates: Vec<(String, String)> = tokio::task::spawn_blocking(move || {
        let ns_index = NamespaceIndex::build(&mods);
        let mut results = Vec::new();
        for (rel_or_abs, mod_dir) in targets {
            let vars = match read_mod_user_ini_vars_with_index(&inst, &mods, &mod_dir, &ns_index) {
                Ok(v) if !v.is_empty() => v,
                _ => continue,
            };
            let mut map: HashMap<String, String> = HashMap::new();
            for entry in vars {
                let rel_lower = entry.ini_rel_path.replace('\\', "/").to_ascii_lowercase();
                if rel_lower == LIVE_STATE_HELPER_INI
                    || rel_lower.ends_with(&format!("/{LIVE_STATE_HELPER_INI}"))
                {
                    continue;
                }
                map.insert(entry.raw_key, entry.value);
            }
            if live_helper_path(&mod_dir).is_file() {
                if let Ok(prefs) =
                    inspect_mod_preferences_with_index(Some(&inst), &mods, &mod_dir, &ns_index)
                {
                    for var in prefs.variables {
                        if !var.is_persisted && var.current_value.trim() != var.default_value.trim()
                        {
                            let key = if let Some(raw) = var.raw_user_ini_key {
                                raw
                            } else if let Some(rel) = var.ini_rel_path {
                                format!("{rel}::{}", var.var_name)
                            } else {
                                var.var_name
                            };
                            map.entry(key).or_insert(var.current_value);
                        }
                    }
                }
            }
            if map.is_empty() {
                continue;
            }
            match serde_json::to_string(&map) {
                Ok(json) => results.push((rel_or_abs, json)),
                Err(error) => {
                    log::warn!(
                        "Failed to serialize mod INI preferences for '{rel_or_abs}': {error}"
                    )
                }
            }
        }
        results
    })
    .await
    .map_err(|error| CollectionError::Io(error.to_string()))?;

    crate::modules::collections::adapters::sqlite::update_member_ini_preferences_batch(
        pool,
        collection_id,
        &updates,
    )
    .await?;
    Ok(())
}

/// Apply saved `collection_mods.ini_preferences_json` values back into `<instance>/d3dx_user.ini`
/// after activating a collection whose `sync_ini_preferences` flag is enabled.
pub async fn restore_collection_ini_preferences(
    pool: &SqlitePool,
    config: &ConfigService,
    game_id: &str,
    collection_id: &str,
) -> Result<usize, CollectionError> {
    restore_collection_ini_preferences_with_watcher(pool, config, None, game_id, collection_id)
        .await
}

pub async fn restore_collection_ini_preferences_with_watcher(
    pool: &SqlitePool,
    config: &ConfigService,
    watcher: Option<&WatcherState>,
    game_id: &str,
    collection_id: &str,
) -> Result<usize, CollectionError> {
    let settings = crate::modules::collections::adapters::sqlite::get_collection_sync_settings(
        pool,
        game_id,
        collection_id,
    )
    .await?;
    if !settings.sync_ini_preferences {
        return Ok(0);
    }

    let Some((instance_path, mods_path, _)) = resolve_game_ini_paths(config, game_id) else {
        return Ok(0);
    };
    if instance_path.as_os_str().is_empty() {
        return Ok(0);
    }
    let Ok(canonical_root) = std::fs::canonicalize(&mods_path) else {
        return Ok(0);
    };

    let rows = crate::modules::collections::adapters::sqlite::get_collection_ini_sync_members(
        pool,
        game_id,
        collection_id,
        true,
    )
    .await?;

    let resolved =
        resolve_member_mod_dirs_batch(pool, game_id, &mods_path, &canonical_root, &rows).await?;
    let mut targets = Vec::with_capacity(resolved.len());
    for (idx, mod_dir) in resolved {
        let row = &rows[idx];
        let Some(raw_json) = row.ini_preferences_json.as_deref() else {
            continue;
        };
        let Ok(map) = serde_json::from_str::<HashMap<String, String>>(raw_json) else {
            continue;
        };
        if map.is_empty() {
            continue;
        }
        let is_enabled = mod_dir.strip_prefix(&mods_path).ok().is_some_and(|rel| {
            crate::modules::workspace::api::is_effectively_enabled_path(&rel.to_string_lossy())
        });
        if !is_enabled {
            continue;
        }
        targets.push((row.mod_path.clone(), mod_dir, map));
    }
    if targets.is_empty() {
        return Ok(0);
    }

    let suppress_targets: Vec<PathBuf> = targets.iter().map(|(_, dir, _)| dir.clone()).collect();
    let _watcher_guard = watcher.map(|w| w.suppressor.suppress_paths(&suppress_targets));
    let inst = instance_path.clone();
    let mods = mods_path.clone();
    let applied_count = tokio::task::spawn_blocking(move || {
        let ns_index = NamespaceIndex::build(&mods);
        let mut count = 0usize;
        for (mod_path, mod_dir, map) in targets {
            match write_mod_user_ini_vars_with_index(&inst, &mods, &mod_dir, &map, &ns_index) {
                Ok(written) => {
                    count += written;
                    if written > 0 {
                        if mod_stash_path(&mod_dir).is_file() {
                            if let Err(err) = capture_mod_user_ini_stash_with_index(
                                &inst, &mods, &mod_dir, false, &ns_index,
                            ) {
                                log::warn!(
                                    "Failed to refresh user INI stash for '{mod_path}': {err}"
                                );
                            }
                        }
                        if live_helper_path(&mod_dir).is_file() {
                            if let Err(err) = sync_existing_live_state_helper(Some(&inst), &mod_dir)
                            {
                                log::warn!(
                                    "Failed to sync live state helper for '{mod_path}': {err}"
                                );
                            }
                        }
                    }
                }
                Err(err) => {
                    log::warn!(
                        "Failed to restore collection INI preferences for '{mod_path}': {err}"
                    );
                }
            }
        }
        count
    })
    .await
    .map_err(|error| CollectionError::Io(error.to_string()))?;
    Ok(applied_count)
}

/// Apply the collection's configured `swaplock_mode` (`lock_gameplay` / `lock_all` / `unlocked`) to
/// its existing member folders after collection activation.
pub async fn enforce_collection_swaplock_policy(
    pool: &SqlitePool,
    config: &ConfigService,
    watcher: &WatcherState,
    game_id: &str,
    collection_id: &str,
) -> Result<bool, CollectionError> {
    let settings = crate::modules::collections::adapters::sqlite::get_collection_sync_settings(
        pool,
        game_id,
        collection_id,
    )
    .await?;
    let mode = CollectionSwapLockMode::from_db(settings.swaplock_mode.as_deref());
    if mode == CollectionSwapLockMode::Inherit {
        return Ok(false);
    }
    let Some((instance_path, mods_path, game_type)) = resolve_game_ini_paths(config, game_id)
    else {
        return Ok(false);
    };
    let member_roots =
        resolve_collection_member_roots(pool, config, game_id, collection_id).await?;
    if member_roots.is_empty() {
        return Ok(false);
    }

    let session = watcher.current_session_for_root(&mods_path);
    let guard = watcher.suppressor.suppress_paths(&member_roots);
    let mods_path_owned = mods_path.clone();
    let result = tokio::task::spawn_blocking(move || -> Result<(bool, Vec<PathBuf>), crate::shared::errors::AppError> {
        match mode {
        CollectionSwapLockMode::Inherit => Ok((false, Vec::new())),
        CollectionSwapLockMode::LockGameplay | CollectionSwapLockMode::LockAll => {
            let (_, toggle_key, hud_notice) = read_swaplock_helper_metadata(&mods_path_owned);
            let text_namespace = if !instance_path.as_os_str().is_empty() {
                crate::modules::system::api::app::post_apply::detect_text_renderer_namespace(
                    &instance_path,
                    &mods_path_owned,
                    game_type,
                )
            } else {
                None
            };
            let filter = if mode == CollectionSwapLockMode::LockAll {
                SwapLockKeyFilter::All
            } else {
                SwapLockKeyFilter::GameplayColliding
            };
            let (report, echo_paths) = apply_swaplock_for_scope(
                &mods_path_owned,
                None,
                Some(&member_roots),
                &SwapLockApplyInput {
                    toggle_key,
                    filter,
                    hud_notice: hud_notice && text_namespace.is_some(),
                },
                text_namespace.as_deref(),
            )?;
            Ok((report.processed_sections > 0 || report.helper_written, echo_paths))
        }
        CollectionSwapLockMode::Unlocked => {
            let (report, echo_paths) =
                unlock_swaplock_for_scope(&mods_path_owned, None, Some(&member_roots))?;
            Ok((report.unlocked_sections > 0 || report.helper_removed, echo_paths))
        }
        }
    })
    .await
    .map_err(|error| CollectionError::Io(error.to_string()))?
    .map_err(|error| CollectionError::Io(error.to_string()))?;

    let (changed, echo_paths) = result;
    if let Some(session) = session.as_ref() {
        if !echo_paths.is_empty() {
            watcher
                .suppressor
                .commit_scoped_echoes(session, &echo_paths);
        }
    }
    drop(guard);
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::collections::adapters::sqlite as collection;
    use crate::modules::games::api::domain::models::GameType;
    use crate::test_utils::{init_test_db, insert_test_game, TestGameFixture};

    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn capture_and_restore_round_trip_respects_sync_toggle() {
        let ctx = init_test_db().await;
        let temp = tempfile::tempdir().unwrap();
        let instance_path = temp.path().join("GIMI");
        let mods_path = instance_path.join("Mods");
        let mod_dir = mods_path.join("Amber").join("Outrider");
        std::fs::create_dir_all(&mod_dir).unwrap();
        std::fs::write(
            instance_path.join("d3dx_user.ini"),
            "[Constants]\n$\\mods\\Amber\\Outrider\\mod.ini\\$swapvar = 2\n",
        )
        .unwrap();

        insert_test_game(
            &ctx.pool,
            &TestGameFixture {
                id: "game-ini",
                name: "GIMI",
                game_type: GameType::Gimi,
                path: &instance_path.to_string_lossy(),
                mods_path: Some(&mods_path.to_string_lossy()),
            },
        )
        .await
        .unwrap();

        let config = ConfigService::new_for_test_async(ctx.pool.clone()).await;
        assert_eq!(config.get_settings().games[0].instance_path, instance_path);

        collection::create(&ctx.pool, "col-ini", "game-ini", "INI Preset", true, false)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO collection_mods (collection_id, mod_path, mod_path_key, object_ref_key, node_type, is_safe, safety_source) VALUES (?, ?, ?, ?, ?, 1, 'manual')",
        )
        .bind("col-ini")
        .bind("Amber/Outrider")
        .bind("amber/outrider")
        .bind("amber")
        .bind("FlatModRoot")
        .execute(&ctx.pool)
        .await
        .unwrap();

        capture_live_ini_preferences_for_collection(&ctx.pool, &config, "game-ini", "col-ini")
            .await
            .unwrap();

        std::fs::write(
            instance_path.join("d3dx_user.ini"),
            "[Constants]\n$\\mods\\Amber\\Outrider\\mod.ini\\$swapvar = 0\n",
        )
        .unwrap();

        let applied = restore_collection_ini_preferences(&ctx.pool, &config, "game-ini", "col-ini")
            .await
            .unwrap();
        assert_eq!(applied, 1);
        let restored = crate::modules::library::api::ini::user_ini::read_mod_user_ini_vars(
            &instance_path,
            &mods_path,
            &mod_dir,
        )
        .unwrap();
        assert_eq!(restored.len(), 1);
        assert_eq!(restored[0].value, "2");

        collection::update_sync_ini_preferences(&ctx.pool, "col-ini", false)
            .await
            .unwrap();
        let skipped = restore_collection_ini_preferences(&ctx.pool, &config, "game-ini", "col-ini")
            .await
            .unwrap();
        assert_eq!(skipped, 0);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn enforce_collection_swaplock_policy_scopes_to_members_and_unlocks() {
        let ctx = init_test_db().await;
        let temp = tempfile::tempdir().unwrap();
        let instance_path = temp.path().join("GIMI");
        let mods_path = instance_path.join("Mods");
        let member_dir = mods_path.join("Amber").join("MemberMod");
        let outside_dir = mods_path.join("Amber").join("OutsideMod");
        std::fs::create_dir_all(&member_dir).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();
        std::fs::write(
            member_dir.join("mod.ini"),
            "[Constants]\r\nglobal persist $var = 0\r\n[KeySwap]\r\nkey = e\r\n$var = 0, 1\r\n",
        )
        .unwrap();
        std::fs::write(
            outside_dir.join("mod.ini"),
            "[Constants]\r\nglobal persist $var = 0\r\n[KeySwap]\r\nkey = q\r\n$var = 0, 1\r\n",
        )
        .unwrap();

        insert_test_game(
            &ctx.pool,
            &TestGameFixture {
                id: "game-swap",
                name: "GIMI",
                game_type: GameType::Gimi,
                path: &instance_path.to_string_lossy(),
                mods_path: Some(&mods_path.to_string_lossy()),
            },
        )
        .await
        .unwrap();

        let config = ConfigService::new_for_test_async(ctx.pool.clone()).await;
        let watcher = WatcherState::new();
        collection::create(&ctx.pool, "col-swap", "game-swap", "Combat", true, false)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO collection_mods (collection_id, mod_path, mod_path_key, object_ref_key, node_type, is_safe, safety_source) VALUES (?, ?, ?, ?, ?, 1, 'manual')",
        )
        .bind("col-swap")
        .bind("Amber/MemberMod")
        .bind("amber/membermod")
        .bind("amber")
        .bind("FlatModRoot")
        .execute(&ctx.pool)
        .await
        .unwrap();

        collection::update_swaplock_mode(
            &ctx.pool,
            "col-swap",
            CollectionSwapLockMode::LockGameplay,
        )
        .await
        .unwrap();
        let changed = enforce_collection_swaplock_policy(
            &ctx.pool,
            &config,
            &watcher,
            "game-swap",
            "col-swap",
        )
        .await
        .unwrap();
        assert!(changed);
        assert!(std::fs::read_to_string(member_dir.join("mod.ini"))
            .unwrap()
            .contains("emmm_swaplocked"));
        assert!(!std::fs::read_to_string(outside_dir.join("mod.ini"))
            .unwrap()
            .contains("emmm_swaplocked"));

        collection::update_swaplock_mode(&ctx.pool, "col-swap", CollectionSwapLockMode::Unlocked)
            .await
            .unwrap();
        let unlocked = enforce_collection_swaplock_policy(
            &ctx.pool,
            &config,
            &watcher,
            "game-swap",
            "col-swap",
        )
        .await
        .unwrap();
        assert!(unlocked);
        assert!(!std::fs::read_to_string(member_dir.join("mod.ini"))
            .unwrap()
            .contains("emmm_swaplocked"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn restore_ini_preferences_never_matches_other_object_or_disabled_mod() {
        let ctx = init_test_db().await;
        let temp = tempfile::tempdir().unwrap();
        let instance_path = temp.path().join("GIMI");
        let mods_path = instance_path.join("Mods");
        let object_a_disabled = mods_path.join("ObjectA").join("DISABLED Outfit");
        let object_b_enabled = mods_path.join("ObjectB").join("Outfit");
        std::fs::create_dir_all(&object_a_disabled).unwrap();
        std::fs::create_dir_all(&object_b_enabled).unwrap();
        std::fs::write(instance_path.join("d3dx_user.ini"), "[Constants]\n").unwrap();

        insert_test_game(
            &ctx.pool,
            &TestGameFixture {
                id: "game-ini-scope",
                name: "GIMI",
                game_type: GameType::Gimi,
                path: &instance_path.to_string_lossy(),
                mods_path: Some(&mods_path.to_string_lossy()),
            },
        )
        .await
        .unwrap();
        let mods_path_str = mods_path.to_string_lossy().to_string();
        let key_b =
            crate::shared::path_key::folder_path_key("ObjectB/Outfit", Some(&mods_path_str));
        let key_a =
            crate::shared::path_key::folder_path_key("ObjectA/Outfit", Some(&mods_path_str));
        sqlx::query(
            "INSERT INTO mods (id, game_id, actual_name, folder_path, folder_path_key, status) VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind("mod-b")
        .bind("game-ini-scope")
        .bind("Outfit")
        .bind("ObjectB/Outfit")
        .bind(&key_b)
        .bind(1)
        .execute(&ctx.pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO mods (id, game_id, actual_name, folder_path, folder_path_key, status) VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind("mod-a")
        .bind("game-ini-scope")
        .bind("Outfit")
        .bind("ObjectA/DISABLED Outfit")
        .bind(&key_a)
        .bind(0)
        .execute(&ctx.pool)
        .await
        .unwrap();

        let config = ConfigService::new_for_test_async(ctx.pool.clone()).await;
        collection::create(
            &ctx.pool,
            "col-scope",
            "game-ini-scope",
            "Scope",
            true,
            false,
        )
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO collection_mods (collection_id, mod_path, mod_path_key, object_ref_key, node_type, is_safe, safety_source, ini_preferences_json) VALUES (?, ?, ?, ?, ?, 1, 'manual', ?)",
        )
        .bind("col-scope")
        .bind("ObjectA/Outfit")
        .bind("objecta/outfit")
        .bind("objecta")
        .bind("FlatModRoot")
        .bind(r#"{"$\\mods\\ObjectA\\Outfit\\mod.ini\\$swapvar":"3"}"#)
        .execute(&ctx.pool)
        .await
        .unwrap();

        // Disabled mod (e.g. skipped by Safe Mode) must not receive overrides,
        // and ObjectA/Outfit must never resolve to ObjectB/Outfit.
        let written =
            restore_collection_ini_preferences(&ctx.pool, &config, "game-ini-scope", "col-scope")
                .await
                .unwrap();
        assert_eq!(written, 0);
        let canonical_root = std::fs::canonicalize(&mods_path).unwrap();
        let members =
            crate::modules::collections::adapters::sqlite::get_collection_ini_sync_members(
                &ctx.pool,
                "game-ini-scope",
                "col-scope",
                false,
            )
            .await
            .unwrap();
        let resolved = resolve_member_mod_dirs_batch(
            &ctx.pool,
            "game-ini-scope",
            &mods_path,
            &canonical_root,
            &members,
        )
        .await
        .unwrap();
        let resolved_b = resolved
            .into_iter()
            .next()
            .map(|(_, dir)| dir)
            .expect("should resolve ObjectA/DISABLED Outfit via exact folder_path_key");
        assert_eq!(resolved_b, object_a_disabled);
    }
}
