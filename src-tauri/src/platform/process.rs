use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::shared::errors::AppError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ExternalCodeEditor {
    VsCode,
    NotepadPlusPlus,
    SublimeText,
    Zed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct DetectedCodeEditor {
    pub id: ExternalCodeEditor,
    pub label: String,
    pub executable: String,
}

#[cfg(target_os = "windows")]
fn wide_null(value: &std::ffi::OsStr) -> Result<Vec<u16>, AppError> {
    use std::os::windows::ffi::OsStrExt;

    let mut units = Vec::new();
    for unit in value.encode_wide() {
        if unit == 0 {
            return Err(AppError::Validation(
                "Windows process argument contains an interior NUL character".to_string(),
            ));
        }
        units.push(unit);
    }
    units.push(0);
    Ok(units)
}

#[cfg(target_os = "windows")]
fn shell_execute(
    verb: &str,
    path: &Path,
    parameters: Option<&str>,
    working_directory: Option<&Path>,
) -> Result<(), AppError> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let normalized_path = strip_windows_verbatim_prefix(path);
    let normalized_dir = working_directory.map(strip_windows_verbatim_prefix);
    let verb = wide_null(std::ffi::OsStr::new(verb))?;
    let path_wide = wide_null(normalized_path.as_os_str())?;
    let parameters_wide = parameters
        .map(|value| wide_null(std::ffi::OsStr::new(value)))
        .transpose()?;
    let working_directory_wide = normalized_dir
        .as_deref()
        .map(|directory| wide_null(directory.as_os_str()))
        .transpose()?;
    let parameters_ptr = parameters_wide
        .as_ref()
        .map_or(std::ptr::null(), |value| value.as_ptr());
    let working_directory_ptr = working_directory_wide
        .as_ref()
        .map_or(std::ptr::null(), |directory| directory.as_ptr());

    // ShellExecuteW receives separately encoded values, so no user-controlled path is parsed by a shell.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            path_wide.as_ptr(),
            parameters_ptr,
            working_directory_ptr,
            SW_SHOWNORMAL,
        )
    } as isize;

    if result > 32 {
        return Ok(());
    }

    let is_runas = verb.starts_with(&['r' as u16, 'u' as u16, 'n' as u16]);
    let reason = describe_shell_execute_error(result, is_runas);
    Err(AppError::Io(format!(
        "Failed to open '{}': {reason}",
        path.display()
    )))
}

#[cfg(any(target_os = "windows", test))]
fn describe_shell_execute_error(result: isize, is_runas: bool) -> String {
    match result {
        0 | 8 => "Out of memory or system resources".to_string(),
        2 => "File not found".to_string(),
        3 => "Path not found".to_string(),
        5 if is_runas => "Elevation was cancelled or denied".to_string(),
        5 => "Access denied".to_string(),
        11 => "Invalid or non-Win32 executable".to_string(),
        26 => "Sharing violation (file is in use)".to_string(),
        27 | 31 => "No application is associated with this file type".to_string(),
        32 => "File association is incomplete or missing".to_string(),
        _ => format!("ShellExecuteW returned error code {result}"),
    }
}

fn quote_windows_arguments<T: AsRef<str>>(arguments: &[T]) -> String {
    arguments
        .iter()
        .map(|argument| quote_windows_argument(argument.as_ref()))
        .collect::<Vec<_>>()
        .join(" ")
}

fn quote_windows_argument(argument: &str) -> String {
    if !argument.is_empty() && !argument.contains([' ', '\t', '"', '\r', '\n', '\x0b', '\x0c']) {
        return argument.to_string();
    }

    let mut quoted = String::from('"');
    let mut backslashes = 0;

    for character in argument.chars() {
        match character {
            '\\' => backslashes += 1,
            '"' => {
                quoted.push_str(&"\\".repeat(backslashes * 2 + 1));
                quoted.push('"');
                backslashes = 0;
            }
            _ => {
                quoted.push_str(&"\\".repeat(backslashes));
                quoted.push(character);
                backslashes = 0;
            }
        }
    }

    quoted.push_str(&"\\".repeat(backslashes * 2));
    quoted.push('"');
    quoted
}

#[cfg(target_os = "windows")]
struct ComInitGuard {
    should_uninit: bool,
}

#[cfg(target_os = "windows")]
impl Drop for ComInitGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe {
                windows::Win32::System::Com::CoUninitialize();
            }
        }
    }
}

#[cfg(target_os = "windows")]
enum ExplorerLaunchError {
    Unavailable(AppError),
    ExecutionFailed(AppError),
}

