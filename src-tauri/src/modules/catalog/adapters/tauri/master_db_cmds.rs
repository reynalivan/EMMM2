use crate::modules::games::api::game::schema_loader;
use crate::shared::errors::AppError;
use tauri::Manager;

#[cfg(test)]
#[path = "master_db_cmds/tests.rs"]
mod catalog_refresh_tests;

/// The bundled-resources directory, or a typed error.
///
/// Five commands re-derived this, and `search_master_db` did it twice in one
/// body so a cache hit still paid a second lookup.
fn resource_dir(app: &tauri::AppHandle) -> Result<std::path::PathBuf, AppError> {
    app.path()
        .resource_dir()
        .map_err(|error| AppError::Internal(format!("Failed to get resource dir: {error}")))
}

/// Get the game schema (categories + filters) for a specific game type.
/// Falls back to default [Character, Weapon, UI, Other] if schema.json is missing/corrupt.
///
/// Covers: NC-3.4-02 (Schema Load Failure → fallback)
#[tauri::command]
#[specta::specta]
pub async fn get_game_schema(
    app: tauri::AppHandle,
    game_type: i32,
) -> Result<schema_loader::GameSchema, AppError> {
    let resource_dir = resource_dir(&app)?;

    log::info!("get_game_schema: resource_dir = {}", resource_dir.display());

    let schema = schema_loader::load_schema(&resource_dir, game_type);
    Ok(schema)
}

/// Get a single object by ID (full details including metadata).
#[tauri::command]
#[specta::specta]
pub async fn get_object(
    pool: tauri::State<'_, sqlx::SqlitePool>,
    id: String,
) -> Result<Option<crate::modules::workspace::api::scanner::core::types::GameObject>, AppError> {
    let row =
        crate::modules::catalog::application::objects::query::get_object_by_id_service(&pool, &id)
            .await?;
    Ok(row)
}

/// Get the user-installed MasterDB catalog for a specific game type.
/// Returns DbEntry array directly, eliminating manual String parsing.
/// When hash_db is present in source, merges hashes into matching entries.
#[tauri::command]
#[specta::specta]
pub async fn get_master_db(
    app: tauri::AppHandle,
    update_state: tauri::State<
        '_,
        crate::modules::workspace::api::scanner::master_db::CatalogUpdateState,
    >,
    game_type: i32,
) -> Result<Vec<crate::modules::matching::api::deep_matcher::DbEntry>, AppError> {
    use tauri::Manager;
    let _read = update_state.0.read().await;
    let app_data_dir = app.path().app_data_dir()?;
    Ok(tokio::task::spawn_blocking(move || {
        crate::modules::workspace::api::scanner::master_db::load_master_db_entries(
            &app_data_dir,
            game_type,
        )
    })
    .await
    .map_err(|error| AppError::Internal(format!("MasterDB load worker failed: {error}")))??)
}

/// Report whether a user-installed, data-only catalog pack is available.
#[tauri::command]
#[specta::specta]
pub fn get_catalog_pack_status(
    app: tauri::AppHandle,
    update_state: tauri::State<
        '_,
        crate::modules::workspace::api::scanner::master_db::CatalogUpdateState,
    >,
) -> crate::modules::workspace::api::scanner::master_db::CatalogPackStatus {
    let Ok(_read) = update_state.0.try_read() else {
        return crate::modules::workspace::api::scanner::master_db::CatalogPackStatus {
            state: "loading".to_string(),
            pack_id: None,
            version: None,
            message: Some("Catalog update in progress".to_string()),
            entries: 0,
        };
    };
    crate::modules::workspace::api::scanner::master_db::asset_pack::status(&app)
}

/// Open the user-writable folder where a manually extracted catalog pack belongs.
#[tauri::command]
#[specta::specta]
pub fn open_catalog_pack_folder(app: tauri::AppHandle) -> Result<(), AppError> {
    use tauri::Manager;
    let root = app.path().app_data_dir()?.join("asset-pack");
    std::fs::create_dir_all(&root)?;
    crate::platform::process::reveal_in_file_manager(&root)
}

