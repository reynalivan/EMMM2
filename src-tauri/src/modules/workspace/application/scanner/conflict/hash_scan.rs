//! Evidence-backed 3DMigoto resource and shader conflict detection.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::{DirEntry, WalkDir};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ConflictKind {
    ResourceHash,
    ShaderHash,
    ShaderReplacement,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ConflictCertainty {
    Definite,
    Potential,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct ConflictEvidence {
    pub mod_path: String,
    pub source_path: String,
    pub section_name: String,
    pub namespace: Option<String>,
    pub condition: Option<String>,
    pub priority: Option<i64>,
    pub match_first_index: Option<u32>,
    pub shader_stage: Option<String>,
}

/// A potential collision plus the source facts needed to judge it.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct ConflictInfo {
    pub hash: String,
    pub section_name: String,
    pub mod_paths: Vec<String>,
    pub is_active: bool,
    pub kind: ConflictKind,
    pub certainty: ConflictCertainty,
    pub has_conditional_evidence: bool,
    pub evidence: Vec<ConflictEvidence>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct HashEntry {
    kind: ConflictKind,
    hash: String,
    evidence: ConflictEvidence,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedConflictModPayload {
    version: u8,
    mod_root: String,
    manifest: crate::shared::fs_manifest::ModDirFileManifest,
    entries: Vec<HashEntry>,
}

const CONFLICT_CACHE_VERSION: u8 = 1;

/// Detect collisions across INI overrides and legacy ShaderFixes replacements.
pub fn detect_conflicts(ini_files: &[(PathBuf, PathBuf)]) -> Vec<ConflictInfo> {
    let mod_roots: Vec<_> = ini_files
        .iter()
        .map(|(mod_root, _)| mod_root.clone())
        .collect();
    detect_conflicts_with_roots(ini_files, &mod_roots)
}

/// Discover INI files that GIMI can load from one enabled mod root.
///
/// The runtime recursively includes mod content but excludes descendant entries
/// whose name starts with `DISABLED`. Keeping this policy beside the ShaderFixes
/// traversal prevents the two conflict sources from drifting.
pub fn discover_runtime_ini_files(mod_root: &Path) -> Vec<PathBuf> {
    runtime_entries(mod_root)
        .filter(|entry| entry.file_type().is_file())
        .filter(is_runtime_ini)
        .map(|entry| entry.into_path())
        .collect()
}

/// Variant used when a mod contains only a legacy ShaderFixes replacement.
pub fn detect_conflicts_with_roots(
    ini_files: &[(PathBuf, PathBuf)],
    mod_roots: &[PathBuf],
) -> Vec<ConflictInfo> {
    let mut groups: HashMap<(ConflictKind, String, Option<String>), Vec<HashEntry>> =
        HashMap::new();

    for (mod_root, ini_path) in ini_files {
        add_entries(&mut groups, parse_ini_hashes(ini_path, mod_root));
    }
    let mut scanned_roots = HashSet::new();
    for mod_root in mod_roots {
        if scanned_roots.insert(mod_root) {
            add_entries(&mut groups, scan_shader_replacements(mod_root));
        }
    }

    collect_conflicts(groups)
}

/// Scan each enabled mod root once for both runtime INIs and ShaderFixes
/// replacements. The combined walk keeps conflict sources in lockstep while
/// avoiding a second recursive traversal of the same root.
type ConflictGroupMap = HashMap<(ConflictKind, String, Option<String>), Vec<HashEntry>>;

pub(crate) fn detect_runtime_conflicts(mod_roots: &[PathBuf]) -> Vec<ConflictInfo> {
    use rayon::prelude::*;

    let mut scanned_roots = HashSet::new();
    let unique_roots: Vec<&PathBuf> = mod_roots
        .iter()
        .filter(|mod_root| scanned_roots.insert(*mod_root))
        .collect();

    let per_root: Vec<ConflictGroupMap> = unique_roots
        .par_iter()
        .map(|mod_root| {
            let mut local = HashMap::new();
            for entry in runtime_entries(mod_root).filter(|entry| entry.file_type().is_file()) {
                if is_runtime_ini(&entry) {
                    add_entries(&mut local, parse_ini_hashes(entry.path(), mod_root));
                }
                if let Some(replacement) = replacement_entry(entry.path(), mod_root) {
                    add_entry(&mut local, replacement);
                }
            }
            local
        })
        .collect();

    let mut groups: HashMap<(ConflictKind, String, Option<String>), Vec<HashEntry>> =
        HashMap::new();
    for local in per_root {
        for (key, entries) in local {
            groups.entry(key).or_default().extend(entries);
        }
    }

    collect_conflicts(groups)
}

/// Incremental conflict scanner backed by a stat-only per-mod manifest cache.
///
/// Unchanged mods are validated using only `metadata()` calls on recorded
/// directories and tracked files (zero `WalkDir`, zero file reads). Only new
/// or modified mods are walked and parsed, and only those entries are returned
/// in `dirty_entries` for SQLite persistence.
pub(crate) fn detect_runtime_conflicts_cached(
    game_id: &str,
    mods_root: &Path,
    enabled_paths: &[crate::modules::system::api::domain::mod_path::ModFolderPath],
    cache: &HashMap<String, String>,
) -> (Vec<ConflictInfo>, Vec<(String, String)>) {
    use rayon::prelude::*;

    let mut seen_keys = HashSet::new();
    let targets: Vec<(String, PathBuf)> = enabled_paths
        .iter()
        .filter_map(|stored| {
            let resolved = stored.resolve(mods_root);
            let cache_key = format!(
                "{game_id}::{}",
                crate::shared::path_key::folder_path_key(stored.as_stored(), None)
            );
            seen_keys
                .insert(cache_key.clone())
                .then_some((cache_key, resolved))
        })
        .collect();

    let per_root: Vec<(ConflictGroupMap, Option<(String, String)>)> = targets
        .into_par_iter()
        .map(|(cache_key, mod_root)| {
            let mod_root_str = mod_root.to_string_lossy().to_string();
            if let Some(payload_json) = cache.get(&cache_key) {
                if let Ok(cached) = serde_json::from_str::<CachedConflictModPayload>(payload_json) {
                    let same_root = if cfg!(windows) {
                        cached
                            .mod_root
                            .replace('\\', "/")
                            .eq_ignore_ascii_case(&mod_root_str.replace('\\', "/"))
                    } else {
                        cached.mod_root == mod_root_str
                    };
                    if cached.version == CONFLICT_CACHE_VERSION
                        && same_root
                        && cached.manifest.is_fresh(&mod_root)
                    {
                        let mut local = HashMap::new();
                        add_entries(&mut local, cached.entries);
                        return (local, None);
                    }
                }
            }
            if !mod_root.is_dir() {
                return (HashMap::new(), None);
            }

            let mut dirs = Vec::new();
            let mut files = Vec::new();
            let mut entries = Vec::new();
            for entry in runtime_entries(&mod_root) {
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                if meta.is_dir() {
                    dirs.push((
                        crate::shared::fs_manifest::relative_slash_path(&mod_root, entry.path()),
                        crate::shared::fs_manifest::metadata_mtime_ns(&meta),
                    ));
                    continue;
                }
                if !meta.is_file() {
                    continue;
                }
                let is_ini = is_runtime_ini(&entry);
                let replacement = replacement_entry(entry.path(), &mod_root);
                if is_ini || replacement.is_some() {
                    files.push((
                        crate::shared::fs_manifest::relative_slash_path(&mod_root, entry.path()),
                        meta.len(),
                        crate::shared::fs_manifest::metadata_mtime_ns(&meta),
                    ));
                }
                if is_ini {
                    entries.extend(parse_ini_hashes(entry.path(), &mod_root));
                }
                if let Some(rep) = replacement {
                    entries.push(rep);
                }
            }
            dirs.sort_by(|left, right| left.0.cmp(&right.0));
            files.sort_by(|left, right| left.0.cmp(&right.0));

            let dirty = serde_json::to_string(&CachedConflictModPayload {
                version: CONFLICT_CACHE_VERSION,
                mod_root: mod_root_str,
                manifest: crate::shared::fs_manifest::ModDirFileManifest { dirs, files },
                entries: entries.clone(),
            })
            .ok()
            .map(|json| (cache_key, json));

            let mut local = HashMap::new();
            add_entries(&mut local, entries);
            (local, dirty)
        })
        .collect();

    let mut groups: ConflictGroupMap = HashMap::new();
    let mut dirty_entries = Vec::new();
    for (local, dirty) in per_root {
        for (key, entries) in local {
            groups.entry(key).or_default().extend(entries);
        }
        if let Some(entry) = dirty {
            dirty_entries.push(entry);
        }
    }

    (collect_conflicts(groups), dirty_entries)
}

fn collect_conflicts(
    groups: HashMap<(ConflictKind, String, Option<String>), Vec<HashEntry>>,
) -> Vec<ConflictInfo> {
    let mut conflicts: Vec<_> = groups
        .into_iter()
        .filter_map(|((_kind, _hash, _stage), entries)| build_conflict(entries))
        .collect();
    conflicts.sort_by(|left, right| {
        left.hash
            .cmp(&right.hash)
            .then_with(|| format!("{:?}", left.kind).cmp(&format!("{:?}", right.kind)))
    });
    conflicts
}

fn add_entries(
    groups: &mut HashMap<(ConflictKind, String, Option<String>), Vec<HashEntry>>,
    entries: Vec<HashEntry>,
) {
    for entry in entries {
        add_entry(groups, entry);
    }
}

fn add_entry(
    groups: &mut HashMap<(ConflictKind, String, Option<String>), Vec<HashEntry>>,
    entry: HashEntry,
) {
    let key = (
        entry.kind,
        entry.hash.clone(),
        entry.evidence.shader_stage.clone(),
    );
    groups.entry(key).or_default().push(entry);
}

fn build_conflict(entries: Vec<HashEntry>) -> Option<ConflictInfo> {
    // A hash group can contain many sections across many mods. Build the
    // lookup once so deciding whether an entry overlaps another mod does not
    // rescan the entire group for every entry.
    let mut all_mod_paths = HashSet::new();
    let mut unindexed_mod_paths = HashSet::new();
    let mut indexed_mod_paths: HashMap<u32, HashSet<&str>> = HashMap::new();
    for entry in &entries {
        let mod_path = entry.evidence.mod_path.as_str();
        all_mod_paths.insert(mod_path);
        match entry.evidence.match_first_index {
            Some(index) => {
                indexed_mod_paths.entry(index).or_default().insert(mod_path);
            }
            None => {
                unindexed_mod_paths.insert(mod_path);
            }
        }
    }

    let involved: Vec<_> = entries
        .iter()
        .filter(|entry| match entry.evidence.match_first_index {
            // An unindexed section can overlap any section from another mod.
            None => all_mod_paths.len() > 1,
            // An indexed section can overlap an unindexed section, or another
            // section using the same index, as long as it belongs to another
            // mod. The lookup avoids a per-entry scan of the whole hash group.
            Some(index) => {
                let mod_path = entry.evidence.mod_path.as_str();
                unindexed_mod_paths.iter().any(|other| *other != mod_path)
                    || indexed_mod_paths
                        .get(&index)
                        .is_some_and(|paths| paths.iter().any(|other| *other != mod_path))
            }
        })
        .collect();

    let mut mod_paths: Vec<_> = involved
        .iter()
        .map(|entry| entry.evidence.mod_path.clone())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    if mod_paths.len() < 2 {
        return None;
    }
    mod_paths.sort();

    let first = involved.first()?;
    let mut evidence: Vec<_> = involved
        .iter()
        .map(|entry| entry.evidence.clone())
        .collect();
    evidence.sort_by(|left, right| {
        left.mod_path
            .cmp(&right.mod_path)
            .then_with(|| left.source_path.cmp(&right.source_path))
            .then_with(|| left.section_name.cmp(&right.section_name))
    });

    Some(ConflictInfo {
        hash: first.hash.clone(),
        section_name: first.evidence.section_name.clone(),
        is_active: mod_paths.iter().filter(|path| path_is_active(path)).count() >= 2,
        kind: first.kind,
        // Resource overrides can carry draw/resource match constraints that
        // this evidence parser does not evaluate, so a shared hash alone is
        // never strong enough to call their overlap definite.
        certainty: if first.kind == ConflictKind::ResourceHash
            || evidence.iter().any(|item| item.condition.is_some())
        {
            ConflictCertainty::Potential
        } else {
            ConflictCertainty::Definite
        },
        has_conditional_evidence: evidence.iter().any(|item| item.condition.is_some()),
        mod_paths,
        evidence,
    })
}

fn path_is_active(path: &str) -> bool {
    Path::new(path).components().all(|component| {
        !crate::modules::workspace::domain::normalizer::is_disabled_folder(
            &component.as_os_str().to_string_lossy(),
        )
    })
}

fn parse_ini_hashes(ini_path: &Path, mod_root: &Path) -> Vec<HashEntry> {
    let bytes = match fs::read(ini_path) {
        Ok(bytes) => bytes,
        Err(error) => {
            log::warn!("Failed to read INI {}: {error}", ini_path.display());
            return Vec::new();
        }
    };
    let (content, _, _) = crate::modules::library::api::ini::document::decode_ini_bytes(&bytes);
    let namespace = content
        .lines()
        .find_map(|line| property(line, "namespace").map(str::to_string));

    let mut entries = Vec::new();
    let mut section: Option<SectionEvidence> = None;
    for line in content.lines() {
        if let Some(name) = section_name(line) {
            if let Some(previous) = section.take() {
                entries.extend(previous.finish(ini_path, mod_root, namespace.as_deref()));
            }
            section = section_kind(&name).map(|kind| SectionEvidence::new(kind, name));
            continue;
        }
        if let Some(current) = section.as_mut() {
            current.observe(line);
        }
    }
    if let Some(last) = section {
        entries.extend(last.finish(ini_path, mod_root, namespace.as_deref()));
    }
    entries
}

struct SectionEvidence {
    kind: ConflictKind,
    name: String,
    hashes: Vec<String>,
    condition: Option<String>,
    priority: Option<i64>,
    match_first_index: Option<u32>,
}

impl SectionEvidence {
    fn new(kind: ConflictKind, name: String) -> Self {
        Self {
            kind,
            name,
            hashes: Vec::new(),
            condition: None,
            priority: None,
            match_first_index: None,
        }
    }

    fn observe(&mut self, line: &str) {
        if let Some(value) =
            property(line, "hash").and_then(|value| normalize_hash(value, self.kind))
        {
            self.hashes.push(value);
        }
        if let Some(value) = property(line, "condition") {
            self.condition = Some(value.to_string());
        }
        self.priority = property(line, "match_priority")
            .or_else(|| property(line, "priority"))
            .and_then(|value| value.parse().ok())
            .or(self.priority);
        self.match_first_index = property(line, "match_first_index")
            .and_then(parse_u32)
            .or(self.match_first_index);
    }

    fn finish(self, ini_path: &Path, mod_root: &Path, namespace: Option<&str>) -> Vec<HashEntry> {
        self.hashes
            .into_iter()
            .map(|hash| HashEntry {
                kind: self.kind,
                hash,
                evidence: ConflictEvidence {
                    mod_path: mod_root.to_string_lossy().to_string(),
                    source_path: ini_path.to_string_lossy().to_string(),
                    section_name: self.name.clone(),
                    namespace: namespace.map(str::to_string),
                    condition: self.condition.clone(),
                    priority: self.priority,
                    match_first_index: self.match_first_index,
                    shader_stage: None,
                },
            })
            .collect()
    }
}

fn section_name(line: &str) -> Option<String> {
    crate::modules::library::api::ini::document::parse_ini_section_name(line).map(str::to_string)
}

fn section_kind(name: &str) -> Option<ConflictKind> {
    let lower = name.to_ascii_lowercase();
    if lower.starts_with("textureoverride") {
        return Some(ConflictKind::ResourceHash);
    }
    if lower.starts_with("shaderoverride") {
        return Some(ConflictKind::ShaderHash);
    }
    None
}

fn property<'a>(line: &'a str, expected: &str) -> Option<&'a str> {
    let code = line.split(';').next()?.trim();
    let (key, value) = code.split_once('=')?;
    key.trim()
        .eq_ignore_ascii_case(expected)
        .then(|| value.trim())
        .filter(|value| !value.is_empty())
}

