use crate::modules::discover::domain::{UpdateCarryoverOptions, UpdateCarryoverSummaryDto};
use crate::modules::library::api::ini::document::{list_ini_files, read_ini_document};
use crate::modules::library::api::ini::write::save_ini_with_updates;
use crate::modules::library::api::mods::info_json::{read_info_json, write_info_json, ModInfo};
use crate::modules::workspace::api::scanner::core::thumbnail::{
    is_image_file, list_preview_images,
};
use crate::platform::images::thumbnail_cache::ThumbnailCache;
use crate::shared::errors::AppError;
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

/// Preserve `info.json`, custom preview thumbnails, and matching `[Key*]` bindings
/// from the backed-up previous mod folder into the freshly updated mod folder.
pub fn apply_update_carryover(
    backup_payload_dir: &Path,
    new_mod_dir: &Path,
    updated_version: Option<&str>,
    options: &UpdateCarryoverOptions,
) -> Result<UpdateCarryoverSummaryDto, AppError> {
    let mut summary = UpdateCarryoverSummaryDto::default();

    if options.preserve_info_json {
        match carryover_info_json(backup_payload_dir, new_mod_dir, updated_version) {
            Ok(preserved) => summary.preserved_info_json = preserved,
            Err(err) => {
                log::warn!(
                    "Update carry-over could not preserve info.json in '{}': {err}",
                    new_mod_dir.display()
                );
            }
        }
    }

    if options.preserve_custom_preview {
        match carryover_custom_preview(backup_payload_dir, new_mod_dir) {
            Ok(preserved) => summary.preserved_custom_preview = preserved,
            Err(err) => {
                log::warn!(
                    "Update carry-over could not preserve custom preview in '{}': {err}",
                    new_mod_dir.display()
                );
            }
        }
    }

    if options.preserve_ini_keybinds {
        match carryover_ini_keybinds(backup_payload_dir, new_mod_dir) {
            Ok((carried, conflicts)) => {
                summary.carried_ini_keybinds = carried;
                summary.skipped_ini_conflicts = conflicts;
            }
            Err(err) => {
                log::warn!(
                    "Update carry-over could not transfer INI keybinds in '{}': {err}",
                    new_mod_dir.display()
                );
            }
        }
        if let Err(err) = carryover_mod_state_stash(backup_payload_dir, new_mod_dir) {
            log::warn!(
                "Update carry-over could not transfer saved INI state stash in '{}': {err}",
                new_mod_dir.display()
            );
        }
    }

    Ok(summary)
}

fn carryover_mod_state_stash(
    backup_payload_dir: &Path,
    new_mod_dir: &Path,
) -> Result<(), AppError> {
    let source =
        crate::modules::library::api::ini::persist_stash::mod_stash_path(backup_payload_dir);
    let Ok(meta) = fs::symlink_metadata(&source) else {
        return Ok(());
    };
    if !meta.is_file() || meta.file_type().is_symlink() {
        return Ok(());
    }
    let dest = crate::modules::library::api::ini::persist_stash::mod_stash_path(new_mod_dir);
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    if !dest.exists() {
        fs::copy(&source, &dest)?;
    }
    Ok(())
}

fn carryover_info_json(
    backup_payload_dir: &Path,
    new_mod_dir: &Path,
    updated_version: Option<&str>,
) -> Result<bool, AppError> {
    let old_info = match read_info_json(backup_payload_dir) {
        Ok(Some(info)) => info,
        Ok(None) => return Ok(false),
        Err(err) => {
            log::warn!(
                "Update carry-over skipped malformed backed-up info.json in '{}': {err}",
                backup_payload_dir.display()
            );
            return Ok(false);
        }
    };

    let existing_new = read_info_json(new_mod_dir).ok().flatten();
    let mut merged = merge_mod_info(old_info, existing_new, updated_version);

    // Keep legacy version normalized cleanly when no new version was published.
    if merged.version.trim().is_empty() {
        merged.version = "1.0".to_string();
    }

    write_info_json(new_mod_dir, &merged)
        .map_err(|err| AppError::Io(format!("Failed to write carried-over info.json: {err}")))?;
    Ok(true)
}

