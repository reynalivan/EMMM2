use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::modules::library::application::mod_health::library_rules;
use crate::platform::fs::atomic_file::atomic_write;
use crate::platform::fs::file_utils::ensure_non_symlink_within;
use crate::shared::errors::AppError;

pub const AUTO_VARIANT_FILE: &str = "emmm_auto_variant.ini";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum AutoVariantLibraryKind {
    Tracking,
    Region,
    HealthBar,
    Offset,
}

impl AutoVariantLibraryKind {
    fn rule_id(self) -> &'static str {
        match self {
            Self::Tracking => "tracking",
            Self::Region => "region",
            Self::HealthBar => "healthbar",
            Self::Offset => "offset",
        }
    }

    fn display_name(self) -> &'static str {
        match self {
            Self::Tracking => "Tracking",
            Self::Region => "Region",
            Self::HealthBar => "HealthBar",
            Self::Offset => "Offset",
        }
    }

    fn variable_expr(self) -> &'static str {
        match self {
            Self::Tracking => "$\\global\\Tracking\\active",
            Self::Region => "$\\global\\Region\\current",
            Self::HealthBar => "$\\global\\HealthBar\\pct",
            Self::Offset => "$\\global\\Offset\\value",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct AutoVariantRuleDto {
    pub library: AutoVariantLibraryKind,
    pub operator: String,
    pub value: String,
    pub target_variant: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct AutoVariantPreviewDto {
    pub generated_ini: String,
    pub missing_libraries: Vec<String>,
    pub target_file: String,
}

fn validate_operator(raw: &str) -> Result<&'static str, AppError> {
    match raw.trim() {
        "==" => Ok("=="),
        "!=" => Ok("!="),
        "<=" => Ok("<="),
        ">=" => Ok(">="),
        "<" => Ok("<"),
        ">" => Ok(">"),
        other => Err(AppError::Validation(format!(
            "Unsupported auto-variant operator: {other}"
        ))),
    }
}

fn validate_value(raw: &str) -> Result<String, AppError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    {
        return Err(AppError::Validation(format!(
            "Auto-variant rule value contains invalid characters: {raw}"
        )));
    }
    Ok(trimmed.to_string())
}

pub fn preview_auto_variant(
    mods_root: Option<&Path>,
    importer_root: Option<&Path>,
    rules: &[AutoVariantRuleDto],
) -> Result<AutoVariantPreviewDto, AppError> {
    if rules.is_empty() {
        return Err(AppError::Validation(
            "Add at least one auto-variant rule".to_string(),
        ));
    }

    let inventory = match mods_root {
        Some(root) => library_rules::list_active_known_libraries(root, importer_root)?,
        None => Vec::new(),
    };

    let mut missing_libraries = Vec::new();
    let mut lines = vec![
        "; emmm_auto_variant.ini — managed by EMMM Auto-Variant Builder".to_string(),
        "; EMMM:AUTO_VARIANT:BEGIN".to_string(),
        "namespace = EMMM\\AutoVariant".to_string(),
        String::new(),
        "[Present]".to_string(),
        "run = CommandListEMMM_AutoVariant".to_string(),
        String::new(),
        "[CommandListEMMM_AutoVariant]".to_string(),
    ];

    for (idx, rule) in rules.iter().enumerate() {
        let op = validate_operator(&rule.operator)?;
        let val = validate_value(&rule.value)?;
        let is_present = inventory.iter().any(|entry| {
            entry.id == rule.library.rule_id()
                && (!entry.core_paths.is_empty() || !entry.mods_paths.is_empty())
        });
        if !is_present {
            let name = rule.library.display_name().to_string();
            if !missing_libraries.contains(&name) {
                missing_libraries.push(name);
            }
        }
        let kw = if idx == 0 { "if" } else { "elif" };
        lines.push(format!("{kw} {} {op} {val}", rule.library.variable_expr()));
        lines.push(format!("    $swapvar = {}", rule.target_variant));
    }
    lines.push("endif".to_string());
    lines.push("; EMMM:AUTO_VARIANT:END".to_string());
    lines.push(String::new());

    Ok(AutoVariantPreviewDto {
        generated_ini: lines.join("\n"),
        missing_libraries,
        target_file: AUTO_VARIANT_FILE.to_string(),
    })
}

