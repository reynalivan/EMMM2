use std::path::Path;

use crate::shared::errors::AppError;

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

    let reason = if result == 5 && verb.starts_with(&['r' as u16, 'u' as u16, 'n' as u16]) {
        "Elevation was cancelled or denied".to_string()
    } else {
        format!("ShellExecuteW returned error code {result}")
    };
    Err(AppError::Io(format!(
        "Failed to open '{}': {reason}",
        path.display()
    )))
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
    #[cfg(target_os = "windows")]
    {
        let parameters = quote_windows_arguments(arguments);
        shell_execute(
            "runas",
            executable,
            Some(&parameters),
            Some(working_directory),
        )
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (executable, working_directory, arguments);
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

pub fn reveal_in_file_manager(path: &Path) -> Result<(), AppError> {
    #[cfg(target_os = "windows")]
    {
        let explorer = std::env::var_os("SystemRoot")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"))
            .join("explorer.exe");
        let normalized = strip_windows_verbatim_prefix(path);
        let mut command = std::process::Command::new(explorer);
        if normalized.is_file() {
            let mut select_arg = std::ffi::OsString::from("/select,");
            select_arg.push(normalized.as_os_str());
            command.arg(select_arg);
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
}