/// Validate the candidate pack before replacing cached catalog data.
#[tauri::command]
#[specta::specta]
pub async fn refresh_catalog_pack(
    app: tauri::AppHandle,
    pool: tauri::State<'_, sqlx::SqlitePool>,
) -> Result<crate::modules::workspace::api::scanner::master_db::CatalogPackRefreshResult, AppError>
{
    let update_state =
        app.state::<crate::modules::workspace::api::scanner::master_db::CatalogUpdateState>();
    let _operation = update_state.0.write().await;
    refresh_catalog_pack_service(&app, pool.inner()).await
}

/// Refresh catalog state from a manually managed pack.
/// Catalog-owned thumbnail references are cleared only for this explicit
/// refresh path; importing a reviewed pack never changes object metadata.
pub(crate) async fn refresh_catalog_pack_service(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
) -> Result<crate::modules::workspace::api::scanner::master_db::CatalogPackRefreshResult, AppError>
{
    let result = refresh_catalog_metadata(&app.path().app_data_dir()?, pool).await?;
    crate::modules::workspace::api::scanner::master_db::MasterDbCache::invalidate(app).await;
    Ok(result)
}

async fn refresh_catalog_metadata(
    app_data_dir: &std::path::Path,
    pool: &sqlx::SqlitePool,
) -> Result<crate::modules::workspace::api::scanner::master_db::CatalogPackRefreshResult, AppError>
{
    let app_data_dir = app_data_dir.to_path_buf();
    let review = tokio::task::spawn_blocking(move || {
        crate::modules::workspace::api::scanner::master_db::asset_pack::CatalogPack::load(
            &app_data_dir,
        )?
        .review()
    })
    .await
    .map_err(|error| AppError::Internal(format!("Catalog pack review worker failed: {error}")))??;
    crate::modules::catalog::adapters::sqlite::object::clear_catalog_thumbnail_references(pool)
        .await?;
    Ok(
        crate::modules::workspace::api::scanner::master_db::CatalogPackRefreshResult {
            state: "ready".to_string(),
            entries: review.entries,
        },
    )
}

/// Check the installed pack's declared public GitHub release channel. This is
/// read-only and uses no GitHub credentials from the user or the application.
#[tauri::command]
#[specta::specta]
pub async fn check_catalog_update(
    app: tauri::AppHandle,
    update_state: tauri::State<
        '_,
        crate::modules::workspace::api::scanner::master_db::CatalogUpdateState,
    >,
) -> Result<crate::modules::workspace::api::scanner::master_db::CatalogUpdateCheck, AppError> {
    use tauri::Manager;
    let _operation = update_state.0.write().await;
    let app_data_dir = app.path().app_data_dir()?;
    let update =
        crate::modules::workspace::api::scanner::master_db::catalog_update::check(&app_data_dir)
            .await?;
    Ok(update)
}

/// Download, verify, validate, and atomically activate the latest signed
/// catalog release. The active catalog is left untouched on every failure.
#[tauri::command]
#[specta::specta]
pub async fn install_catalog_update(
    app: tauri::AppHandle,
    pool: tauri::State<'_, sqlx::SqlitePool>,
    update_state: tauri::State<
        '_,
        crate::modules::workspace::api::scanner::master_db::CatalogUpdateState,
    >,
) -> Result<crate::modules::workspace::api::scanner::master_db::CatalogUpdateInstallResult, AppError>
{
    use tauri::Manager;
    let _operation = update_state.0.write().await;
    let app_data_dir = app.path().app_data_dir()?;
    let installed = crate::modules::workspace::api::scanner::master_db::catalog_update::install(
        &app_data_dir,
        pool.inner(),
    )
    .await?;
    crate::modules::workspace::api::scanner::master_db::MasterDbCache::invalidate(&app).await;
    Ok(installed)
}

