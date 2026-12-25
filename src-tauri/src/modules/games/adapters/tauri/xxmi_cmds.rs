use crate::modules::games::application::xxmi_installer::{
    default_xxmi_install_dir, install_portable_xxmi, XxmiInstallResultDto, XxmiInstallerState,
};
use crate::shared::errors::AppError;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct XxmiDefaultInstallDirDto {
    pub path: Option<String>,
}

#[tauri::command]
#[specta::specta]
pub fn get_default_xxmi_install_dir() -> XxmiDefaultInstallDirDto {
    XxmiDefaultInstallDirDto {
        path: default_xxmi_install_dir().map(|p| p.to_string_lossy().to_string()),
    }
}

#[tauri::command]
#[specta::specta]
pub async fn install_portable_xxmi_cmd(
    app: AppHandle,
    destination: Option<String>,
    state: State<'_, XxmiInstallerState>,
) -> Result<XxmiInstallResultDto, AppError> {
    let cancel_flag = state.reset();
    install_portable_xxmi(&app, destination.as_deref(), cancel_flag).await
}

#[tauri::command]
#[specta::specta]
pub fn cancel_xxmi_install(state: State<'_, XxmiInstallerState>) -> Result<(), AppError> {
    state.cancel();
    Ok(())
}
