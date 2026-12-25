//! Fail-fast install-directory writability probe for app self-updates.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::Utc;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct InstallWritability {
    pub writable: bool,
    pub install_dir: String,
    pub reason: Option<String>,
}

struct ProbeCleanupGuard {
    paths: Vec<PathBuf>,
}

impl Drop for ProbeCleanupGuard {
    fn drop(&mut self) {
        for path in &self.paths {
            let _ = fs::remove_file(path);
        }
    }
}

/// Probe whether `dir` permits creating, writing, and renaming a small temporary file.
/// Cleans up all temporary artifacts unconditionally on drop.
pub fn probe_dir_allows_replacement(dir: &Path, exe_stem: &str) -> Result<(), String> {
    if !dir.is_dir() {
        return Err(format!(
            "Install folder does not exist or is not a directory: {}",
            dir.display()
        ));
    }
    let stem: String = exe_stem
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(24)
        .collect();
    let label = if stem.is_empty() { "emmm" } else { &stem };
    let nonce = format!(
        "{}.{}",
        std::process::id(),
        Utc::now().timestamp_nanos_opt().unwrap_or(0)
    );
    let src = dir.join(format!(".{label}.{nonce}.write_test"));
    let dst = dir.join(format!(".{label}.{nonce}.rename_test"));
    let _cleanup = ProbeCleanupGuard {
        paths: vec![src.clone(), dst.clone()],
    };

    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&src)
        .map_err(|err| format!("Cannot write to install folder ({}): {err}", dir.display()))?;
    file.write_all(b"emmm")
        .and_then(|()| file.flush())
        .map_err(|err| format!("Cannot write probe file ({}): {err}", dir.display()))?;
    drop(file);

    fs::rename(&src, &dst).map_err(|err| {
        format!(
            "Cannot rename files in install folder ({}): {err}",
            dir.display()
        )
    })?;
    fs::rename(&dst, &src)
        .map_err(|err| format!("Cannot restore probe file ({}): {err}", dir.display()))?;
    Ok(())
}

/// Probe the directory containing the currently running executable.
pub fn probe_current_install_writability() -> InstallWritability {
    let exe = match std::env::current_exe() {
        Ok(path) => path,
        Err(err) => {
            return InstallWritability {
                writable: false,
                install_dir: String::new(),
                reason: Some(format!("Unable to determine executable path: {err}")),
            };
        }
    };
    let Some(dir) = exe.parent() else {
        return InstallWritability {
            writable: false,
            install_dir: exe.display().to_string(),
            reason: Some("Current executable has no parent directory".to_string()),
        };
    };
    let exe_stem = exe.file_stem().and_then(|s| s.to_str()).unwrap_or("emmm");
    let install_dir = dir.display().to_string();
    match probe_dir_allows_replacement(dir, exe_stem) {
        Ok(()) => InstallWritability {
            writable: true,
            install_dir,
            reason: None,
        },
        Err(reason) => InstallWritability {
            writable: false,
            install_dir,
            reason: Some(reason),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn writable_dir_passes_and_leaves_no_artifacts() {
        let dir = TempDir::new().unwrap();
        assert!(probe_dir_allows_replacement(dir.path(), "emmm").is_ok());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn missing_dir_fails_with_actionable_reason() {
        let dir = TempDir::new().unwrap();
        let missing = dir.path().join("does-not-exist");
        let err = probe_dir_allows_replacement(&missing, "emmm").unwrap_err();
        assert!(err.contains("does not exist"), "{err}");
    }

    #[test]
    fn file_path_instead_of_dir_fails_safely() {
        let dir = TempDir::new().unwrap();
        let file = dir.path().join("not-a-dir.txt");
        fs::write(&file, b"hi").unwrap();
        let err = probe_dir_allows_replacement(&file, "emmm").unwrap_err();
        assert!(err.contains("not a directory"), "{err}");
    }
}
