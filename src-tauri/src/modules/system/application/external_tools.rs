//! Validated custom external tool invocation without shell interpolation.

use crate::modules::mutation::coordinator::{MutationCoordinator, MutationExemption};
use crate::modules::settings::api::config::{
    validate_custom_tool_tokens, validate_elevated_tool_executable, ConfigService,
    CustomToolDefinition, CustomToolScope,
};
use crate::platform::fs::file_utils::{
    is_reparse_or_symlink as is_symlink_or_reparse, is_unc_or_device_path,
};
use crate::platform::fs::guard::validate_path;
use crate::shared::errors::AppError;
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use tauri::{Emitter, Manager};

static TRACKED_KILL_ON_EXIT_PIDS: OnceLock<Mutex<HashMap<u32, Option<u64>>>> = OnceLock::new();

fn tracked_pids() -> &'static Mutex<HashMap<u32, Option<u64>>> {
    TRACKED_KILL_ON_EXIT_PIDS.get_or_init(|| Mutex::new(HashMap::new()))
}

#[cfg(windows)]
fn process_creation_time_100ns(pid: u32) -> Option<u64> {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }
        let mut creation = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut exit = creation;
        let mut kernel = creation;
        let mut user = creation;
        let ok = GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user);
        let _ = CloseHandle(handle);
        if ok == 0 {
            return None;
        }
        Some((u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime))
    }
}

#[cfg(not(windows))]
fn process_creation_time_100ns(_pid: u32) -> Option<u64> {
    None
}

fn track_kill_on_exit_pid(pid: u32) {
    let created = process_creation_time_100ns(pid);
    if let Ok(mut map) = tracked_pids().lock() {
        map.insert(pid, created);
    }
}

fn untrack_kill_on_exit_pid(pid: u32) {
    if let Ok(mut map) = tracked_pids().lock() {
        map.remove(&pid);
    }
}

