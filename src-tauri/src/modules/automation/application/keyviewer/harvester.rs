//! Typed KeyViewer target harvesting from enabled mod INI files.
//!
//! A resource hash alone is not a safe runtime observer: a character mod can
//! contain body, face, dress, and shared texture hashes. The harvester keeps
//! the resource slot and draw discriminator so the selector can prefer
//! geometry without rescanning INI files later.

use crate::modules::library::api::ini::document::list_ini_files;
use crate::modules::matching::api::deep_matcher::models::types::RuntimeResourceKind;
use crate::shared::errors::AppError;
use regex::Regex;
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{atomic::Ordering, Arc, LazyLock};

#[path = "harvester_cache.rs"]
mod harvester_cache;
pub(crate) use harvester_cache::harvest_cache_metrics;
#[cfg(test)]
use harvester_cache::record_harvest_read;
use harvester_cache::{
    cache_path_key, ini_content_digest, snapshot_ini_files, CachedModHarvest, HarvestCacheKey,
    IniFileContent, IniFileContents, HARVESTED_MODS, HARVEST_CACHE, HARVEST_CACHE_HITS,
    HARVEST_CACHE_MISSES,
};
#[cfg(test)]
pub(crate) use harvester_cache::{
    cached_entry_count_for_root, harvest_digest_count, harvest_read_count,
};
pub use harvester_cache::{
    evict_cached_root_by_key, invalidate_cached_mod, invalidate_cached_mods, retain_cached_mods,
};

static HASH_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\s*hash\s*=\s*(?:0x)?([0-9a-f]{8})\s*(?:[;#].*)?$").expect("valid hash regex")
});

static TEXTURE_OVERRIDE_SECTION_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\s*\[(TextureOverride[^\]]*)\]\s*(?:[;#].*)?$")
        .expect("valid texture override section regex")
});

const DENYLIST_PREFIXES: &[&str] = &[
    "textureoverridenotification",
    "textureoverrideui",
    "textureoverridecursor",
];

/// Installed `checktextureoverride` callback slots. Harvesting accepts a
/// target only when the package can observe that exact resource slot.
#[derive(Debug, Clone, Default)]
pub struct HarvestCapabilities {
    callback_slots: HashSet<String>,
}

impl HarvestCapabilities {
    pub fn from_callback_slots<I, S>(slots: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        Self {
            callback_slots: slots
                .into_iter()
                .map(|slot| slot.as_ref().trim().to_ascii_lowercase())
                .filter(|slot| !slot.is_empty())
                .collect(),
        }
    }

    fn supports(&self, slot: &str) -> bool {
        self.callback_slots.contains(slot)
    }

    pub(crate) fn cache_key(&self) -> String {
        let mut slots: Vec<_> = self.callback_slots.iter().cloned().collect();
        slots.sort_unstable();
        slots.join(",")
    }
}

/// Resource target from an enabled `TextureOverride` section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarvestedTarget {
    pub hash: String,
    pub resource_kind: RuntimeResourceKind,
    pub callback_slot: String,
    pub match_first_index: Option<u32>,
    pub section_name: String,
    pub file_path: PathBuf,
}

#[derive(Debug, Default)]
struct OverrideSection {
    name: String,
    hashes: Vec<String>,
    slots: HashSet<String>,
    has_shader_slot: bool,
    match_first_index: Option<u32>,
}

impl OverrideSection {
    fn new(name: String) -> Self {
        Self {
            name,
            hashes: Vec::new(),
            slots: HashSet::new(),
            has_shader_slot: false,
            match_first_index: None,
        }
    }

    fn observe(&mut self, line: &str) {
        if let Some(captures) = HASH_RE.captures(line) {
            self.hashes.push(captures[1].to_ascii_lowercase());
            return;
        }

        let Some((key, value)) = assignment(line) else {
            return;
        };
        let key = key.to_ascii_lowercase();
        if resource_kind_for_slot(&key).is_some() {
            self.slots.insert(key);
            return;
        }
        if matches!(key.as_str(), "ps" | "vs" | "cs" | "gs" | "hs" | "ds") {
            self.has_shader_slot = true;
            return;
        }
        if key == "match_first_index" {
            self.match_first_index = parse_u32(value).or(self.match_first_index);
        }
    }

