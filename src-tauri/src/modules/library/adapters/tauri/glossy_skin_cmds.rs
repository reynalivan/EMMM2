use super::resolve_game_type;
use crate::modules::games::api::domain::models::GameType;
use crate::modules::library::application::glossy_skin::{
    apply_glossy_skin,
    detector::{
        backup_path_for, resolve_paired_metal_map, resolve_paired_normal_map,
        resolve_paired_transparency_mask, scan_targets_light,
    },
    extract_hair_palette_from_path,
    face_sync::prefetch_auto_face_hash,
    material_segment::{
        cluster_materials_with_aux, encode_cluster_preview_with_highlight, encode_mask_overlay_png,
        pick_uv_island_mask, MaterialAuxMaps, MaterialSegmentResult, UvPickResult,
    },
    preview_glossy_skin, preview_transformed_lightmaps,
    processor::decode_source_rgba,
    read_glossy_active_state, revert_glossy_skin,
    variants::{
        delete_variant, list_variants, set_variant_hotkeys, upsert_variant, StudioVariantOpResult,
        StudioVariantUpsertInput, StudioVariantsManifest,
    },
    ExtractedHairPalette, FaceSyncContext, GlossyActiveState, GlossyApplyResult, GlossyPreviewPlan,
    GlossyRevertResult, GlossySkinParams,
};
use crate::modules::library::application::mod3d::base_assets::resolve_effective_base_assets_dir;
use crate::modules::mutation::coordinator::{MutationCoordinator, MutationExemption};
use crate::modules::settings::api::config::ConfigService;
use crate::modules::workspace::api::scanner::watcher::WatcherState;
use crate::platform::fs::guard::validate_path;
use crate::shared::errors::AppError;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf, Prefix};
use tauri::{AppHandle, Manager, State};

fn build_face_sync_context(app: &AppHandle, config: &ConfigService) -> FaceSyncContext {
    let app_data_dir = app.path().app_data_dir().ok();
    let configured_base_dir =
        config.with_settings(|settings| settings.external_tools.mod_3d_base_assets_dir.clone());
    let local_base_assets_dir = resolve_effective_base_assets_dir(configured_base_dir.as_deref());
    FaceSyncContext {
        app_data_dir,
        local_base_assets_dir,
    }
}

fn is_unc_path_str(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    raw.starts_with(r"\\")
        || raw.starts_with("//")
        || lower.starts_with(r"\\?\unc")
        || lower.starts_with(r"\\.\unc")
}

fn is_unc_canonical_path(path: &Path) -> bool {
    if path.components().any(|c| {
        matches!(
            c,
            Component::Prefix(p)
                if matches!(p.kind(), Prefix::UNC(..) | Prefix::VerbatimUNC(..))
        )
    }) {
        return true;
    }
    let s = path.to_string_lossy();
    let lower = s.to_ascii_lowercase();
    s.starts_with("//") || lower.starts_with(r"\\?\unc") || lower.starts_with(r"\\.\unc")
}

pub(crate) fn validate_reference_image_path(raw: &str) -> Result<PathBuf, AppError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::Validation(
            "Reference image path is empty.".to_string(),
        ));
    }
    if is_unc_path_str(trimmed) {
        return Err(AppError::Validation(
            "UNC paths are not allowed for reference images.".to_string(),
        ));
    }
    let path = PathBuf::from(trimmed);
    if !path.is_absolute() || is_unc_canonical_path(&path) {
        return Err(AppError::Validation(
            "Reference image path must be a local absolute path.".to_string(),
        ));
    }
    let meta = std::fs::symlink_metadata(&path)
        .map_err(|err| AppError::Validation(format!("Reference image not readable: {err}")))?;
    if meta.file_type().is_symlink() {
        return Err(AppError::Validation(
            "Symlinks are not allowed for reference images.".to_string(),
        ));
    }
    if !meta.is_file() {
        return Err(AppError::Validation(
            "Reference image path must point to a file.".to_string(),
        ));
    }
    let canon = std::fs::canonicalize(&path)
        .map_err(|err| AppError::Validation(format!("Failed to resolve reference image: {err}")))?;
    if is_unc_canonical_path(&canon) || !canon.is_file() {
        return Err(AppError::Validation(
            "Resolved reference image path must be a local file.".to_string(),
        ));
    }
    Ok(canon)
}

