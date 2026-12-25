use crate::modules::library::application::mods::{info_json, metadata};
use crate::modules::mutation::coordinator::MutationCoordinator;
use crate::modules::settings::api::config::ConfigService;
use crate::modules::workspace::api::scanner::watcher::WatcherState;
use crate::platform::fs::guard::validate_path;
use crate::shared::errors::AppError;
use tauri::Manager;

async fn record_mod_meta_history(
    pool: &sqlx::SqlitePool,
    game_id: String,
    action_kind: &str,
    summary_text: String,
    target_path: Option<String>,
    summary_params_json: serde_json::Value,
) {
    let steps = target_path
        .map(|p| {
            vec![crate::modules::history::api::NewHistoryStep::simple(
                0,
                "metadata",
                "mod",
                None,
                Some(p),
            )]
        })
        .unwrap_or_default();
    let _ = crate::modules::history::api::record_best_effort(
        pool,
        crate::modules::history::api::NewHistoryRecord::info_only(
            game_id,
            crate::modules::history::api::HistoryCategory::Classification,
            action_kind,
            summary_text,
        )
        .with_params(summary_params_json.to_string())
        .with_steps(steps),
    )
    .await;
}

pub(super) async fn object_absolute_path(
    pool: &sqlx::SqlitePool,
    game_id: &str,
    object_id: &str,
) -> Result<String, AppError> {
    let object =
        crate::modules::catalog::api::sqlite::object::get_game_object_by_id(pool, object_id)
            .await?
            .filter(|object| object.game_id == game_id)
            .ok_or_else(|| AppError::NotFound(format!("Object not found: {object_id}")))?;
    let mods_path = crate::modules::games::api::sqlite::game::get_mod_path(pool, game_id)
        .await?
        .ok_or_else(|| AppError::NotFound("Game mods path not found".to_string()))?;
    Ok(std::path::Path::new(&mods_path)
        .join(object.folder_path)
        .to_string_lossy()
        .to_string())
}

