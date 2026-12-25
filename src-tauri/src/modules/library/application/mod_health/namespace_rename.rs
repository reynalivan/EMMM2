//! Atomic duplicate mod namespace renaming with preview diffs and `.emmm-backup` rollback.

use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use super::library_rules::{
    extract_declared_namespace, match_core_importer_namespace, match_known_library,
    normalize_namespace_token,
};
use crate::modules::library::application::ini::document::MAX_PARSEABLE_INI_BYTES;
use crate::modules::library::application::ini::encoding::{
    decode_ini_bytes, decode_ini_source, encode_ini_text, IniEncoding,
};
use crate::modules::library::application::ini::syntax::strip_3dmigoto_comment;
use crate::modules::workspace::api::domain::normalizer::is_disabled_folder;
use crate::platform::fs::atomic_file::atomic_write;
use crate::platform::fs::file_utils::ensure_non_symlink_within;
use crate::shared::errors::AppError;

const MAX_DIFF_LINES_PER_FILE: usize = 12;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct IniRepairFilePreviewDto {
    pub relative_path: String,
    pub replacement_count: u32,
    pub sample_diff: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct NamespaceRenamePreviewDto {
    pub old_namespace: String,
    pub new_namespace: String,
    pub files: Vec<IniRepairFilePreviewDto>,
    pub total_replacements: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct NamespaceRenameApplyResultDto {
    pub old_namespace: String,
    pub new_namespace: String,
    pub modified_files: Vec<String>,
    pub backup_files: Vec<String>,
}

pub(crate) fn validate_relative_ini_path(
    mods_root: &Path,
    relative_ini_path: &str,
) -> Result<PathBuf, AppError> {
    let rel = Path::new(relative_ini_path);
    if relative_ini_path.trim().is_empty()
        || rel.is_absolute()
        || rel.components().any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(AppError::Security(format!(
            "Invalid relative INI path: {relative_ini_path}"
        )));
    }
    let full = ensure_non_symlink_within(mods_root, &mods_root.join(rel))?;
    if !full.is_file() {
        return Err(AppError::NotFound(format!(
            "INI file not found: {relative_ini_path}"
        )));
    }
    let is_ini = full
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("ini"));
    if !is_ini {
        return Err(AppError::Validation(format!(
            "Target file is not an .ini file: {relative_ini_path}"
        )));
    }
    Ok(full)
}

pub(crate) fn ensure_backup_once(target: &Path) -> Result<PathBuf, AppError> {
    let ext = target.extension().and_then(|e| e.to_str()).unwrap_or("ini");
    let backup = target.with_extension(format!("{ext}.emmm-backup"));
    if !backup.exists() {
        fs::copy(target, &backup)?;
    }
    Ok(backup)
}

fn validate_target_namespace(raw: &str) -> Result<String, AppError> {
    let cleaned = raw.trim().replace('/', "\\").trim_matches('\\').to_string();
    if cleaned.is_empty() || cleaned.len() > 160 {
        return Err(AppError::Validation(
            "Target namespace must be between 1 and 160 characters".to_string(),
        ));
    }
    let safe = cleaned
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '\\' | '_' | '-' | '.'));
    if !safe || cleaned.contains("\\\\") {
        return Err(AppError::Validation(format!(
            "Invalid namespace '{raw}'. Use ASCII letters, digits, '_', '-', '.', or '\\'."
        )));
    }
    if match_known_library(&cleaned).is_some() || match_core_importer_namespace(&cleaned).is_some()
    {
        return Err(AppError::Validation(format!(
            "Namespace '{cleaned}' is reserved for a helper library or core importer"
        )));
    }
    Ok(cleaned)
}

fn collect_active_declared_namespaces(mods_root: &Path) -> HashSet<String> {
    let mut out = HashSet::new();
    for entry in WalkDir::new(mods_root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            if e.depth() == 0 {
                return true;
            }
            let name = e.file_name().to_string_lossy();
            !name.starts_with('.') && !is_disabled_folder(&name)
        })
        .flatten()
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if !path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("ini"))
        {
            continue;
        }
        if fs::metadata(path).is_ok_and(|m| m.len() > MAX_PARSEABLE_INI_BYTES) {
            continue;
        }
        let Ok(bytes) = fs::read(path) else {
            continue;
        };
        let (decoded, _, _) = decode_ini_bytes(&bytes);
        let lines: Vec<String> = decoded.lines().map(str::to_string).collect();
        if let Some(ns) = extract_declared_namespace(&lines) {
            out.insert(ns);
        }
    }
    out
}

