//! Preset-to-preset collection diffing, Explorer-rename-tolerant folder IDs,
//! and metadata-first compressed archive helpers (`manifest.json` as entry #1).

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::shared::errors::AppError;

const MANIFEST_ENTRY_NAME: &str = "manifest.json";
const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;
const MAX_LABEL_CHARS: usize = 48;

/// Lightweight mod state item used for preset-to-preset collection comparison.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct CollectionModStateEntry {
    pub mod_key: String,
    pub mod_name: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct CollectionStateChangeDto {
    pub mod_key: String,
    pub mod_name: String,
    pub source_enabled: bool,
    pub target_enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct CollectionIniVarChangeDto {
    pub key: String,
    pub source_value: Option<String>,
    pub target_value: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct CollectionPresetDiffDto {
    pub added_mods: Vec<CollectionModStateEntry>,
    pub removed_mods: Vec<CollectionModStateEntry>,
    pub state_changes: Vec<CollectionStateChangeDto>,
    pub ini_var_changes: Vec<CollectionIniVarChangeDto>,
}

/// Compare two collection snapshots (`source` → `target`) without touching disk.
pub fn diff_collection_presets(
    source_mods: &[CollectionModStateEntry],
    target_mods: &[CollectionModStateEntry],
    source_ini_vars: &BTreeMap<String, String>,
    target_ini_vars: &BTreeMap<String, String>,
) -> CollectionPresetDiffDto {
    let source_map: BTreeMap<&str, &CollectionModStateEntry> = source_mods
        .iter()
        .map(|m| (m.mod_key.as_str(), m))
        .collect();
    let target_map: BTreeMap<&str, &CollectionModStateEntry> = target_mods
        .iter()
        .map(|m| (m.mod_key.as_str(), m))
        .collect();

    let mut added_mods = Vec::new();
    let mut removed_mods = Vec::new();
    let mut state_changes = Vec::new();

    for (key, target) in &target_map {
        match source_map.get(key) {
            None => added_mods.push((*target).clone()),
            Some(source) if source.enabled != target.enabled => {
                state_changes.push(CollectionStateChangeDto {
                    mod_key: (*key).to_string(),
                    mod_name: target.mod_name.clone(),
                    source_enabled: source.enabled,
                    target_enabled: target.enabled,
                });
            }
            Some(_) => {}
        }
    }
    for (key, source) in &source_map {
        if !target_map.contains_key(key) {
            removed_mods.push((*source).clone());
        }
    }

    let all_var_keys: BTreeSet<&str> = source_ini_vars
        .keys()
        .chain(target_ini_vars.keys())
        .map(String::as_str)
        .collect();
    let mut ini_var_changes = Vec::new();
    for key in all_var_keys {
        let sv = source_ini_vars.get(key);
        let tv = target_ini_vars.get(key);
        if sv != tv {
            ini_var_changes.push(CollectionIniVarChangeDto {
                key: key.to_string(),
                source_value: sv.cloned(),
                target_value: tv.cloned(),
            });
        }
    }

    CollectionPresetDiffDto {
        added_mods,
        removed_mods,
        state_changes,
        ini_var_changes,
    }
}

fn is_bidi_or_invisible(ch: char) -> bool {
    matches!(
        ch,
        '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2069}'
            | '\u{FEFF}'
    ) || ch.is_control()
}

/// Produce a Windows-Explorer-rename-tolerant folder name: `<sanitized_label> [<8-hex-id>]`.
/// Strips bidi/invisible Unicode and truncates with `…` (never ASCII `...`).
pub fn format_explorer_safe_folder_name(label: &str, id: &str) -> String {
    let cleaned: String = label
        .chars()
        .filter(|ch| !is_bidi_or_invisible(*ch))
        .map(|ch| match ch {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            other => other,
        })
        .collect();
    let trimmed = cleaned.trim().trim_end_matches(['.', ' ']);
    let mut safe_label = if trimmed.is_empty() {
        String::from("Collection")
    } else {
        let chars: Vec<char> = trimmed.chars().collect();
        if chars.len() > MAX_LABEL_CHARS {
            let mut s: String = chars[..MAX_LABEL_CHARS.saturating_sub(1)].iter().collect();
            s.push('…');
            s
        } else {
            trimmed.to_string()
        }
    };
    let hex_suffix: String = id
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .take(8)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    let suffix = if hex_suffix.is_empty() {
        let digest = blake3::hash(id.as_bytes()).to_hex();
        digest[..8].to_string()
    } else {
        hex_suffix
    };
    safe_label.push_str(&format!(" [{suffix}]"));
    safe_label
}

/// Extract the 8-hex-char suffix ID if a folder still carries `[<8-hex>]` after Explorer rename.
pub fn extract_explorer_suffix_id(folder_name: &str) -> Option<String> {
    let start = folder_name.rfind('[')?;
    let end = folder_name.rfind(']')?;
    if end <= start + 1 {
        return None;
    }
    let inner = &folder_name[start + 1..end];
    (inner.len() == 8 && inner.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| inner.to_ascii_lowercase())
}

/// Write a metadata-first Zstd-compressed `.zip` archive where `manifest.json` is ALWAYS entry #0,
/// enabling instant metadata inspection without decompressing the remaining payload.
pub fn write_metadata_first_archive<M: Serialize>(
    dest_path: &Path,
    manifest: &M,
    payload_files: &[(&str, &[u8])],
) -> Result<String, AppError> {
    let manifest_bytes = serde_json::to_vec_pretty(manifest)
        .map_err(|e| AppError::Validation(format!("Failed to serialize archive manifest: {e}")))?;

    let parent = dest_path
        .parent()
        .ok_or_else(|| AppError::Validation("Archive destination has no parent".into()))?;
    std::fs::create_dir_all(parent)?;
    let part_path = dest_path.with_extension("zip.part");
    let mut hasher = blake3::Hasher::new();

    {
        let file = File::create(&part_path)?;
        let mut writer = ZipWriter::new(file);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Zstd);

        writer
            .start_file(MANIFEST_ENTRY_NAME, opts)
            .map_err(|e| AppError::Io(format!("Failed to write manifest entry: {e}")))?;
        writer.write_all(&manifest_bytes)?;
        hasher.update(&manifest_bytes);

        for (rel_path, bytes) in payload_files {
            if rel_path.contains("..") || rel_path.starts_with('/') || rel_path.starts_with('\\') {
                let _ = std::fs::remove_file(&part_path);
                return Err(AppError::Security(format!(
                    "Unsafe relative path in archive payload: {rel_path}"
                )));
            }
            writer
                .start_file(*rel_path, opts)
                .map_err(|e| AppError::Io(format!("Failed to write archive entry: {e}")))?;
            writer.write_all(bytes)?;
            hasher.update(rel_path.as_bytes());
            hasher.update(bytes);
        }
        let mut inner = writer
            .finish()
            .map_err(|e| AppError::Io(format!("Failed to finalize archive: {e}")))?;
        inner.flush()?;
    }

    std::fs::rename(&part_path, dest_path)?;
    Ok(hasher.finalize().to_hex().to_string())
}

/// Fast-read ONLY entry #0 (`manifest.json`) of a metadata-first archive
/// without decompressing the remaining payload.
pub fn read_archive_manifest_fast<M: for<'de> Deserialize<'de>>(
    archive_path: &Path,
) -> Result<M, AppError> {
    let file = File::open(archive_path)?;
    let mut archive =
        ZipArchive::new(file).map_err(|e| AppError::Validation(format!("Invalid archive: {e}")))?;
    if archive.is_empty() {
        return Err(AppError::Validation("Archive is empty".into()));
    }
    let first = archive
        .by_index(0)
        .map_err(|e| AppError::Validation(format!("Failed to open first archive entry: {e}")))?;
    let entry_path = first
        .name()
        .map_err(|e| AppError::Validation(format!("Invalid archive entry name: {e}")))?
        .replace('\\', "/");
    if entry_path != MANIFEST_ENTRY_NAME {
        return Err(AppError::Validation(format!(
            "Expected '{MANIFEST_ENTRY_NAME}' as first archive entry, got '{entry_path}'"
        )));
    }
    if first.size() > MAX_MANIFEST_BYTES {
        return Err(AppError::Validation(
            "Archive manifest exceeds 1 MiB limit".into(),
        ));
    }
    let mut buf = Vec::new();
    first.take(MAX_MANIFEST_BYTES).read_to_end(&mut buf)?;
    serde_json::from_slice(&buf)
        .map_err(|e| AppError::Validation(format!("Invalid archive manifest JSON: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn diffs_collection_presets_and_ini_vars() {
        let src = vec![
            CollectionModStateEntry {
                mod_key: "a".into(),
                mod_name: "Mod A".into(),
                enabled: true,
            },
            CollectionModStateEntry {
                mod_key: "b".into(),
                mod_name: "Mod B".into(),
                enabled: false,
            },
        ];
        let tgt = vec![
            CollectionModStateEntry {
                mod_key: "b".into(),
                mod_name: "Mod B".into(),
                enabled: true,
            },
            CollectionModStateEntry {
                mod_key: "c".into(),
                mod_name: "Mod C".into(),
                enabled: true,
            },
        ];
        let src_vars = BTreeMap::from([("$x".into(), "0".into()), ("$y".into(), "1".into())]);
        let tgt_vars = BTreeMap::from([("$x".into(), "2".into())]);

        let diff = diff_collection_presets(&src, &tgt, &src_vars, &tgt_vars);
        assert_eq!(diff.added_mods.len(), 1);
        assert_eq!(diff.added_mods[0].mod_key, "c");
        assert_eq!(diff.removed_mods.len(), 1);
        assert_eq!(diff.removed_mods[0].mod_key, "a");
        assert_eq!(diff.state_changes.len(), 1);
        assert_eq!(diff.state_changes[0].mod_key, "b");
        assert_eq!(diff.ini_var_changes.len(), 2);
    }

    #[test]
    fn explorer_safe_name_strips_bidi_and_preserves_suffix_id() {
        let name = format_explorer_safe_folder_name("Raid\u{202E}: Set...", "A1B2C3D4-dead-beef");
        assert!(!name.contains('\u{202E}'));
        assert!(!name.contains("..."));
        assert_eq!(
            extract_explorer_suffix_id(&name).as_deref(),
            Some("a1b2c3d4")
        );
        assert_eq!(
            extract_explorer_suffix_id("User Renamed [a1b2c3d4]").as_deref(),
            Some("a1b2c3d4")
        );
    }

    #[test]
    fn metadata_first_archive_reads_manifest_without_extracting_payload() {
        #[derive(Debug, PartialEq, Serialize, Deserialize)]
        struct TestManifest {
            label: String,
            count: u32,
        }
        let dir = TempDir::new().unwrap();
        let archive = dir.path().join("preset.tar.gz");
        let manifest = TestManifest {
            label: "Abyss".into(),
            count: 12,
        };
        let digest = write_metadata_first_archive(
            &archive,
            &manifest,
            &[("mods/test.ini", b"[TextureOverride]\n")],
        )
        .unwrap();
        assert_eq!(digest.len(), 64);
        let read_back: TestManifest = read_archive_manifest_fast(&archive).unwrap();
        assert_eq!(read_back, manifest);
    }
}
