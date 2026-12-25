use crate::modules::mcp::adapters::bridge::server::{start_or_sync_bridge, McpBridgeState};
use crate::modules::mcp::application::registry;
use crate::modules::mcp::domain::{
    default_app_data_dir, detect_mcp_executable, McpSelfCheckResult, McpStatusDto,
    MCP_PROTOCOL_VERSION,
};
use crate::modules::settings::api::config::{ConfigService, McpSettings};
use crate::shared::errors::AppError;
use tauri::{AppHandle, Manager, State};

fn build_status_dto(
    app: &AppHandle,
    config: &ConfigService,
    bridge: &McpBridgeState,
) -> McpStatusDto {
    let mcp = config.with_settings(|s| s.mcp.clone().clamped());
    let (bridge_running, bridge_endpoint) = bridge.status();
    let app_data_path = app
        .path()
        .app_data_dir()
        .unwrap_or_else(|_| default_app_data_dir());
    bridge.audit_log.set_persist_dir(app_data_path.clone());
    let (detected_executable_path, executable_exists) = detect_mcp_executable();

    McpStatusDto {
        enabled: mcp.enabled,
        allow_mutations: mcp.allow_mutations,
        allow_ini_mutations: mcp.allow_ini_mutations,
        startup_timeout_sec: mcp.startup_timeout_sec,
        tool_timeout_sec: mcp.tool_timeout_sec,
        custom_executable_path: mcp.custom_executable_path,
        custom_workspace_path: mcp.custom_workspace_path,
        detected_executable_path,
        executable_exists,
        detected_app_data_dir: app_data_path.to_string_lossy().to_string(),
        bridge_running,
        bridge_endpoint,
        exposed_tools: registry::tool_summaries(mcp.allow_mutations, mcp.allow_ini_mutations),
        recent_activity: bridge.audit_log.snapshot(),
    }
}

#[specta::specta]
#[tauri::command]
pub fn get_mcp_status(
    app: AppHandle,
    config: State<'_, ConfigService>,
    bridge: State<'_, McpBridgeState>,
) -> Result<McpStatusDto, AppError> {
    Ok(build_status_dto(&app, config.inner(), bridge.inner()))
}

#[specta::specta]
#[tauri::command]
pub fn update_mcp_config(
    app: AppHandle,
    config: State<'_, ConfigService>,
    bridge: State<'_, McpBridgeState>,
    next_config: McpSettings,
) -> Result<McpStatusDto, AppError> {
    let sanitized = next_config.clamped();
    let enabled = sanitized.enabled;
    config.update_settings(move |current| {
        current.mcp = sanitized;
        Ok(())
    })?;
    start_or_sync_bridge(&app, enabled);
    Ok(build_status_dto(&app, config.inner(), bridge.inner()))
}

#[specta::specta]
#[tauri::command]
pub fn run_mcp_self_check(
    config: State<'_, ConfigService>,
    bridge: State<'_, McpBridgeState>,
) -> Result<McpSelfCheckResult, AppError> {
    let (mcp, games_count) = config.with_settings(|s| (s.mcp.clone().clamped(), s.games.len()));
    let (bridge_running, _endpoint) = bridge.status();
    let visible = registry::visible_tools(mcp.allow_mutations, mcp.allow_ini_mutations);
    let ok = mcp.enabled && bridge_running;

    Ok(McpSelfCheckResult {
        ok,
        protocol_version: MCP_PROTOCOL_VERSION.to_string(),
        tool_count: visible.len() as u32,
        mutation_tools_enabled: mcp.enabled && (mcp.allow_mutations || mcp.allow_ini_mutations),
        games_detected: games_count as u32,
        bridge_connected: bridge_running,
        message: if ok {
            format!(
                "AI Assistant Bridge is active ({} tools, {} games detected).",
                visible.len(),
                games_count
            )
        } else if !mcp.enabled {
            "AI Assistant Bridge is currently turned off.".to_string()
        } else {
            "AI Assistant Bridge is enabled, but the local IPC pipe is not listening.".to_string()
        },
    })
}

#[specta::specta]
#[tauri::command]
pub fn clear_mcp_audit_log(
    app: AppHandle,
    config: State<'_, ConfigService>,
    bridge: State<'_, McpBridgeState>,
) -> Result<McpStatusDto, AppError> {
    bridge.audit_log.clear();
    Ok(build_status_dto(&app, config.inner(), bridge.inner()))
}