fn pick_unique_namespace(mods_root: &Path, original_ns: &str) -> Result<String, AppError> {
    let occupied = collect_active_declared_namespaces(mods_root);
    let base_norm = normalize_namespace_token(original_ns);
    for suffix in 1..=9999 {
        let candidate = format!("{original_ns}_{suffix}");
        let cand_norm = format!("{base_norm}_{suffix}");
        if !occupied.contains(&cand_norm) {
            return Ok(candidate);
        }
    }
    Err(AppError::Validation(format!(
        "Could not allocate a unique namespace suffix for '{original_ns}'"
    )))
}

fn ini_belongs_to_namespace(path: &Path, old_ns_norm: &str) -> bool {
    if fs::metadata(path).is_ok_and(|m| m.len() > MAX_PARSEABLE_INI_BYTES) {
        return false;
    }
    let Ok(bytes) = fs::read(path) else {
        return false;
    };
    let (content, _, _) = decode_ini_bytes(&bytes);
    let lines: Vec<String> = content.lines().map(str::to_string).collect();
    if extract_declared_namespace(&lines).as_deref() == Some(old_ns_norm) {
        return true;
    }
    let needles = [format!("\\{old_ns_norm}\\"), format!("/{old_ns_norm}/")];
    content.lines().any(|raw| {
        let lower = strip_3dmigoto_comment(raw).to_ascii_lowercase();
        needles.iter().any(|needle| lower.contains(needle.as_str()))
    })
}

fn collect_sibling_ini_paths(
    mods_root: &Path,
    target_ini: &Path,
    old_ns_norm: &str,
) -> Vec<PathBuf> {
    let canonical_mods = mods_root
        .canonicalize()
        .unwrap_or_else(|_| mods_root.to_path_buf());
    let Some(mod_dir) = target_ini.parent() else {
        return vec![target_ini.to_path_buf()];
    };
    let mut paths = Vec::new();
    for entry in WalkDir::new(mod_dir)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            if e.depth() == 0 {
                return true;
            }
            let name = e.file_name().to_string_lossy();
            !name.starts_with('.') && !is_disabled_folder(&name)
        })
        .flatten()
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("ini"))
            && !path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case("desktop.ini"))
        {
            paths.push(path.to_path_buf());
        }
    }

    // Walk up ancestor directories strictly inside `mods_root` and include only direct
    // `.ini` files that belong to `old_ns_norm` (never descending into sibling mod folders).
    let mut ancestor = mod_dir.parent();
    while let Some(dir) = ancestor {
        if !dir.starts_with(&canonical_mods) || dir == canonical_mods {
            break;
        }
        let mut matched_in_dir = Vec::new();
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                if !entry.file_type().is_ok_and(|ft| ft.is_file()) {
                    continue;
                }
                let path = entry.path();
                let is_ini = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("ini"))
                    && !path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.eq_ignore_ascii_case("desktop.ini"));
                if is_ini && ini_belongs_to_namespace(&path, old_ns_norm) {
                    matched_in_dir.push(path);
                }
            }
        }
        if matched_in_dir.is_empty() {
            break;
        }
        paths.extend(matched_in_dir);
        ancestor = dir.parent();
    }
    paths.sort();
    paths.dedup();
    paths
}

fn replace_ns_reference_in_line(line: &str, old_ns_norm: &str, new_ns: &str) -> (String, u32) {
    let needles = [format!("\\{old_ns_norm}\\"), format!("/{old_ns_norm}/")];
    let mut current = line.to_string();
    let mut count = 0u32;

    for needle in &needles {
        let mut rebuilt = String::with_capacity(current.len());
        let mut cursor = 0usize;
        let lower_full = current.to_ascii_lowercase();
        while cursor < current.len() {
            if let Some(pos) = lower_full[cursor..].find(needle.as_str()) {
                let abs = cursor + pos;
                rebuilt.push_str(&current[cursor..abs]);
                rebuilt.push('\\');
                rebuilt.push_str(new_ns);
                rebuilt.push('\\');
                cursor = abs + needle.len();
                count += 1;
            } else {
                rebuilt.push_str(&current[cursor..]);
                break;
            }
        }
        current = rebuilt;
    }
    (current, count)
}

