//! Union-Find detector for mutually-overriding sub-`.ini` variant groups within a mod.
//!
//! Groups sub-`.ini` files that share at least one override hash so complex mods
//! without `type = cycle` can still be inspected and switched as exclusive variants.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use crate::modules::library::application::ini::encoding::decode_ini_bytes;
use crate::modules::matching::api::deep_matcher::analysis::content::extract_hashes_from_ini_text;
use crate::modules::workspace::api::domain::normalizer::{
    is_disabled_folder, normalize_display_name,
};
use crate::platform::fs::shared_read::read_bytes_shared;
use crate::shared::errors::AppError;

const MAX_COMPONENT_INI_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct ModComponentEntry {
    pub rel_path: String,
    pub name: String,
    pub enabled: bool,
    pub is_backup: bool,
    pub group_id: Option<String>,
    pub hashes: Vec<String>,
    #[specta(type = f64)]
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct ComponentVariantGroup {
    pub id: String,
    pub label: String,
    pub files: Vec<String>,
    pub active_file: Option<String>,
    pub hash_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct ModComponentsAnalysis {
    pub components: Vec<ModComponentEntry>,
    pub groups: Vec<ComponentVariantGroup>,
}

fn is_backup_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("backup")
        || lower.contains("beifen")
        || lower.contains("_bak")
        || lower.contains(".bak")
        || lower.contains("_orig")
        || name.contains("备份")
}

fn is_hex_hash_segment(segment: &str) -> bool {
    segment.len() >= 6 && segment.bytes().all(|b| b.is_ascii_hexdigit())
}

fn meaningful_parent_folder(rel_path: &str) -> Option<String> {
    let mut parts: Vec<&str> = rel_path.split('/').collect();
    let _file_name = parts.pop()?;
    for part in parts.into_iter().rev() {
        let stripped = normalize_display_name(part);
        let candidate = stripped.trim();
        if candidate.is_empty() || is_hex_hash_segment(candidate) {
            continue;
        }
        return Some(candidate.to_string());
    }
    None
}

fn common_stem_prefix(names: &[String]) -> Option<String> {
    let first = names.first()?;
    let mut prefix_len = first.len();
    for name in &names[1..] {
        let mut matched = 0usize;
        for (a, b) in first.chars().zip(name.chars()) {
            if a == b {
                matched += a.len_utf8();
            } else {
                break;
            }
        }
        prefix_len = prefix_len.min(matched);
    }
    let trimmed = first[..prefix_len].trim_matches(|c: char| c == ' ' || c == '-' || c == '_');
    (trimmed.chars().count() >= 2).then(|| trimmed.to_string())
}

struct UnionFind {
    parent: Vec<usize>,
}

impl UnionFind {
    fn new(n: usize) -> Self {
        Self {
            parent: (0..n).collect(),
        }
    }

    fn find(&mut self, mut x: usize) -> usize {
        while self.parent[x] != x {
            let grand = self.parent[self.parent[x]];
            self.parent[x] = grand;
            x = self.parent[x];
        }
        x
    }

    fn union(&mut self, a: usize, b: usize) {
        let ra = self.find(a);
        let rb = self.find(b);
        if ra != rb {
            self.parent[rb] = ra;
        }
    }
}

/// Walk every `.ini` file inside `mod_root` and cluster mutually-overriding
/// non-backup files into exclusive variant groups via Union-Find.
pub fn analyze_mod_components(mod_root: &Path) -> Result<ModComponentsAnalysis, AppError> {
    if !mod_root.is_dir() {
        return Err(AppError::Validation(format!(
            "Mod folder does not exist: {}",
            mod_root.display()
        )));
    }

    let mut entries: Vec<(String, String, u64, std::path::PathBuf)> = Vec::new();
    for entry in WalkDir::new(mod_root)
        .into_iter()
        .filter_entry(|e| {
            let name = e.file_name().to_string_lossy();
            !name.eq_ignore_ascii_case("desktop.ini")
        })
        .flatten()
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if !path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("ini"))
        {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        let rel_path = path
            .strip_prefix(mod_root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        let size_bytes = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        entries.push((rel_path, name, size_bytes, path.to_path_buf()));
    }

    entries.sort_by_key(|entry| entry.0.to_ascii_lowercase());

    let mut components = Vec::with_capacity(entries.len());
    let mut hash_sets: Vec<BTreeSet<String>> = Vec::with_capacity(entries.len());

    for (rel_path, name, size_bytes, path) in entries {
        let disabled = rel_path.split('/').any(is_disabled_folder);
        let is_backup = disabled && is_backup_name(&name);
        let mut hashes = BTreeSet::new();
        if !is_backup && size_bytes <= MAX_COMPONENT_INI_BYTES {
            if let Ok(bytes) = read_bytes_shared(&path, Some(MAX_COMPONENT_INI_BYTES)) {
                let (decoded, _, _) = decode_ini_bytes(&bytes);
                for h in extract_hashes_from_ini_text(&decoded) {
                    hashes.insert(h);
                }
            }
        }
        components.push(ModComponentEntry {
            rel_path,
            name,
            enabled: !disabled,
            is_backup,
            group_id: None,
            hashes: hashes.iter().cloned().collect(),
            size_bytes,
        });
        hash_sets.push(hashes);
    }

    let mut uf = UnionFind::new(components.len());
    let mut hash_to_idx: HashMap<&str, usize> = HashMap::new();
    for (idx, hs) in hash_sets.iter().enumerate() {
        for hash in hs {
            if let Some(&prev) = hash_to_idx.get(hash.as_str()) {
                uf.union(prev, idx);
            } else {
                hash_to_idx.insert(hash.as_str(), idx);
            }
        }
    }

    let mut clusters: HashMap<usize, Vec<usize>> = HashMap::new();
    for idx in 0..components.len() {
        clusters.entry(uf.find(idx)).or_default().push(idx);
    }

    let mut ordered_clusters: Vec<Vec<usize>> = clusters
        .into_values()
        .filter(|members| members.len() >= 2)
        .collect();
    ordered_clusters.sort_by_key(|members| members[0]);

    let mut groups = Vec::with_capacity(ordered_clusters.len());
    let mut label_counts: HashMap<String, usize> = HashMap::new();

    for (group_idx, mut members) in ordered_clusters.into_iter().enumerate() {
        let group_id = format!("g{}", group_idx + 1);
        members.sort_by(|&a, &b| {
            (
                !components[a].enabled,
                components[a].rel_path.to_ascii_lowercase(),
            )
                .cmp(&(
                    !components[b].enabled,
                    components[b].rel_path.to_ascii_lowercase(),
                ))
        });

        let mut all_hashes = BTreeSet::new();
        let mut files = Vec::with_capacity(members.len());
        let mut active_file = None;
        let mut stems = Vec::with_capacity(members.len());
        let mut folder_votes: HashMap<String, usize> = HashMap::new();

        for &idx in &members {
            components[idx].group_id = Some(group_id.clone());
            files.push(components[idx].rel_path.clone());
            for h in &hash_sets[idx] {
                all_hashes.insert(h.as_str());
            }
            if components[idx].enabled && active_file.is_none() {
                active_file = Some(components[idx].rel_path.clone());
            }
            let stripped = normalize_display_name(&components[idx].name);
            let stem = Path::new(stripped.as_ref())
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(stripped.as_ref())
                .to_string();
            stems.push(stem);
            if let Some(folder) = meaningful_parent_folder(&components[idx].rel_path) {
                *folder_votes.entry(folder).or_default() += 1;
            }
        }

        let folder_label = folder_votes
            .iter()
            .max_by_key(|(_, count)| *count)
            .filter(|(_, count)| **count >= 2 || folder_votes.len() == 1)
            .map(|(name, _)| name.clone());
        let raw_label = folder_label
            .or_else(|| common_stem_prefix(&stems))
            .filter(|l| !is_hex_hash_segment(l.trim()))
            .unwrap_or_else(|| "Variant Group".to_string());

        let count = label_counts.entry(raw_label.clone()).or_insert(0);
        *count += 1;
        let label = if *count > 1 {
            format!("{raw_label} #{count}")
        } else {
            raw_label
        };

        groups.push(ComponentVariantGroup {
            id: group_id,
            label,
            files,
            active_file,
            hash_count: all_hashes.len() as u32,
        });
    }

    Ok(ModComponentsAnalysis { components, groups })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn groups_mutually_overriding_inis_and_skips_backup_and_hex_folders() {
        let tmp = TempDir::new().expect("tempdir");
        let hex_dir = tmp.path().join("0f82a13e");
        let weapon_dir = tmp.path().join("Weapon");
        fs::create_dir_all(&hex_dir).expect("mkdir hex");
        fs::create_dir_all(&weapon_dir).expect("mkdir weapon");

        let shared_a = "[TextureOverrideBody]\nhash = deadbeef\n";
        let shared_b = "[TextureOverrideBodyAlt]\nhash = deadbeef\n";
        let backup = "[TextureOverrideBodyOld]\nhash = deadbeef\n";
        let weapon_a = "[TextureOverrideSword]\nhash = 12345678\n";
        let weapon_b = "[TextureOverrideAxe]\nhash = 12345678\n";

        fs::write(hex_dir.join("Body_A.ini"), shared_a).unwrap();
        fs::write(hex_dir.join("DISABLED_Body_B.ini"), shared_b).unwrap();
        fs::write(hex_dir.join("DISABLED_BACKUP_Body.ini"), backup).unwrap();
        fs::write(weapon_dir.join("Sword.ini"), weapon_a).unwrap();
        fs::write(weapon_dir.join("DISABLED_Axe.ini"), weapon_b).unwrap();

        let analysis = analyze_mod_components(tmp.path()).expect("analyze");
        assert_eq!(analysis.groups.len(), 2);

        let body_group = analysis
            .groups
            .iter()
            .find(|g| g.files.iter().any(|f| f.contains("Body_A.ini")))
            .expect("body group");
        assert_eq!(body_group.label, "Body");
        assert_eq!(body_group.files.len(), 2);
        assert_eq!(
            body_group.active_file.as_deref(),
            Some("0f82a13e/Body_A.ini")
        );

        let backup_entry = analysis
            .components
            .iter()
            .find(|c| c.name == "DISABLED_BACKUP_Body.ini")
            .expect("backup entry");
        assert!(backup_entry.is_backup);
        assert!(backup_entry.group_id.is_none());

        let weapon_group = analysis
            .groups
            .iter()
            .find(|g| g.files.iter().any(|f| f.contains("Sword.ini")))
            .expect("weapon group");
        assert_eq!(weapon_group.label, "Weapon");
        assert_eq!(weapon_group.files.len(), 2);
    }

    #[test]
    fn treats_ini_inside_disabled_parent_directory_as_disabled() {
        let tmp = TempDir::new().expect("tempdir");
        let disabled_dir = tmp.path().join("DISABLED_Alt");
        fs::create_dir_all(&disabled_dir).expect("mkdir");
        fs::write(
            tmp.path().join("main.ini"),
            "[TextureOverrideA]\nhash = aabbccdd\n",
        )
        .unwrap();
        fs::write(
            disabled_dir.join("alt.ini"),
            "[TextureOverrideB]\nhash = aabbccdd\n",
        )
        .unwrap();

        let analysis = analyze_mod_components(tmp.path()).expect("analyze");
        let alt = analysis
            .components
            .iter()
            .find(|c| c.rel_path == "DISABLED_Alt/alt.ini")
            .expect("alt entry");
        assert!(!alt.enabled);
        assert_eq!(analysis.groups.len(), 1);
        assert_eq!(analysis.groups[0].active_file.as_deref(), Some("main.ini"));
    }
}
