use crate::modules::mutation::coordinator::{MutationCoordinator, MutationExemption};
use crate::modules::settings::api::config::ConfigService;
use crate::modules::workspace::api::scanner::watcher::WatcherState;
use crate::platform::fs::guard::validate_path;
use crate::shared::errors::AppError;
use serde::Serialize;
use specta::Type;
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use tauri::State;

const RESOURCE_EXTENSIONS: &[&str] = &["buf", "ib", "vb", "dds", "png", "tga", "jpg", "jpeg"];
const HASH_CHUNK_BYTES: usize = 64 * 1024;
const SKIP_DIR_NAMES: &[&str] = &[".git", ".orig_textures_backup", ".studio-tex-backup"];

#[derive(Debug, Clone, Serialize, Type)]
pub struct DuplicateResourceGroup {
    pub hash: String,
    pub size_bytes: u64,
    pub reclaimable_bytes: u64,
    pub files: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Type)]
pub struct NoopSwitchFinding {
    pub ini_path: String,
    pub section_name: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Type)]
pub struct ResourceDedupeReport {
    pub scanned_files: u32,
    pub duplicate_groups: Vec<DuplicateResourceGroup>,
    pub total_duplicate_files: u32,
    pub reclaimable_bytes: u64,
    pub noop_switches: Vec<NoopSwitchFinding>,
}

#[derive(Debug, Clone, Serialize, Type)]
pub struct PruneNoopSwitchesResult {
    pub modified_files: u32,
    pub removed_sections: u32,
    pub backup_files: Vec<String>,
}

fn should_skip_dir(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .map(|name| {
            SKIP_DIR_NAMES
                .iter()
                .any(|skip| name.eq_ignore_ascii_case(skip))
        })
        .unwrap_or(false)
}

fn collect_files(root: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            continue;
        }
        let path = entry.path();
        if file_type.is_dir() {
            if !should_skip_dir(&path) {
                collect_files(&path, out)?;
            }
            continue;
        }
        out.push(path);
    }
    Ok(())
}

fn hash_file_blake3(path: &Path) -> io::Result<String> {
    let mut file = fs::File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; HASH_CHUNK_BYTES];
    loop {
        let read = file.read(&mut buf)?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

fn is_resource_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| {
            RESOURCE_EXTENSIONS
                .iter()
                .any(|cand| ext.eq_ignore_ascii_case(cand))
        })
        .unwrap_or(false)
}

fn is_ini_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.eq_ignore_ascii_case("ini"))
        .unwrap_or(false)
}

fn is_key_switch_section(header_name: &str) -> bool {
    let lower = header_name.to_ascii_lowercase();
    lower.starts_with("key")
}

fn analyze_key_section_noop(body_lines: &[&str]) -> Option<&'static str> {
    let mut meaningful_lines = 0usize;
    let mut has_effect = false;
    let mut cycle_values: Option<Vec<String>> = None;

    for raw in body_lines {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with(';') || trimmed.starts_with('#') {
            continue;
        }
        meaningful_lines += 1;
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("key") || lower.starts_with("back") || lower.starts_with("type") {
            continue;
        }
        if lower.starts_with('$') {
            if let Some((_, rhs)) = trimmed.split_once('=') {
                let items: Vec<String> = rhs
                    .split(',')
                    .map(|part| part.trim().to_ascii_lowercase())
                    .filter(|part| !part.is_empty())
                    .collect();
                if items.len() > 1 && items.iter().all(|v| v == &items[0]) {
                    cycle_values = Some(items);
                    continue;
                }
            }
        }
        has_effect = true;
    }

    if meaningful_lines == 0 {
        return Some("Empty [Key*] section with no bindings or actions");
    }
    if !has_effect {
        if cycle_values.is_some() {
            return Some("Cycle values are all identical (no state change)");
        }
        return Some("No variable assignment, condition, or run action");
    }
    None
}