fn rewrite_namespace_content(
    content: &str,
    old_ns_norm: &str,
    new_ns: &str,
) -> (String, u32, Vec<String>) {
    let line_ending = if content.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let had_trailing = content.ends_with('\n');
    let mut before_section = true;
    let mut out_lines = Vec::new();
    let mut count = 0u32;
    let mut diffs = Vec::new();

    for (idx, raw) in content.split('\n').enumerate() {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        let code = strip_3dmigoto_comment(line);
        let trimmed = code.trim();
        if trimmed.starts_with('[') {
            before_section = false;
        }

        if trimmed.is_empty() {
            out_lines.push(line.to_string());
            continue;
        }

        let mut updated = line.to_string();
        let mut line_changed = false;

        if before_section {
            if let Some((lhs, rhs)) = line.split_once('=') {
                if lhs.trim().eq_ignore_ascii_case("namespace") {
                    let (rhs_code, comment_tail) = match rhs.split_once(';') {
                        Some((before, after)) => (before, format!(";{after}")),
                        None => (rhs, String::new()),
                    };
                    if normalize_namespace_token(rhs_code) == old_ns_norm {
                        let rhs_leading_ws: String =
                            rhs_code.chars().take_while(|c| c.is_whitespace()).collect();
                        let rhs_trailing_ws: String = rhs_code
                            .chars()
                            .rev()
                            .take_while(|c| c.is_whitespace())
                            .collect::<String>()
                            .chars()
                            .rev()
                            .collect();
                        updated = format!(
                            "{lhs}={rhs_leading_ws}{new_ns}{rhs_trailing_ws}{comment_tail}"
                        );
                        count += 1;
                        line_changed = true;
                    }
                }
            }
        }

        if !line_changed {
            let (replaced, ref_hits) = replace_ns_reference_in_line(line, old_ns_norm, new_ns);
            if ref_hits > 0 {
                updated = replaced;
                count += ref_hits;
                line_changed = true;
            }
        }

        if line_changed && diffs.len() < MAX_DIFF_LINES_PER_FILE {
            let line_no = idx + 1;
            diffs.push(format!("- L{line_no}: {}", line.trim()));
            diffs.push(format!("+ L{line_no}: {}", updated.trim()));
        }
        out_lines.push(updated);
    }

    let mut joined = out_lines.join(line_ending);
    if had_trailing && !joined.ends_with('\n') {
        joined.push_str(line_ending);
    }
    (joined, count, diffs)
}

struct PlannedFileEdit {
    abs_path: PathBuf,
    relative_path: String,
    updated_content: String,
    encoding: IniEncoding,
    had_bom: bool,
    replacement_count: u32,
    sample_diff: Vec<String>,
}

