//! Safe Junk & Orphan Asset Cleaner that ALWAYS sends removed files to the OS Recycle Bin.
//!
//! - `junk`: `*.bak`, `*.tmp`, `*.part`, and leftover `.zip`/`.rar`/`.7z` inside a mod folder.
//! - `orphan`: `.psd`/`.blend` source files and `.dds`/`.buf` files not mentioned in ANY `.ini`
//!   file inside that mod (including `DISABLED*.ini`). Never checked by default in UI.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use walkdir::WalkDir;

use crate::modules::workspace::api::scanner::core::walker;
use crate::platform::fs::recycle_bin::move_path_to_recycle_bin;
use crate::shared::errors::AppError;
use crate::shared::path_key::exact_location_key_for_path;

const MAX_INI_BYTES: u64 = 4 * 1024 * 1024;
const MAX_REPORT_ITEMS: usize = 2_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum JunkOrphanKind {
    Junk,
    Orphan,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct JunkOrphanItemDto {
    pub path: String,
    pub rel_path: String,
    pub mod_name: String,
    pub kind: JunkOrphanKind,
    pub reason: String,
    #[specta(type = f64)]
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct JunkOrphanReportDto {
    pub items: Vec<JunkOrphanItemDto>,
    #[specta(type = f64)]
    pub total_junk_bytes: u64,
    #[specta(type = f64)]
    pub total_orphan_bytes: u64,
    pub hidden_unsafe_count: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct JunkOrphanTrashResultDto {
    pub trashed_count: u32,
    #[specta(type = f64)]
    pub freed_bytes: u64,
    pub skipped_count: u32,
    pub errors: Vec<String>,
}

fn is_junk_file(name_lower: &str) -> bool {
    // Dedicated Texture Backup Cleanup handles `.dds.bak`; keep `.ini.bak` intact for INI recovery.
    if name_lower.ends_with(".dds.bak") || name_lower.ends_with(".ini.bak") {
        return false;
    }
    name_lower.ends_with(".bak")
        || name_lower.ends_with(".tmp")
        || name_lower.ends_with(".part")
        || name_lower.ends_with(".zip")
        || name_lower.ends_with(".rar")
        || name_lower.ends_with(".7z")
}

fn collect_ini_asset_tokens(ini_content: &str, out: &mut HashSet<String>) {
    for raw_line in ini_content.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with(';') {
            continue;
        }
        let code = trimmed.split(';').next().unwrap_or(trimmed);
        for token in code.split(['/', '\\', '=', '"', '\'', '\t', ',']) {
            let cleaned = token.trim().to_ascii_lowercase();
            if cleaned.ends_with(".dds") || cleaned.ends_with(".buf") {
                out.insert(cleaned);
            }
        }
    }
}

fn is_source_artifact(name_lower: &str) -> bool {
    name_lower.ends_with(".psd") || name_lower.ends_with(".blend")
}

fn is_referenceable_asset(name_lower: &str) -> bool {
    name_lower.ends_with(".dds") || name_lower.ends_with(".buf")
}

fn scan_mod_junk_orphans(
    canonical_root: &Path,
    mod_dir: &Path,
    mod_name: &str,
    reported_count: &AtomicUsize,
    items: &mut Vec<JunkOrphanItemDto>,
) {
    let mut ini_tokens = HashSet::new();
    let mut ini_scan_incomplete = false;
    let mut files = Vec::new();

    for entry in WalkDir::new(mod_dir)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            e.depth() == 0
                || !e.file_type().is_dir()
                || !e.file_name().to_string_lossy().starts_with('.')
        })
        .filter_map(Result::ok)
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let name_lower = entry.file_name().to_string_lossy().to_ascii_lowercase();
        let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
        if name_lower.ends_with(".ini") {
            if size_bytes > MAX_INI_BYTES {
                ini_scan_incomplete = true;
                log::warn!(
                    "Skipping orphan classification for mod '{mod_name}': INI '{}' exceeds {} bytes",
                    path.display(),
                    MAX_INI_BYTES
                );
                continue;
            }
            let read_result = fs::File::open(path).and_then(|file| {
                let mut bytes = Vec::new();
                file.take(MAX_INI_BYTES + 1).read_to_end(&mut bytes)?;
                Ok(bytes)
            });
            match read_result {
                Ok(bytes) if bytes.len() as u64 <= MAX_INI_BYTES => {
                    let (content, _had_bom, _clean) =
                        crate::modules::library::api::ini::encoding::decode_ini_bytes(&bytes);
                    collect_ini_asset_tokens(&content, &mut ini_tokens);
                }
                Ok(_) => {
                    ini_scan_incomplete = true;
                    log::warn!(
                        "Skipping orphan classification for mod '{mod_name}': INI '{}' exceeded {} bytes during read",
                        path.display(),
                        MAX_INI_BYTES
                    );
                }
                Err(err) => {
                    ini_scan_incomplete = true;
                    log::warn!(
                        "Skipping orphan classification for mod '{mod_name}': failed to read INI '{}': {err}",
                        path.display()
                    );
                }
            }
            continue;
        }
        files.push((path.to_path_buf(), name_lower, size_bytes));
    }

    for (path, name_lower, size_bytes) in files {
        if reported_count.load(Ordering::Relaxed) >= MAX_REPORT_ITEMS {
            break;
        }
        let rel_path = path
            .strip_prefix(canonical_root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");

        if is_junk_file(&name_lower) {
            if !try_reserve_report_slot(reported_count) {
                break;
            }
            items.push(JunkOrphanItemDto {
                path: path.to_string_lossy().into_owned(),
                rel_path,
                mod_name: mod_name.to_string(),
                kind: JunkOrphanKind::Junk,
                reason: "junk_file".to_string(),
                size_bytes,
            });
            continue;
        }
        if is_source_artifact(&name_lower) {
            if !try_reserve_report_slot(reported_count) {
                break;
            }
            items.push(JunkOrphanItemDto {
                path: path.to_string_lossy().into_owned(),
                rel_path,
                mod_name: mod_name.to_string(),
                kind: JunkOrphanKind::Orphan,
                reason: "source_artifact".to_string(),
                size_bytes,
            });
            continue;
        }
        if is_referenceable_asset(&name_lower) {
            // Avoid false-positive orphan flags if any `.ini` in this mod was unreadable or truncated.
            if ini_scan_incomplete {
                continue;
            }
            let file_name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if !file_name.is_empty() && !ini_tokens.contains(&file_name) {
                if !try_reserve_report_slot(reported_count) {
                    break;
                }
                items.push(JunkOrphanItemDto {
                    path: path.to_string_lossy().into_owned(),
                    rel_path,
                    mod_name: mod_name.to_string(),
                    kind: JunkOrphanKind::Orphan,
                    reason: "unreferenced_asset".to_string(),
                    size_bytes,
                });
            }
        }
    }
}