fn scan_ini_noop_switches(mod_root: &Path, ini_path: &Path) -> Vec<NoopSwitchFinding> {
    let Ok(content) = fs::read_to_string(ini_path) else {
        return Vec::new();
    };
    let rel = ini_path
        .strip_prefix(mod_root)
        .unwrap_or(ini_path)
        .to_string_lossy()
        .replace('\\', "/");

    let mut findings = Vec::new();
    let mut current_section: Option<String> = None;
    let mut body: Vec<&str> = Vec::new();

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') && trimmed.len() > 2 {
            if let Some(prev_name) = current_section.take() {
                if is_key_switch_section(&prev_name) {
                    if let Some(reason) = analyze_key_section_noop(&body) {
                        findings.push(NoopSwitchFinding {
                            ini_path: rel.clone(),
                            section_name: prev_name,
                            reason: reason.to_string(),
                        });
                    }
                }
            }
            current_section = Some(trimmed[1..trimmed.len() - 1].trim().to_string());
            body.clear();
        } else if current_section.is_some() {
            body.push(line);
        }
    }

    if let Some(prev_name) = current_section.take() {
        if is_key_switch_section(&prev_name) {
            if let Some(reason) = analyze_key_section_noop(&body) {
                findings.push(NoopSwitchFinding {
                    ini_path: rel,
                    section_name: prev_name,
                    reason: reason.to_string(),
                });
            }
        }
    }

    findings
}

fn prune_ini_file(ini_path: &Path) -> io::Result<(u32, Option<PathBuf>)> {
    let content = fs::read_to_string(ini_path)?;
    let line_ending = if content.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };

    let mut blocks: Vec<(Option<String>, Vec<String>)> = Vec::new();
    let mut current_name: Option<String> = None;
    let mut current_lines: Vec<String> = Vec::new();

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') && trimmed.len() > 2 {
            if current_name.is_some() || !current_lines.is_empty() {
                blocks.push((current_name.take(), std::mem::take(&mut current_lines)));
            }
            current_name = Some(trimmed[1..trimmed.len() - 1].trim().to_string());
            current_lines.push(line.to_string());
        } else {
            current_lines.push(line.to_string());
        }
    }
    if current_name.is_some() || !current_lines.is_empty() {
        blocks.push((current_name, current_lines));
    }

    let mut kept_blocks: Vec<String> = Vec::new();
    let mut removed = 0u32;

    for (name_opt, lines) in blocks {
        if let Some(ref name) = name_opt {
            if is_key_switch_section(name) {
                let body_refs: Vec<&str> = lines.iter().skip(1).map(|s| s.as_str()).collect();
                if analyze_key_section_noop(&body_refs).is_some() {
                    removed += 1;
                    continue;
                }
            }
        }
        kept_blocks.push(lines.join(line_ending));
    }

    if removed == 0 {
        return Ok((0, None));
    }

    let backup_path = ini_path.with_extension("ini.noop-bak");
    if !backup_path.exists() {
        fs::copy(ini_path, &backup_path)?;
    }

    let mut updated = kept_blocks.join(line_ending);
    if content.ends_with('\n') && !updated.ends_with('\n') {
        updated.push_str(line_ending);
    }

    let tmp_path = ini_path.with_extension("ini.tmp");
    fs::write(&tmp_path, updated)?;
    fs::rename(&tmp_path, ini_path)?;

    Ok((removed, Some(backup_path)))
}

