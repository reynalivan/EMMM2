//! Configurable pre-launch compatibility and performance guards.
//!
//! Pure evaluator returning structured findings with distinct `fixable` vs `advisory` status
//! so callers can present "Fix & Launch" vs per-launch "Ignore once" without mutating user settings.

use crate::modules::system::api::app::post_apply::preflight::{
    has_active_d3dx_logging, has_active_debugger_include, has_disabled_shader_cache,
};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum LaunchGuardCode {
    LoggingActive,
    ShaderCacheDisabled,
    DebuggerActive,
    ReshadeLoadOrderRisk,
    UncompressedDdsWarning,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct LaunchGuardFinding {
    pub code: LaunchGuardCode,
    pub message: String,
    pub fixable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct LaunchGuardConfig {
    pub enabled: bool,
    pub check_logging: bool,
    pub check_shader_cache: bool,
    pub check_debugger: bool,
    pub check_reshade: bool,
    pub check_uncompressed_dds: bool,
}

impl Default for LaunchGuardConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            check_logging: true,
            check_shader_cache: true,
            check_debugger: true,
            check_reshade: true,
            check_uncompressed_dds: false, // opt-in per audit
        }
    }
}

/// Evaluates read-only pre-launch guard findings for an importer directory.
/// Unreadable configs produce an empty list rather than blocking launch.
pub fn evaluate_launch_guards(
    importer_root: &Path,
    config: &LaunchGuardConfig,
    uncompressed_dds_count: u32,
) -> Vec<LaunchGuardFinding> {
    if !config.enabled {
        return Vec::new();
    }
    let mut findings = Vec::new();
    if let Ok(d3dx_text) = fs::read_to_string(importer_root.join("d3dx.ini")) {
        if config.check_logging && has_active_d3dx_logging(&d3dx_text) {
            findings.push(LaunchGuardFinding {
                code: LaunchGuardCode::LoggingActive,
                message:
                    "3DMigoto [Logging] is active in d3dx.ini and may hurt FPS and bloat logs."
                        .into(),
                fixable: true,
            });
        }
        if config.check_shader_cache && has_disabled_shader_cache(&d3dx_text) {
            findings.push(LaunchGuardFinding {
                code: LaunchGuardCode::ShaderCacheDisabled,
                message: "[Rendering] cache_shaders = 0 slows shader compilation and reloads."
                    .into(),
                fixable: true,
            });
        }
        if config.check_debugger && has_active_debugger_include(&d3dx_text) {
            findings.push(LaunchGuardFinding {
                code: LaunchGuardCode::DebuggerActive,
                message: "Debugger.ini is included in d3dx.ini and adds per-frame overhead.".into(),
                fixable: true,
            });
        }
    }
    if config.check_reshade {
        let has_ini = importer_root.join("ReShade.ini").is_file();
        let has_dll = importer_root.join("ReShade64.dll").is_file()
            || importer_root.join("dxgi.dll").is_file()
            || importer_root.join("d3d11_reshade.dll").is_file();
        if has_ini && has_dll {
            findings.push(LaunchGuardFinding {
                code: LaunchGuardCode::ReshadeLoadOrderRisk,
                message: "ReShade detected alongside importer; prefer Inject mode over Hook mode."
                    .into(),
                fixable: false,
            });
        }
    }
    if config.check_uncompressed_dds && uncompressed_dds_count > 0 {
        findings.push(LaunchGuardFinding {
            code: LaunchGuardCode::UncompressedDdsWarning,
            message: format!(
                "{uncompressed_dds_count} uncompressed DDS texture(s) detected in enabled mods."
            ),
            fixable: false,
        });
    }
    findings
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn evaluates_enabled_guards_and_respects_master_toggle() {
        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join("d3dx.ini"),
            "[Include]\ninclude = Core\\Debugger\\Debugger.ini\n[Logging]\ncalls = 1\n[Rendering]\ncache_shaders = 0\n",
        )
        .unwrap();
        fs::write(dir.path().join("ReShade.ini"), "[GENERAL]\n").unwrap();
        fs::write(dir.path().join("ReShade64.dll"), b"mz").unwrap();

        let off = LaunchGuardConfig {
            enabled: false,
            ..Default::default()
        };
        assert!(evaluate_launch_guards(dir.path(), &off, 5).is_empty());

        let on = LaunchGuardConfig {
            check_uncompressed_dds: true,
            ..Default::default()
        };
        let findings = evaluate_launch_guards(dir.path(), &on, 3);
        assert_eq!(findings.len(), 5);
        assert!(findings
            .iter()
            .any(|f| f.code == LaunchGuardCode::LoggingActive));
        assert!(findings
            .iter()
            .any(|f| f.code == LaunchGuardCode::ShaderCacheDisabled));
        assert!(findings
            .iter()
            .any(|f| f.code == LaunchGuardCode::DebuggerActive));
        assert!(findings
            .iter()
            .any(|f| f.code == LaunchGuardCode::ReshadeLoadOrderRisk));
        assert!(findings
            .iter()
            .any(|f| f.code == LaunchGuardCode::UncompressedDdsWarning));
    }
}