fn try_reserve_report_slot(counter: &AtomicUsize) -> bool {
    counter
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
            (current < MAX_REPORT_ITEMS).then_some(current + 1)
        })
        .is_ok()
}

pub fn scan_junk_orphans_blocking(
    mods_root: &Path,
    path_to_mod: &HashMap<String, (String, bool)>,
    safe_mode_active: bool,
) -> Result<JunkOrphanReportDto, AppError> {
    let canonical_root = mods_root
        .canonicalize()
        .map_err(|e| AppError::NotFound(format!("Mods root unavailable: {e}")))?;
    let candidates = walker::scan_mod_folders(&canonical_root)?;
    let reported_count = AtomicUsize::new(0);
    let hidden_unsafe_count = AtomicUsize::new(0);

    let per_mod_items: Vec<Vec<JunkOrphanItemDto>> = candidates
        .into_par_iter()
        .filter_map(|candidate| {
            let key = exact_location_key_for_path(&candidate.path);
            let is_safe = path_to_mod.get(&key).map(|(_, safe)| *safe).unwrap_or(true);
            if safe_mode_active && !is_safe {
                hidden_unsafe_count.fetch_add(1, Ordering::Relaxed);
                return None;
            }
            if reported_count.load(Ordering::Relaxed) >= MAX_REPORT_ITEMS {
                return None;
            }
            let mut local_items = Vec::new();
            scan_mod_junk_orphans(
                &canonical_root,
                &candidate.path,
                &candidate.display_name,
                &reported_count,
                &mut local_items,
            );
            Some(local_items)
        })
        .collect();

    let mut items: Vec<JunkOrphanItemDto> = per_mod_items.into_iter().flatten().collect();
    let hidden_unsafe_count = hidden_unsafe_count.load(Ordering::Relaxed) as u32;

    items.sort_by(|a, b| {
        b.size_bytes
            .cmp(&a.size_bytes)
            .then_with(|| a.rel_path.cmp(&b.rel_path))
    });
    let total_junk_bytes = items
        .iter()
        .filter(|i| i.kind == JunkOrphanKind::Junk)
        .fold(0_u64, |acc, i| acc.saturating_add(i.size_bytes));
    let total_orphan_bytes = items
        .iter()
        .filter(|i| i.kind == JunkOrphanKind::Orphan)
        .fold(0_u64, |acc, i| acc.saturating_add(i.size_bytes));

    Ok(JunkOrphanReportDto {
        items,
        total_junk_bytes,
        total_orphan_bytes,
        hidden_unsafe_count,
    })
}