pub fn scan_mod_resources_internal(mod_root: &Path) -> Result<ResourceDedupeReport, AppError> {
    let mut files = Vec::new();
    collect_files(mod_root, &mut files)?;

    let mut by_size: BTreeMap<u64, Vec<PathBuf>> = BTreeMap::new();
    let mut noop_switches = Vec::new();
    let mut scanned_files = 0u32;

    for path in files {
        if is_ini_file(&path) {
            noop_switches.extend(scan_ini_noop_switches(mod_root, &path));
            continue;
        }
        if !is_resource_file(&path) {
            continue;
        }
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        let size = meta.len();
        if size == 0 {
            continue;
        }
        scanned_files += 1;
        by_size.entry(size).or_default().push(path);
    }

    let mut duplicate_groups = Vec::new();
    let mut total_duplicate_files = 0u32;
    let mut reclaimable_bytes = 0u64;

    for (size_bytes, candidates) in by_size {
        if candidates.len() < 2 {
            continue;
        }
        let mut by_hash: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for path in candidates {
            let Ok(hash) = hash_file_blake3(&path) else {
                continue;
            };
            let rel = path
                .strip_prefix(mod_root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            by_hash.entry(hash).or_default().push(rel);
        }
        for (hash, mut group_files) in by_hash {
            if group_files.len() < 2 {
                continue;
            }
            group_files.sort();
            let dup_count = (group_files.len() - 1) as u64;
            let group_reclaimable = dup_count.saturating_mul(size_bytes);
            total_duplicate_files += dup_count as u32;
            reclaimable_bytes = reclaimable_bytes.saturating_add(group_reclaimable);
            duplicate_groups.push(DuplicateResourceGroup {
                hash,
                size_bytes,
                reclaimable_bytes: group_reclaimable,
                files: group_files,
            });
        }
    }

    duplicate_groups.sort_by_key(|group| std::cmp::Reverse(group.reclaimable_bytes));

    Ok(ResourceDedupeReport {
        scanned_files,
        duplicate_groups,
        total_duplicate_files,
        reclaimable_bytes,
        noop_switches,
    })
}

pub fn prune_mod_noop_switches_internal(
    mod_root: &Path,
) -> Result<PruneNoopSwitchesResult, AppError> {
    let mut files = Vec::new();
    collect_files(mod_root, &mut files)?;

    let mut modified_files = 0u32;
    let mut removed_sections = 0u32;
    let mut backup_files = Vec::new();

    for path in files {
        if !is_ini_file(&path) {
            continue;
        }
        let (removed, backup) = prune_ini_file(&path)?;
        if removed > 0 {
            modified_files += 1;
            removed_sections += removed;
            if let Some(backup_path) = backup {
                let rel = backup_path
                    .strip_prefix(mod_root)
                    .unwrap_or(&backup_path)
                    .to_string_lossy()
                    .replace('\\', "/");
                backup_files.push(rel);
            }
        }
    }

    Ok(PruneNoopSwitchesResult {
        modified_files,
        removed_sections,
        backup_files,
    })
}

#[specta::specta]
#[tauri::command]
pub async fn scan_mod_resource_dedupe(
    config: State<'_, ConfigService>,
    game_id: String,
    folder_path: String,
) -> Result<ResourceDedupeReport, AppError> {
    let mod_root = validate_path(&config, &game_id, &folder_path)?.into_path_buf();
    if !mod_root.is_dir() {
        return Err(AppError::Validation(
            "Resource dedupe target must be a mod folder".to_string(),
        ));
    }
    tokio::task::spawn_blocking(move || scan_mod_resources_internal(&mod_root)).await?
}

#[specta::specta]
#[tauri::command]
pub async fn prune_mod_noop_switches(
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, WatcherState>,
    game_id: String,
    folder_path: String,
) -> Result<PruneNoopSwitchesResult, AppError> {
    let mod_root = validate_path(&config, &game_id, &folder_path)?.into_path_buf();
    if !mod_root.is_dir() {
        return Err(AppError::Validation(
            "No-op switch prune target must be a mod folder".to_string(),
        ));
    }
    let _guard = op_lock
        .acquire_exempt(MutationExemption::PreviewFile)
        .await?;
    let _watcher_guard = watcher.suppressor.suppress_paths([&mod_root]);
    tokio::task::spawn_blocking(move || prune_mod_noop_switches_internal(&mod_root)).await?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_duplicate_resources_and_noop_switches() {
        let dir = tempfile::tempdir().expect("tempdir");
        fs::write(dir.path().join("a.dds"), b"DDS identical payload").unwrap();
        fs::write(dir.path().join("b.dds"), b"DDS identical payload").unwrap();
        fs::write(dir.path().join("c.dds"), b"DDS unique payload 123").unwrap();
        fs::write(
            dir.path().join("mod.ini"),
            "[KeyEmpty]\n\n[KeyNoopCycle]\nkey = k\ntype = cycle\n$swap = 1, 1, 1\n\n[KeyValid]\nkey = j\ntype = cycle\n$swap = 0, 1\n",
        )
        .unwrap();

        let report = scan_mod_resources_internal(dir.path()).expect("scan");
        assert_eq!(report.scanned_files, 3);
        assert_eq!(report.duplicate_groups.len(), 1);
        assert_eq!(report.total_duplicate_files, 1);
        assert_eq!(report.noop_switches.len(), 2);

        let pruned = prune_mod_noop_switches_internal(dir.path()).expect("prune");
        assert_eq!(pruned.modified_files, 1);
        assert_eq!(pruned.removed_sections, 2);
        let after = fs::read_to_string(dir.path().join("mod.ini")).unwrap();
        assert!(!after.contains("[KeyEmpty]"));
        assert!(!after.contains("[KeyNoopCycle]"));
        assert!(after.contains("[KeyValid]"));
    }
}
