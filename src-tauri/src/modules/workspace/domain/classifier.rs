//! Folder classification engine for the Navigable FolderGrid system.
//!
//! Classifies mod folders as one of:
//! - `ContainerFolder` — navigable, contains subfolders
//! - `ModPackRoot` — has valid 3DMigoto mod ini + assets
//! - `VariantContainer` — orchestrator with multiple variant subfolders
//! - `InternalAssets` — child folder referenced by parent's `filename=` directives
//!
//! # Covers: navigablefoldergrid.md §5

use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use crate::shared::path_key::{canonical_name_key, names_equal_by_key, path_file_name_lossy};

/// The classification result for a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeType {
    ContainerFolder,
    ModPackRoot,
    VariantContainer,
    InternalAssets,
    FlatModRoot,
}

impl NodeType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::ContainerFolder => "ContainerFolder",
            Self::ModPackRoot => "ModPackRoot",
            Self::VariantContainer => "VariantContainer",
            Self::InternalAssets => "InternalAssets",
            Self::FlatModRoot => "FlatModRoot",
        }
    }

    pub fn from_str_label(value: &str) -> Option<Self> {
        match value {
            "ContainerFolder" => Some(Self::ContainerFolder),
            "ModPackRoot" => Some(Self::ModPackRoot),
            "VariantContainer" => Some(Self::VariantContainer),
            "InternalAssets" => Some(Self::InternalAssets),
            "FlatModRoot" => Some(Self::FlatModRoot),
            _ => None,
        }
    }

    pub fn is_terminal_mod(&self) -> bool {
        matches!(
            self,
            Self::FlatModRoot | Self::ModPackRoot | Self::VariantContainer
        )
    }
}

/// Memoized top-down terminal-mod folder resolver shared by catalog counts and
/// collection previews so sibling mods reuse ancestor directory & INI scans.
#[derive(Default)]
pub struct TerminalFolderResolver {
    seen: HashMap<PathBuf, (NodeType, Vec<String>)>,
}

impl TerminalFolderResolver {
    pub fn classify_with_warnings(&mut self, path: &Path) -> (NodeType, Vec<String>) {
        if let Some(cached) = self.seen.get(path) {
            return cached.clone();
        }
        let (node_type, _reasons, warnings) = classify_folder(path);
        let entry = (node_type, warnings);
        self.seen.insert(path.to_path_buf(), entry.clone());
        entry
    }

    pub fn classify_terminal(&mut self, path: Option<&Path>) -> Option<NodeType> {
        let (node_type, _) = self.classify_with_warnings(path?);
        node_type.is_terminal_mod().then_some(node_type)
    }

    pub fn classify_terminal_with_warnings(
        &mut self,
        path: Option<&Path>,
    ) -> Option<(NodeType, Vec<String>)> {
        let (node_type, warnings) = self.classify_with_warnings(path?);
        node_type.is_terminal_mod().then_some((node_type, warnings))
    }

    pub fn cumulative_candidate_paths(
        path: &Option<PathBuf>,
        segment_count: usize,
    ) -> Vec<Option<PathBuf>> {
        let Some(full_path) = path.clone() else {
            return Vec::new();
        };
        let mut current = full_path;
        let mut reversed = Vec::with_capacity(segment_count);
        reversed.push(Some(current.clone()));
        for _ in 1..segment_count {
            let Some(parent) = current.parent() else {
                reversed.push(None);
                continue;
            };
            let parent_path = parent.to_path_buf();
            reversed.push(Some(parent_path.clone()));
            current = parent_path;
        }
        reversed.reverse();
        reversed
    }

    pub fn relative_segments_for_anchors(
        anchors: &[&str],
        path: &str,
        fallback_name: &str,
    ) -> Vec<String> {
        let path_segments = Self::split_segments(path);
        for anchor in anchors {
            let anchor_segments = Self::split_segments(anchor);
            if anchor_segments.is_empty() || anchor_segments.len() > path_segments.len() {
                continue;
            }
            if let Some(start_index) = Self::find_anchor_start(&path_segments, &anchor_segments) {
                let relative = path_segments[(start_index + anchor_segments.len())..].to_vec();
                if !relative.is_empty() {
                    return relative;
                }
            }
        }
        vec![Self::path_leaf(path, fallback_name)]
    }

