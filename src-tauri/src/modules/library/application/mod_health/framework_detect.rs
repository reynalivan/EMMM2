//! Shared 3DMigoto framework/library detection for import & update bundles.
//!
//! A folder is "framework-shaped" when it declares at least one `namespace = ...`
//! and ships no model (`.buf`/`.ib`/`.vb*`) or texture (`.dds` / referenced images)
//! assets, making it safe to separate from regular mod update merges.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use super::library_rules::normalize_namespace_token;
use crate::modules::library::application::ini::document::MAX_PARSEABLE_INI_BYTES;
use crate::modules::library::application::ini::encoding::decode_ini_bytes;
use crate::modules::workspace::api::domain::normalizer::is_disabled_folder;

const IMAGE_EXTS: [&str; 5] = ["png", "jpg", "jpeg", "tga", "bmp"];
const JIGGLEFORGE_CONFIG_FILE: &str = "JiggleForge.txt";
const JIGGLEFORGE_RUNTIME_DIR: &str = "_JiggleForgeRuntime";
const JIGGLEFORGE_BACKUP_FILE: &str = "JiggleForge.original.zip";

/// Returns explicit JiggleForge adaptation markers present directly under `mod_root`.
/// Avoids deep scanning ordinary mods.
pub fn detect_jiggleforge_markers(mod_root: &Path) -> Vec<&'static str> {
    let mut markers = Vec::new();
    if mod_root.join(JIGGLEFORGE_CONFIG_FILE).is_file() {
        markers.push(JIGGLEFORGE_CONFIG_FILE);
    }
    if mod_root.join(JIGGLEFORGE_RUNTIME_DIR).is_dir() {
        markers.push(JIGGLEFORGE_RUNTIME_DIR);
    }
    if mod_root.join(JIGGLEFORGE_BACKUP_FILE).is_file() {
        markers.push(JIGGLEFORGE_BACKUP_FILE);
    }
    markers
}

/// Returns true when a folder carries any explicit JiggleForge adaptation marker.
pub fn is_jiggleforge_adapted_mod(mod_root: &Path) -> bool {
    !detect_jiggleforge_markers(mod_root).is_empty()
}

/// Returns true for JiggleForge's pre-adaptation backup archive, which must be ignored
/// as a regular mod asset or stray archive anomaly.
pub fn is_jiggleforge_backup_archive(file_name: &str) -> bool {
    file_name.eq_ignore_ascii_case(JIGGLEFORGE_BACKUP_FILE)
}
const REF_PREFIXES: [&str; 8] = [
    "commandlist",
    "customshader",
    "resource",
    "preset",
    "shaderoverride",
    "textureoverride",
    "shaderregex",
    "key",
];
const REF_STOPS: [char; 15] = [
    '=', ',', '(', ')', '!', '<', '>', '&', '|', '+', '*', '/', '%', ';', '$',
];
const MAX_SCAN_FILES: usize = 8_000;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FolderAssetFacts {
    pub declared_namespaces: BTreeSet<String>,
    pub called_namespaces: BTreeSet<String>,
    pub has_models: bool,
    pub has_textures: bool,
    pub ini_count: usize,
}

impl FolderAssetFacts {
    pub fn is_framework_shaped(&self) -> bool {
        !self.has_models && !self.has_textures && !self.declared_namespaces.is_empty()
    }

    pub fn external_called_namespaces(&self) -> BTreeSet<String> {
        self.called_namespaces
            .iter()
            .filter(|ns| !self.declared_namespaces.contains(*ns))
            .cloned()
            .collect()
    }