fn normalize_hash(value: &str, kind: ConflictKind) -> Option<String> {
    let value = value.trim();
    let expected_length = match kind {
        ConflictKind::ResourceHash => 8,
        ConflictKind::ShaderHash | ConflictKind::ShaderReplacement => 16,
    };
    (value.len() == expected_length && value.chars().all(|character| character.is_ascii_hexdigit()))
        .then(|| value.to_ascii_lowercase())
}

fn parse_u32(value: &str) -> Option<u32> {
    value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
        .map_or_else(
            || value.parse().ok(),
            |hex| u32::from_str_radix(hex, 16).ok(),
        )
}

fn scan_shader_replacements(mod_root: &Path) -> Vec<HashEntry> {
    runtime_entries(mod_root)
        .filter(|entry| entry.file_type().is_file())
        .filter_map(|entry| replacement_entry(entry.path(), mod_root))
        .collect()
}

fn runtime_entries(mod_root: &Path) -> impl Iterator<Item = DirEntry> + '_ {
    WalkDir::new(mod_root)
        .follow_links(false)
        .into_iter()
        .filter_entry(move |entry| {
            entry.path() == mod_root
                || !crate::modules::workspace::domain::normalizer::is_disabled_folder(
                    &entry.file_name().to_string_lossy(),
                )
        })
        .filter_map(Result::ok)
}