    pub fn split_segments(path: &str) -> Vec<String> {
        path.replace('\\', "/")
            .split('/')
            .map(str::trim)
            .filter(|segment| !segment.is_empty())
            .map(|segment| segment.to_string())
            .collect()
    }

    pub fn find_anchor_start(
        path_segments: &[String],
        anchor_segments: &[String],
    ) -> Option<usize> {
        for index in 0..=(path_segments.len() - anchor_segments.len()) {
            let matches = anchor_segments.iter().enumerate().all(|(offset, anchor)| {
                canonical_name_key(&path_segments[index + offset]) == canonical_name_key(anchor)
            });
            if matches {
                return Some(index);
            }
        }
        None
    }

    pub fn path_leaf(path: &str, fallback_name: &str) -> String {
        Self::split_segments(path)
            .last()
            .cloned()
            .unwrap_or_else(|| fallback_name.to_string())
    }
}

/// File extensions that indicate 3DMigoto mod assets.
const MOD_ASSET_EXTENSIONS: &[&str] = &["buf", "ib", "dds", "hlsl", "vb"];

/// Section prefixes that indicate a valid 3DMigoto mod ini.
const MOD_SECTION_PREFIXES: &[&str] = &[
    "textureoverride",
    "shaderoverride",
    "resource",
    "shaderregex",
    "commandlist",
];

fn is_mod_section_name(section: &str) -> bool {
    let lower = canonical_name_key(section);
    lower == "include" || MOD_SECTION_PREFIXES.iter().any(|p| lower.starts_with(p))
}

/// A folder with a root mod ini becomes a `VariantContainer` at this many
/// ini-bearing children — or at the lower bar when its ini names subfolders.
const VARIANT_CONTAINER_MIN_CHILDREN: usize = 3;
const VARIANT_CONTAINER_MIN_CHILDREN_REFERENCED: usize = 2;

/// One directory pass: the folder's mod ini candidates, child dirs and asset presence.
pub(crate) struct FolderScan {
    /// `.ini` files directly inside the folder, `desktop.ini` excluded.
    ini_files: Vec<PathBuf>,
    pub(crate) child_dirs: Vec<PathBuf>,
    has_assets: bool,
}

/// An inspection failure that cannot be treated as an empty/non-mod folder
/// while building an authoritative disk projection.
#[derive(Debug)]
pub enum ClassificationError {
    ReadDirectory {
        path: PathBuf,
        source: std::io::Error,
    },
    ReadDirectoryEntry {
        path: PathBuf,
        source: std::io::Error,
    },
    ReadEntryMetadata {
        path: PathBuf,
        source: std::io::Error,
    },
    ReadIni {
        path: PathBuf,
        source: std::io::Error,
    },
    InvalidIniEncoding {
        path: PathBuf,
    },
}

impl fmt::Display for ClassificationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ReadDirectory { path, source } => {
                write!(
                    formatter,
                    "Failed to read directory '{}': {source}",
                    path.display()
                )
            }
            Self::ReadDirectoryEntry { path, source } => write!(
                formatter,
                "Failed to read a directory entry in '{}': {source}",
                path.display()
            ),
            Self::ReadEntryMetadata { path, source } => write!(
                formatter,
                "Failed to inspect directory entry '{}': {source}",
                path.display()
            ),
            Self::ReadIni { path, source } => {
                write!(
                    formatter,
                    "Failed to read INI file '{}': {source}",
                    path.display()
                )
            }
            Self::InvalidIniEncoding { path } => write!(
                formatter,
                "Unsupported INI encoding in '{}'; use UTF-8, Shift-JIS, GBK, UTF-16LE, or Windows-1252",
                path.display()
            ),
        }
    }
}