    fn finish(self, file_path: &Path, capabilities: &HarvestCapabilities) -> Vec<HarvestedTarget> {
        if self.has_shader_slot && self.slots.is_empty() {
            return Vec::new();
        }
        let Some((resource_kind, callback_slot)) = self.select_resource(capabilities) else {
            return Vec::new();
        };
        self.hashes
            .into_iter()
            .map(|hash| HarvestedTarget {
                hash,
                resource_kind,
                callback_slot: callback_slot.clone(),
                match_first_index: self.match_first_index,
                section_name: self.name.clone(),
                file_path: file_path.to_path_buf(),
            })
            .collect()
    }

    fn select_resource(
        &self,
        capabilities: &HarvestCapabilities,
    ) -> Option<(RuntimeResourceKind, String)> {
        let mut slots: Vec<_> = self.slots.iter().cloned().collect();
        slots.sort_by(|left, right| {
            slot_rank(left)
                .cmp(&slot_rank(right))
                .then_with(|| left.cmp(right))
        });
        for slot in slots {
            let resource_kind = resource_kind_for_slot(&slot)?;
            if capabilities.supports(&slot) {
                return Some((resource_kind, slot));
            }
        }

        // Older packages frequently name the section but do not state `vb0`.
        // This fallback is only valid when the installed profile confirms its
        // `vb0` callback, never just because a section happens to say Position.
        if section_is_position(&self.name) && capabilities.supports("vb0") {
            return Some((RuntimeResourceKind::PositionVb, "vb0".to_string()));
        }
        None
    }
}

fn is_denylisted(section_name: &str) -> bool {
    let lower = section_name.to_ascii_lowercase();
    DENYLIST_PREFIXES
        .iter()
        .any(|prefix| lower.starts_with(prefix))
}

fn assignment(line: &str) -> Option<(&str, &str)> {
    let line = line.split([';', '#']).next()?.trim();
    let (key, value) = line.split_once('=')?;
    let key = key.trim();
    let value = value.trim();
    (!key.is_empty() && !value.is_empty()).then_some((key, value))
}

fn parse_u32(value: &str) -> Option<u32> {
    let value = value.trim();
    value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
        .map_or_else(
            || value.parse().ok(),
            |hex| u32::from_str_radix(hex, 16).ok(),
        )
}

fn resource_kind_for_slot(slot: &str) -> Option<RuntimeResourceKind> {
    match slot {
        "vb0" => Some(RuntimeResourceKind::PositionVb),
        "vb1" | "vb2" => Some(RuntimeResourceKind::DrawVb),
        "ib" => Some(RuntimeResourceKind::IndexBuffer),
        _ if slot.starts_with("ps-t")
            && !slot[4..].is_empty()
            && slot[4..]
                .chars()
                .all(|character| character.is_ascii_digit()) =>
        {
            Some(RuntimeResourceKind::Texture)
        }
        _ if slot.starts_with("vb")
            && !slot[2..].is_empty()
            && slot[2..]
                .chars()
                .all(|character| character.is_ascii_digit()) =>
        {
            Some(RuntimeResourceKind::VertexBuffer)
        }
        _ => None,
    }
}

fn slot_rank(slot: &str) -> u8 {
    match resource_kind_for_slot(slot) {
        Some(RuntimeResourceKind::PositionVb) => 0,
        Some(RuntimeResourceKind::DrawVb | RuntimeResourceKind::VertexBuffer) => 1,
        Some(RuntimeResourceKind::IndexBuffer) => 2,
        Some(RuntimeResourceKind::Texture) => 3,
        Some(RuntimeResourceKind::Shader) | None => 4,
    }
}

fn section_is_position(section_name: &str) -> bool {
    section_name
        .to_ascii_lowercase()
        .strip_prefix("textureoverride")
        .is_some_and(|name| name.ends_with("position"))
}

/// Harvest observer-ready, typed targets from one INI file.
pub fn harvest_targets_from_ini(
    file_path: &Path,
    capabilities: &HarvestCapabilities,
) -> Result<Vec<HarvestedTarget>, AppError> {
    let bytes = fs::read(file_path)?;
    let (text, _, _) = crate::modules::library::api::ini::document::decode_ini_bytes(&bytes);
    Ok(harvest_targets_from_text(&text, file_path, capabilities))
}

fn harvest_targets_from_text(
    text: &str,
    file_path: &Path,
    capabilities: &HarvestCapabilities,
) -> Vec<HarvestedTarget> {
    let mut targets = Vec::new();
    let mut current: Option<OverrideSection> = None;

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            if let Some(section) = current.take() {
                targets.extend(section.finish(file_path, capabilities));
            }
            current = TEXTURE_OVERRIDE_SECTION_RE
                .captures(trimmed)
                .map(|captures| captures[1].to_string())
                .filter(|name| !is_denylisted(name))
                .map(OverrideSection::new);
            continue;
        }
        if let Some(section) = current.as_mut() {
            section.observe(trimmed);
        }
    }
    if let Some(section) = current {
        targets.extend(section.finish(file_path, capabilities));
    }
    targets
}