    pub fn calls_any(&self, namespaces: &BTreeSet<String>) -> bool {
        namespaces
            .iter()
            .any(|ns| self.called_namespaces.contains(ns) && !self.declared_namespaces.contains(ns))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum BundleFolderKind {
    StandaloneMod,
    FrameworkCandidate,
    SharedFramework,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct BundleFolderClassificationDto {
    pub path: String,
    pub kind: BundleFolderKind,
    pub declared_namespaces: Vec<String>,
    pub caller_paths: Vec<String>,
    pub matching_installed_paths: Vec<String>,
}

pub(crate) fn is_model_ext(ext: &str) -> bool {
    matches!(ext, "buf" | "ib" | "vb")
        || ext
            .strip_prefix("vb")
            .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
}

pub(crate) fn lower_ext(name: &str) -> &str {
    name.rsplit_once('.').map(|(_, ext)| ext).unwrap_or("")
}

pub fn scan_folder_asset_facts(root: &Path) -> FolderAssetFacts {
    let mut facts = FolderAssetFacts::default();
    let mut image_names = BTreeSet::new();
    let mut referenced_files = BTreeSet::new();

    for entry in WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            if e.depth() == 0 {
                return true;
            }
            let name = e.file_name().to_string_lossy();
            name != ".emmm" && !name.eq_ignore_ascii_case(".backup") && !is_disabled_folder(&name)
        })
        .flatten()
        .filter(|e| e.file_type().is_file())
        .take(MAX_SCAN_FILES)
    {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(OsStr::to_str) else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        let ext = lower_ext(&lower);

        if is_model_ext(ext) {
            facts.has_models = true;
        } else if ext == "dds" {
            facts.has_textures = true;
        } else if IMAGE_EXTS.contains(&ext) {
            image_names.insert(lower);
        } else if ext == "ini" {
            facts.ini_count += 1;
            let Ok(meta) = fs::metadata(path) else {
                continue;
            };
            if meta.len() > MAX_PARSEABLE_INI_BYTES {
                continue;
            }
            if let Ok(bytes) = fs::read(path) {
                let (text, _, _) = decode_ini_bytes(&bytes);
                scan_ini_text(&text, &mut facts, &mut referenced_files);
            }
        }
    }

    if image_names.iter().any(|img| referenced_files.contains(img)) {
        facts.has_textures = true;
    }
    facts
}

fn scan_ini_text(
    text: &str,
    facts: &mut FolderAssetFacts,
    referenced_files: &mut BTreeSet<String>,
) {
    let mut before_first_section = true;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            before_first_section = false;
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            let key = key.trim();
            if before_first_section && key.eq_ignore_ascii_case("namespace") {
                let ns = normalize_namespace_token(value);
                if !ns.is_empty() {
                    facts.declared_namespaces.insert(ns);
                }
                continue;
            }
            if key.eq_ignore_ascii_case("filename") {
                if let Some(file_name) = value
                    .trim()
                    .rsplit(['\\', '/'])
                    .next()
                    .filter(|s| !s.is_empty())
                {
                    referenced_files.insert(file_name.to_ascii_lowercase());
                }
                continue;
            }
        }
        collect_called_namespaces(line, &mut facts.called_namespaces);
    }
}

fn ref_prefix_matches(lower: &str, backslash_idx: usize) -> bool {
    let head = &lower[..backslash_idx];
    if head.ends_with('$') {
        return true;
    }
    let start = head
        .char_indices()
        .rev()
        .take_while(|(_, ch)| ch.is_ascii_alphabetic())
        .last()
        .map(|(idx, _)| idx);
    start.is_some_and(|idx| REF_PREFIXES.contains(&&head[idx..]))
}

fn collect_called_namespaces(line: &str, out: &mut BTreeSet<String>) {
    let lower = line.to_ascii_lowercase();
    let mut cursor = 0;
    while let Some(offset) = lower[cursor..].find('\\') {
        let bs = cursor + offset;
        cursor = bs + 1;
        if !ref_prefix_matches(&lower, bs) {
            continue;
        }
        let tail = &lower[cursor..];
        let end = tail
            .find(|c: char| c.is_whitespace() || REF_STOPS.contains(&c))
            .unwrap_or(tail.len());
        let parts: Vec<&str> = tail[..end].split('\\').collect();
        if parts.len() >= 2 && parts.iter().all(|p| !p.is_empty()) {
            let ns = normalize_namespace_token(&parts[..parts.len() - 1].join("\\"));
            if !ns.is_empty() {
                out.insert(ns);
            }
        }
    }
}

