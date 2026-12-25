use super::persist_upgrade::collect_mod_ini_groups;
use super::{
    inspect_mod_preferences_with_index, save_mod_preferences_to_ini, ModPreferenceUpdateEntry,
    ModPreferenceVarDto,
};
use crate::modules::library::application::ini::persist_stash::{
    capture_mod_user_ini_stash_with_index, live_helper_path, mod_stash_path,
    sync_existing_live_state_helper,
};
use crate::modules::library::application::ini::user_ini::NamespaceIndex;
use crate::modules::workspace::api::domain::normalizer::is_disabled_folder;
use crate::shared::errors::AppError;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct SaveStateVarDiffDto {
    pub mod_name: String,
    pub ini_rel_path: String,
    pub var_name: String,
    pub old_value: String,
    pub new_value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct BulkSaveStateReportDto {
    pub scanned_mods: u32,
    pub affected_mods: u32,
    pub changed_vars: u32,
    pub updated_files: u32,
    pub updated_vars: u32,
    pub skipped_files: Vec<String>,
    pub diffs: Vec<SaveStateVarDiffDto>,
}

fn is_path_enabled_under_mods(mods_path: &Path, candidate: &Path) -> bool {
    let rel = candidate.strip_prefix(mods_path).unwrap_or(candidate);
    !rel.components().any(|component| match component {
        std::path::Component::Normal(name) => is_disabled_folder(&name.to_string_lossy()),
        _ => false,
    })
}

fn build_save_entries(
    vars: &[ModPreferenceVarDto],
) -> Vec<(ModPreferenceUpdateEntry, &ModPreferenceVarDto)> {
    let mut name_counts: HashMap<String, usize> = HashMap::new();
    for var in vars {
        let lower = var.var_name.to_ascii_lowercase();
        *name_counts.entry(lower).or_insert(0) += 1;
    }

    let mut entries = Vec::new();
    for var in vars {
        let cur = var.current_value.trim();
        let def = var.default_value.trim();
        if cur == def {
            continue;
        }
        let key = if let Some(raw) = var.raw_user_ini_key.as_deref() {
            raw.to_string()
        } else if let Some(rel) = var.ini_rel_path.as_deref() {
            format!("{rel}::{}", var.var_name)
        } else if name_counts
            .get(&var.var_name.to_ascii_lowercase())
            .copied()
            .unwrap_or(0)
            > 1
        {
            continue;
        } else {
            var.var_name.clone()
        };
        entries.push((
            ModPreferenceUpdateEntry {
                key,
                value: cur.to_string(),
            },
            var,
        ));
    }
    entries
}

type ModPendingDiffsEntry = (
    PathBuf,
    String,
    Vec<(ModPreferenceUpdateEntry, SaveStateVarDiffDto)>,
);

fn collect_active_mods_with_pending_diffs(
    instance_path: Option<&Path>,
    mods_path: &Path,
    target_roots: Option<&[PathBuf]>,
    ns_index: &NamespaceIndex,
) -> Result<(u32, Vec<ModPendingDiffsEntry>), AppError> {
    let mod_folders: Vec<PathBuf> = if let Some(roots) = target_roots {
        let mut unique = std::collections::BTreeSet::new();
        for root in roots {
            if root.is_dir() && root.starts_with(mods_path) {
                unique.insert(root.clone());
            }
        }
        unique.into_iter().collect()
    } else {
        collect_mod_ini_groups(mods_path)?.into_keys().collect()
    };

    let mut scanned_active = 0u32;
    let mut pending_mods = Vec::new();

    for mod_folder in mod_folders {
        if !is_path_enabled_under_mods(mods_path, &mod_folder) {
            continue;
        }
        scanned_active += 1;
        let Ok(prefs) =
            inspect_mod_preferences_with_index(instance_path, mods_path, &mod_folder, ns_index)
        else {
            continue;
        };
        let entries = build_save_entries(&prefs.variables);
        if entries.is_empty() {
            continue;
        }
        let mod_name = mod_folder
            .strip_prefix(mods_path)
            .unwrap_or(&mod_folder)
            .to_string_lossy()
            .replace('\\', "/");
        let items = entries
            .into_iter()
            .map(|(entry, var)| {
                let diff = SaveStateVarDiffDto {
                    mod_name: mod_name.clone(),
                    ini_rel_path: var.ini_rel_path.clone().unwrap_or_default(),
                    var_name: var.var_name.clone(),
                    old_value: var.default_value.clone(),
                    new_value: var.current_value.clone(),
                };
                (entry, diff)
            })
            .collect();
        pending_mods.push((mod_folder, mod_name, items));
    }

    Ok((scanned_active, pending_mods))
}

/// Inspect every enabled mod under `mods_path` (or only `target_roots`) and report variables whose
/// live/active value differs from the INI `[Constants]` default without modifying any files on disk.
pub fn scan_active_mods_save_diff(
    instance_path: Option<&Path>,
    mods_path: &Path,
) -> Result<BulkSaveStateReportDto, AppError> {
    scan_active_mods_save_diff_for_roots(instance_path, mods_path, None)
}

pub fn scan_active_mods_save_diff_for_roots(
    instance_path: Option<&Path>,
    mods_path: &Path,
    target_roots: Option<&[PathBuf]>,
) -> Result<BulkSaveStateReportDto, AppError> {
    let ns_index = NamespaceIndex::build(mods_path);
    let (scanned_mods, pending_mods) =
        collect_active_mods_with_pending_diffs(instance_path, mods_path, target_roots, &ns_index)?;
    let affected_mods = pending_mods.len() as u32;
    let mut diffs = Vec::new();
    for (_, _, items) in pending_mods {
        for (_, diff) in items {
            diffs.push(diff);
        }
    }
    let changed_vars = diffs.len() as u32;

    Ok(BulkSaveStateReportDto {
        scanned_mods,
        affected_mods,
        changed_vars,
        updated_files: 0,
        updated_vars: 0,
        skipped_files: Vec::new(),
        diffs,
    })
}

/// Bake active/live variable values permanently as `global persist` defaults into every affected
/// enabled mod under `mods_path`, keeping `.emmm.orig`/`.bak` backups, live helpers, and stashes synced.
pub fn save_all_active_mods_preferences(
    instance_path: Option<&Path>,
    mods_path: &Path,
) -> Result<(BulkSaveStateReportDto, Vec<PathBuf>), AppError> {
    save_all_active_mods_preferences_for_roots(instance_path, mods_path, None)
}

pub fn save_all_active_mods_preferences_for_roots(
    instance_path: Option<&Path>,
    mods_path: &Path,
    target_roots: Option<&[PathBuf]>,
) -> Result<(BulkSaveStateReportDto, Vec<PathBuf>), AppError> {
    let ns_index = NamespaceIndex::build(mods_path);
    let (scanned_mods, pending_mods) =
        collect_active_mods_with_pending_diffs(instance_path, mods_path, target_roots, &ns_index)?;
    let affected_mods = pending_mods.len() as u32;
    let mut changed_vars = 0u32;
    let mut updated_files = 0u32;
    let mut updated_vars = 0u32;
    let mut skipped_files = Vec::new();
    let mut diffs = Vec::new();
    let mut touched_paths = Vec::new();

    for (mod_folder, mod_name, items) in pending_mods {
        let entries: Vec<ModPreferenceUpdateEntry> =
            items.iter().map(|(entry, _)| entry.clone()).collect();
        changed_vars += items.len() as u32;
        match save_mod_preferences_to_ini(instance_path, mods_path, &mod_folder, &entries) {
            Ok((vars_written, mod_touched)) => {
                updated_files += mod_touched.len() as u32;
                updated_vars += vars_written;
                touched_paths.extend(mod_touched);
                if live_helper_path(&mod_folder).is_file()
                    && sync_existing_live_state_helper(instance_path, &mod_folder).unwrap_or(false)
                {
                    touched_paths.push(live_helper_path(&mod_folder));
                }
                if let Some(inst) = instance_path.filter(|p| !p.as_os_str().is_empty()) {
                    if mod_stash_path(&mod_folder).is_file() {
                        let _ = capture_mod_user_ini_stash_with_index(
                            inst,
                            mods_path,
                            &mod_folder,
                            false,
                            &ns_index,
                        );
                    }
                }
                for (_, diff) in items {
                    diffs.push(diff);
                }
            }
            Err(_) => {
                skipped_files.push(mod_name);
            }
        }
    }

    Ok((
        BulkSaveStateReportDto {
            scanned_mods,
            affected_mods,
            changed_vars,
            updated_files,
            updated_vars,
            skipped_files,
            diffs,
        },
        touched_paths,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    #[test]
    fn scans_and_bakes_active_mods_while_skipping_disabled_mods() {
        let temp = TempDir::new().unwrap();
        let instance = temp.path();
        let mods = instance.join("Mods");
        let active_mod = mods.join("Character").join("Banji");
        let disabled_mod = mods.join("Character").join("DISABLED OldMod");
        fs::create_dir_all(&active_mod).unwrap();
        fs::create_dir_all(&disabled_mod).unwrap();

        fs::write(
            active_mod.join("banji.ini"),
            "[Constants]\r\nglobal persist $swapkey0 = 0\r\nglobal persist $swapkey1 = 1\r\n\r\n[KeySwap]\r\nkey = 1\r\n$swapkey0 = 0, 1\r\n",
        )
        .unwrap();
        fs::write(
            disabled_mod.join("old.ini"),
            "[Constants]\r\nglobal persist $swapkey0 = 0\r\n\r\n[KeySwap]\r\nkey = 1\r\n$swapkey0 = 0, 1\r\n",
        )
        .unwrap();
        fs::write(
            instance.join("d3dx_user.ini"),
            "[Constants]\r\n$\\mods\\character\\banji\\banji.ini\\swapkey0 = 1\r\n$\\mods\\character\\oldmod\\old.ini\\swapkey0 = 2\r\n",
        )
        .unwrap();

        let preview = scan_active_mods_save_diff(Some(instance), &mods).unwrap();
        assert_eq!(preview.scanned_mods, 1);
        assert_eq!(preview.affected_mods, 1);
        assert_eq!(preview.changed_vars, 1);
        assert_eq!(preview.diffs.len(), 1);
        assert_eq!(preview.diffs[0].mod_name, "Character/Banji");
        assert_eq!(preview.diffs[0].ini_rel_path, "banji.ini");
        assert_eq!(preview.diffs[0].var_name, "$swapkey0");
        assert_eq!(preview.diffs[0].old_value, "0");
        assert_eq!(preview.diffs[0].new_value, "1");

        // Scan must not modify INI on disk.
        let before_ini = fs::read_to_string(active_mod.join("banji.ini")).unwrap();
        assert!(before_ini.contains("global persist $swapkey0 = 0"));

        let (applied, touched) = save_all_active_mods_preferences(Some(instance), &mods).unwrap();
        assert_eq!(applied.updated_files, 1);
        assert_eq!(applied.updated_vars, 1);
        assert_eq!(touched.len(), 1);
        let after_ini = fs::read_to_string(active_mod.join("banji.ini")).unwrap();
        assert!(after_ini.contains("global persist $swapkey0 = 1"));
        assert!(active_mod.join("banji.ini.emmm.orig").is_file());

        // Disabled mod was never touched.
        let disabled_ini = fs::read_to_string(disabled_mod.join("old.ini")).unwrap();
        assert!(disabled_ini.contains("global persist $swapkey0 = 0"));
    }
}