fn merge_mod_info(
    old: ModInfo,
    new_upstream: Option<ModInfo>,
    updated_version: Option<&str>,
) -> ModInfo {
    let mut merged = old.clone();

    if let Some(new_ver) = updated_version.map(str::trim).filter(|s| !s.is_empty()) {
        merged.version = new_ver.to_string();
    } else if let Some(upstream) = new_upstream.as_ref() {
        let up_ver = upstream.version.trim();
        if !up_ver.is_empty() && up_ver != "1.0" {
            merged.version = up_ver.to_string();
        }
    }

    if let Some(upstream) = new_upstream.as_ref() {
        for (key, value) in &upstream.metadata {
            merged
                .metadata
                .entry(key.clone())
                .or_insert_with(|| value.clone());
        }
    }

    merged
}

const PREVIEW_VISIBILITY_FILE: &str = ".emmm_preview_visibility.json";

fn carryover_custom_preview(
    backup_payload_dir: &Path,
    new_mod_dir: &Path,
) -> Result<bool, AppError> {
    let mut preserved = false;

    if let Some(custom_preview) = find_root_preview_custom(backup_payload_dir) {
        if let Some(file_name) = custom_preview.file_name() {
            remove_conflicting_preview_customs(new_mod_dir, file_name);
            let dest = new_mod_dir.join(file_name);
            fs::copy(&custom_preview, &dest)?;
            ThumbnailCache::invalidate(&dest);
            preserved = true;
        }
    }

    // Keep secondary user-imported gallery previews (e.g. pasted `preview_<name>.webp`)
    // even when upstream includes a default `preview.<ext>`.
    let existing_names: std::collections::HashSet<String> = fs::read_dir(new_mod_dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            e.path()
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::to_ascii_lowercase)
        })
        .collect();
    for gallery_file in find_secondary_gallery_previews(backup_payload_dir) {
        let Some(file_name) = gallery_file.file_name() else {
            continue;
        };
        let lower_name = file_name.to_string_lossy().to_ascii_lowercase();
        if existing_names.contains(&lower_name) {
            continue;
        }
        let dest = new_mod_dir.join(file_name);
        fs::copy(&gallery_file, &dest)?;
        ThumbnailCache::invalidate(&dest);
        preserved = true;
    }

    let old_vis = backup_payload_dir.join(PREVIEW_VISIBILITY_FILE);
    let new_vis = new_mod_dir.join(PREVIEW_VISIBILITY_FILE);
    if old_vis.is_file() && !new_vis.exists() && fs::copy(&old_vis, &new_vis).is_ok() {
        preserved = true;
    }

    if !preserved && list_preview_images(new_mod_dir).is_empty() {
        if let Some(fallback_preview) = find_root_preview_fallback(backup_payload_dir) {
            if let Some(file_name) = fallback_preview.file_name() {
                let dest = new_mod_dir.join(file_name);
                fs::copy(&fallback_preview, &dest)?;
                ThumbnailCache::invalidate(&dest);
                preserved = true;
            }
        }
    }

    if preserved {
        ThumbnailCache::invalidate_folder(&new_mod_dir.to_string_lossy());
    }

    Ok(preserved)
}

fn remove_conflicting_preview_customs(dir: &Path, keep_file_name: &std::ffi::OsStr) {
    let keep_lower = keep_file_name.to_string_lossy().to_ascii_lowercase();
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() || !is_image_file(&path) {
            continue;
        }
        let is_custom = path
            .file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|stem| stem.eq_ignore_ascii_case("preview_custom"));
        if !is_custom {
            continue;
        }
        let matches_keep = path
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|name| name.to_ascii_lowercase() == keep_lower);
        if !matches_keep {
            let _ = fs::remove_file(&path);
        }
    }
}

fn find_secondary_gallery_previews(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut matches: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && is_image_file(path)
                && path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .is_some_and(|stem| {
                        let lower = stem.to_ascii_lowercase();
                        lower.starts_with("preview_") && lower != "preview_custom"
                    })
        })
        .collect();
    matches.sort();
    matches
}

fn find_root_preview_custom(dir: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    let mut matches: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && is_image_file(path)
                && path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .is_some_and(|stem| stem.eq_ignore_ascii_case("preview_custom"))
        })
        .collect();
    matches.sort();
    matches.into_iter().next()
}

fn find_root_preview_fallback(dir: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    let mut matches: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && is_image_file(path)
                && path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .is_some_and(|stem| {
                        let lower = stem.to_ascii_lowercase();
                        lower == "preview" || lower.starts_with("preview_")
                    })
        })
        .collect();
    matches.sort();
    matches.into_iter().next()
}