#[cfg(target_os = "windows")]
fn ensure_no_interior_nul(value: &str) -> Result<(), AppError> {
    if value.contains('\0') {
        return Err(AppError::Validation(
            "Windows process argument contains an interior NUL character".to_string(),
        ));
    }
    Ok(())
}

/// Launches an executable through the running Windows Desktop Shell (`explorer.exe`)
/// via `IShellWindows` -> `IShellFolderViewDual` -> `IShellDispatch2::ShellExecute`.
///
/// This ensures the spawned process has `explorer.exe` as its parent process rather
/// than `EMMM2.exe`, and inherits neither EMMM2's handles nor its job object.
#[cfg(target_os = "windows")]
fn launch_detached_via_explorer(
    verb: &str,
    path: &Path,
    parameters: Option<&str>,
    working_directory: Option<&Path>,
) -> Result<(), ExplorerLaunchError> {
    use windows::core::{Interface, BSTR};
    use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, IDispatch, IServiceProvider, CLSCTX_LOCAL_SERVER,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Shell::{
        IShellBrowser, IShellDispatch2, IShellFolderViewDual, IShellWindows, SID_STopLevelBrowser,
        ShellWindows, CSIDL_DESKTOP, SVGIO_BACKGROUND, SWC_DESKTOP, SWFO_NEEDDISPATCH,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let normalized_path = strip_windows_verbatim_prefix(path);
    let normalized_dir = working_directory.map(strip_windows_verbatim_prefix);
    let path_str = normalized_path.to_string_lossy();
    let dir_str = normalized_dir
        .as_deref()
        .map(|directory| directory.to_string_lossy().into_owned())
        .unwrap_or_default();
    let params_str = parameters
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or_default();

    ensure_no_interior_nul(verb).map_err(ExplorerLaunchError::ExecutionFailed)?;
    ensure_no_interior_nul(&path_str).map_err(ExplorerLaunchError::ExecutionFailed)?;
    ensure_no_interior_nul(params_str).map_err(ExplorerLaunchError::ExecutionFailed)?;
    ensure_no_interior_nul(&dir_str).map_err(ExplorerLaunchError::ExecutionFailed)?;

    unsafe {
        let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let _com_guard = if hr.is_ok() {
            ComInitGuard {
                should_uninit: true,
            }
        } else if hr == RPC_E_CHANGED_MODE {
            ComInitGuard {
                should_uninit: false,
            }
        } else {
            return Err(ExplorerLaunchError::Unavailable(AppError::Io(format!(
                "COM initialization failed: {hr:?}"
            ))));
        };

        let shell_windows: IShellWindows =
            CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER).map_err(|err| {
                ExplorerLaunchError::Unavailable(AppError::Io(format!(
                    "Failed to acquire IShellWindows: {err}"
                )))
            })?;

        let mut hwnd = 0i32;
        let desktop_loc = VARIANT::from(CSIDL_DESKTOP as i32);
        let empty = VARIANT::default();
        let desktop_disp: IDispatch = shell_windows
            .FindWindowSW(
                &desktop_loc,
                &empty,
                SWC_DESKTOP,
                &mut hwnd,
                SWFO_NEEDDISPATCH,
            )
            .map_err(|err| {
                ExplorerLaunchError::Unavailable(AppError::Io(format!(
                    "Failed to locate desktop shell window: {err}"
                )))
            })?;

        let service_provider: IServiceProvider = desktop_disp.cast().map_err(|err| {
            ExplorerLaunchError::Unavailable(AppError::Io(format!(
                "Desktop IServiceProvider cast failed: {err}"
            )))
        })?;
        let shell_browser: IShellBrowser = service_provider
            .QueryService(&SID_STopLevelBrowser)
            .map_err(|err| {
                ExplorerLaunchError::Unavailable(AppError::Io(format!(
                    "QueryService IShellBrowser failed: {err}"
                )))
            })?;
        let shell_view = shell_browser.QueryActiveShellView().map_err(|err| {
            ExplorerLaunchError::Unavailable(AppError::Io(format!(
                "QueryActiveShellView failed: {err}"
            )))
        })?;
        let view_disp: IDispatch = shell_view.GetItemObject(SVGIO_BACKGROUND).map_err(|err| {
            ExplorerLaunchError::Unavailable(AppError::Io(format!(
                "GetItemObject background failed: {err}"
            )))
        })?;
        let folder_view: IShellFolderViewDual = view_disp.cast().map_err(|err| {
            ExplorerLaunchError::Unavailable(AppError::Io(format!(
                "IShellFolderViewDual cast failed: {err}"
            )))
        })?;
        let app_disp: IDispatch = folder_view.Application().map_err(|err| {
            ExplorerLaunchError::Unavailable(AppError::Io(format!(
                "IShellFolderViewDual::Application failed: {err}"
            )))
        })?;
        let shell_dispatch: IShellDispatch2 = app_disp.cast().map_err(|err| {
            ExplorerLaunchError::Unavailable(AppError::Io(format!(
                "IShellDispatch2 cast failed: {err}"
            )))
        })?;

        let file_bstr = BSTR::from(path_str.as_ref());
        let args_var = VARIANT::from(BSTR::from(params_str));
        let dir_var = VARIANT::from(BSTR::from(dir_str.as_str()));
        let verb_var = VARIANT::from(BSTR::from(verb));
        let show_var = VARIANT::from(SW_SHOWNORMAL.0);

        shell_dispatch
            .ShellExecute(&file_bstr, &args_var, &dir_var, &verb_var, &show_var)
            .map_err(|err| {
                ExplorerLaunchError::ExecutionFailed(AppError::Io(format!(
                    "Explorer ShellExecute failed for '{}': {err}",
                    path.display()
                )))
            })?;
    }

    Ok(())
}

