use crate::modules::browser::api::{
    get_download_by_id, get_downloads_root_for_game, start_concurrent_download_with_provenance,
    BrowserDownloadDto, BrowserGameBananaProvenance, DiscoverDownloadMeta,
};
use crate::modules::discover::application::thumbnail::cache_thumbnail;
use crate::modules::discover::domain::{
    map_gb_category_to_stable, validate_gamebanana_download_url, DiscoverDownloadRequest,
};
use crate::shared::errors::AppError;
use sqlx::SqlitePool;
use tauri::AppHandle;

const ALLOWED_ARCHIVE_EXTENSIONS: &[&str] = &["zip", "7z", "rar", "tar", "gz"];

fn has_allowed_archive_extension(file_name: &str) -> bool {
    std::path::Path::new(file_name)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ALLOWED_ARCHIVE_EXTENSIONS
                .iter()
                .any(|allowed| ext.eq_ignore_ascii_case(allowed))
        })
}

pub async fn enqueue_discover_download(
    app: &AppHandle,
    db: &SqlitePool,
    request: DiscoverDownloadRequest,
) -> Result<BrowserDownloadDto, AppError> {
    if request.mod_id == 0 {
        return Err(AppError::Validation("Invalid mod ID".to_string()));
    }
    let mod_id = request.mod_id;
    let valid_download_url = validate_gamebanana_download_url(&request.download_url)?;

    if !has_allowed_archive_extension(&request.file_name) {
        return Err(AppError::Validation(format!(
            "Unsupported archive extension for '{}'. Open in Web Browser to download manually.",
            request.file_name
        )));
    }

    // Ensure the target game exists in DB before scheduling.
    let _ = crate::modules::games::api::sqlite::game::get_game_type(db, &request.game_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Game '{}'", request.game_id)))?;

    let local_thumbnail_path = match request.thumbnail_url.as_deref() {
        Some(url) => cache_thumbnail(app, mod_id, url).await,
        None => None,
    };

    let gb_category_name = request
        .category_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let mapped_category = gb_category_name
        .as_deref()
        .map(|cat| map_gb_category_to_stable(cat).to_string());

    let meta = DiscoverDownloadMeta {
        mod_name: Some(request.mod_name.clone()),
        author: request.author_name.clone(),
        gb_category_name,
        mapped_category,
        preferred_object_id: request
            .preferred_object_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned),
        thumbnail_url: request.thumbnail_url.clone(),
        local_thumbnail_path,
        gb_file_id: (request.file_id > 0).then_some(request.file_id),
        gb_file_md5: request
            .file_md5
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_lowercase()),
        gb_date_added: request.date_added.filter(|&ts| ts > 0),
        gb_date_modified: request.date_modified.filter(|&ts| ts > 0),
        gb_version: request
            .version
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned),
        replaces_mod_id: request
            .replaces_mod_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned),
        expected_file_size: request.expected_file_size.filter(|&sz| sz > 0),
    };
    let discover_meta_json = serde_json::to_string(&meta)
        .map_err(|err| AppError::Internal(format!("Failed to encode Discover metadata: {err}")))?;

    let provenance = BrowserGameBananaProvenance {
        origin_page_url: format!("https://gamebanana.com/mods/{mod_id}"),
        item_type: "Mod".to_string(),
        item_id: mod_id,
        discover_meta_json: Some(discover_meta_json),
    };

    let downloads_root = get_downloads_root_for_game(app, db, &request.game_id).await;
    let download_id = start_concurrent_download_with_provenance(
        app.clone(),
        db.clone(),
        valid_download_url,
        request.file_name,
        downloads_root,
        None,
        request.game_id,
        None,
        Some(provenance),
    )
    .await
    .map_err(AppError::Browser)?;

    let row = get_download_by_id(db, &download_id)
        .await
        .map_err(AppError::Browser)?
        .ok_or_else(|| AppError::Internal("Enqueued download row missing".to_string()))?;

    Ok(row)
}