fn carryover_ini_keybinds(
    backup_payload_dir: &Path,
    new_mod_dir: &Path,
) -> Result<(u32, Vec<String>), AppError> {
    let old_inis = list_ini_files(backup_payload_dir).unwrap_or_default();
    let new_inis = list_ini_files(new_mod_dir).unwrap_or_default();
    if old_inis.is_empty() || new_inis.is_empty() {
        return Ok((0, Vec::new()));
    }

    let mut new_by_rel: HashMap<String, PathBuf> = HashMap::new();
    let mut new_by_stem: HashMap<String, Vec<PathBuf>> = HashMap::new();
    for path in &new_inis {
        let rel = normalized_rel_key(path, new_mod_dir);
        new_by_rel.insert(rel, path.clone());
        if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
            new_by_stem
                .entry(stem.to_ascii_lowercase())
                .or_default()
                .push(path.clone());
        }
    }

    let mut carried: u32 = 0;
    let mut skipped_sections: BTreeSet<String> = BTreeSet::new();

    for old_path in old_inis {
        let rel = normalized_rel_key(&old_path, backup_payload_dir);
        let target_new_path = new_by_rel.get(&rel).cloned().or_else(|| {
            let stem = old_path.file_stem()?.to_str()?.to_ascii_lowercase();
            let candidates = new_by_stem.get(&stem)?;
            (candidates.len() == 1).then(|| candidates[0].clone())
        });

        let Ok(old_doc) = read_ini_document(&old_path) else {
            continue;
        };
        if old_doc.key_bindings.is_empty() {
            continue;
        }

        let Some(new_path) = target_new_path else {
            for binding in &old_doc.key_bindings {
                skipped_sections.insert(binding.section_name.clone());
            }
            continue;
        };

        let Ok(new_doc) = read_ini_document(&new_path) else {
            for binding in &old_doc.key_bindings {
                skipped_sections.insert(binding.section_name.clone());
            }
            continue;
        };

        let mut updates: Vec<(usize, String)> = Vec::new();
        let mut used_targets = vec![false; new_doc.key_bindings.len()];
        let mut file_carried: u32 = 0;
        let mut touched_sections: Vec<String> = Vec::new();

        for old_binding in &old_doc.key_bindings {
            let section_key = old_binding.section_name.to_ascii_lowercase();
            let Some((new_pos, new_binding)) =
                new_doc
                    .key_bindings
                    .iter()
                    .enumerate()
                    .find(|(idx, candidate)| {
                        !used_targets[*idx]
                            && candidate.section_name.to_ascii_lowercase() == section_key
                    })
            else {
                skipped_sections.insert(old_binding.section_name.clone());
                continue;
            };
            used_targets[new_pos] = true;

            let mut slot_missing = false;
            if let Some(old_val) = old_binding.key.as_deref() {
                let old_trimmed = old_val.trim();
                if let Some(new_idx) = new_binding.key_line_idx {
                    let differs = new_binding
                        .key
                        .as_deref()
                        .map(str::trim)
                        .is_none_or(|cur| !cur.eq_ignore_ascii_case(old_trimmed));
                    if !old_trimmed.is_empty() && differs {
                        if let Some(updated_line) =
                            rewrite_ini_key_assignment(&new_doc.raw_lines[new_idx], old_trimmed)
                        {
                            updates.push((new_idx, updated_line));
                            file_carried = file_carried.saturating_add(1);
                            touched_sections.push(old_binding.section_name.clone());
                        }
                    }
                } else if !old_trimmed.is_empty() {
                    slot_missing = true;
                }
            }

            if let Some(old_back) = old_binding.back.as_deref() {
                let old_trimmed = old_back.trim();
                if let Some(new_back_idx) = new_binding.back_line_idx {
                    let differs = new_binding
                        .back
                        .as_deref()
                        .map(str::trim)
                        .is_none_or(|cur| !cur.eq_ignore_ascii_case(old_trimmed));
                    if !old_trimmed.is_empty() && differs {
                        if let Some(updated_line) = rewrite_ini_key_assignment(
                            &new_doc.raw_lines[new_back_idx],
                            old_trimmed,
                        ) {
                            updates.push((new_back_idx, updated_line));
                            file_carried = file_carried.saturating_add(1);
                            touched_sections.push(old_binding.section_name.clone());
                        }
                    }
                } else if !old_trimmed.is_empty() {
                    slot_missing = true;
                }
            }

            if slot_missing {
                skipped_sections.insert(old_binding.section_name.clone());
            }
        }

        if !updates.is_empty() {
            match save_ini_with_updates(&new_doc, &new_doc.source_hash, &updates) {
                Ok(_) => {
                    carried = carried.saturating_add(file_carried);
                }
                Err(err) => {
                    log::warn!(
                        "Could not carry over keybinds into '{}': {err}",
                        new_path.display()
                    );
                    for sec in touched_sections {
                        skipped_sections.insert(sec);
                    }
                }
            }
        }
    }

    Ok((carried, skipped_sections.into_iter().collect()))
}

