use super::*;

#[specta::specta]
#[tauri::command]
pub async fn set_mod_3d_base_assets_config(
    app: tauri::AppHandle,
    dir: Option<String>,
    auto_download: bool,
    state: State<'_, ConfigService>,
) -> Result<AppSettings, AppError> {
    let saved = tokio::task::block_in_place(|| {
        state.set_mod_3d_base_assets_config(dir.map(PathBuf::from), auto_download)
    })?;
    crate::modules::system::api::sync_asset_protocol_scope(&app);
    Ok(saved)
}

#[specta::specta]
#[tauri::command]
pub async fn save_custom_tools(
    tools: Vec<crate::modules::settings::application::config::CustomToolDefinition>,
    state: State<'_, ConfigService>,
) -> Result<AppSettings, AppError> {
    tokio::task::block_in_place(|| state.set_custom_tools(tools))
}