pub async fn scan_junk_orphans(
    db: &SqlitePool,
    mods_root: &Path,
    game_id: &str,
    safe_mode_active: bool,
) -> Result<JunkOrphanReportDto, AppError> {
    let path_to_mod =
        crate::modules::duplicates::application::load_mod_path_map(db, mods_root, game_id).await?;
    let root = mods_root.to_path_buf();
    tokio::task::spawn_blocking(move || {
        scan_junk_orphans_blocking(&root, &path_to_mod, safe_mode_active)
    })
    .await
    .map_err(|err| AppError::Io(format!("Junk/orphan scan failed: {err}")))?
}

/// Validates every requested path is a regular non-`.ini` file inside `mods_root`
/// (and outside unsafe mods when Safe Mode is active), then moves it to the OS Recycle Bin.
pub fn trash_junk_orphans_blocking(
    mods_root: &Path,
    paths: &[String],
    unsafe_roots: &HashSet<std::path::PathBuf>,
) -> Result<JunkOrphanTrashResultDto, AppError> {
    let canonical_root = mods_root
        .canonicalize()
        .map_err(|e| AppError::NotFound(format!("Mods root unavailable: {e}")))?;
    let mut result = JunkOrphanTrashResultDto::default();
    let mut seen = HashSet::new();

    for raw in paths {
        let p = Path::new(raw);
        let Ok(canon) = p.canonicalize() else {
            result.skipped_count = result.skipped_count.saturating_add(1);
            continue;
        };
        if !seen.insert(canon.clone()) {
            continue;
        }
        if !canon.starts_with(&canonical_root) || canon == canonical_root || !canon.is_file() {
            result.skipped_count = result.skipped_count.saturating_add(1);
            continue;
        }
        if fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink()) {
            result.skipped_count = result.skipped_count.saturating_add(1);
            continue;
        }
        if canon
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("ini"))
        {
            result.skipped_count = result.skipped_count.saturating_add(1);
            continue;
        }
        if unsafe_roots.iter().any(|u| canon.starts_with(u)) {
            result.skipped_count = result.skipped_count.saturating_add(1);
            continue;
        }
        let size = fs::metadata(&canon).map(|m| m.len()).unwrap_or(0);
        match move_path_to_recycle_bin(&canon) {
            Ok(()) => {
                result.trashed_count = result.trashed_count.saturating_add(1);
                result.freed_bytes = result.freed_bytes.saturating_add(size);
            }
            Err(err) => {
                result.errors.push(format!("{}: {err}", canon.display()));
            }
        }
    }

    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_junk_and_unreferenced_orphans_without_touching_referenced_assets() {
        let dir = tempfile::tempdir().unwrap();
        let mod_dir = dir.path().join("HeroMod");
        fs::create_dir_all(&mod_dir).unwrap();
        fs::write(
            mod_dir.join("mod.ini"),
            "[ResourceBody]\nfilename = mybody.dds\n; filename = commented.dds\nfilename = used.dds\n",
        )
        .unwrap();
        fs::write(mod_dir.join("mybody.dds"), vec![1_u8; 512]).unwrap();
        fs::write(mod_dir.join("body.dds"), vec![1_u8; 512]).unwrap();
        fs::write(mod_dir.join("commented.dds"), vec![1_u8; 512]).unwrap();
        fs::write(mod_dir.join("used.dds"), vec![1_u8; 1024]).unwrap();
        fs::write(mod_dir.join("unused.dds"), vec![2_u8; 2048]).unwrap();
        fs::write(mod_dir.join("old.dds.bak"), vec![3_u8; 512]).unwrap();
        fs::write(mod_dir.join("mod.ini.bak"), vec![3_u8; 256]).unwrap();
        fs::write(mod_dir.join("temp.tmp"), vec![3_u8; 512]).unwrap();
        fs::write(mod_dir.join("leftover.zip"), vec![4_u8; 768]).unwrap();
        fs::write(mod_dir.join("source.psd"), vec![5_u8; 4096]).unwrap();

        let report = scan_junk_orphans_blocking(dir.path(), &HashMap::new(), false).unwrap();
        let names: Vec<&str> = report.items.iter().map(|i| i.rel_path.as_str()).collect();
        assert!(!names.contains(&"HeroMod/used.dds"));
        assert!(!names.contains(&"HeroMod/mybody.dds"));
        assert!(!names.contains(&"HeroMod/old.dds.bak"));
        assert!(!names.contains(&"HeroMod/mod.ini.bak"));
        // Exact token match catches `body.dds` even when `mybody.dds` exists, and ignores `; commented.dds`.
        assert!(names.contains(&"HeroMod/body.dds"));
        assert!(names.contains(&"HeroMod/commented.dds"));
        assert!(names.contains(&"HeroMod/unused.dds"));
        assert!(names.contains(&"HeroMod/temp.tmp"));
        assert!(names.contains(&"HeroMod/leftover.zip"));
        assert!(names.contains(&"HeroMod/source.psd"));
        assert_eq!(report.total_junk_bytes, 512 + 768);
        assert_eq!(report.total_orphan_bytes, 512 + 512 + 2048 + 4096);
    }

    #[test]
    fn decodes_utf16_ini_and_skips_unreferenced_orphans_when_ini_exceeds_limit() {
        let dir = tempfile::tempdir().unwrap();
        let utf16_mod = dir.path().join("Utf16Mod");
        fs::create_dir_all(&utf16_mod).unwrap();
        let text = "[Resource]\nfilename = tex_utf16.dds\n";
        let mut utf16_bytes = vec![0xFF, 0xFE];
        for unit in text.encode_utf16() {
            utf16_bytes.extend_from_slice(&unit.to_le_bytes());
        }
        fs::write(utf16_mod.join("mod.ini"), utf16_bytes).unwrap();
        fs::write(utf16_mod.join("tex_utf16.dds"), vec![1_u8; 512]).unwrap();
        fs::write(utf16_mod.join("unused_utf16.dds"), vec![1_u8; 256]).unwrap();

        let big_mod = dir.path().join("BigIniMod");
        fs::create_dir_all(&big_mod).unwrap();
        fs::write(big_mod.join("mod.ini"), "[Resource]\nfilename = base.dds\n").unwrap();
        let mut oversized = b"[TextureOverride]\nhash = 12345678\n".to_vec();
        oversized.resize((MAX_INI_BYTES as usize) + 16, b';');
        fs::write(big_mod.join("huge.ini"), oversized).unwrap();
        fs::write(big_mod.join("maybe_used.dds"), vec![1_u8; 512]).unwrap();
        fs::write(big_mod.join("leftover.tmp"), vec![1_u8; 128]).unwrap();

        let report = scan_junk_orphans_blocking(dir.path(), &HashMap::new(), false).unwrap();
        let names: Vec<&str> = report.items.iter().map(|i| i.rel_path.as_str()).collect();
        assert!(!names.contains(&"Utf16Mod/tex_utf16.dds"));
        assert!(names.contains(&"Utf16Mod/unused_utf16.dds"));
        assert!(!names.contains(&"BigIniMod/maybe_used.dds"));
        assert!(names.contains(&"BigIniMod/leftover.tmp"));
    }
}