fn normalized_rel_key(path: &Path, root: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
        .to_ascii_lowercase()
}

fn rewrite_ini_key_assignment(raw_line: &str, new_value: &str) -> Option<String> {
    let comment_idx = raw_line.find([';', '#']);
    let (code_part, comment_part) = match comment_idx {
        Some(idx) => (&raw_line[..idx], Some(&raw_line[idx..])),
        None => (raw_line, None),
    };
    let eq_idx = code_part.find('=')?;
    let lhs = &code_part[..=eq_idx];
    let after_eq = &code_part[eq_idx + 1..];
    let leading_ws_len = after_eq.len() - after_eq.trim_start().len();
    let leading_ws = if leading_ws_len > 0 {
        &after_eq[..leading_ws_len]
    } else {
        " "
    };
    let trailing_ws_len = after_eq.len() - after_eq.trim_end().len();
    let trailing_ws = if comment_part.is_some() && trailing_ws_len > 0 {
        &after_eq[after_eq.len() - trailing_ws_len..]
    } else {
        ""
    };
    Some(format!(
        "{}{}{}{}{}",
        lhs,
        leading_ws,
        new_value,
        trailing_ws,
        comment_part.unwrap_or("")
    ))
}

#[cfg(test)]
mod tests {
    use super::apply_update_carryover;
    use crate::modules::discover::domain::UpdateCarryoverOptions;
    use crate::modules::library::api::mods::info_json::{
        read_info_json, write_info_json, ModInfo, ThumbnailCrop,
    };
    use std::fs;

    #[test]
    fn preserves_info_custom_preview_and_matching_ini_keybinds() {
        let dir = tempfile::tempdir().unwrap();
        let backup = dir.path().join("backup_payload");
        let new_mod = dir.path().join("new_mod");
        fs::create_dir_all(&backup).unwrap();
        fs::create_dir_all(&new_mod).unwrap();

        let mut old_info = ModInfo::from_folder_name("Ayaka Dress");
        old_info.author = "CustomAuthor".to_string();
        old_info.is_favorite = true;
        old_info.thumbnail_crop = Some(ThumbnailCrop {
            x: 0.25,
            y: 0.75,
            scale: 1.5,
        });
        write_info_json(&backup, &old_info).unwrap();

        fs::write(backup.join("preview_custom.png"), b"custom-png-bytes").unwrap();
        fs::write(new_mod.join("preview.png"), b"stock-png-bytes").unwrap();

        fs::write(
            backup.join("mod.ini"),
            "[KeySwap]\nkey = VK_F8 ; user custom\ntype = cycle\n\n[KeyRemoved]\nkey = p\n",
        )
        .unwrap();
        fs::write(
            new_mod.join("mod.ini"),
            "[KeySwap]\nkey = k ; upstream default\ntype = cycle\n",
        )
        .unwrap();

        let summary = apply_update_carryover(
            &backup,
            &new_mod,
            Some("2.5"),
            &UpdateCarryoverOptions::default(),
        )
        .unwrap();

        assert!(summary.preserved_info_json);
        assert!(summary.preserved_custom_preview);
        assert_eq!(summary.carried_ini_keybinds, 1);
        assert_eq!(summary.skipped_ini_conflicts, vec!["KeyRemoved"]);

        let merged = read_info_json(&new_mod).unwrap().unwrap();
        assert_eq!(merged.author, "CustomAuthor");
        assert!(merged.is_favorite);
        assert_eq!(merged.version, "2.5");
        assert_eq!(merged.thumbnail_crop.unwrap().scale, 1.5);

        assert_eq!(
            fs::read(new_mod.join("preview_custom.png")).unwrap(),
            b"custom-png-bytes"
        );
        let updated_ini = fs::read_to_string(new_mod.join("mod.ini")).unwrap();
        assert!(updated_ini.contains("key = VK_F8 ; upstream default"));
        assert!(new_mod.join("mod.ini.bak").exists());
    }

    #[test]
    fn opt_out_carryover_leaves_upstream_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let backup = dir.path().join("backup");
        let new_mod = dir.path().join("new_mod");
        fs::create_dir_all(&backup).unwrap();
        fs::create_dir_all(&new_mod).unwrap();