pub fn apply_auto_variant(
    mod_root: &Path,
    mods_root: Option<&Path>,
    importer_root: Option<&Path>,
    rules: &[AutoVariantRuleDto],
    allow_missing_libraries: bool,
) -> Result<AutoVariantPreviewDto, AppError> {
    if !mod_root.is_dir() {
        return Err(AppError::NotFound(format!(
            "Mod folder not found: {}",
            mod_root.display()
        )));
    }
    let preview = preview_auto_variant(mods_root, importer_root, rules)?;
    if !preview.missing_libraries.is_empty() && !allow_missing_libraries {
        return Err(AppError::Validation(format!(
            "Missing required helper libraries in Core/ or Mods/: {}",
            preview.missing_libraries.join(", ")
        )));
    }
    let dest = mod_root.join(AUTO_VARIANT_FILE);
    if fs::symlink_metadata(&dest).is_ok() {
        let verified_dest = ensure_non_symlink_within(mod_root, &dest)?;
        let backup = mod_root.join(format!("{AUTO_VARIANT_FILE}.emmm-backup"));
        if fs::symlink_metadata(&backup).is_ok() {
            ensure_non_symlink_within(mod_root, &backup)?;
        } else {
            fs::copy(&verified_dest, &backup)?;
        }
    }
    atomic_write(&dest, preview.generated_ini.as_bytes())?;
    Ok(preview)
}

pub fn remove_auto_variant(mod_root: &Path) -> Result<bool, AppError> {
    let dest = mod_root.join(AUTO_VARIANT_FILE);
    if fs::symlink_metadata(&dest).is_err() {
        return Ok(false);
    }
    let verified = ensure_non_symlink_within(mod_root, &dest)?;
    fs::remove_file(&verified)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn generates_checks_missing_libs_and_removes_auto_variant_cleanly() {
        let dir = TempDir::new().unwrap();
        let mods = dir.path().join("Mods");
        let mod_dir = mods.join("Furina");
        let core_libs = dir.path().join("Core").join("GIMI").join("Libraries");
        fs::create_dir_all(&mod_dir).unwrap();
        fs::create_dir_all(&core_libs).unwrap();
        fs::write(
            dir.path().join("d3dx.ini"),
            "[Include]\ninclude_recursive = Mods\n",
        )
        .unwrap();
        fs::write(
            core_libs.join("HealthBar.ini"),
            "namespace = global\\HealthBar\n",
        )
        .unwrap();

        let rules = vec![
            AutoVariantRuleDto {
                library: AutoVariantLibraryKind::HealthBar,
                operator: "<=".to_string(),
                value: "0.5".to_string(),
                target_variant: 1,
            },
            AutoVariantRuleDto {
                library: AutoVariantLibraryKind::Region,
                operator: "==".to_string(),
                value: "2".to_string(),
                target_variant: 2,
            },
        ];

        let preview = preview_auto_variant(Some(&mods), Some(dir.path()), &rules).unwrap();
        assert_eq!(preview.missing_libraries, vec!["Region".to_string()]);
        assert!(preview
            .generated_ini
            .contains("if $\\global\\HealthBar\\pct <= 0.5"));
        assert!(preview
            .generated_ini
            .contains("elif $\\global\\Region\\current == 2"));

        assert!(
            apply_auto_variant(&mod_dir, Some(&mods), Some(dir.path()), &rules, false).is_err()
        );
        apply_auto_variant(&mod_dir, Some(&mods), Some(dir.path()), &rules, true).unwrap();
        assert!(mod_dir.join(AUTO_VARIANT_FILE).is_file());

        assert!(remove_auto_variant(&mod_dir).unwrap());
        assert!(!mod_dir.join(AUTO_VARIANT_FILE).exists());
    }
}
