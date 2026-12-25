//! Windows elevation (Administrator) detection and safe non-elevated relaunch.
//!
//! Windows UIPI blocks File Explorer drag-and-drop into an elevated process.
//! EMMM exposes status to the UI so it can show a non-blocking action bar with
//! an optional "Restart without Admin" button instead of silently relaunching.

use std::path::PathBuf;

use crate::shared::errors::AppError;

fn relaunch_guard_path() -> PathBuf {
    std::env::temp_dir().join("emmm_deprivileged_once")
}

#[cfg(target_os = "windows")]
pub fn is_running_elevated() -> bool {
    use windows_sys::Win32::Foundation::BOOL;
    use windows_sys::Win32::Security::{
        AllocateAndInitializeSid, CheckTokenMembership, FreeSid, PSID, SID_IDENTIFIER_AUTHORITY,
    };

    const SECURITY_BUILTIN_DOMAIN_RID: u32 = 0x0000_0020;
    const DOMAIN_ALIAS_RID_ADMINS: u32 = 0x0000_0220;

    let authority = SID_IDENTIFIER_AUTHORITY {
        Value: [0, 0, 0, 0, 0, 5],
    };
    let mut admin_group: PSID = std::ptr::null_mut();
    let ok = unsafe {
        AllocateAndInitializeSid(
            &authority,
            2,
            SECURITY_BUILTIN_DOMAIN_RID,
            DOMAIN_ALIAS_RID_ADMINS,
            0,
            0,
            0,
            0,
            0,
            0,
            &mut admin_group,
        )
    };
    if ok == 0 {
        return false;
    }

    let mut is_member: BOOL = 0;
    let check = unsafe { CheckTokenMembership(std::ptr::null_mut(), admin_group, &mut is_member) };
    unsafe {
        FreeSid(admin_group);
    }
    check != 0 && is_member != 0
}

#[cfg(not(target_os = "windows"))]
pub fn is_running_elevated() -> bool {
    false
}

/// Clears any stale one-shot relaunch marker on startup.
pub fn clear_relaunch_guard() {
    let path = relaunch_guard_path();
    if path.exists() {
        let _ = std::fs::remove_file(path);
    }
}

/// Spawns a new un-elevated instance via `explorer.exe` and signals the caller
/// to exit cleanly. Protected by a one-shot temp flag so UAC policies cannot
/// cause an infinite relaunch loop.
#[cfg(target_os = "windows")]
pub fn spawn_unelevated_relaunch() -> Result<(), AppError> {
    let guard = relaunch_guard_path();
    let exe = std::env::current_exe()
        .map_err(|err| AppError::Internal(format!("Could not locate EMMM executable: {err}")))?;
    let exe_str = exe.to_string_lossy();
    if exe_str.contains('"') || exe_str.chars().any(char::is_control) {
        return Err(AppError::Validation(
            "Executable path contains characters that cannot be safely relaunched.".into(),
        ));
    }
    let mut guard_file = match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&guard)
    {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
            return Err(AppError::Validation(
                "An un-elevated relaunch was already attempted. Please start EMMM normally from Explorer."
                    .into(),
            ));
        }
        Err(err) => {
            return Err(AppError::Internal(format!(
                "Could not write relaunch guard file: {err}"
            )));
        }
    };
    let _ = std::io::Write::write_all(&mut guard_file, b"1");
    drop(guard_file);
    // Delay the un-elevated launch slightly so the current process exits and
    // releases the single-instance lock before Explorer starts the replacement.
    // The executable path is passed via env var and quoted for paths with spaces.
    std::process::Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-Command",
            "Start-Sleep -Milliseconds 700; Start-Process -FilePath 'explorer.exe' -ArgumentList ('\"{0}\"' -f $env:EMMM_RELAUNCH_EXE)",
        ])
        .env("EMMM_RELAUNCH_EXE", exe)
        .spawn()
        .map_err(|err| {
            let _ = std::fs::remove_file(&guard);
            AppError::Internal(format!("Could not schedule un-elevated relaunch: {err}"))
        })?;
    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub fn spawn_unelevated_relaunch() -> Result<(), AppError> {
    Err(AppError::Validation(
        "Un-elevated relaunch is only supported on Windows.".into(),
    ))
}