async fn run_studio_read_blocking<T, F>(
    config: &ConfigService,
    game_id: &str,
    mod_path: &str,
    work: F,
) -> Result<T, AppError>
where
    T: Send + 'static,
    F: FnOnce(PathBuf) -> Result<T, AppError> + Send + 'static,
{
    let target = validate_path(config, game_id, mod_path)?.into_path_buf();
    tokio::task::spawn_blocking(move || work(target)).await?
}

async fn run_studio_write_blocking<T, F>(
    config: &ConfigService,
    op_lock: &MutationCoordinator,
    watcher: &WatcherState,
    game_id: &str,
    mod_path: &str,
    work: F,
) -> Result<T, AppError>
where
    T: Send + 'static,
    F: FnOnce(PathBuf) -> Result<T, AppError> + Send + 'static,
{
    let target = validate_path(config, game_id, mod_path)?.into_path_buf();
    let _guard = op_lock
        .acquire_exempt(MutationExemption::PreviewFile)
        .await?;
    let _watcher_guard = watcher.suppressor.suppress_paths([&target]);
    tokio::task::spawn_blocking(move || work(target)).await?
}

fn load_dds_or_backup(target: &Path, rel: &str) -> Result<image::RgbaImage, AppError> {
    let abs = target.join(rel);
    let bak = backup_path_for(&abs);
    let src = if bak.is_file() { bak } else { abs };
    decode_source_rgba(&src, Some(256))
}

#[specta::specta]
#[tauri::command]
pub async fn glossy_skin_status(
    config: State<'_, ConfigService>,
    _op_lock: State<'_, MutationCoordinator>,
    game_id: String,
    mod_path: String,
) -> Result<Option<GlossyActiveState>, AppError> {
    run_studio_read_blocking(&config, &game_id, &mod_path, |target| {
        Ok(read_glossy_active_state(&target))
    })
    .await
}

#[specta::specta]
#[tauri::command]
pub async fn glossy_skin_preview(
    app: AppHandle,
    config: State<'_, ConfigService>,
    game_id: String,
    mod_path: String,
) -> Result<GlossyPreviewPlan, AppError> {
    let game_type = resolve_game_type(&config, &game_id)?;
    let face_ctx = build_face_sync_context(&app, &config);
    run_studio_read_blocking(&config, &game_id, &mod_path, move |target| {
        preview_glossy_skin(&target, game_type, &face_ctx)
    })
    .await
}