impl std::error::Error for ClassificationError {}

fn is_ignored_os_ini(fname: &str) -> bool {
    names_equal_by_key(fname, "desktop.ini")
        || names_equal_by_key(fname, "disabled_desktop.ini")
        || names_equal_by_key(fname, "disabled desktop.ini")
}

/// True when an `.ini` filename is disabled using the 3DMigoto `DISABLED` prefix convention.
fn is_disabled_ini_filename(fname: &str) -> bool {
    fname
        .get(..8)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("disabled"))
}

/// True when any segment of a mod-relative path carries an authoritative or legacy `DISABLED` prefix.
pub fn is_disabled_relative_path(rel_path: &str) -> bool {
    !crate::shared::folder_policy::is_effectively_enabled_path(rel_path)
}

fn scan_folder(path: &Path) -> Option<FolderScan> {
    let entries = fs::read_dir(path).ok()?;

    let mut scan = FolderScan {
        ini_files: Vec::new(),
        child_dirs: Vec::new(),
        has_assets: false,
    };

    for entry in entries.filter_map(|e| e.ok()) {
        // `file_type()` comes free from the directory read; `is_dir()`/`is_file()`
        // would each cost a fresh stat, and this runs per entry of every folder.
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let p = entry.path();
        if file_type.is_dir() {
            let fname = path_file_name_lossy(&p).unwrap_or_default();
            if !fname.starts_with('.') {
                scan.child_dirs.push(p);
            }
        } else if file_type.is_file() {
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();

            if ext == "ini" {
                let fname = path_file_name_lossy(&p).unwrap_or_default();
                if !is_ignored_os_ini(&fname) {
                    scan.ini_files.push(p);
                }
            } else if !scan.has_assets && MOD_ASSET_EXTENSIONS.contains(&ext.as_str()) {
                scan.has_assets = true;
            }
        }
    }

    Some(scan)
}