/// Everything one pass over a mod's INI files yields.
#[derive(Debug, Clone, Default)]
pub struct ModHarvest {
    pub targets: Vec<HarvestedTarget>,
    pub keybinds: Vec<crate::modules::library::api::ini::document::KeyBinding>,
    /// Lowercased `[Key*]` section -> compact cycle label summary from `ini::cycles`.
    pub cycle_summaries: BTreeMap<String, String>,
    /// Lowercased `[Key*]` section -> inferred human label from controlled `$var` or comment.
    pub control_labels: BTreeMap<String, String>,
    /// `true` when any `[Key*]` condition checks `$lock` or `$swaplock`.
    pub has_lock_guard: bool,
    /// `true` when any INI file renders its own `PrintText`/`TextParams` HUD.
    pub has_builtin_hud: bool,
    /// Optional key binding from `[KeyHelp]` if present.
    pub help_key: Option<String>,
    /// Digest of every effective INI read for this mod. The generator uses
    /// these to distinguish a real INI edit from an unchanged watcher burst.
    pub ini_fingerprints: Vec<String>,
}

/// Harvest targets and key bindings from one mod with exactly one INI read per
/// file. This runs during artifact generation, never from the Present loop.
pub fn harvest_mod(
    mod_path: &Path,
    capabilities: &HarvestCapabilities,
) -> Result<Arc<ModHarvest>, AppError> {
    let ini_files = list_ini_files(mod_path)?;
    let key = HarvestCacheKey {
        mod_path: cache_path_key(mod_path),
        capability_slots: capabilities.cache_key(),
    };
    let (snapshots, contents) = match snapshot_ini_files(&ini_files) {
        Ok(snapshot) => snapshot,
        // A file can disappear between a watcher event and the sync. Preserve
        // the prior best-effort harvest behaviour, but do not cache uncertainty.
        Err(error) => {
            log::warn!(
                "[keyviewer] Could not snapshot INI files in {}: {error}",
                mod_path.display()
            );
            HARVEST_CACHE_MISSES.fetch_add(1, Ordering::Relaxed);
            let harvest = Arc::new(harvest_ini_files(ini_files, capabilities)?);
            HARVESTED_MODS.fetch_add(1, Ordering::Relaxed);
            return Ok(harvest);
        }
    };

    let cached_harvest = {
        let cache = crate::shared::sync::lock(&HARVEST_CACHE);
        cache
            .get(&key)
            .filter(|cached| cached.files == snapshots)
            .map(|cached| Arc::clone(&cached.harvest))
    };
    if let Some(harvest) = cached_harvest {
        HARVEST_CACHE_HITS.fetch_add(1, Ordering::Relaxed);
        return Ok(harvest);
    }

    HARVEST_CACHE_MISSES.fetch_add(1, Ordering::Relaxed);
    let harvest = Arc::new(harvest_ini_contents(contents, capabilities));
    HARVESTED_MODS.fetch_add(1, Ordering::Relaxed);
    crate::shared::sync::lock(&HARVEST_CACHE).insert(
        key,
        CachedModHarvest {
            files: snapshots,
            harvest: Arc::clone(&harvest),
        },
    );
    Ok(harvest)
}

fn harvest_ini_files(
    ini_files: Vec<PathBuf>,
    capabilities: &HarvestCapabilities,
) -> Result<ModHarvest, AppError> {
    let contents = ini_files
        .into_iter()
        .filter_map(|ini_path| {
            #[cfg(test)]
            record_harvest_read(&ini_path);
            let bytes = match fs::read(&ini_path) {
                Ok(bytes) => bytes,
                Err(error) => {
                    log::warn!("[keyviewer] Failed to read {}: {error}", ini_path.display());
                    return None;
                }
            };
            let content_digest = ini_content_digest(&ini_path, &bytes);
            Some(IniFileContent {
                path: ini_path,
                bytes,
                content_digest,
            })
        })
        .collect();
    Ok(harvest_ini_contents(contents, capabilities))
}