fn is_runtime_ini(entry: &DirEntry) -> bool {
    !entry.file_name().eq_ignore_ascii_case("desktop.ini")
        && entry
            .path()
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("ini"))
}

fn replacement_entry(path: &Path, mod_root: &Path) -> Option<HashEntry> {
    let extension = path.extension()?.to_str()?;
    if !matches!(extension.to_ascii_lowercase().as_str(), "txt" | "bin") {
        return None;
    }
    let stem = path.file_stem()?.to_str()?.to_ascii_lowercase();
    let (hash, suffix) = stem.split_once('-')?;
    let stage = suffix.strip_suffix("_replace")?;
    if hash.len() != 16
        || !hash.chars().all(|character| character.is_ascii_hexdigit())
        || !matches!(stage, "ps" | "vs" | "cs" | "gs" | "hs" | "ds")
    {
        return None;
    }

    Some(HashEntry {
        kind: ConflictKind::ShaderReplacement,
        hash: hash.to_string(),
        evidence: ConflictEvidence {
            mod_path: mod_root.to_string_lossy().to_string(),
            source_path: path.to_string_lossy().to_string(),
            section_name: path.file_name()?.to_string_lossy().to_string(),
            namespace: None,
            condition: None,
            priority: None,
            match_first_index: None,
            shader_stage: Some(stage.to_string()),
        },
    })
}

