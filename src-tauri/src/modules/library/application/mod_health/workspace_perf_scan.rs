use super::super::ini::document::MAX_PARSEABLE_INI_BYTES;
use super::super::ini::encoding::decode_ini_bytes;
use super::service::perf::{
    compute_perf_profile_from_inputs, count_ini_hooks_in_lines, PerfFileInput,
};
use super::types::{GameHeavyModsReportDto, HeavyModSummaryDto, ModPerfTier};
use crate::shared::errors::AppError;
use rayon::prelude::*;
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

const HELPER_DIR_NAMES: &[&str] = &["buffervalues", "shaderfixes", "shaders"];
const MAX_SCAN_ENTRIES: usize = 50_000;

struct RawModFile {
    absolute_path: PathBuf,
    relative_path: String,
    size_bytes: u64,
    is_ini: bool,
}

fn is_helper_dir(path: &Path, mods_root: &Path) -> bool {
    let Ok(rel) = path.strip_prefix(mods_root) else {
        return false;
    };
    rel.components().any(|component| {
        let Component::Normal(name) = component else {
            return false;
        };
        let lower = name.to_string_lossy().to_ascii_lowercase();
        HELPER_DIR_NAMES.contains(&lower.as_str())
    })
}

fn find_mod_root(dir: &Path, mods_root: &Path, ini_dirs: &HashSet<PathBuf>) -> Option<PathBuf> {
    let mut cursor = dir;
    let mut best: Option<PathBuf> = None;
    loop {
        if ini_dirs.contains(cursor) {
            best = Some(cursor.to_path_buf());
        }
        if cursor == mods_root {
            return best;
        }
        let Some(parent) = cursor.parent() else {
            return best;
        };
        cursor = parent;
    }
}

fn collect_active_files(mods_root: &Path) -> (Vec<RawModFile>, HashSet<PathBuf>) {
    let mut files: Vec<RawModFile> = Vec::new();
    let mut ini_dirs: HashSet<PathBuf> = HashSet::new();

    super::active_walk::walk_active_tree(
        mods_root,
        MAX_SCAN_ENTRIES,
        false,
        |dir| !is_helper_dir(dir, mods_root),
        |item| {
            let ext = item
                .path
                .extension()
                .and_then(|e| e.to_str())
                .map(str::to_ascii_lowercase)
                .unwrap_or_default();
            let is_ini = ext == "ini" && !item.file_name.eq_ignore_ascii_case("desktop.ini");
            let is_asset = matches!(ext.as_str(), "dds" | "buf" | "ib");
            if !is_ini && !is_asset {
                return;
            }
            let Ok(meta) = item.entry.metadata() else {
                return;
            };
            if is_ini {
                if let Some(parent) = item.path.parent() {
                    ini_dirs.insert(parent.to_path_buf());
                }
            }
            let rel = item
                .path
                .strip_prefix(mods_root)
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or(item.file_name);
            files.push(RawModFile {
                absolute_path: item.path,
                relative_path: rel,
                size_bytes: meta.len(),
                is_ini,
            });
        },
    );

    (files, ini_dirs)
}

fn count_hooks_for_ini(path: &Path, size_bytes: u64) -> u32 {
    if size_bytes > MAX_PARSEABLE_INI_BYTES {
        return 0;
    }
    let Ok(mut file) = fs::File::open(path) else {
        return 0;
    };
    let mut bytes = Vec::new();
    if file.read_to_end(&mut bytes).is_err() {
        return 0;
    }
    let (decoded, _, _) = decode_ini_bytes(&bytes);
    let lines: Vec<String> = decoded.lines().map(str::to_string).collect();
    count_ini_hooks_in_lines(&lines)
}

/// Header-only parallel scan across all active mods in `mods_root` to detect
/// Heavy/Overkill mods likely to cause high VRAM usage or FPS drops.
pub fn scan_workspace_heavy_mods(mods_root: &Path) -> Result<GameHeavyModsReportDto, AppError> {
    if !mods_root.is_dir() {
        return Err(AppError::NotFound(format!(
            "Mods folder not found: {}",
            mods_root.display()
        )));
    }
    let canonical_root = mods_root
        .canonicalize()
        .unwrap_or_else(|_| mods_root.to_path_buf());
    let (files, ini_dirs) = collect_active_files(&canonical_root);

    let mut groups: BTreeMap<PathBuf, Vec<RawModFile>> = BTreeMap::new();
    for file in files {
        let Some(parent) = file.absolute_path.parent() else {
            continue;
        };
        let Some(mod_root) = find_mod_root(parent, &canonical_root, &ini_dirs) else {
            continue;
        };
        groups.entry(mod_root).or_default().push(file);
    }

    let profiles: Vec<(String, String, super::types::ModPerfProfile)> = groups
        .into_par_iter()
        .map(|(mod_root, mod_files)| {
            let mut hook_count = 0_u32;
            let mut perf_inputs = Vec::with_capacity(mod_files.len());
            for f in &mod_files {
                if f.is_ini {
                    hook_count = hook_count
                        .saturating_add(count_hooks_for_ini(&f.absolute_path, f.size_bytes));
                } else {
                    perf_inputs.push(PerfFileInput {
                        absolute_path: f.absolute_path.as_path(),
                        relative_path: f.relative_path.as_str(),
                        size_bytes: f.size_bytes,
                    });
                }
            }
            let profile = compute_perf_profile_from_inputs(&perf_inputs, hook_count);
            let rel = mod_root
                .strip_prefix(&canonical_root)
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            let name = mod_root
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| rel.clone());
            (rel, name, profile)
        })
        .collect();

    let mut report = GameHeavyModsReportDto {
        scanned_mod_count: profiles.len() as u32,
        heavy_count: 0,
        overkill_count: 0,
        medium_count: 0,
        total_est_vram_bytes: 0,
        total_savable_vram_bytes: 0,
        heavy_mods: Vec::new(),
    };

    for (relative_path, name, profile) in profiles {
        report.total_est_vram_bytes = report
            .total_est_vram_bytes
            .saturating_add(profile.est_vram_bytes);
        report.total_savable_vram_bytes = report
            .total_savable_vram_bytes
            .saturating_add(profile.est_savable_vram_bytes);
        match profile.tier {
            ModPerfTier::Overkill => {
                report.overkill_count += 1;
                report.heavy_mods.push(HeavyModSummaryDto {
                    relative_path,
                    name,
                    profile,
                });
            }
            ModPerfTier::Heavy => {
                report.heavy_count += 1;
                report.heavy_mods.push(HeavyModSummaryDto {
                    relative_path,
                    name,
                    profile,
                });
            }
            ModPerfTier::Medium => {
                report.medium_count += 1;
            }
            ModPerfTier::Light => {}
        }
    }

    report.heavy_mods.sort_by(|a, b| {
        let weight_a = a
            .profile
            .est_vram_bytes
            .saturating_add(a.profile.mesh_buffer_bytes);
        let weight_b = b
            .profile
            .est_vram_bytes
            .saturating_add(b.profile.mesh_buffer_bytes);
        weight_b.cmp(&weight_a).then_with(|| a.name.cmp(&b.name))
    });

    Ok(report)
}