/// Stage and inspect a public GitHub release asset. The returned token is the
/// reviewed archive identity; activation requires a separate confirmation.
#[tauri::command]
#[specta::specta]
pub async fn preview_catalog_github_import(
    app: tauri::AppHandle,
    import_state: tauri::State<
        '_,
        crate::modules::workspace::api::scanner::master_db::CatalogImportState,
    >,
    _update_state: tauri::State<
        '_,
        crate::modules::workspace::api::scanner::master_db::CatalogUpdateState,
    >,
    source_url: String,
) -> Result<crate::modules::workspace::api::scanner::master_db::CatalogImportPreview, AppError> {
    use tauri::Manager;
    let app_data_dir = app.path().app_data_dir()?;
    crate::modules::workspace::api::scanner::master_db::catalog_import::preview_github(
        import_state.inner(),
        &app_data_dir,
        &source_url,
    )
    .await
    .map_err(Into::into)
}

/// Show the native picker and stage a local catalog ZIP for the same review
/// and activation flow used by GitHub releases. Selecting a file never moves
/// or deletes it.
#[tauri::command]
#[specta::specta]
pub async fn preview_catalog_local_import(
    app: tauri::AppHandle,
    import_state: tauri::State<
        '_,
        crate::modules::workspace::api::scanner::master_db::CatalogImportState,
    >,
    _update_state: tauri::State<
        '_,
        crate::modules::workspace::api::scanner::master_db::CatalogUpdateState,
    >,
) -> Result<
    Option<crate::modules::workspace::api::scanner::master_db::CatalogImportPreview>,
    AppError,
> {
    use tauri_plugin_dialog::DialogExt;
    let app_for_dialog = app.clone();
    let selected = tokio::task::spawn_blocking(move || {
        app_for_dialog
            .dialog()
            .file()
            .add_filter("Catalog Pack", &["zip"])
            .blocking_pick_file()
    })
    .await
    .map_err(|error| AppError::Internal(format!("Catalog file picker task failed: {error}")))?;
    let Some(selected) = selected else {
        return Ok(None);
    };
    let path = selected.into_path().map_err(|_| {
        AppError::Validation("Selected catalog ZIP is not available as a local file".to_string())
    })?;
    use tauri::Manager;
    let app_data_dir = app.path().app_data_dir()?;
    crate::modules::workspace::api::scanner::master_db::catalog_import::preview_local_archive(
        import_state.inner(),
        &app_data_dir,
        &path,
    )
    .await
    .map(Some)
    .map_err(Into::into)
}

/// Atomically activate the exact reviewed catalog archive, no matter which
/// manual source produced its staging token.
#[tauri::command]
#[specta::specta]
pub async fn install_catalog_import(
    app: tauri::AppHandle,
    pool: tauri::State<'_, sqlx::SqlitePool>,
    import_state: tauri::State<
        '_,
        crate::modules::workspace::api::scanner::master_db::CatalogImportState,
    >,
    update_state: tauri::State<
        '_,
        crate::modules::workspace::api::scanner::master_db::CatalogUpdateState,
    >,
    staging_token: String,
) -> Result<crate::modules::workspace::api::scanner::master_db::CatalogPackRefreshResult, AppError>
{
    use tauri::Manager;
    let _operation = update_state.0.write().await;
    let app_data_dir = app.path().app_data_dir()?;
    let result = crate::modules::workspace::api::scanner::master_db::catalog_import::install(
        import_state.inner(),
        &app_data_dir,
        &staging_token,
        pool.inner(),
    )
    .await;
    // Also clear reads that may have observed a temporary swap before rollback.
    crate::modules::workspace::api::scanner::master_db::MasterDbCache::invalidate(&app).await;
    result.map_err(Into::into)
}

#[tauri::command]
#[specta::specta]
pub async fn discard_catalog_import(
    app: tauri::AppHandle,
    import_state: tauri::State<
        '_,
        crate::modules::workspace::api::scanner::master_db::CatalogImportState,
    >,
    update_state: tauri::State<
        '_,
        crate::modules::workspace::api::scanner::master_db::CatalogUpdateState,
    >,
    staging_token: String,
) -> Result<(), AppError> {
    let _operation = update_state.0.write().await;
    crate::modules::workspace::api::scanner::master_db::catalog_import::discard(
        import_state.inner(),
        &app.path().app_data_dir()?,
        &staging_token,
    )
    .await
    .map_err(Into::into)
}

