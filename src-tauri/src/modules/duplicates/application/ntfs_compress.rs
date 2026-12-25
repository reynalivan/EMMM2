//! Transparent Windows NTFS compression wrapper (`compact.exe`) for active mod folders.
//!
//! Uses explicit argument arrays (zero shell invocation) and validates canonical confinement.
//! On non-Windows platforms returns a clean unsupported validation error.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::platform::fs::file_utils::is_reparse_or_symlink;
use crate::shared::errors::AppError;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum NtfsCompressionAlgo {
    #[default]
    Xpress8k,
    Lzx,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct NtfsCompressionResultDto {
    pub target_path: String,
    pub compressed: bool,
    pub output_summary: String,
}

pub(crate) fn clean_local_ntfs_path(path: &Path) -> Result<String, AppError> {
    use std::path::{Component, Prefix};
    let raw = path.to_string_lossy();
    let lower = raw.to_ascii_lowercase();
    if lower.starts_with(r"\\?\unc\") || lower.starts_with(r"\\.\") {
        return Err(AppError::Security(format!(
            "NTFS compression rejects UNC or device paths: {raw}"
        )));
    }
    for component in path.components() {
        if let Component::Prefix(prefix) = component {
            match prefix.kind() {
                Prefix::UNC(..) | Prefix::VerbatimUNC(..) | Prefix::DeviceNS(..) => {
                    return Err(AppError::Security(format!(
                        "NTFS compression rejects UNC or device paths: {raw}"
                    )));
                }
                Prefix::Disk(_) | Prefix::VerbatimDisk(_) | Prefix::Verbatim(_) => {}
            }
        }
    }
    let cleaned = if let Some(stripped) = raw.strip_prefix(r"\\?\") {
        let bytes = stripped.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            stripped.to_string()
        } else {
            return Err(AppError::Security(format!(
                "NTFS compression rejects non-disk verbatim path: {raw}"
            )));
        }
    } else if raw.starts_with(r"\\") {
        return Err(AppError::Security(format!(
            "NTFS compression rejects UNC path: {raw}"
        )));
    } else {
        raw.into_owned()
    };
    Ok(cleaned)
}

#[cfg(target_os = "windows")]
pub fn set_ntfs_compression(
    target: &Path,
    compress: bool,
    algo: NtfsCompressionAlgo,
) -> Result<NtfsCompressionResultDto, AppError> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    clean_local_ntfs_path(target)?;
    let link_meta = std::fs::symlink_metadata(target)
        .map_err(|e| AppError::NotFound(format!("Target unavailable: {e}")))?;
    if is_reparse_or_symlink(&link_meta) {
        return Err(AppError::Security(
            "NTFS compression target must not be a symlink or reparse point".to_string(),
        ));
    }
    let canonical = target
        .canonicalize()
        .map_err(|e| AppError::NotFound(format!("Target unavailable: {e}")))?;
    let canon_meta = std::fs::symlink_metadata(&canonical)
        .map_err(|e| AppError::NotFound(format!("Target unavailable: {e}")))?;
    if is_reparse_or_symlink(&canon_meta) {
        return Err(AppError::Security(
            "NTFS compression target must not be a symlink or reparse point".to_string(),
        ));
    }
    if !canonical.is_dir() {
        return Err(AppError::Validation(
            "NTFS compression target must be a mod directory".to_string(),
        ));
    }

    let clean_path = clean_local_ntfs_path(&canonical)?;
    let compact_exe = resolve_compact_executable()?;
    let mut cmd = Command::new(compact_exe);
    cmd.creation_flags(CREATE_NO_WINDOW);
    if compress {
        let exe_flag = match algo {
            NtfsCompressionAlgo::Xpress8k => "/EXE:XPRESS8K",
            NtfsCompressionAlgo::Lzx => "/EXE:LZX",
        };
        cmd.args(["/C", "/I", "/Q", exe_flag, &format!("/S:{clean_path}")]);
    } else {
        cmd.args(["/U", "/I", "/Q", &format!("/S:{clean_path}")]);
    }

    let output = cmd
        .output()
        .map_err(|err| AppError::Io(format!("Failed to invoke compact.exe: {err}")))?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if !output.status.success() {
        return Err(AppError::Validation(format!(
            "NTFS compression failed (volume may not be NTFS): {}",
            if stderr.is_empty() { stdout } else { stderr }
        )));
    }

    Ok(NtfsCompressionResultDto {
        target_path: clean_path,
        compressed: compress,
        output_summary: stdout.lines().last().unwrap_or("Done").to_string(),
    })
}