#[specta::specta]
#[tauri::command]
pub async fn glossy_skin_preview_lightmaps(
    app: AppHandle,
    config: State<'_, ConfigService>,
    game_id: String,
    mod_path: String,
    target_rel_paths: Vec<String>,
    params: GlossySkinParams,
) -> Result<HashMap<String, String>, AppError> {
    let game_type = resolve_game_type(&config, &game_id)?;
    let face_ctx = build_face_sync_context(&app, &config);
    run_studio_read_blocking(&config, &game_id, &mod_path, move |target| {
        preview_transformed_lightmaps(&target, game_type, &target_rel_paths, &params, &face_ctx)
    })
    .await
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn glossy_skin_apply(
    app: AppHandle,
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
    mod_path: String,
    target_rel_paths: Vec<String>,
    params: GlossySkinParams,
) -> Result<GlossyApplyResult, AppError> {
    let game_type = resolve_game_type(&config, &game_id)?;
    let target = validate_path(&config, &game_id, &mod_path)?.into_path_buf();
    let face_ctx = build_face_sync_context(&app, &config);

    // Pre-fetch optional upstream `hash.json` BEFORE acquiring `op_lock` so network latency
    // never holds the global mutation lock.
    let resolved_preview = params.resolved(game_type);
    if resolved_preview.auto_sync_face
        && (resolved_preview.has_skin_tone_fx() || resolved_preview.has_diffuse_fx())
    {
        let prefetch_target = target.clone();
        let prefetch_ctx = face_ctx.clone();
        let _ = tokio::task::spawn_blocking(move || {
            prefetch_auto_face_hash(&prefetch_target, game_type, &prefetch_ctx);
        })
        .await;
    }

    let _guard = op_lock
        .acquire_exempt(MutationExemption::PreviewFile)
        .await?;
    let _watcher_guard = Manager::try_state::<WatcherState>(&app)
        .map(|watcher| watcher.suppressor.suppress_paths([&target]));
    let mut summary_parts = vec![format!("{:?}", params.preset)];
    if params.skin_tan_amount > 0 {
        summary_parts.push(format!("Tan {}%", params.skin_tan_amount));
    }
    if params.skin_brighten_amount > 0 {
        summary_parts.push(format!("Fair {}%", params.skin_brighten_amount));
    }
    if params.outfit_finish
        != crate::modules::library::application::glossy_skin::OutfitFinishPreset::Off
    {
        summary_parts.push(format!("{:?}", params.outfit_finish));
        if params.stocking_sheer > 0 {
            summary_parts.push(format!("Sheer {}%", params.stocking_sheer));
        }
    }
    if params.wet_fx.preset != crate::modules::library::application::glossy_skin::WetPreset::Off {
        summary_parts.push(format!("{:?}", params.wet_fx.preset));
    }
    if params.variant_mode {
        summary_parts.push("Variant".to_string());
    }
    let summary_label = summary_parts.join(" · ");
    let metadata_json = serde_json::to_string(&params).unwrap_or_else(|_| "{}".to_string());
    let result = tokio::task::spawn_blocking(move || {
        apply_glossy_skin(&target, game_type, &target_rel_paths, &params, &face_ctx)
    })
    .await??;

    if result.applied > 0 {
        if let Some(pool) = Manager::try_state::<sqlx::SqlitePool>(&app) {
            let _ = crate::modules::history::api::record_best_effort(
                pool.inner(),
                crate::modules::history::api::NewHistoryRecord::undoable(
                    game_id,
                    crate::modules::history::api::HistoryCategory::Tooling,
                    "glossy-skin",
                    format!(
                        "Applied Skin & Material Studio ({summary_label}) to {} texture(s)",
                        result.applied
                    ),
                )
                .with_delegated_rollback("glossy_skin_revert")
                .with_metadata(metadata_json)
                .with_step(crate::modules::history::api::NewHistoryStep::tool(
                    "texture",
                    None,
                    Some(mod_path),
                )),
            )
            .await;
        }
    }

    Ok(result)
}

fn load_target_and_diffuse(
    target: &Path,
    game_type: GameType,
    target_rel_path: &str,
) -> Result<
    (
        crate::modules::library::application::glossy_skin::detector::LightTargetEntry,
        image::RgbaImage,
        Option<image::RgbaImage>,
    ),
    AppError,
> {
    let plan = scan_targets_light(target, game_type);
    let entry = plan
        .entries
        .into_iter()
        .find(|e| e.rel_path == target_rel_path)
        .ok_or_else(|| AppError::NotFound(format!("Target not found: {target_rel_path}")))?;
    let target_rgba = load_dds_or_backup(target, &entry.rel_path)?;
    let diff_rgba = entry
        .paired_diffuse_rel_path
        .as_deref()
        .and_then(|drel| load_dds_or_backup(target, drel).ok());
    Ok((entry, target_rgba, diff_rgba))
}

#[specta::specta]
#[tauri::command]
pub async fn glossy_detect_material_clusters(
    config: State<'_, ConfigService>,
    game_id: String,
    mod_path: String,
    target_rel_path: String,
    k: Option<u8>,
    selected_ids: Option<Vec<u8>>,
) -> Result<MaterialSegmentResult, AppError> {
    let game_type = resolve_game_type(&config, &game_id)?;
    run_studio_read_blocking(&config, &game_id, &mod_path, move |target| {
        let (entry, target_rgba, diff_rgba) =
            load_target_and_diffuse(&target, game_type, &target_rel_path)?;
        let load_aux = |rel_opt: Option<String>| -> Option<image::RgbaImage> {
            rel_opt.and_then(|rel| load_dds_or_backup(&target, &rel).ok())
        };
        let nm_img = load_aux(resolve_paired_normal_map(&target, &entry.rel_path));
        let metal_img = load_aux(resolve_paired_metal_map(&target, &entry.rel_path));
        let trans_img = load_aux(resolve_paired_transparency_mask(&target, &entry.rel_path));
        let aux = MaterialAuxMaps {
            normal_map: nm_img.as_ref(),
            metal_map: metal_img.as_ref(),
            transparency_mask: trans_img.as_ref(),
        };
        let (labels, clusters, work_base) = cluster_materials_with_aux(
            game_type,
            entry.target_kind,
            &entry.rel_path.to_ascii_lowercase(),
            &target_rgba,
            diff_rgba.as_ref(),
            &aux,
            k.unwrap_or(4).clamp(3, 6) as usize,
        );
        let preview_data_url = encode_cluster_preview_with_highlight(
            &work_base,
            &labels,
            selected_ids.as_deref().unwrap_or(&[]),
        )
        .unwrap_or_default();
        Ok(MaterialSegmentResult {
            width: work_base.width(),
            height: work_base.height(),
            clusters,
            preview_data_url,
        })
    })
    .await
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn glossy_pick_uv_cluster(
    config: State<'_, ConfigService>,
    game_id: String,
    mod_path: String,
    target_rel_path: String,
    u: f32,
    v: f32,
    tolerance: Option<f32>,
) -> Result<UvPickResult, AppError> {
    let game_type = resolve_game_type(&config, &game_id)?;
    run_studio_read_blocking(&config, &game_id, &mod_path, move |target| {
        let (entry, target_rgba, diff_rgba) =
            load_target_and_diffuse(&target, game_type, &target_rel_path)?;
        let tol = tolerance.unwrap_or(0.14).clamp(0.03, 0.35);
        let (mask, coverage_pct, swatch_hex) = pick_uv_island_mask(
            &target_rgba,
            diff_rgba.as_ref(),
            entry.target_kind.is_diffuse_only(),
            u,
            v,
            tol,
        );
        let base_for_preview = diff_rgba.as_ref().unwrap_or(&target_rgba);
        let base_resized = if base_for_preview.dimensions() == target_rgba.dimensions() {
            base_for_preview.clone()
        } else {
            image::imageops::resize(
                base_for_preview,
                target_rgba.width(),
                target_rgba.height(),
                image::imageops::FilterType::Triangle,
            )
        };
        let preview_data_url = encode_mask_overlay_png(&base_resized, &mask).unwrap_or_default();
        Ok(UvPickResult {
            coverage_pct,
            swatch_hex,
            preview_data_url,
            seed_u: u.clamp(0.0, 1.0),
            seed_v: v.clamp(0.0, 1.0),
            tolerance: tol,
        })
    })
    .await
}

#[specta::specta]
#[tauri::command]
pub async fn glossy_extract_hair_palette(
    image_path: String,
) -> Result<ExtractedHairPalette, AppError> {
    tokio::task::spawn_blocking(move || {
        let validated = validate_reference_image_path(&image_path)?;
        extract_hair_palette_from_path(&validated)
    })
    .await?
}

#[specta::specta]
#[tauri::command]
pub async fn glossy_skin_revert(
    app: AppHandle,
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
    mod_path: String,
) -> Result<GlossyRevertResult, AppError> {
    let target = validate_path(&config, &game_id, &mod_path)?.into_path_buf();
    let _guard = op_lock
        .acquire_exempt(MutationExemption::PreviewFile)
        .await?;
    let _watcher_guard = Manager::try_state::<WatcherState>(&app)
        .map(|watcher| watcher.suppressor.suppress_paths([&target]));
    let result = tokio::task::spawn_blocking(move || revert_glossy_skin(&target)).await??;
    if result.restored > 0 {
        if let Some(pool) = Manager::try_state::<sqlx::SqlitePool>(&app) {
            let _ = crate::modules::history::api::record_best_effort(
                pool.inner(),
                crate::modules::history::api::NewHistoryRecord::info_only(
                    game_id,
                    crate::modules::history::api::HistoryCategory::Tooling,
                    "glossy-skin-revert",
                    format!(
                        "Restored original textures ({} file(s)) via Skin & Material Studio",
                        result.restored
                    ),
                )
                .with_step(crate::modules::history::api::NewHistoryStep::tool(
                    "texture",
                    Some(mod_path),
                    None,
                )),
            )
            .await;
        }
    }
    Ok(result)
}

#[specta::specta]
#[tauri::command]
pub async fn studio_variants_list(
    config: State<'_, ConfigService>,
    game_id: String,
    mod_path: String,
) -> Result<StudioVariantsManifest, AppError> {
    run_studio_read_blocking(&config, &game_id, &mod_path, |target| {
        Ok(list_variants(&target))
    })
    .await
}

#[specta::specta]
#[tauri::command]
pub async fn studio_variant_upsert(
    app: AppHandle,
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    mod_path: String,
    input: StudioVariantUpsertInput,
) -> Result<StudioVariantOpResult, AppError> {
    let game_type = resolve_game_type(&config, &game_id)?;
    let face_ctx = build_face_sync_context(&app, &config);
    let target = validate_path(&config, &game_id, &mod_path)?.into_path_buf();
    let resolved_preview = input.glossy_params.resolved(game_type);
    if !input.target_paths.is_empty()
        && resolved_preview.auto_sync_face
        && (resolved_preview.has_skin_tone_fx() || resolved_preview.has_diffuse_fx())
    {
        let prefetch_target = target.clone();
        let prefetch_ctx = face_ctx.clone();
        let _ = tokio::task::spawn_blocking(move || {
            prefetch_auto_face_hash(&prefetch_target, game_type, &prefetch_ctx);
        })
        .await;
    }
    let _guard = op_lock
        .acquire_exempt(MutationExemption::PreviewFile)
        .await?;
    let _watcher_guard = watcher.suppressor.suppress_paths([&target]);
    tokio::task::spawn_blocking(move || upsert_variant(&target, game_type, input, &face_ctx))
        .await?
}

#[specta::specta]
#[tauri::command]
pub async fn studio_variant_delete(
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    mod_path: String,
    variant_id: String,
) -> Result<StudioVariantOpResult, AppError> {
    run_studio_write_blocking(
        &config,
        &op_lock,
        &watcher,
        &game_id,
        &mod_path,
        move |target| delete_variant(&target, &variant_id),
    )
    .await
}

#[specta::specta]
#[tauri::command]
pub async fn studio_variant_set_hotkeys(
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    mod_path: String,
    cycle_key: String,
    cycle_back: String,
) -> Result<StudioVariantOpResult, AppError> {
    run_studio_write_blocking(
        &config,
        &op_lock,
        &watcher,
        &game_id,
        &mod_path,
        move |target| set_variant_hotkeys(&target, &cycle_key, &cycle_back),
    )
    .await
}

#[specta::specta]
#[tauri::command]
pub async fn inspect_mod_profile_cmd(
    config: State<'_, ConfigService>,
    game_id: String,
    mod_path: String,
) -> Result<crate::modules::library::application::mod_profile::ModProfile, AppError> {
    let game_type = resolve_game_type(&config, &game_id)?;
    run_studio_read_blocking(&config, &game_id, &mod_path, move |target| {
        crate::modules::library::application::mod_profile::profile_mod(&target, game_type)
            .map(|arc| (*arc).clone())
    })
    .await
}