#[specta::specta]
#[tauri::command]
pub async fn read_mod_info(
    config: tauri::State<'_, ConfigService>,
    game_id: String,
    folder_path: String,
) -> Result<Option<info_json::ModInfo>, AppError> {
    let path = validate_path(&config, &game_id, &folder_path)?;
    Ok(info_json::read_info_json(&path)?)
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)] // Tauri boundary: injected states plus the mutation payload.
pub async fn update_mod_info(
    app: tauri::AppHandle,
    config: tauri::State<'_, ConfigService>,
    pool: tauri::State<'_, sqlx::SqlitePool>,
    state: tauri::State<'_, WatcherState>,
    op_lock: tauri::State<'_, MutationCoordinator>,
    game_id: String,
    folder_path: String,
    update: info_json::ModInfoUpdate,
) -> Result<info_json::ModInfo, AppError> {
    if update.is_safe.is_some() {
        return Err(AppError::Validation(
            "Safety changes must use toggle_mod_safe".to_string(),
        ));
    }
    let path = validate_path(&config, &game_id, &folder_path)?;
    let source_proof = crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&path)?;
    let root = config.require_mods_root(&game_id)?;
    let root_proof = crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&root)?;
    let info_path = path.join("info.json");
    let changed_path = info_path.to_string_lossy().to_string();
    crate::modules::reconciliation::api::disk_reconcile::emit::ensure_mutation_preflight_for_paths(
        &app,
        pool.inner(),
        &game_id,
        Some(std::slice::from_ref(&changed_path)),
    )
    .await?;
    let disk_reconcile = app.state::<crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState>();
    let game_guard = disk_reconcile.game_lock(&game_id).lock_owned().await;
    let lock = op_lock
        .acquire_exempt(crate::modules::mutation::coordinator::MutationExemption::LibraryMetadata)
        .await?;
    disk_reconcile.ensure_core_ready_for_mutation(&game_id)?;
    let session = state.current_session_for_root(&root);
    let guard = state.suppressor.suppress_paths([path.as_ref()]);
    root_proof.validate(&config.require_mods_root(&game_id)?)?;
    source_proof.validate(&path)?;
    root_proof.validate(&root)?;
    validate_path(&config, &game_id, &path.to_string_lossy())?;
    let info_before_text = std::fs::read_to_string(&info_path).ok();
    let info = info_json::update_info_json(&path, &update)?;
    let info_after_text = std::fs::read_to_string(&info_path).ok();
    if update.clear_target_skin == Some(true) || update.target_skin.is_some() {
        let rel_path_key = {
            let relative = path.strip_prefix(&root).unwrap_or(&path);
            crate::shared::path_key::folder_path_key(&relative.to_string_lossy(), None)
        };
        if update.clear_target_skin == Some(true) {
            if let Err(err) =
                crate::modules::library::adapters::sqlite::mods::set_mod_target_skin_by_folder_key(
                    pool.inner(),
                    &game_id,
                    &rel_path_key,
                    None,
                    "auto",
                )
                .await
            {
                log::warn!(
                    "Cleared target_skin in info.json for '{}' but DB sync failed: {err}",
                    path.display()
                );
            }
        } else if let Some(ref skin) = update.target_skin {
            let trimmed = skin.trim();
            let (val, src): (Option<&str>, &str) = if trimmed.is_empty() {
                (None, "auto")
            } else {
                (Some(trimmed), "manual")
            };
            if let Err(err) =
                crate::modules::library::adapters::sqlite::mods::set_mod_target_skin_by_folder_key(
                    pool.inner(),
                    &game_id,
                    &rel_path_key,
                    val,
                    src,
                )
                .await
            {
                log::warn!(
                    "Updated target_skin in info.json for '{}' but DB sync failed: {err}",
                    path.display()
                );
            }
        }
    }
    if let Some(session) = session.as_ref() {
        state.suppressor.commit_scoped_echoes(session, [&info_path]);
    }
    drop(guard);
    let mutation_lease =
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskMutationLease::from_exempt_guard(
            game_guard,
            lock,
        );
    let reconcile = crate::modules::reconciliation::api::disk_reconcile::emit::run_internal_disk_reconcile_with_path_hints_under_lease(
        &app,
        pool.inner(),
        &game_id,
        vec![changed_path],
        Vec::new(),
        &mutation_lease,
    )
    .await;
    drop(mutation_lease);
    let failure = match reconcile {
        Ok(result) if result.status.applied() => None,
        Ok(result) => Some(AppError::Io(result.error_message.unwrap_or_else(|| {
            format!(
                "Metadata reconcile was blocked with status {:?}",
                result.status
            )
        }))),
        Err(error) => Some(error),
    };
    if let Some(failure) = failure {
        return Err(AppError::Io(format!(
            "Metadata was saved on disk, but synchronization is pending: {failure}. Refresh to retry synchronization; do not repeat the edit."
        )));
    }

    let before_json = serde_json::json!({ "raw_text": info_before_text }).to_string();
    let after_json = serde_json::json!({ "raw_text": info_after_text }).to_string();
    let _ = crate::modules::history::api::record_best_effort(
        pool.inner(),
        crate::modules::history::api::NewHistoryRecord::undoable(
            game_id,
            crate::modules::history::api::HistoryCategory::Classification,
            "mod-info-update",
            "Updated mod metadata (info.json)",
        )
        .with_step(
            crate::modules::history::api::NewHistoryStep::simple(
                0,
                "info_json",
                "mod",
                None,
                Some(folder_path),
            )
            .with_before_json(Some(before_json))
            .with_after_json(Some(after_json)),
        ),
    )
    .await;
    Ok(info)
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn set_mod_target_skin(
    app: tauri::AppHandle,
    config: tauri::State<'_, ConfigService>,
    pool: tauri::State<'_, sqlx::SqlitePool>,
    state: tauri::State<'_, WatcherState>,
    op_lock: tauri::State<'_, MutationCoordinator>,
    game_id: String,
    mod_id: String,
    target_skin: Option<String>,
) -> Result<Option<String>, AppError> {
    let disk_reconcile = app.state::<crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState>();
    let _game_guard = disk_reconcile.game_lock(&game_id).lock_owned().await;
    let _operation_guard = op_lock
        .acquire_exempt(crate::modules::mutation::coordinator::MutationExemption::LibraryMetadata)
        .await?;
    let mod_row = crate::modules::library::adapters::sqlite::mods::get_mod_folder_and_object_by_id(
        pool.inner(),
        &game_id,
        &mod_id,
    )
    .await?;
    let (folder_path, object_id) =
        mod_row.ok_or_else(|| AppError::NotFound(format!("Mod '{mod_id}' in game '{game_id}'")))?;
    let mods_root = config.require_mods_root(&game_id)?;
    let raw_full_path = {
        let p = std::path::Path::new(&folder_path);
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            mods_root.join(p)
        }
    };
    let resolved_path =
        crate::modules::library::application::mods::core_ops::resolve_existing_runtime_variant(
            &mods_root,
            &raw_full_path,
            true,
        )
        .or_else(|| {
            crate::modules::library::application::mods::core_ops::resolve_existing_runtime_variant(
                &mods_root,
                &raw_full_path,
                false,
            )
        });

    let validated_dir = match resolved_path {
        Some(candidate) => Some(validate_path(
            &config,
            &game_id,
            &candidate.to_string_lossy(),
        )?),
        None => None,
    };

    let normalized_manual = target_skin
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    let (effective_skin, source) = if let Some(manual) = normalized_manual {
        (Some(manual), "manual")
    } else if let Some(ref dir) = validated_dir {
        let inferred = infer_mod_target_skin_from_disk(
            pool.inner(),
            &game_id,
            object_id.as_deref(),
            dir.as_ref(),
        )
        .await;
        (inferred, "auto")
    } else {
        (None, "auto")
    };

    let prev_target_skin: Option<String> =
        sqlx::query_scalar("SELECT target_skin FROM mods WHERE id = ? AND game_id = ? LIMIT 1")
            .bind(&mod_id)
            .bind(&game_id)
            .fetch_optional(pool.inner())
            .await
            .ok()
            .flatten()
            .flatten();
    crate::modules::library::adapters::sqlite::mods::set_mod_target_skin_fields(
        pool.inner(),
        &game_id,
        &mod_id,
        effective_skin.as_deref(),
        source,
    )
    .await?;

    if let Some(dir) = validated_dir {
        let session = state.current_session_for_root(&mods_root);
        let guard = state.suppressor.suppress_paths([dir.as_ref()]);
        let update = if source == "manual" {
            info_json::ModInfoUpdate {
                target_skin: effective_skin.clone(),
                clear_target_skin: Some(effective_skin.is_none()),
                ..Default::default()
            }
        } else {
            info_json::ModInfoUpdate {
                clear_target_skin: Some(true),
                ..Default::default()
            }
        };
        if let Err(err) = info_json::update_info_json(dir.as_ref(), &update) {
            log::warn!(
                "Updated DB target_skin for '{}' but could not persist info.json: {err}",
                dir.as_ref().display()
            );
        } else if let Some(session) = session.as_ref() {
            state
                .suppressor
                .commit_scoped_echoes(session, [dir.as_ref().join("info.json")]);
        }
        drop(guard);
    } else {
        log::warn!(
            "Updated DB target_skin for mod '{mod_id}' but folder '{}' was not found on disk",
            raw_full_path.display()
        );
    }

    let before_json =
        serde_json::json!({ "mod_id": mod_id, "target_skin": prev_target_skin }).to_string();
    let after_json =
        serde_json::json!({ "mod_id": mod_id, "target_skin": effective_skin }).to_string();
    let _ = crate::modules::history::api::record_best_effort(
        pool.inner(),
        crate::modules::history::api::NewHistoryRecord::undoable(
            game_id,
            crate::modules::history::api::HistoryCategory::Classification,
            "mod-target-skin",
            match effective_skin.as_deref() {
                Some(skin) => format!("Set mod target skin to '{skin}'"),
                None => "Cleared mod target skin override".to_string(),
            },
        )
        .with_params(
            serde_json::json!({ "mod_id": mod_id, "target_skin": effective_skin, "source": source })
                .to_string(),
        )
        .with_step(
            crate::modules::history::api::NewHistoryStep::simple(
                0,
                "mod_metadata",
                "mod",
                None,
                Some(folder_path),
            )
            .with_before_json(Some(before_json))
            .with_after_json(Some(after_json)),
        ),
    )
    .await;
    Ok(effective_skin)
}

