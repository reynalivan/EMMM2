//! Per-file installation integrity manifest verifier (`EMMM.manifest.sha256`).
//!
//! Parses standard `sha256sum`-compatible lines (`<64-hex> *<relative/slash/path>`),
//! rejects path traversal and symlink escapes, and reports missing or mismatched files.

use std::fs;
use std::path::{Component, Path};

use serde::{Deserialize, Serialize};

use crate::platform::fs::file_utils::ensure_non_symlink_within;
use crate::shared::sha256::sha256_file_hex;

pub const INTEGRITY_MANIFEST_FILE_NAME: &str = "EMMM.manifest.sha256";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct IntegrityVerificationResult {
    pub manifest_found: bool,
    pub expected_count: u32,
    pub verified_count: u32,
    pub issues: Vec<String>,
}

fn parse_manifest_line(line: &str) -> Option<(&str, &str)> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }
    let (hash, rest) = trimmed.split_once(char::is_whitespace)?;
    if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let rel = rest.trim().strip_prefix('*').unwrap_or(rest.trim());
    if rel.is_empty() {
        return None;
    }
    Some((hash, rel))
}

fn is_safe_relative_path(raw: &str) -> bool {
    let normalized = raw.replace('\\', "/");
    let path = Path::new(&normalized);
    if path.is_absolute() {
        return false;
    }
    let mut has_normal = false;
    for comp in path.components() {
        match comp {
            Component::Normal(_) => has_normal = true,
            _ => return false,
        }
    }
    has_normal
}

/// Verifies every file listed in `<install_dir>/EMMM.manifest.sha256`.
pub fn verify_installation_integrity(install_dir: &Path) -> IntegrityVerificationResult {
    let manifest_path = install_dir.join(INTEGRITY_MANIFEST_FILE_NAME);
    if !manifest_path.is_file() {
        return IntegrityVerificationResult {
            manifest_found: false,
            expected_count: 0,
            verified_count: 0,
            issues: vec![format!(
                "Missing integrity manifest: {INTEGRITY_MANIFEST_FILE_NAME}"
            )],
        };
    }

    let Ok(content) = fs::read_to_string(&manifest_path) else {
        return IntegrityVerificationResult {
            manifest_found: true,
            expected_count: 0,
            verified_count: 0,
            issues: vec!["Failed to read integrity manifest.".to_string()],
        };
    };

    let mut expected_count = 0u32;
    let mut verified_count = 0u32;
    let mut issues = Vec::new();

    for raw in content.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((expected_hash, rel_raw)) = parse_manifest_line(trimmed) else {
            issues.push(format!("Invalid manifest line: {trimmed}"));
            continue;
        };
        expected_count += 1;

        if !is_safe_relative_path(rel_raw) {
            issues.push(format!("Unsafe manifest path rejected: {rel_raw}"));
            continue;
        }

        let target = install_dir.join(rel_raw.replace('/', std::path::MAIN_SEPARATOR_STR));
        if !target.is_file() {
            issues.push(format!("Missing file: {rel_raw}"));
            continue;
        }
        if ensure_non_symlink_within(install_dir, &target).is_err() {
            issues.push(format!("Symlink or escaped path rejected: {rel_raw}"));
            continue;
        }
        match sha256_file_hex(&target) {
            Ok(actual) if actual.eq_ignore_ascii_case(expected_hash) => {
                verified_count += 1;
            }
            Ok(_) => {
                issues.push(format!("SHA-256 mismatch: {rel_raw}"));
            }
            Err(err) => {
                issues.push(format!("Failed to hash {rel_raw}: {err}"));
            }
        }
    }

    if expected_count == 0 && issues.is_empty() {
        issues.push("Integrity manifest is empty.".to_string());
    }

    IntegrityVerificationResult {
        manifest_found: true,
        expected_count,
        verified_count,
        issues,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::sha256::sha256_hex;
    use tempfile::TempDir;

    #[test]
    fn reports_missing_manifest() {
        let dir = TempDir::new().unwrap();
        let res = verify_installation_integrity(dir.path());
        assert!(!res.manifest_found);
        assert_eq!(res.issues.len(), 1);
    }

    #[test]
    fn verifies_valid_manifest_and_detects_tamper_missing_and_traversal() {
        let dir = TempDir::new().unwrap();
        let ok_file = dir.path().join("bin").join("app.bin");
        fs::create_dir_all(ok_file.parent().unwrap()).unwrap();
        fs::write(&ok_file, b"hello").unwrap();
        let bad_file = dir.path().join("bad.bin");
        fs::write(&bad_file, b"tampered").unwrap();

        let manifest = format!(
            "# comment\n{} *bin/app.bin\n{} *bad.bin\n{} *missing.bin\n{} *../escape.bin\n",
            sha256_hex(b"hello"),
            sha256_hex(b"original"),
            sha256_hex(b"missing"),
            sha256_hex(b"escape"),
        );
        fs::write(dir.path().join(INTEGRITY_MANIFEST_FILE_NAME), manifest).unwrap();

        let res = verify_installation_integrity(dir.path());
        assert!(res.manifest_found);
        assert_eq!(res.expected_count, 4);
        assert_eq!(res.verified_count, 1);
        assert_eq!(res.issues.len(), 3);
        assert!(res.issues.iter().any(|m| m.contains("SHA-256 mismatch")));
        assert!(res.issues.iter().any(|m| m.contains("Missing file")));
        assert!(res
            .issues
            .iter()
            .any(|m| m.contains("Unsafe manifest path")));
    }
}