        write_info_json(&backup, &ModInfo::from_folder_name("Old")).unwrap();
        fs::write(backup.join("preview_custom.png"), b"old").unwrap();
        fs::write(backup.join("mod.ini"), "[KeySwap]\nkey = VK_F8\n").unwrap();
        fs::write(new_mod.join("mod.ini"), "[KeySwap]\nkey = k\n").unwrap();

        let opts = UpdateCarryoverOptions {
            preserve_info_json: false,
            preserve_custom_preview: false,
            preserve_ini_keybinds: false,
        };
        let summary = apply_update_carryover(&backup, &new_mod, Some("2.0"), &opts).unwrap();
        assert!(!summary.preserved_info_json);
        assert!(!summary.preserved_custom_preview);
        assert_eq!(summary.carried_ini_keybinds, 0);
        assert!(!new_mod.join("info.json").exists());
        assert!(!new_mod.join("preview_custom.png").exists());
        assert!(fs::read_to_string(new_mod.join("mod.ini"))
            .unwrap()
            .contains("key = k"));
    }

    #[test]
    fn carries_multi_binding_section_missing_back_conflict_metadata_and_gallery_previews() {
        let dir = tempfile::tempdir().unwrap();
        let backup = dir.path().join("backup");
        let new_mod = dir.path().join("new_mod");
        fs::create_dir_all(&backup).unwrap();
        fs::create_dir_all(&new_mod).unwrap();

        let mut old_info = ModInfo::from_folder_name("Raiden");
        old_info.metadata.insert("custom".into(), "keep".into());
        write_info_json(&backup, &old_info).unwrap();

        let mut upstream_info = ModInfo::from_folder_name("Raiden");
        upstream_info
            .metadata
            .insert("upstream_tag".into(), "v2".into());
        write_info_json(&new_mod, &upstream_info).unwrap();

        fs::write(backup.join("preview_custom.png"), b"custom").unwrap();
        fs::write(new_mod.join("preview_custom.jpg"), b"old-upstream-custom").unwrap();
        fs::write(backup.join("preview_hair.webp"), b"hair-webp").unwrap();
        fs::write(
            backup.join(".emmm_preview_visibility.json"),
            b"{\"hidden\":[]}",
        )
        .unwrap();
        fs::write(new_mod.join("preview.png"), b"stock").unwrap();

        fs::write(
            backup.join("mod.ini"),
            "[KeySwap]\nkey = VK_F7\nback = VK_F6\nkey = VK_F8\n",
        )
        .unwrap();
        fs::write(new_mod.join("mod.ini"), "[KeySwap]\nkey = 1\nkey = 2\n").unwrap();

        let summary = apply_update_carryover(
            &backup,
            &new_mod,
            Some("2.0"),
            &UpdateCarryoverOptions::default(),
        )
        .unwrap();

        assert_eq!(summary.carried_ini_keybinds, 2);
        assert_eq!(summary.skipped_ini_conflicts, vec!["KeySwap"]);

        let merged = read_info_json(&new_mod).unwrap().unwrap();
        assert_eq!(merged.version, "2.0");
        assert_eq!(
            merged.metadata.get("custom").map(String::as_str),
            Some("keep")
        );
        assert_eq!(
            merged.metadata.get("upstream_tag").map(String::as_str),
            Some("v2")
        );

        assert!(new_mod.join("preview_custom.png").exists());
        assert!(!new_mod.join("preview_custom.jpg").exists());
        assert!(new_mod.join("preview_hair.webp").exists());
        assert!(new_mod.join(".emmm_preview_visibility.json").exists());

        let ini_text = fs::read_to_string(new_mod.join("mod.ini")).unwrap();
        assert!(ini_text.contains("key = VK_F7"));
        assert!(ini_text.contains("key = VK_F8"));
    }

    #[test]
    fn carries_over_emmm_mod_state_stash_when_ini_carryover_enabled() {
        let dir = tempfile::tempdir().unwrap();
        let backup = dir.path().join("backup_payload");
        let new_mod = dir.path().join("new_mod");
        fs::create_dir_all(backup.join(".emmm")).unwrap();
        fs::create_dir_all(&new_mod).unwrap();

        fs::write(
            backup.join(".emmm/mod_state.cfg"),
            br#"{"version":1,"entries":[]}"#,
        )
        .unwrap();

        apply_update_carryover(
            &backup,
            &new_mod,
            Some("2.0"),
            &UpdateCarryoverOptions::default(),
        )
        .unwrap();
        assert!(new_mod.join(".emmm/mod_state.cfg").is_file());
    }
}