/// Classify folders in an import/update bundle to separate shared frameworks from regular mods.
pub fn classify_bundle_folders(
    bundle_paths: &[std::path::PathBuf],
    installed_paths: &[std::path::PathBuf],
) -> Vec<BundleFolderClassificationDto> {
    let bundle_facts: Vec<(String, FolderAssetFacts)> = bundle_paths
        .iter()
        .map(|p| (p.to_string_lossy().into_owned(), scan_folder_asset_facts(p)))
        .collect();
    let installed_facts: Vec<(String, FolderAssetFacts)> = installed_paths
        .iter()
        .map(|p| (p.to_string_lossy().into_owned(), scan_folder_asset_facts(p)))
        .collect();

    bundle_facts
        .iter()
        .enumerate()
        .map(|(idx, (path, facts))| {
            if !facts.is_framework_shaped() {
                return BundleFolderClassificationDto {
                    path: path.clone(),
                    kind: BundleFolderKind::StandaloneMod,
                    declared_namespaces: facts.declared_namespaces.iter().cloned().collect(),
                    caller_paths: Vec::new(),
                    matching_installed_paths: Vec::new(),
                };
            }
            let declared = &facts.declared_namespaces;
            let mut caller_paths: Vec<String> = bundle_facts
                .iter()
                .enumerate()
                .filter(|(other_idx, (_, other))| *other_idx != idx && other.calls_any(declared))
                .map(|(_, (p, _))| p.clone())
                .collect();
            for (inst_path, inst_facts) in &installed_facts {
                if inst_facts.calls_any(declared) {
                    caller_paths.push(inst_path.clone());
                }
            }
            let matching_installed_paths: Vec<String> = installed_facts
                .iter()
                .filter(|(_, inst_facts)| {
                    inst_facts.is_framework_shaped()
                        && inst_facts
                            .declared_namespaces
                            .iter()
                            .any(|ns| declared.contains(ns))
                })
                .map(|(p, _)| p.clone())
                .collect();

            let kind = if !caller_paths.is_empty() || !matching_installed_paths.is_empty() {
                BundleFolderKind::SharedFramework
            } else {
                BundleFolderKind::FrameworkCandidate
            };
            BundleFolderClassificationDto {
                path: path.clone(),
                kind,
                declared_namespaces: declared.iter().cloned().collect(),
                caller_paths,
                matching_installed_paths,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn distinguishes_shared_framework_from_asset_mod() {
        let dir = TempDir::new().unwrap();
        let fw = dir.path().join("ORFixLib");
        let skin = dir.path().join("HeroSkin");
        fs::create_dir_all(&fw).unwrap();
        fs::create_dir_all(&skin).unwrap();

        fs::write(
            fw.join("orfix.ini"),
            "namespace = global\\ORFix\n[CommandListORFix]\n",
        )
        .unwrap();
        fs::write(
            skin.join("mod.ini"),
            "[TextureOverrideBody]\nrun = CommandList\\global\\ORFix\\ORFix\n",
        )
        .unwrap();
        fs::write(skin.join("body.dds"), b"DDS").unwrap();

        let classified = classify_bundle_folders(&[fw.clone(), skin.clone()], &[]);
        assert_eq!(classified[0].kind, BundleFolderKind::SharedFramework);
        assert_eq!(classified[0].caller_paths.len(), 1);
        assert_eq!(classified[1].kind, BundleFolderKind::StandaloneMod);
    }

    #[test]
    fn detects_jiggleforge_markers_and_backup_archive() {
        let dir = TempDir::new().unwrap();
        assert!(!is_jiggleforge_adapted_mod(dir.path()));
        assert!(detect_jiggleforge_markers(dir.path()).is_empty());

        fs::write(dir.path().join("JiggleForge.txt"), b"schema=4").unwrap();
        fs::create_dir_all(dir.path().join("_JiggleForgeRuntime")).unwrap();
        fs::write(dir.path().join("JiggleForge.original.zip"), b"PK").unwrap();

        assert!(is_jiggleforge_adapted_mod(dir.path()));
        assert_eq!(
            detect_jiggleforge_markers(dir.path()),
            vec![
                "JiggleForge.txt",
                "_JiggleForgeRuntime",
                "JiggleForge.original.zip"
            ]
        );
        assert!(is_jiggleforge_backup_archive("jiggleforge.original.zip"));
        assert!(!is_jiggleforge_backup_archive("mod_backup.zip"));
    }
}