fn format_cycle_summary(
    summary: &crate::modules::library::api::ini::cycles::IniKeyControlSummary,
) -> Option<String> {
    if !summary.cycle_labels.is_empty() {
        let count = summary.cycle_labels.len();
        if count <= 3 {
            return Some(format!("({})", summary.cycle_labels.join(" / ")));
        }
        let remaining = count.saturating_sub(2);
        return Some(format!(
            "({} / {} +{remaining} more)",
            summary.cycle_labels[0], summary.cycle_labels[1]
        ));
    }
    if summary.raw_values.len() >= 2 {
        let count = summary.raw_values.len();
        if count <= 3 {
            return Some(format!("({})", summary.raw_values.join(" / ")));
        }
        return Some(format!("[{count} states]"));
    }
    None
}

fn contains_ascii_ci(haystack: &str, needle: &[u8]) -> bool {
    let bytes = haystack.as_bytes();
    if needle.is_empty() || bytes.len() < needle.len() {
        return false;
    }
    bytes
        .windows(needle.len())
        .any(|window| window.eq_ignore_ascii_case(needle))
}

fn has_active_builtin_hud_directive(text: &str) -> bool {
    text.lines().any(|line| {
        let code = line.split([';', '#']).next().unwrap_or("").trim();
        !code.is_empty()
            && (contains_ascii_ci(code, b"printtext") || contains_ascii_ci(code, b"textparams"))
    })
}

fn is_help_or_menu_section(section_name: &str) -> bool {
    let trimmed = section_name.trim();
    trimmed.eq_ignore_ascii_case("keyhelp")
        || trimmed.eq_ignore_ascii_case("keymenu")
        || trimmed.eq_ignore_ascii_case("keyhud")
        || trimmed.eq_ignore_ascii_case("keytoggleui")
        || trimmed.eq_ignore_ascii_case("keyui")
}

fn harvest_ini_contents(
    contents: IniFileContents,
    capabilities: &HarvestCapabilities,
) -> ModHarvest {
    use crate::modules::library::api::ini::{cycles, document};

    let mut harvest = ModHarvest::default();
    for IniFileContent {
        path: ini_path,
        bytes,
        content_digest,
    } in contents
    {
        harvest.ini_fingerprints.push(format!("{content_digest:x}"));
        let decoded = document::decode_ini_source(&bytes);
        if !harvest.has_builtin_hud && has_active_builtin_hud_directive(&decoded.text) {
            harvest.has_builtin_hud = true;
        }
        harvest.targets.extend(harvest_targets_from_text(
            &decoded.text,
            &ini_path,
            capabilities,
        ));
        if bytes.len() as u64 <= document::MAX_PARSEABLE_INI_BYTES {
            let parsed_keybinds: Vec<_> =
                document::parse_key_bindings_from_decoded(&decoded.text, decoded.clean)
                    .into_iter()
                    .filter(|binding| {
                        binding
                            .key
                            .as_deref()
                            .is_some_and(|key| !key.trim().is_empty())
                            || binding
                                .back
                                .as_deref()
                                .is_some_and(|back| !back.trim().is_empty())
                    })
                    .collect();
            if !parsed_keybinds.is_empty() {
                let raw_lines: Vec<&str> = decoded.text.lines().collect();
                let controls = cycles::analyze_ini_key_controls(&raw_lines, &parsed_keybinds);
                for (section_lower, summary) in controls {
                    if let Some(inferred) = summary.inferred_var_label.as_ref() {
                        harvest
                            .control_labels
                            .entry(section_lower.clone())
                            .or_insert_with(|| inferred.clone());
                    }
                    if let Some(formatted) = format_cycle_summary(&summary) {
                        harvest
                            .cycle_summaries
                            .entry(section_lower)
                            .or_insert(formatted);
                    }
                }
                for binding in &parsed_keybinds {
                    if binding.condition.as_deref().is_some_and(|c| {
                        contains_ascii_ci(c, b"$lock") || contains_ascii_ci(c, b"$swaplock")
                    }) {
                        harvest.has_lock_guard = true;
                    }
                    if harvest.help_key.is_none() && is_help_or_menu_section(&binding.section_name)
                    {
                        harvest.help_key = binding
                            .key
                            .as_deref()
                            .map(str::trim)
                            .filter(|k| !k.is_empty())
                            .map(str::to_string);
                    }
                }
                harvest.keybinds.extend(parsed_keybinds);
            }
        }
    }
    harvest
}

#[cfg(test)]
#[path = "harvest_dispatch_benchmark.rs"]
mod dispatch_benchmark;

#[cfg(test)]
#[path = "harvest_cache_benchmark.rs"]
mod cache_benchmark;