#[cfg(target_os = "windows")]
fn resolve_compact_executable() -> Result<std::path::PathBuf, AppError> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

    let mut buf = vec![0u16; 260];
    let mut len = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) };
    if len as usize >= buf.len() {
        buf.resize(len as usize, 0);
        len = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) };
    }
    if len > 0 && (len as usize) < buf.len() {
        let sys_dir = std::path::PathBuf::from(OsString::from_wide(&buf[..len as usize]));
        if sys_dir.is_absolute() {
            let cleaned = clean_local_ntfs_path(&sys_dir)?;
            return Ok(std::path::PathBuf::from(cleaned).join("compact.exe"));
        }
    }

    if let Some(root) = std::env::var_os("SystemRoot") {
        let root_path = std::path::PathBuf::from(root);
        if root_path.is_absolute() {
            let cleaned = clean_local_ntfs_path(&root_path)?;
            return Ok(std::path::PathBuf::from(cleaned)
                .join("System32")
                .join("compact.exe"));
        }
    }
    Err(AppError::Io(
        "Unable to resolve a safe local Windows System32 directory for compact.exe".to_string(),
    ))
}

#[cfg(not(target_os = "windows"))]
pub fn set_ntfs_compression(
    _target: &Path,
    _compress: bool,
    _algo: NtfsCompressionAlgo,
) -> Result<NtfsCompressionResultDto, AppError> {
    Err(AppError::Validation(
        "NTFS transparent compression is only supported on Windows.".to_string(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_unc_verbatim_unc_and_device_paths() {
        for bad in [
            r"\\server\share\mods",
            r"\\?\UNC\server\share\mods",
            r"\\.\C:\mods",
            r"\\?\Volume{00000000-0000-0000-0000-000000000000}\mods",
        ] {
            assert!(
                matches!(
                    clean_local_ntfs_path(Path::new(bad)),
                    Err(AppError::Security(_))
                ),
                "expected {bad} to be rejected"
            );
        }
    }

    #[test]
    fn strips_verbatim_prefix_only_for_local_drive_paths() {
        assert_eq!(
            clean_local_ntfs_path(Path::new(r"\\?\C:\Games\Mods\Hero")).unwrap(),
            r"C:\Games\Mods\Hero"
        );
        assert_eq!(
            clean_local_ntfs_path(Path::new(r"C:\Games\Mods\Hero")).unwrap(),
            r"C:\Games\Mods\Hero"
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn rejects_symlink_target_before_running_compact() {
        let dir = tempfile::tempdir().unwrap();
        let real_dir = dir.path().join("RealMod");
        let link_dir = dir.path().join("LinkMod");
        std::fs::create_dir(&real_dir).unwrap();
        if std::os::windows::fs::symlink_dir(&real_dir, &link_dir).is_ok() {
            assert!(matches!(
                set_ntfs_compression(&link_dir, true, NtfsCompressionAlgo::Xpress8k),
                Err(AppError::Security(_))
            ));
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn resolves_compact_exe_to_local_system32() {
        let exe = resolve_compact_executable().expect("resolve compact.exe");
        assert!(exe.is_absolute());
        assert_eq!(
            exe.file_name()
                .and_then(|n| n.to_str())
                .map(|s| s.to_ascii_lowercase()),
            Some("compact.exe".to_string())
        );
    }
}