#[cfg(test)]
#[path = "tests/conflict_tests.rs"]
mod tests;

#[cfg(test)]
mod conflict_cache_tests {
    use super::*;
    use crate::modules::system::api::domain::mod_path::ModFolderPath;

    #[test]
    fn conflict_hash_cache_hits_when_clean_and_invalidates_only_changed_mod() {
        let temp = tempfile::tempdir().expect("tempdir");
        let mod_a = temp.path().join("Alice").join("ModA");
        let mod_b = temp.path().join("Bob").join("ModB");
        fs::create_dir_all(&mod_a).expect("mod_a");
        fs::create_dir_all(&mod_b).expect("mod_b");
        let ini_a = mod_a.join("a.ini");
        let ini_b = mod_b.join("b.ini");
        fs::write(&ini_a, "[TextureOverrideA]\nhash = 12345678\n").expect("write a");
        fs::write(&ini_b, "[TextureOverrideB]\nhash = 12345678\n").expect("write b");

        let paths = vec![
            ModFolderPath::from_stored("Alice/ModA"),
            ModFolderPath::from_stored("Bob/ModB"),
        ];

        // Cold pass parses both mods and populates dirty entries.
        let empty = HashMap::new();
        let (conflicts, dirty) = detect_runtime_conflicts_cached("g1", temp.path(), &paths, &empty);
        assert_eq!(conflicts.len(), 1);
        assert_eq!(dirty.len(), 2);

        let mut cache: HashMap<String, String> = dirty.into_iter().collect();

        // Warm pass with zero changes produces zero dirty entries and identical conflicts.
        let (warm_conflicts, warm_dirty) =
            detect_runtime_conflicts_cached("g1", temp.path(), &paths, &cache);
        assert_eq!(warm_conflicts.len(), 1);
        assert!(warm_dirty.is_empty());

        // Modify only ModA's INI (different length so mtime tick resolution never hides it).
        fs::write(&ini_a, "[TextureOverrideA]\nhash = deadbeef\n; changed\n").expect("rewrite a");
        let (after_conflicts, after_dirty) =
            detect_runtime_conflicts_cached("g1", temp.path(), &paths, &cache);
        assert!(after_conflicts.is_empty());
        assert_eq!(after_dirty.len(), 1, "only changed mod should be reparsed");

        for (key, value) in after_dirty {
            cache.insert(key, value);
        }
        let (settled_conflicts, settled_dirty) =
            detect_runtime_conflicts_cached("g1", temp.path(), &paths, &cache);
        assert!(settled_conflicts.is_empty());
        assert!(settled_dirty.is_empty());
    }
}