pub(crate) fn scan_folder_strict(path: &Path) -> Result<FolderScan, ClassificationError> {
    let entries = fs::read_dir(path).map_err(|source| ClassificationError::ReadDirectory {
        path: path.to_path_buf(),
        source,
    })?;
    let mut scan = FolderScan {
        ini_files: Vec::new(),
        child_dirs: Vec::new(),
        has_assets: false,
    };

    for entry in entries {
        let entry = entry.map_err(|source| ClassificationError::ReadDirectoryEntry {
            path: path.to_path_buf(),
            source,
        })?;
        let entry_path = entry.path();
        let file_type =
            entry
                .file_type()
                .map_err(|source| ClassificationError::ReadEntryMetadata {
                    path: entry_path.clone(),
                    source,
                })?;
        if file_type.is_dir() {
            let fname = path_file_name_lossy(&entry_path).unwrap_or_default();
            if !fname.starts_with('.') {
                scan.child_dirs.push(entry_path);
            }
        } else if file_type.is_file() {
            let ext = entry_path
                .extension()
                .and_then(|extension| extension.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            if ext == "ini" {
                let fname = path_file_name_lossy(&entry_path).unwrap_or_default();
                if !is_ignored_os_ini(&fname) {
                    scan.ini_files.push(entry_path);
                }
            } else if !scan.has_assets && MOD_ASSET_EXTENSIONS.contains(&ext.as_str()) {
                scan.has_assets = true;
            }
        }
    }

    Ok(scan)
}

#[derive(Clone, Copy)]
enum StrictMode {
    BestEffort,
    #[cfg(test)]
    StrictAll,
    StrictDirsTolerantIni,
}

/// What a single `.ini` file inside a mod folder contributes to classification.
struct IniScan {
    is_mod: bool,
    /// A 0 KB ini counts as a mod ini, but is reported as corrupt.
    is_corrupt: bool,
    has_encoding_warning: bool,
    referenced_subs: Vec<String>,
}

fn scan_ini_file(path: &Path) -> IniScan {
    let mut scan = IniScan {
        is_mod: false,
        is_corrupt: false,
        has_encoding_warning: false,
        referenced_subs: Vec::new(),
    };

    let Ok(meta) = fs::metadata(path) else {
        return scan;
    };
    if meta.len() == 0 {
        scan.is_mod = true;
        scan.is_corrupt = true;
        return scan;
    }
    if meta.len() > crate::modules::library::api::ini::document::MAX_INI_BYTES {
        return scan;
    }

    let Ok(bytes) = fs::read(path) else {
        return scan;
    };
    let (content, _, _) = crate::modules::library::api::ini::document::decode_ini_bytes(&bytes);

    let (is_mod, referenced_subs) = scan_ini_content(&content);
    scan.is_mod = is_mod;
    scan.referenced_subs = referenced_subs;
    scan
}

fn scan_ini_file_strict(
    path: &Path,
    fail_on_encoding: bool,
) -> Result<IniScan, ClassificationError> {
    let len = fs::metadata(path)
        .map_err(|source| ClassificationError::ReadIni {
            path: path.to_path_buf(),
            source,
        })?
        .len();
    if len == 0 {
        return Ok(IniScan {
            is_mod: true,
            is_corrupt: true,
            has_encoding_warning: false,
            referenced_subs: Vec::new(),
        });
    }
    if len > crate::modules::library::api::ini::document::MAX_INI_BYTES {
        return Ok(IniScan {
            is_mod: false,
            is_corrupt: false,
            has_encoding_warning: false,
            referenced_subs: Vec::new(),
        });
    }

    let bytes = fs::read(path).map_err(|source| ClassificationError::ReadIni {
        path: path.to_path_buf(),
        source,
    })?;
    let (content, _, clean) = crate::modules::library::api::ini::document::decode_ini_bytes(&bytes);
    if !clean && fail_on_encoding {
        return Err(ClassificationError::InvalidIniEncoding {
            path: path.to_path_buf(),
        });
    }
    if !clean {
        log::warn!(
            "Unsupported INI encoding in '{}'; continuing onboarding classification with lossy UTF-8 fallback",
            path.display()
        );
    }
    let (is_mod, referenced_subs) = scan_ini_content(&content);
    Ok(IniScan {
        is_mod,
        is_corrupt: false,
        has_encoding_warning: !clean,
        referenced_subs,
    })
}

fn scan_folder_for_mode(
    path: &Path,
    mode: StrictMode,
) -> Result<Option<FolderScan>, ClassificationError> {
    match mode {
        StrictMode::BestEffort => Ok(scan_folder(path)),
        #[cfg(test)]
        StrictMode::StrictAll => scan_folder_strict(path).map(Some),
        StrictMode::StrictDirsTolerantIni => scan_folder_strict(path).map(Some),
    }
}

fn scan_ini_file_for_mode(path: &Path, mode: StrictMode) -> Result<IniScan, ClassificationError> {
    match mode {
        StrictMode::BestEffort => Ok(scan_ini_file(path)),
        #[cfg(test)]
        StrictMode::StrictAll => scan_ini_file_strict(path, true),
        StrictMode::StrictDirsTolerantIni => scan_ini_file_strict(path, false),
    }
}

/// Returns the node type, a list of diagnostic reasons, and a list of warnings.
fn classify_folder_with_mode(
    path: &Path,
    mode: StrictMode,
) -> Result<(NodeType, Vec<String>, Vec<String>), ClassificationError> {
    if !path.is_dir() {
        return Ok((NodeType::ContainerFolder, vec![], vec![]));
    }

    let Some(scan) = scan_folder_for_mode(path, mode)? else {
        return Ok((NodeType::ContainerFolder, vec![], vec![]));
    };
    classify_folder_from_scan(&scan, mode)
}

fn classify_folder_from_scan(
    scan: &FolderScan,
    mode: StrictMode,
) -> Result<(NodeType, Vec<String>, Vec<String>), ClassificationError> {
    let ini_files = &scan.ini_files;
    let child_dirs = &scan.child_dirs;
    let has_assets = scan.has_assets;

    // Scan ini files for mod sections and referenced subfolders
    let mut has_mod_ini = false;
    let mut reasons: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut referenced_subs: Vec<String> = Vec::new();

    for ini_path in ini_files {
        let fname = path_file_name_lossy(ini_path).unwrap_or_default();
        let scan = scan_ini_file_for_mode(ini_path, mode)?;

        let is_disabled_ini = is_disabled_ini_filename(&fname);

        if scan.is_corrupt {
            has_mod_ini = true;
            if !is_disabled_ini {
                warnings.push(format!("[WARNING] Corrupt INI file: {} (0 KB)", fname));
            }
            reasons.push(format!("Corrupt Mod ini: {fname}"));
            continue;
        }

        if scan.has_encoding_warning && !is_disabled_ini {
            warnings.push(format!("[WARNING] Lossy INI encoding: {}", fname));
        }

        if scan.is_mod {
            has_mod_ini = true;
            reasons.push(format!("Mod ini: {fname}"));
        }
        referenced_subs.extend(scan.referenced_subs);
    }

    if !referenced_subs.is_empty() {
        reasons.push(format!(
            "References subfolders: {}",
            referenced_subs.join(", ")
        ));
    }

    // Each `has_any_mod_ini` is a full child scan plus an ini read, so only run
    // it when a root ini makes the answer reachable, and stop at the threshold
    // the check below compares against.
    let child_dirs_with_ini = if has_mod_ini {
        let mut count = 0;
        for dir in child_dirs {
            if has_any_mod_ini_for_mode(dir, mode)? {
                count += 1;
                if count == VARIANT_CONTAINER_MIN_CHILDREN {
                    break;
                }
            }
        }
        count
    } else {
        0
    };

    // 2. VariantContainer explicit check
    // MUST have a root mod ini AND enough variant subfolders
    if has_mod_ini
        && (child_dirs_with_ini >= VARIANT_CONTAINER_MIN_CHILDREN
            || (!referenced_subs.is_empty()
                && child_dirs_with_ini >= VARIANT_CONTAINER_MIN_CHILDREN_REFERENCED))
    {
        reasons.push(format!(
            "{child_dirs_with_ini} child dirs with mod ini -> VariantContainer"
        ));
        return Ok((NodeType::VariantContainer, reasons, warnings));
    }

    // 1. ModPackRoot explicit check (Has INI and Assets)
    if has_mod_ini && has_assets {
        reasons.push("Has mod ini and mod assets -> ModPackRoot".into());
        return Ok((NodeType::ModPackRoot, reasons, warnings));
    }

    // 3. Fallback for non-Mod folders
    if !has_mod_ini {
        reasons.push("No root mod ini and not enough variant subfolders -> ContainerFolder".into());
        return Ok((NodeType::ContainerFolder, reasons, warnings));
    }

    // 4. Meaningful children check for FlatModRoot (Requires Mod INI)
    let has_meaningful_children = child_dirs.iter().any(|dir| {
        let fname = path_file_name_lossy(dir).unwrap_or_default();
        !referenced_subs
            .iter()
            .any(|sub| names_equal_by_key(sub, &fname))
    });

    if !has_meaningful_children {
        reasons.push(
            "No meaningful subfolders (all children are internal/assets) -> FlatModRoot".into(),
        );
        return Ok((NodeType::FlatModRoot, reasons, warnings));
    }

    // 5. Fallback ModPackRoot (Has Mod INI but no assets, yet has meaningful subfolders)
    reasons.push("Fallback -> ModPackRoot (no assets, but has ini and meaningful folders)".into());
    Ok((NodeType::ModPackRoot, reasons, warnings))
}

/// Returns best-effort subfolder names referenced by `filename=` directives in
/// this directory's `.ini` files (used to mark child asset folders as `InternalAssets`).
pub(crate) fn collect_referenced_subfolders(path: &Path) -> Vec<String> {
    let Some(scan) = scan_folder(path) else {
        return Vec::new();
    };
    let mut referenced_subs = Vec::new();
    for ini_path in &scan.ini_files {
        let ini_scan = scan_ini_file(ini_path);
        for sub in ini_scan.referenced_subs {
            if !referenced_subs
                .iter()
                .any(|existing: &String| names_equal_by_key(existing, &sub))
            {
                referenced_subs.push(sub);
            }
        }
    }
    referenced_subs
}

/// Returns a best-effort folder classification for non-authoritative UI discovery.
/// Read and decode failures intentionally remain non-fatal here.
pub fn classify_folder(path: &Path) -> (NodeType, Vec<String>, Vec<String>) {
    classify_folder_with_mode(path, StrictMode::BestEffort).unwrap_or((
        NodeType::ContainerFolder,
        vec![],
        vec![],
    ))
}

/// Reuses a strict directory pass when a caller also needs the child folders
/// for a separate operation, such as building a filesystem census.
#[cfg(test)]
pub(crate) fn classify_folder_strict_from_scan(
    scan: &FolderScan,
) -> Result<(NodeType, Vec<String>, Vec<String>), ClassificationError> {
    classify_folder_from_scan(scan, StrictMode::StrictAll)
}

/// Onboarding discovery fails on unreadable directories, but falls back cleanly
/// to lossy UTF-8 when an individual INI file uses an exotic/mixed encoding.
pub(crate) fn classify_folder_onboarding_from_scan(
    scan: &FolderScan,
) -> Result<(NodeType, Vec<String>, Vec<String>), ClassificationError> {
    classify_folder_from_scan(scan, StrictMode::StrictDirsTolerantIni)
}

fn has_any_mod_ini_for_mode(path: &Path, mode: StrictMode) -> Result<bool, ClassificationError> {
    let Some(scan) = scan_folder_for_mode(path, mode)? else {
        return Ok(false);
    };
    for ini_path in &scan.ini_files {
        if scan_ini_file_for_mode(ini_path, mode)?.is_mod {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Scan INI content for mod section headers and `filename=` references.
///
/// Returns: (has_mod_section, referenced_subfolder_names)
fn scan_ini_content(content: &str) -> (bool, Vec<String>) {
    let mut has_mod_section = false;
    let mut referenced_subs: Vec<String> = Vec::new();

    for line in content.lines() {
        let trimmed = line.trim();

        // Check section headers (allows trailing `;` comments)
        if let Some(section) =
            crate::modules::library::api::ini::document::parse_ini_section_name(trimmed)
        {
            if is_mod_section_name(section) {
                has_mod_section = true;
            }
            continue;
        }

        // Check filename= references for subfolder detection
        if let Some((key, value)) = trimmed.split_once('=') {
            if !key.trim().eq_ignore_ascii_case("filename") {
                continue;
            }

            let mut val = value.trim();
            while let Some(stripped) = val.strip_prefix("./").or_else(|| val.strip_prefix(".\\")) {
                val = stripped.trim_start();
            }
            // Extract first path component (subfolder name). Any path containing a
            // separator names a subfolder even when that subfolder contains a dot (e.g. `v1.0/a.buf`).
            let mut parts = val.split(['/', '\\']);
            if let Some(sub) = parts.next() {
                let sub = sub.trim();
                let has_subpath = parts.next().is_some();
                if !sub.is_empty()
                    && (has_subpath || !sub.contains('.'))
                    && !sub.starts_with('$')
                    && !referenced_subs
                        .iter()
                        .any(|item| names_equal_by_key(item, sub))
                {
                    referenced_subs.push(sub.to_string());
                }
            }
        }
    }

    (has_mod_section, referenced_subs)
}

#[cfg(test)]
#[path = "tests/classifier_tests.rs"]
mod tests;
