use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::UNIX_EPOCH;

use regex::Regex;
use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use crate::modules::games::api::domain::models::GameType;
use crate::modules::workspace::api::scanner::master_db::asset_pack::CatalogPack;
use crate::platform::fs::recycle_bin::move_path_to_recycle_bin;
use crate::shared::errors::AppError;

const MAX_DUMP_FILES_INSPECTED: usize = 20_000;
const MAX_UNIQUE_HASHES: usize = 500;
const DUMP_PREFIX: &str = "frameanalysis-";

static DUMP_TOKEN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(vb\d+|ib|ps-t\d+|vs|ps|cs)=([0-9a-f]{8,16})")
        .expect("valid frame dump token regex")
});

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct FrameDumpSummaryDto {
    pub name: String,
    #[specta(type = Option<f64>)]
    pub created_unix_ms: Option<i64>,
    #[specta(type = f64)]
    pub file_count: u64,
    #[specta(type = f64)]
    pub size_bytes: u64,
    pub is_truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct FrameDumpHashEntryDto {
    pub hash: String,
    pub resource_kind: String,
    pub slot: String,
    #[specta(type = f64)]
    pub file_count: u64,
    pub sample_file: String,
    pub matched_object_name: Option<String>,
    pub matched_object_type: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct FrameDumpReportDto {
    pub name: String,
    #[specta(type = f64)]
    pub file_count: u64,
    #[specta(type = f64)]
    pub size_bytes: u64,
    pub is_truncated: bool,
    pub hashes: Vec<FrameDumpHashEntryDto>,
    pub matched_objects: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct DeleteFrameDumpResultDto {
    pub deleted_names: Vec<String>,
    #[specta(type = f64)]
    pub reclaimed_bytes: u64,
    pub permanent: bool,
}

fn validate_dump_dir(importer_root: &Path, dump_name: &str) -> Result<PathBuf, AppError> {
    if dump_name.is_empty()
        || dump_name.contains(['/', '\\'])
        || dump_name.contains("..")
        || !dump_name.to_ascii_lowercase().starts_with(DUMP_PREFIX)
    {
        return Err(AppError::Security(format!(
            "Invalid FrameAnalysis directory name: {dump_name}"
        )));
    }
    let target = importer_root.join(dump_name);
    let meta = fs::symlink_metadata(&target)
        .map_err(|err| AppError::NotFound(format!("Frame dump not found ({dump_name}): {err}")))?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(AppError::Security(format!(
            "Refusing to access symlink or non-directory dump target: {dump_name}"
        )));
    }
    let canonical_root = importer_root.canonicalize().map_err(|err| {
        AppError::NotFound(format!(
            "Importer root unavailable {}: {err}",
            importer_root.display()
        ))
    })?;
    let canonical_target = target.canonicalize()?;
    if canonical_target.parent() != Some(canonical_root.as_path()) {
        return Err(AppError::Security(format!(
            "Frame dump escapes importer root: {dump_name}"
        )));
    }
    Ok(canonical_target)
}

fn measure_dump_dir(dir: &Path) -> (u64, u64, bool) {
    let mut file_count = 0u64;
    let mut size_bytes = 0u64;
    let mut is_truncated = false;
    for entry in WalkDir::new(dir).follow_links(false).into_iter().flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        file_count += 1;
        size_bytes = size_bytes.saturating_add(entry.metadata().map(|m| m.len()).unwrap_or(0));
        if file_count as usize >= MAX_DUMP_FILES_INSPECTED {
            is_truncated = true;
            break;
        }
    }
    (file_count, size_bytes, is_truncated)
}

fn resource_kind_for_slot(slot: &str) -> &'static str {
    if slot == "vb0" {
        "position_vb"
    } else if slot.starts_with("vb") {
        "vertex_buffer"
    } else if slot == "ib" {
        "index_buffer"
    } else if slot.starts_with("ps-t") {
        "texture"
    } else {
        "shader"
    }
}

fn load_catalog_hash_lookup(
    app_data_dir: Option<&Path>,
    game_type: GameType,
) -> HashMap<String, (String, String)> {
    let Some(app_data_dir) = app_data_dir else {
        return HashMap::new();
    };
    let Ok(pack) = CatalogPack::load(app_data_dir) else {
        return HashMap::new();
    };
    let Ok(entries) = pack.keyviewer_entries_for(game_type as i32) else {
        return HashMap::new();
    };
    let mut map = HashMap::new();
    for entry in entries {
        for target in entry.runtime_targets {
            map.entry(target.hash.to_ascii_lowercase())
                .or_insert_with(|| (entry.name.clone(), entry.object_type.clone()));
        }
    }
    map
}

pub fn list_frame_dumps(importer_root: &Path) -> Result<Vec<FrameDumpSummaryDto>, AppError> {
    if !importer_root.is_dir() {
        return Ok(Vec::new());
    }
    let mut dumps = Vec::new();
    let entries = fs::read_dir(importer_root)?;
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() || !ft.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.to_ascii_lowercase().starts_with(DUMP_PREFIX) {
            continue;
        }
        let created_unix_ms = entry
            .metadata()
            .ok()
            .and_then(|m| m.created().or_else(|_| m.modified()).ok())
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|dur| dur.as_millis() as i64);
        let (file_count, size_bytes, is_truncated) = measure_dump_dir(&entry.path());
        dumps.push(FrameDumpSummaryDto {
            name,
            created_unix_ms,
            file_count,
            size_bytes,
            is_truncated,
        });
    }
    dumps.sort_by(|a, b| b.name.cmp(&a.name));
    Ok(dumps)
}