/// Best-effort synchronous termination of tracked `kill_on_exit` tools during app shutdown.
pub fn terminate_tracked_tools() {
    let entries: Vec<(u32, Option<u64>)> = tracked_pids()
        .lock()
        .map(|mut map| map.drain().collect())
        .unwrap_or_default();
    for (pid, expected_created) in entries {
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::CloseHandle;
            use windows_sys::Win32::System::Threading::{
                OpenProcess, TerminateProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
            };
            // Skip if PID was reused after the tracked process exited.
            if let Some(expected) = expected_created {
                if process_creation_time_100ns(pid) != Some(expected) {
                    continue;
                }
            }
            unsafe {
                let handle = OpenProcess(
                    PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION,
                    0,
                    pid,
                );
                if !handle.is_null() {
                    let _ = TerminateProcess(handle, 1);
                    let _ = CloseHandle(handle);
                }
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (pid, expected_created);
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct CustomToolContext {
    pub mod_path: Option<PathBuf>,
    pub object_path: Option<PathBuf>,
    pub mods_root: Option<PathBuf>,
    pub game_instance_path: Option<PathBuf>,
    pub game_exe: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedToolInvocation {
    pub executable: PathBuf,
    pub args: Vec<String>,
    pub working_dir: Option<PathBuf>,
    pub run_as_admin: bool,
    pub auto_reconcile_after_exit: bool,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct CustomExternalToolLaunchResult {
    pub tool_id: String,
    pub tool_name: String,
    pub launched_elevated: bool,
    pub auto_reconcile_after_exit: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct CustomExternalToolExitedEvent {
    pub tool_id: String,
    pub tool_name: String,
    pub game_id: String,
    pub exit_code: Option<i32>,
    pub success: bool,
    pub error: Option<String>,
}

fn expand_template(template: &str, ctx: &CustomToolContext) -> Result<String, AppError> {
    validate_custom_tool_tokens(template)?;
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            return Err(AppError::Validation("Unclosed template token".to_string()));
        };
        let token = after[..end].trim();
        let value = match token {
            "ModPath" => ctx.mod_path.as_deref().ok_or_else(|| {
                AppError::Validation("Tool requires a selected mod target ({{ModPath}})".into())
            })?,
            "ObjectPath" => ctx.object_path.as_deref().ok_or_else(|| {
                AppError::Validation(
                    "Tool requires an object folder target ({{ObjectPath}})".into(),
                )
            })?,
            "ModsRoot" => ctx.mods_root.as_deref().ok_or_else(|| {
                AppError::Validation("Game Mods root path is unavailable ({{ModsRoot}})".into())
            })?,
            "GameInstancePath" => ctx.game_instance_path.as_deref().ok_or_else(|| {
                AppError::Validation(
                    "Game instance path is unavailable ({{GameInstancePath}})".into(),
                )
            })?,
            "GameExe" => ctx.game_exe.as_deref().ok_or_else(|| {
                AppError::Validation("Game executable path is unavailable ({{GameExe}})".into())
            })?,
            other => {
                return Err(AppError::Validation(format!(
                    "Unsupported placeholder token '{{{{{other}}}}}'"
                )));
            }
        };
        let raw = value.to_string_lossy();
        if raw.contains('\0') {
            return Err(AppError::Validation(
                "Resolved tool argument contains invalid NUL byte".to_string(),
            ));
        }
        out.push_str(&raw);
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    if out.contains('\0') {
        return Err(AppError::Validation(
            "Resolved tool argument contains invalid NUL byte".to_string(),
        ));
    }
    Ok(out)
}

/// Resolve each argument and working directory individually with zero shell interpolation.
pub fn resolve_tool_invocation(
    tool: &CustomToolDefinition,
    ctx: &CustomToolContext,
) -> Result<ResolvedToolInvocation, AppError> {
    if !tool.executable.is_absolute() || is_unc_or_device_path(&tool.executable) {
        return Err(AppError::Validation(format!(
            "External tool executable must be a local absolute path: {}",
            tool.executable.display()
        )));
    }
    let exe_meta = std::fs::symlink_metadata(&tool.executable).map_err(|_| {
        AppError::NotFound(format!(
            "External tool executable not found: {}",
            tool.executable.display()
        ))
    })?;
    if is_symlink_or_reparse(&exe_meta) || !exe_meta.is_file() {
        return Err(AppError::Validation(format!(
            "External tool executable must be a regular, non-symlink file: {}",
            tool.executable.display()
        )));
    }
    if tool.run_as_admin {
        validate_elevated_tool_executable(&tool.executable)?;
    }
    match tool.scope {
        CustomToolScope::Mod if ctx.mod_path.is_none() => {
            return Err(AppError::Validation(
                "This custom tool requires a mod target folder".to_string(),
            ));
        }
        CustomToolScope::Object if ctx.object_path.is_none() => {
            return Err(AppError::Validation(
                "This custom tool requires an object target folder".to_string(),
            ));
        }
        _ => {}
    }

    let mut args = Vec::with_capacity(tool.args.len());
    for raw_arg in &tool.args {
        args.push(expand_template(raw_arg, ctx)?);
    }

    let working_dir = match tool.working_dir_template.as_deref() {
        Some(raw_dir) if !raw_dir.trim().is_empty() => {
            let expanded = expand_template(raw_dir, ctx)?;
            let dir = PathBuf::from(expanded);
            if is_unc_or_device_path(&dir) {
                return Err(AppError::Validation(format!(
                    "Custom tool working directory cannot be a UNC or device path: {}",
                    dir.display()
                )));
            }
            let dir_meta = std::fs::symlink_metadata(&dir).map_err(|_| {
                AppError::Validation(format!(
                    "Custom tool working directory does not exist: {}",
                    dir.display()
                ))
            })?;
            if is_symlink_or_reparse(&dir_meta) || !dir_meta.is_dir() {
                return Err(AppError::Validation(format!(
                    "Custom tool working directory must be a regular, non-symlink directory: {}",
                    dir.display()
                )));
            }
            Some(dir)
        }
        _ => tool.executable.parent().map(Path::to_path_buf),
    };

    Ok(ResolvedToolInvocation {
        executable: tool.executable.clone(),
        args,
        working_dir,
        run_as_admin: tool.run_as_admin,
        auto_reconcile_after_exit: tool.auto_reconcile_after_exit,
    })
}

pub async fn run_custom_external_tool_service(
    app: &tauri::AppHandle,
    config: &ConfigService,
    op_lock: &MutationCoordinator,
    game_id: &str,
    tool_id: &str,
    target_path: Option<&str>,
) -> Result<CustomExternalToolLaunchResult, AppError> {
    let settings = config.get_settings();
    let tool = settings
        .external_tools
        .custom_tools
        .iter()
        .find(|t| t.id == tool_id)
        .cloned()
        .ok_or_else(|| AppError::NotFound(format!("Custom external tool '{tool_id}' not found")))?;

    let game = settings
        .games
        .iter()
        .find(|g| g.id == game_id)
        .cloned()
        .ok_or_else(|| AppError::NotFound(format!("Game '{game_id}' not found")))?;

    let validated_target = match target_path.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => Some(validate_path(config, game_id, raw)?.as_ref().to_path_buf()),
        None => None,
    };

    let (mod_path, object_path) = match tool.scope {
        CustomToolScope::Mod => (
            validated_target.clone(),
            validated_target
                .as_deref()
                .and_then(Path::parent)
                .map(Path::to_path_buf),
        ),
        CustomToolScope::Object => (None, validated_target.clone()),
        CustomToolScope::Global => (validated_target.clone(), None),
    };

    let ctx = CustomToolContext {
        mod_path,
        object_path,
        mods_root: Some(game.mod_path.clone()),
        game_instance_path: (!game.instance_path.as_os_str().is_empty())
            .then_some(game.instance_path.clone()),
        game_exe: game.game_exe.clone(),
    };

    let resolved = resolve_tool_invocation(&tool, &ctx)?;
    let _launch_guard = op_lock
        .acquire_exempt(MutationExemption::ExternalToolLaunch)
        .await?;

    if resolved.run_as_admin {
        let working_dir = resolved.working_dir.as_deref().unwrap_or(&game.mod_path);
        crate::platform::process::launch_elevated_with_args(
            &resolved.executable,
            working_dir,
            &resolved.args,
        )?;
        return Ok(CustomExternalToolLaunchResult {
            tool_id: tool.id,
            tool_name: tool.name,
            launched_elevated: true,
            auto_reconcile_after_exit: resolved.auto_reconcile_after_exit,
        });
    }

    let mut command = tokio::process::Command::new(&resolved.executable);
    command.args(&resolved.args);
    if let Some(dir) = &resolved.working_dir {
        command.current_dir(dir);
    }
    let mut child = command.spawn().map_err(|error| {
        AppError::Io(format!(
            "Failed to start custom tool '{}': {error}",
            tool.name
        ))
    })?;
    let tracked_pid = if tool.kill_on_exit {
        child.id().inspect(|pid| track_kill_on_exit_pid(*pid))
    } else {
        None
    };

    let app_handle = app.clone();
    let event_tool_id = tool.id.clone();
    let event_tool_name = tool.name.clone();
    let event_game_id = game_id.to_string();
    let reconcile_paths: Vec<String> = validated_target
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    let auto_reconcile = resolved.auto_reconcile_after_exit;
    tokio::spawn(async move {
        let wait_result = child.wait().await;
        if let Some(pid) = tracked_pid {
            untrack_kill_on_exit_pid(pid);
        }
        let (exit_code, success, error) = match wait_result {
            Ok(status) => (status.code(), status.success(), None),
            Err(err) => (None, false, Some(err.to_string())),
        };
        let _ = app_handle.emit(
            "external-tool:exited",
            CustomExternalToolExitedEvent {
                tool_id: event_tool_id,
                tool_name: event_tool_name,
                game_id: event_game_id.clone(),
                exit_code,
                success,
                error,
            },
        );
        if auto_reconcile {
            if let Some(pool) = app_handle.try_state::<sqlx::SqlitePool>() {
                let _ = crate::modules::reconciliation::api::disk_reconcile::emit::run_internal_disk_reconcile(
                    &app_handle,
                    pool.inner(),
                    &event_game_id,
                    reconcile_paths,
                )
                .await;
            }
        }
    });

    Ok(CustomExternalToolLaunchResult {
        tool_id: tool.id,
        tool_name: tool.name,
        launched_elevated: false,
        auto_reconcile_after_exit: resolved.auto_reconcile_after_exit,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    fn sample_tool(exe: PathBuf) -> CustomToolDefinition {
        CustomToolDefinition {
            id: "tool-orfix".to_string(),
            name: "ORFix".to_string(),
            executable: exe,
            args: vec!["--mod".to_string(), "{{ModPath}}".to_string()],
            working_dir_template: Some("{{ModsRoot}}".to_string()),
            scope: CustomToolScope::Mod,
            run_as_admin: false,
            auto_reconcile_after_exit: true,
            kill_on_exit: false,
        }
    }

    #[test]
    fn resolves_spaced_windows_paths_into_single_arg_without_shell_splitting() {
        let dir = TempDir::new().unwrap();
        let exe = dir.path().join("tool.exe");
        let mods_root = dir.path().join("My Mods Root");
        let mod_path = mods_root.join("Raiden Shogun").join("Alt Skin");
        fs::write(&exe, b"exe").unwrap();
        fs::create_dir_all(&mod_path).unwrap();

        let tool = sample_tool(exe.clone());
        let resolved = resolve_tool_invocation(
            &tool,
            &CustomToolContext {
                mod_path: Some(mod_path.clone()),
                object_path: Some(mods_root.join("Raiden Shogun")),
                mods_root: Some(mods_root.clone()),
                game_instance_path: Some(dir.path().to_path_buf()),
                game_exe: None,
            },
        )
        .unwrap();

        assert_eq!(resolved.executable, exe);
        assert_eq!(
            resolved.args,
            vec!["--mod".to_string(), mod_path.to_string_lossy().into_owned()]
        );
        assert_eq!(resolved.working_dir.as_deref(), Some(mods_root.as_path()));
        assert!(resolved.auto_reconcile_after_exit);
    }

    #[test]
    fn rejects_missing_scope_target_and_invalid_tokens() {
        let dir = TempDir::new().unwrap();
        let exe = dir.path().join("tool.exe");
        fs::write(&exe, b"exe").unwrap();
        let tool = sample_tool(exe.clone());

        let err = resolve_tool_invocation(
            &tool,
            &CustomToolContext {
                mods_root: Some(dir.path().to_path_buf()),
                ..Default::default()
            },
        )
        .unwrap_err();
        assert!(err.to_string().contains("requires a mod target folder"));

        let mut bad_token_tool = sample_tool(exe);
        bad_token_tool.args = vec!["{{EvilShellToken}}".to_string()];
        let err = resolve_tool_invocation(
            &bad_token_tool,
            &CustomToolContext {
                mod_path: Some(dir.path().to_path_buf()),
                mods_root: Some(dir.path().to_path_buf()),
                ..Default::default()
            },
        )
        .unwrap_err();
        assert!(err.to_string().contains("Unsupported"));
    }
}