fn build_rename_plan(
    mods_root: &Path,
    relative_ini_path: &str,
    requested_new_ns: Option<&str>,
) -> Result<(String, String, Vec<PlannedFileEdit>), AppError> {
    let target = validate_relative_ini_path(mods_root, relative_ini_path)?;
    let bytes = fs::read(&target)?;
    let decoded_src = decode_ini_source(&bytes);
    if !decoded_src.clean {
        return Err(AppError::Validation(
            "Target INI could not be decoded cleanly; refusing to rename namespace".to_string(),
        ));
    }
    let decoded = decoded_src.text;
    let lines: Vec<String> = decoded.lines().map(str::to_string).collect();
    let old_ns_norm = extract_declared_namespace(&lines).ok_or_else(|| {
        AppError::Validation(format!(
            "No 'namespace =' declaration found in {relative_ini_path}"
        ))
    })?;
    if match_known_library(&old_ns_norm).is_some()
        || match_core_importer_namespace(&old_ns_norm).is_some()
    {
        return Err(AppError::Validation(format!(
            "Refusing to rename reserved library/importer namespace '{old_ns_norm}'"
        )));
    }
    let old_display = decoded
        .lines()
        .take_while(|l| !l.trim().starts_with('['))
        .find_map(|l| {
            let (k, v) = strip_3dmigoto_comment(l).split_once('=')?;
            k.trim()
                .eq_ignore_ascii_case("namespace")
                .then(|| v.trim().replace('/', "\\").trim_matches('\\').to_string())
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| old_ns_norm.clone());

    let new_ns = match requested_new_ns {
        Some(custom) => validate_target_namespace(custom)?,
        None => pick_unique_namespace(mods_root, &old_display)?,
    };
    if normalize_namespace_token(&new_ns) == old_ns_norm {
        return Err(AppError::Validation(
            "New namespace must differ from the current namespace".to_string(),
        ));
    }

    let canonical_mods = mods_root
        .canonicalize()
        .unwrap_or_else(|_| mods_root.to_path_buf());
    let mut edits = Vec::new();
    for path in collect_sibling_ini_paths(mods_root, &target, &old_ns_norm) {
        if fs::metadata(&path).is_ok_and(|m| m.len() > MAX_PARSEABLE_INI_BYTES) {
            continue;
        }
        let Ok(file_bytes) = fs::read(&path) else {
            continue;
        };
        let decoded_file = decode_ini_source(&file_bytes);
        if !decoded_file.clean {
            log::warn!(
                "Skipping sibling INI with lossy decoding during namespace rename: {}",
                path.display()
            );
            continue;
        }
        let (updated, count, diffs) =
            rewrite_namespace_content(&decoded_file.text, &old_ns_norm, &new_ns);
        if count == 0 {
            continue;
        }
        let rel = path
            .strip_prefix(&canonical_mods)
            .or_else(|_| path.strip_prefix(mods_root))
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| relative_ini_path.replace('\\', "/"));
        edits.push(PlannedFileEdit {
            abs_path: path,
            relative_path: rel,
            updated_content: updated,
            encoding: decoded_file.encoding,
            had_bom: decoded_file.had_bom,
            replacement_count: count,
            sample_diff: diffs,
        });
    }

    if edits.is_empty() {
        return Err(AppError::Validation(
            "No matching namespace declarations or references found to rename".to_string(),
        ));
    }
    Ok((old_display, new_ns, edits))
}

pub fn preview_rename_mod_namespace(
    mods_root: &Path,
    relative_ini_path: &str,
    new_namespace: Option<&str>,
) -> Result<NamespaceRenamePreviewDto, AppError> {
    let (old_namespace, new_namespace, edits) =
        build_rename_plan(mods_root, relative_ini_path, new_namespace)?;
    let total_replacements = edits.iter().map(|e| e.replacement_count).sum();
    let files = edits
        .into_iter()
        .map(|e| IniRepairFilePreviewDto {
            relative_path: e.relative_path,
            replacement_count: e.replacement_count,
            sample_diff: e.sample_diff,
        })
        .collect();
    Ok(NamespaceRenamePreviewDto {
        old_namespace,
        new_namespace,
        files,
        total_replacements,
    })
}