/// Read the latest cached identity-suggestion state for one game. This command
/// never starts disk inspection; an explicit user action owns that lifecycle.
#[tauri::command]
#[specta::specta]
pub async fn get_object_identity_suggestion_status(
    app: tauri::AppHandle,
    pool: tauri::State<'_, sqlx::SqlitePool>,
    game_id: String,
) -> Result<
    crate::modules::catalog::application::objects::identity_suggestions::ObjectIdentitySuggestionStatus,
    AppError,
>{
    crate::modules::catalog::application::objects::identity_suggestions::status(
        &app,
        pool.inner(),
        &game_id,
    )
    .await
}

/// Page review candidates without sending the whole result set to Dashboard.
#[tauri::command]
#[specta::specta]
pub async fn list_object_identity_suggestions(
    app: tauri::AppHandle,
    pool: tauri::State<'_, sqlx::SqlitePool>,
    game_id: String,
    offset: u32,
    limit: u32,
) -> Result<
    crate::modules::catalog::application::objects::identity_suggestions::ObjectIdentitySuggestionPage,
    AppError,
>{
    crate::modules::catalog::application::objects::identity_suggestions::list(
        &app,
        pool.inner(),
        &game_id,
        offset,
        limit,
    )
    .await
}

/// Start a user-requested local catalog inspection for a game or object root.
#[tauri::command]
#[specta::specta]
pub async fn retry_object_identity_suggestions(
    app: tauri::AppHandle,
    game_id: String,
    changed_roots: Option<Vec<String>>,
) -> Result<(), AppError> {
    crate::modules::catalog::application::objects::identity_suggestions::schedule(
        app,
        game_id,
        changed_roots,
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn dismiss_object_identity_suggestion(
    app: tauri::AppHandle,
    pool: tauri::State<'_, sqlx::SqlitePool>,
    game_id: String,
    object_id: String,
) -> Result<(), AppError> {
    crate::modules::catalog::application::objects::identity_suggestions::dismiss(
        &app,
        pool.inner(),
        &game_id,
        &object_id,
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn reset_object_identity_suggestion_dismissals(
    pool: tauri::State<'_, sqlx::SqlitePool>,
    game_id: String,
) -> Result<(), AppError> {
    crate::modules::catalog::application::objects::identity_suggestions::reset_dismissals(
        pool.inner(),
        &game_id,
    )
    .await?;
    let _ = crate::modules::history::api::record_best_effort(
        pool.inner(),
        crate::modules::history::api::NewHistoryRecord::info_only(
            game_id,
            crate::modules::history::api::HistoryCategory::Classification,
            "identity-dismissals-reset",
            "Reset dismissed object identity suggestions",
        ),
    )
    .await;
    Ok(())
}

/// Pin or unpin an object in the database.
#[tauri::command]
#[specta::specta]
pub async fn pin_object(
    pool: tauri::State<'_, sqlx::SqlitePool>,
    id: String,
    pin: bool,
) -> Result<(), AppError> {
    crate::modules::catalog::application::objects::mutate::toggle_pin_object(pool.inner(), &id, pin)
        .await
}

/// Search Master DB from Rust to offload fuzzy matching from the JS thread.
/// Finds the top results matching `query`, optionally filtering by `object_type`.
#[tauri::command]
#[specta::specta]
pub async fn search_master_db(
    app: tauri::AppHandle,
    game_type: i32,
    query: String,
    object_type: Option<String>,
) -> Result<Vec<crate::modules::workspace::api::scanner::master_db::SearchResultEntry>, AppError> {
    let db =
        crate::modules::workspace::api::scanner::master_db::get_cached(&app, game_type).await?;

    Ok(
        crate::modules::workspace::api::scanner::master_db::search_master_db_service(
            &db,
            &query,
            object_type.as_deref(),
        ),
    )
}