pub fn launch_detached(
    executable: &Path,
    working_directory: &Path,
    raw_arguments: Option<&str>,
    elevate: bool,
) -> Result<(), AppError> {
    #[cfg(target_os = "windows")]
    {
        let verb = if elevate { "runas" } else { "open" };
        let params = raw_arguments
            .map(str::trim)
            .filter(|value| !value.is_empty());
        match launch_detached_via_explorer(verb, executable, params, Some(working_directory)) {
            Ok(()) => Ok(()),
            Err(ExplorerLaunchError::Unavailable(explorer_err)) => {
                log::debug!(
                    "Explorer detached launch unavailable for '{}', falling back to ShellExecuteW: {}",
                    executable.display(),
                    explorer_err
                );
                shell_execute(verb, executable, params, Some(working_directory))
            }
            Err(ExplorerLaunchError::ExecutionFailed(err)) => Err(err),
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (executable, working_directory, raw_arguments, elevate);
        Err(AppError::Io(
            "Detached shell launch is only supported on Windows".to_string(),
        ))
    }
}

pub fn launch_detached_with_args(
    executable: &Path,
    working_directory: &Path,
    arguments: &[String],
    elevate: bool,
) -> Result<(), AppError> {
    let parameters = quote_windows_arguments(arguments);
    launch_detached(executable, working_directory, Some(&parameters), elevate)
}

pub fn launch_elevated(executable: &Path, working_directory: &Path) -> Result<(), AppError> {
    #[cfg(target_os = "windows")]
    {
        shell_execute("runas", executable, None, Some(working_directory))
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (executable, working_directory);
        Err(AppError::Io(
            "Elevated launch is only supported on Windows".to_string(),
        ))
    }
}

pub fn launch_elevated_with_args(
    executable: &Path,
    working_directory: &Path,
    arguments: &[String],
) -> Result<(), AppError> {
    let parameters = quote_windows_arguments(arguments);
    launch_elevated_with_raw_args(executable, working_directory, Some(&parameters))
}

pub fn launch_elevated_with_raw_args(
    executable: &Path,
    working_directory: &Path,
    raw_arguments: Option<&str>,
) -> Result<(), AppError> {
    #[cfg(target_os = "windows")]
    {
        let params = raw_arguments
            .map(str::trim)
            .filter(|value| !value.is_empty());
        shell_execute("runas", executable, params, Some(working_directory))
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (executable, working_directory, raw_arguments);
        Err(AppError::Io(
            "Elevated launch is only supported on Windows".to_string(),
        ))
    }
}

pub fn open_path(path: &Path) -> Result<(), AppError> {
    #[cfg(target_os = "windows")]
    {
        shell_execute("open", path, None, path.parent())
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = path;
        Err(AppError::Io(
            "Opening files in their default application is only supported on Windows".to_string(),
        ))
    }
}

pub(crate) fn strip_windows_verbatim_prefix(path: &Path) -> std::path::PathBuf {
    let raw = path.to_string_lossy();
    if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        return std::path::PathBuf::from(format!(r"\\{unc}"));
    }
    if let Some(local) = raw.strip_prefix(r"\\?\") {
        return std::path::PathBuf::from(local);
    }
    path.to_path_buf()
}

#[cfg(target_os = "windows")]
fn windows_explorer_executable() -> std::path::PathBuf {
    std::env::var_os("SystemRoot")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"))
        .join("explorer.exe")
}

