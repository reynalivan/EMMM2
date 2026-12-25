use super::{resolve_mod_target_path, PreparedModSwitch, PreparedWorkspaceSwitch};
use crate::modules::settings::api::config::ConfigService;
use crate::shared::errors::AppError;
use std::collections::HashSet;
use std::path::PathBuf;

pub async fn prepare_randomized_loadout_switch(
    config: &ConfigService,
    pool: &sqlx::SqlitePool,
    game_id: &str,
    target_values: &[String],
    exclusive_object_ids: &HashSet<String>,
) -> Result<PreparedWorkspaceSwitch, AppError> {
    if target_values.is_empty() && exclusive_object_ids.is_empty() {
        return Err(AppError::Validation(
            "A randomized loadout requires at least one mod or vanilla target".to_string(),
        ));
    }

    let mods_root = config
        .mods_root_for(game_id)
        .ok_or_else(|| AppError::NotFound("Game mods path not found".to_string()))?;
    let mut disable_paths = Vec::<PathBuf>::new();
    let mut enable_paths = Vec::<PathBuf>::new();
    let mut changed_object_ids = Vec::<String>::new();
    let mut seen_objects = HashSet::<String>::new();
    let mut seen_disable = HashSet::<String>::new();
    let mut seen_enable = HashSet::<String>::new();
    let mut primary_target = None;

    let mut selected_enable_keys = HashSet::<String>::new();
    for target_value in target_values {
        if let Ok(resolved) = resolve_mod_target_path(pool, game_id, target_value, true).await {
            if let Ok(validated) = crate::platform::fs::guard::validate_mod_target_path(
                config,
                game_id,
                &resolved.path,
            ) {
                selected_enable_keys.insert(validated.to_string_lossy().to_ascii_lowercase());
            }
        }
    }

    for target_value in target_values {
        let resolved_target = resolve_mod_target_path(pool, game_id, target_value, true).await?;
        let validated_target = crate::platform::fs::guard::validate_mod_target_path(
            config,
            game_id,
            &resolved_target.path,
        )?;
        let target_skin = match resolved_target.mod_id.as_deref() {
            Some(mod_id) => {
                crate::modules::library::api::sqlite::mods::get_mod_target_skin(
                    pool, game_id, mod_id,
                )
                .await?
            }
            None => None,
        };
        for object_id in resolved_target.changed_object_ids {
            if exclusive_object_ids.contains(&object_id) {
                let sibling_paths =
                    crate::modules::library::api::sqlite::mods::get_enabled_siblings_paths_for_skin(
                        pool,
                        &object_id,
                        game_id,
                        resolved_target.mod_id.as_deref(),
                        target_skin.as_deref(),
                    )
                    .await?;
                for sibling_path in sibling_paths {
                    let path = mods_root.join(sibling_path);
                    let key = path.to_string_lossy().to_ascii_lowercase();
                    if !selected_enable_keys.contains(&key) && seen_disable.insert(key) {
                        disable_paths.push(path);
                    }
                }
                let activation_path = crate::modules::workspace::application::scanner::conflict::activation_path_for_disabled_ancestor(
                    validated_target.as_ref(),
                    &mods_root,
                );
                let all_sibling_paths =
                    crate::modules::library::api::sqlite::mods::get_object_mod_paths_for_skin(
                        pool,
                        game_id,
                        &object_id,
                        resolved_target.mod_id.as_deref(),
                        target_skin.as_deref(),
                    )
                    .await?;
                for sibling_path in all_sibling_paths {
                    let path = mods_root.join(&sibling_path);
                    let Ok(relative_to_activation) = path.strip_prefix(&activation_path) else {
                        continue;
                    };
                    let remains_disabled = relative_to_activation.components().any(|component| {
                        crate::modules::workspace::domain::normalizer::is_disabled_folder(
                            &component.as_os_str().to_string_lossy(),
                        )
                    });
                    if remains_disabled || !path.exists() {
                        continue;
                    }
                    let key = path.to_string_lossy().to_ascii_lowercase();
                    if !selected_enable_keys.contains(&key) && seen_disable.insert(key) {
                        disable_paths.push(path);
                    }
                }
            }
            if seen_objects.insert(object_id.clone()) {
                changed_object_ids.push(object_id);
            }
        }

        let activation_path = crate::modules::workspace::application::scanner::conflict::activation_path_for_disabled_ancestor(
            validated_target.as_ref(),
            &mods_root,
        );
        let activation_key = activation_path.to_string_lossy().to_ascii_lowercase();
        if seen_enable.insert(activation_key) {
            enable_paths.push(activation_path);
        }
        primary_target.get_or_insert(resolved_target.path);
    }

    // Handle Exclusive objects switched to Vanilla (all active mods disabled, no mod enabled).
    for object_id in exclusive_object_ids {
        if seen_objects.contains(object_id) {
            continue;
        }
        let sibling_paths = crate::modules::library::api::sqlite::mods::get_enabled_siblings_paths(
            pool, object_id, game_id, None,
        )
        .await?;
        for sibling_path in sibling_paths {
            if !crate::modules::workspace::api::is_effectively_enabled_path(&sibling_path) {
                continue;
            }
            let path = mods_root.join(sibling_path);
            if !path.exists() {
                continue;
            }
            let key = path.to_string_lossy().to_ascii_lowercase();
            if seen_disable.insert(key) {
                disable_paths.push(path);
            }
        }
        if seen_objects.insert(object_id.clone()) {
            changed_object_ids.push(object_id.clone());
        }
    }

    let mut batches = Vec::new();
    let mut next_sequence = 0;
    if !disable_paths.is_empty() {
        let mut batch =
            crate::modules::library::api::mods::bulk::prepare_bulk_toggle(&disable_paths, false);
        next_sequence = batch.resequence(next_sequence);
        batches.push(batch);
    }
    if !enable_paths.is_empty() {
        let mut enable_batch =
            crate::modules::library::api::mods::bulk::prepare_bulk_toggle(&enable_paths, true);
        enable_batch.resequence(next_sequence);
        batches.push(enable_batch);
    }

    let primary_target = primary_target
        .or_else(|| {
            disable_paths
                .first()
                .map(|path| path.to_string_lossy().into_owned())
        })
        .unwrap_or_default();
    Ok(PreparedWorkspaceSwitch::Mod(PreparedModSwitch {
        final_target_path: primary_target.clone(),
        target_path: primary_target,
        changed_object_ids,
        duplicates: Vec::new(),
        batches,
        logical_rewrites: Vec::new(),
    }))
}