pub fn apply_rename_mod_namespace(
    mods_root: &Path,
    relative_ini_path: &str,
    new_namespace: Option<&str>,
) -> Result<NamespaceRenameApplyResultDto, AppError> {
    let (old_namespace, new_namespace, edits) =
        build_rename_plan(mods_root, relative_ini_path, new_namespace)?;
    let canonical_mods = mods_root
        .canonicalize()
        .unwrap_or_else(|_| mods_root.to_path_buf());

    let mut written: Vec<(PathBuf, Vec<u8>)> = Vec::new();
    let mut modified_files = Vec::new();
    let mut backup_files = Vec::new();

    for edit in &edits {
        let encoded = encode_ini_text(&edit.updated_content, edit.encoding, edit.had_bom)?;
        let original = fs::read(&edit.abs_path)?;
        let backup = ensure_backup_once(&edit.abs_path)?;
        let backup_rel = backup
            .strip_prefix(&canonical_mods)
            .or_else(|_| backup.strip_prefix(mods_root))
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        if let Err(err) = atomic_write(&edit.abs_path, &encoded) {
            for (prev_path, prev_bytes) in written.into_iter().rev() {
                let _ = atomic_write(&prev_path, &prev_bytes);
            }
            return Err(err);
        }
        written.push((edit.abs_path.clone(), original));
        modified_files.push(edit.relative_path.clone());
        backup_files.push(backup_rel);
    }

    Ok(NamespaceRenameApplyResultDto {
        old_namespace,
        new_namespace,
        modified_files,
        backup_files,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn previews_and_applies_unique_namespace_rename_across_sibling_inis() {
        let dir = TempDir::new().unwrap();
        let mods = dir.path();
        let mod_a = mods.join("Raiden").join("SkinA");
        let mod_b = mods.join("Raiden").join("SkinB");
        fs::create_dir_all(&mod_a).unwrap();
        fs::create_dir_all(&mod_b).unwrap();

        fs::write(
            mod_a.join("main.ini"),
            "namespace = Raiden\\Outfit\n[TextureOverride]\nrun = CommandList\\Raiden\\Outfit\\Apply\n",
        )
        .unwrap();
        fs::write(
            mod_a.join("addon.ini"),
            "[CommandListAddon]\n$\\Raiden\\Outfit\\toggle = 1\n",
        )
        .unwrap();
        fs::write(mod_b.join("main.ini"), "namespace = Raiden\\Outfit\n").unwrap();

        let preview = preview_rename_mod_namespace(mods, "Raiden/SkinB/main.ini", None).unwrap();
        assert_eq!(preview.old_namespace, "Raiden\\Outfit");
        assert_eq!(preview.new_namespace, "Raiden\\Outfit_1");
        assert_eq!(preview.total_replacements, 1);

        let result = apply_rename_mod_namespace(mods, "Raiden/SkinA/main.ini", None).unwrap();
        assert_eq!(result.new_namespace, "Raiden\\Outfit_1");
        assert_eq!(result.modified_files.len(), 2);
        assert!(mod_a.join("main.ini.emmm-backup").is_file());
        assert!(fs::read_to_string(mod_a.join("main.ini"))
            .unwrap()
            .contains("namespace = Raiden\\Outfit_1"));
        assert!(fs::read_to_string(mod_a.join("addon.ini"))
            .unwrap()
            .contains("$\\Raiden\\Outfit_1\\toggle = 1"));
    }

    #[test]
    fn renames_parent_level_sibling_ini_without_touching_other_mods() {
        let dir = TempDir::new().unwrap();
        let mods = dir.path();
        let skin_a = mods.join("Raiden").join("SkinA");
        let sub_a = skin_a.join("sub");
        let skin_b = mods.join("Raiden").join("SkinB");
        fs::create_dir_all(&sub_a).unwrap();
        fs::create_dir_all(&skin_b).unwrap();

        fs::write(sub_a.join("main.ini"), "namespace = Raiden\\Outfit\n").unwrap();
        fs::write(
            skin_a.join("addon.ini"),
            "[CommandListAddon]\nrun = CommandList\\Raiden\\Outfit\\Run\n",
        )
        .unwrap();
        fs::write(skin_b.join("main.ini"), "namespace = Raiden\\Outfit\n").unwrap();

        let res =
            apply_rename_mod_namespace(mods, "Raiden/SkinA/sub/main.ini", Some("Raiden\\Unique"))
                .unwrap();
        assert_eq!(res.modified_files.len(), 2);
        assert!(fs::read_to_string(skin_a.join("addon.ini"))
            .unwrap()
            .contains("CommandList\\Raiden\\Unique\\Run"));
        assert!(fs::read_to_string(skin_b.join("main.ini"))
            .unwrap()
            .contains("namespace = Raiden\\Outfit"));
    }

    #[test]
    fn refuses_reserved_library_or_core_importer_namespaces() {
        let dir = TempDir::new().unwrap();
        let mods = dir.path();
        let lib = mods.join("Libs");
        fs::create_dir_all(&lib).unwrap();
        fs::write(lib.join("orfix.ini"), "namespace = global\\ORFix\n").unwrap();
        fs::write(lib.join("core.ini"), "namespace = GIMIv8\n").unwrap();

        assert!(preview_rename_mod_namespace(mods, "Libs/orfix.ini", None).is_err());
        assert!(preview_rename_mod_namespace(mods, "Libs/core.ini", None).is_err());
        assert!(validate_target_namespace("RabbitFX").is_err());
        assert!(validate_target_namespace("ZZMIv1").is_err());
    }
}