async fn infer_mod_target_skin_from_disk(
    pool: &sqlx::SqlitePool,
    game_id: &str,
    object_id: Option<&str>,
    mod_dir: &std::path::Path,
) -> Option<String> {
    let object_id = object_id?;
    let row = crate::modules::catalog::api::sqlite::object::get_object_hash_db_and_custom_skins(
        pool, game_id, object_id,
    )
    .await
    .ok()
    .flatten();
    let (hash_db_raw, custom_skins_raw) = row?;
    let hash_db: crate::modules::games::api::domain::models::HashDbPayload =
        serde_json::from_str(hash_db_raw.as_deref()?).ok()?;
    let custom_skins: Option<crate::modules::games::api::domain::models::CustomSkinsPayload> =
        custom_skins_raw
            .as_deref()
            .and_then(|raw| serde_json::from_str(raw).ok());

    let mod_dir = mod_dir.to_path_buf();
    let ini_hashes = tokio::task::spawn_blocking(move || {
        crate::modules::library::application::ini::skin_inference::collect_ini_hashes_bounded(
            &mod_dir,
        )
    })
    .await
    .ok()?;
    crate::modules::library::application::ini::skin_inference::infer_target_skin(
        &ini_hashes,
        &hash_db,
        custom_skins.as_ref(),
    )
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)] // Tauri boundary: injected states plus the mutation payload.
pub async fn set_mod_category(
    app: tauri::AppHandle,
    config: tauri::State<'_, ConfigService>,
    pool: tauri::State<'_, sqlx::SqlitePool>,
    disk_reconcile_state: tauri::State<
        '_,
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    op_lock: tauri::State<'_, MutationCoordinator>,
    game_id: String,
    folder_path: String,
    category: String,
) -> Result<(), AppError> {
    let folder = validate_path(&config, &game_id, &folder_path)?;
    let preflight_paths = [folder.to_string_lossy().to_string()];
    crate::modules::reconciliation::api::disk_reconcile::emit::ensure_mutation_preflight_for_paths(
        &app,
        pool.inner(),
        &game_id,
        Some(&preflight_paths),
    )
    .await?;
    let game_lock = disk_reconcile_state.game_lock(&game_id);
    let game_guard = game_lock.lock().await;
    disk_reconcile_state.ensure_core_ready_for_mutation(&game_id)?;
    let operation_guard = op_lock
        .acquire_exempt(crate::modules::mutation::coordinator::MutationExemption::LibraryMetadata)
        .await?;
    metadata::set_mod_category(&pool, &game_id, &folder, &category).await?;
    drop(operation_guard);
    drop(game_guard);
    let runtime_effects = crate::modules::system::api::app::runtime_effects::settle_committed_runtime_effects(
        disk_reconcile_state.inner(),
        crate::modules::system::api::app::runtime_effects::RuntimeSideEffects {
            pool: &pool,
            config: &config,
            game_id: &game_id,
            collections_dirty: false,
            overlay_refresh: true,
            overlay_cause: crate::modules::system::api::app::post_apply::OverlaySyncCause::EffectiveModsChanged,
            overlay_roots: None,
        },
    )
    .await;
    if let Some(warning) = runtime_effects.warning {
        log::warn!("Metadata category update committed with pending runtime effects: {warning}");
    }

    record_mod_meta_history(
        pool.inner(),
        game_id,
        "mod-category-set",
        format!("Set mod category to '{category}'"),
        Some(folder.to_string_lossy().into_owned()),
        serde_json::json!({ "category": category }),
    )
    .await;
    Ok(())
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)] // Tauri boundary: injected states plus the mutation payload.
pub async fn set_object_mods_category(
    app: tauri::AppHandle,
    config: tauri::State<'_, ConfigService>,
    pool: tauri::State<'_, sqlx::SqlitePool>,
    disk_reconcile_state: tauri::State<
        '_,
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    op_lock: tauri::State<'_, MutationCoordinator>,
    game_id: String,
    object_id: String,
    category: String,
) -> Result<usize, AppError> {
    let preflight_paths = [object_absolute_path(pool.inner(), &game_id, &object_id).await?];
    crate::modules::reconciliation::api::disk_reconcile::emit::ensure_mutation_preflight_for_paths(
        &app,
        pool.inner(),
        &game_id,
        Some(&preflight_paths),
    )
    .await?;
    let game_lock = disk_reconcile_state.game_lock(&game_id);
    let game_guard = game_lock.lock().await;
    disk_reconcile_state.ensure_core_ready_for_mutation(&game_id)?;
    let operation_guard = op_lock
        .acquire_exempt(crate::modules::mutation::coordinator::MutationExemption::LibraryMetadata)
        .await?;
    let updated = crate::modules::catalog::api::objects::mutate::set_object_and_mods_category(
        pool.inner(),
        &game_id,
        &object_id,
        &category,
    )
    .await?;
    drop(operation_guard);
    drop(game_guard);

    let runtime_effects = crate::modules::system::api::app::runtime_effects::settle_committed_runtime_effects(
        disk_reconcile_state.inner(),
        crate::modules::system::api::app::runtime_effects::RuntimeSideEffects {
            pool: pool.inner(),
            config: &config,
            game_id: &game_id,
            collections_dirty: true,
            overlay_refresh: true,
            overlay_cause: crate::modules::system::api::app::post_apply::OverlaySyncCause::EffectiveModsChanged,
            overlay_roots: None,
        },
    )
    .await;
    if let Some(warning) = runtime_effects.warning {
        log::warn!("Object metadata update committed with pending runtime effects: {warning}");
    }

    record_mod_meta_history(
        pool.inner(),
        game_id,
        "object-mods-category-set",
        format!("Updated category to '{category}' for {updated} mod(s)"),
        None,
        serde_json::json!({ "object_id": object_id, "category": category, "updated": updated }),
    )
    .await;
    Ok(updated)
}