#[cfg(target_os = "windows")]
fn build_explorer_select_arg(path: &Path) -> std::ffi::OsString {
    let normalized = strip_windows_verbatim_prefix(path);
    let mut select_arg = std::ffi::OsString::from("/select,");
    select_arg.push(normalized.as_os_str());
    select_arg
}

pub fn reveal_in_file_manager(path: &Path) -> Result<(), AppError> {
    #[cfg(target_os = "windows")]
    {
        let normalized = strip_windows_verbatim_prefix(path);
        let mut command = std::process::Command::new(windows_explorer_executable());
        if normalized.is_file() {
            command.arg(build_explorer_select_arg(path));
        } else {
            command.arg(&normalized);
        }
        command.spawn().map(|_| ()).map_err(|error| {
            AppError::Io(format!("Failed to reveal '{}': {error}", path.display()))
        })
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = path;
        Err(AppError::Io(
            "Revealing files is only supported on Windows".to_string(),
        ))
    }
}

pub fn select_in_file_manager(path: &Path) -> Result<String, AppError> {
    #[cfg(target_os = "windows")]
    {
        let normalized = strip_windows_verbatim_prefix(path);
        std::process::Command::new(windows_explorer_executable())
            .arg(build_explorer_select_arg(path))
            .spawn()
            .map_err(|error| AppError::Io(format!("Failed to open explorer: {error}")))?;
        Ok(normalized.to_string_lossy().into_owned())
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = path;
        Err(AppError::Io(
            "Reveal in explorer only supported on Windows".to_string(),
        ))
    }
}

fn find_in_system_path(executable_names: &[&str]) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        for name in executable_names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn first_existing_executable(candidates: &[Option<PathBuf>]) -> Option<PathBuf> {
    candidates
        .iter()
        .flatten()
        .find(|path| path.is_file())
        .cloned()
}

pub fn detect_external_code_editors() -> Vec<DetectedCodeEditor> {
    let program_files = std::env::var_os("ProgramFiles").map(PathBuf::from);
    let program_files_x86 = std::env::var_os("ProgramFiles(x86)").map(PathBuf::from);
    let local_app_data = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);

    let mut detected = Vec::new();

    if let Some(exe) = first_existing_executable(&[
        local_app_data
            .as_ref()
            .map(|dir| dir.join(r"Programs\Microsoft VS Code\Code.exe")),
        program_files
            .as_ref()
            .map(|dir| dir.join(r"Microsoft VS Code\Code.exe")),
        find_in_system_path(&["Code.exe", "code.cmd", "code"]),
    ]) {
        detected.push(DetectedCodeEditor {
            id: ExternalCodeEditor::VsCode,
            label: "VS Code".to_string(),
            executable: exe.to_string_lossy().into_owned(),
        });
    }

    if let Some(exe) = first_existing_executable(&[
        program_files
            .as_ref()
            .map(|dir| dir.join(r"Notepad++\notepad++.exe")),
        program_files_x86
            .as_ref()
            .map(|dir| dir.join(r"Notepad++\notepad++.exe")),
        find_in_system_path(&["notepad++.exe"]),
    ]) {
        detected.push(DetectedCodeEditor {
            id: ExternalCodeEditor::NotepadPlusPlus,
            label: "Notepad++".to_string(),
            executable: exe.to_string_lossy().into_owned(),
        });
    }

    if let Some(exe) = first_existing_executable(&[
        program_files
            .as_ref()
            .map(|dir| dir.join(r"Sublime Text\sublime_text.exe")),
        program_files_x86
            .as_ref()
            .map(|dir| dir.join(r"Sublime Text\sublime_text.exe")),
        find_in_system_path(&["sublime_text.exe", "subl.exe", "subl"]),
    ]) {
        detected.push(DetectedCodeEditor {
            id: ExternalCodeEditor::SublimeText,
            label: "Sublime Text".to_string(),
            executable: exe.to_string_lossy().into_owned(),
        });
    }

    if let Some(exe) = first_existing_executable(&[
        local_app_data
            .as_ref()
            .map(|dir| dir.join(r"Programs\Zed\Zed.exe")),
        find_in_system_path(&["Zed.exe", "zed.exe", "zed"]),
    ]) {
        detected.push(DetectedCodeEditor {
            id: ExternalCodeEditor::Zed,
            label: "Zed".to_string(),
            executable: exe.to_string_lossy().into_owned(),
        });
    }

    detected
}