pub fn inspect_frame_dump(
    importer_root: &Path,
    dump_name: &str,
    game_type: GameType,
    app_data_dir: Option<&Path>,
) -> Result<FrameDumpReportDto, AppError> {
    let dir = validate_dump_dir(importer_root, dump_name)?;
    let catalog_lookup = load_catalog_hash_lookup(app_data_dir, game_type);
    let mut file_count = 0u64;
    let mut size_bytes = 0u64;
    let mut is_truncated = false;
    let mut grouped: BTreeMap<(String, String), (u64, String)> = BTreeMap::new();

    for entry in WalkDir::new(&dir).follow_links(false).into_iter().flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        file_count += 1;
        size_bytes = size_bytes.saturating_add(entry.metadata().map(|m| m.len()).unwrap_or(0));
        let file_name = entry.file_name().to_string_lossy();
        for caps in DUMP_TOKEN_RE.captures_iter(&file_name) {
            let slot = caps[1].to_ascii_lowercase();
            let hash = caps[2].to_ascii_lowercase();
            let key = (hash, slot);
            if !grouped.contains_key(&key) && grouped.len() >= MAX_UNIQUE_HASHES {
                is_truncated = true;
                continue;
            }
            let record = grouped
                .entry(key)
                .or_insert_with(|| (0, file_name.to_string()));
            record.0 += 1;
        }
        if file_count as usize >= MAX_DUMP_FILES_INSPECTED {
            is_truncated = true;
            break;
        }
    }

    let mut matched_objects = BTreeMap::new();
    let hashes: Vec<FrameDumpHashEntryDto> = grouped
        .into_iter()
        .map(|((hash, slot), (count, sample_file))| {
            let matched = catalog_lookup.get(&hash);
            if let Some((obj_name, obj_type)) = matched {
                matched_objects.insert(obj_name.clone(), obj_type.clone());
            }
            FrameDumpHashEntryDto {
                hash,
                resource_kind: resource_kind_for_slot(&slot).to_string(),
                slot,
                file_count: count,
                sample_file,
                matched_object_name: matched.map(|(n, _)| n.clone()),
                matched_object_type: matched.map(|(_, t)| t.clone()),
            }
        })
        .collect();

    Ok(FrameDumpReportDto {
        name: dump_name.to_string(),
        file_count,
        size_bytes,
        is_truncated,
        hashes,
        matched_objects: matched_objects
            .into_iter()
            .map(|(name, kind)| format!("{name} ({kind})"))
            .collect(),
    })
}

pub fn delete_frame_dumps(
    importer_root: &Path,
    dump_names: &[String],
    permanent: bool,
) -> Result<DeleteFrameDumpResultDto, AppError> {
    let mut deleted_names = Vec::new();
    let mut reclaimed_bytes = 0u64;
    for name in dump_names {
        let dir = validate_dump_dir(importer_root, name)?;
        let (_, bytes, _) = measure_dump_dir(&dir);
        if permanent {
            fs::remove_dir_all(&dir)?;
        } else {
            move_path_to_recycle_bin(&dir)?;
        }
        reclaimed_bytes = reclaimed_bytes.saturating_add(bytes);
        deleted_names.push(name.clone());
    }
    Ok(DeleteFrameDumpResultDto {
        deleted_names,
        reclaimed_bytes,
        permanent,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn lists_inspects_and_rejects_traversal_on_frame_dumps() {
        let temp = TempDir::new().unwrap();
        let dump = temp.path().join("FrameAnalysis-2026-12-20-120000");
        let other = temp.path().join("Mods");
        fs::create_dir_all(&dump).unwrap();
        fs::create_dir_all(&other).unwrap();
        fs::write(
            dump.join("000001-vb0=1234abcd-vs=0123456789abcdef.buf"),
            vec![0u8; 64],
        )
        .unwrap();
        fs::write(dump.join("000002-ps-t0=deadbeef.dds"), vec![0u8; 32]).unwrap();

        let listed = list_frame_dumps(temp.path()).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].file_count, 2);
        assert_eq!(listed[0].size_bytes, 96);

        let report =
            inspect_frame_dump(temp.path(), &listed[0].name, GameType::Gimi, None).unwrap();
        assert_eq!(report.hashes.len(), 3);
        assert!(report
            .hashes
            .iter()
            .any(|h| h.hash == "1234abcd" && h.resource_kind == "position_vb"));
        assert!(report
            .hashes
            .iter()
            .any(|h| h.hash == "deadbeef" && h.resource_kind == "texture"));

        assert!(inspect_frame_dump(temp.path(), "../Mods", GameType::Gimi, None).is_err());
        assert!(delete_frame_dumps(temp.path(), &["Mods".to_string()], true).is_err());

        let deleted = delete_frame_dumps(temp.path(), &[listed[0].name.clone()], true).unwrap();
        assert_eq!(deleted.reclaimed_bytes, 96);
        assert!(!dump.exists());
    }
}