pub(crate) fn build_code_editor_command(
    executable: &Path,
    editor: ExternalCodeEditor,
    target_dir: &Path,
) -> std::process::Command {
    let normalized_exe = strip_windows_verbatim_prefix(executable);
    let normalized_dir = strip_windows_verbatim_prefix(target_dir);
    let mut command = std::process::Command::new(normalized_exe);
    // Avoid launching Electron-based editors in Node mode when spawned from Electron/Tauri shells.
    command.env_remove("ELECTRON_RUN_AS_NODE");
    match editor {
        ExternalCodeEditor::NotepadPlusPlus => {
            command
                .arg("-multiInst")
                .arg("-nosession")
                .arg("-openFoldersAsWorkspace")
                .arg(&normalized_dir);
        }
        ExternalCodeEditor::VsCode | ExternalCodeEditor::SublimeText | ExternalCodeEditor::Zed => {
            command.arg(&normalized_dir);
        }
    }
    command
}

pub fn launch_code_editor(
    executable: &Path,
    editor: ExternalCodeEditor,
    target_dir: &Path,
) -> Result<(), AppError> {
    if !executable.is_file() {
        return Err(AppError::NotFound(format!(
            "Code editor executable not found: {}",
            executable.display()
        )));
    }
    if !target_dir.is_dir() {
        return Err(AppError::NotFound(format!(
            "Target directory not found: {}",
            target_dir.display()
        )));
    }
    build_code_editor_command(executable, editor, target_dir)
        .spawn()
        .map(|_| ())
        .map_err(|error| AppError::Io(format!("Failed to launch code editor: {error}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_windows_verbatim_prefix_normalizes_drive_and_unc_paths() {
        assert_eq!(
            strip_windows_verbatim_prefix(Path::new(r"\\?\E:\Mods\Char")),
            Path::new(r"E:\Mods\Char")
        );
        assert_eq!(
            strip_windows_verbatim_prefix(Path::new(r"\\?\UNC\server\share\Mods")),
            Path::new(r"\\server\share\Mods")
        );
    }

    #[test]
    fn quote_windows_argument_quotes_control_whitespace() {
        assert_eq!(quote_windows_argument("plain"), "plain");
        assert_eq!(quote_windows_argument("a\nb"), "\"a\nb\"");
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn wide_null_rejects_interior_nul() {
        assert!(wide_null(std::ffi::OsStr::new("bad\0arg")).is_err());
        assert!(wide_null(std::ffi::OsStr::new("good")).is_ok());
    }

    #[test]
    fn quote_windows_arguments_preserves_xxmi_launch_arguments() {
        let args = ["--nogui", "--xxmi", "GIMI"];

        assert_eq!(super::quote_windows_arguments(&args), "--nogui --xxmi GIMI");
    }

    #[test]
    fn quote_windows_arguments_escapes_spaces_quotes_and_trailing_backslashes() {
        let args = [
            r#"--profile=My Profile"#,
            r#"say\"hello\""#,
            r#"C:\XXMI Folder\\"#,
        ];

        assert_eq!(
            super::quote_windows_arguments(&args),
            r#""--profile=My Profile" "say\\\"hello\\\"" "C:\XXMI Folder\\\\""#
        );
    }

    #[test]
    fn code_editor_command_strips_electron_run_as_node_and_sets_expected_args() {
        let cmd = super::build_code_editor_command(
            Path::new(r"C:\Tools\Code.exe"),
            super::ExternalCodeEditor::VsCode,
            Path::new(r"\\?\E:\Mods\Raiden"),
        );
        let args: Vec<_> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args, vec![r"E:\Mods\Raiden"]);
        assert!(cmd
            .get_envs()
            .any(|(key, val)| key == "ELECTRON_RUN_AS_NODE" && val.is_none()));

        let npp = super::build_code_editor_command(
            Path::new(r"C:\Program Files\Notepad++\notepad++.exe"),
            super::ExternalCodeEditor::NotepadPlusPlus,
            Path::new(r"E:\Mods\Raiden"),
        );
        let npp_args: Vec<_> = npp
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            npp_args,
            vec![
                "-multiInst",
                "-nosession",
                "-openFoldersAsWorkspace",
                r"E:\Mods\Raiden"
            ]
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_explorer_helpers_resolve_system_root_and_strip_verbatim_select_arg() {
        let exe = super::windows_explorer_executable();
        assert!(exe.ends_with("explorer.exe"));
        assert!(exe.is_absolute());

        let select = super::build_explorer_select_arg(Path::new(r"\\?\E:\Mods\Raiden"));
        assert_eq!(select, r"/select,E:\Mods\Raiden");
    }
}
