//! BLAKE3 hashes of the files that identify a mod.

use crate::modules::duplicates::adapters::sqlite::dedup::cache::{
    CachedFileHash, CachedFileHashUpdate,
};
use crate::shared::errors::ScannerError;
use crate::shared::path_key::exact_location_key_for_path;
use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use super::snapshot::ModSnapshot;

/// Textures carry the colour, meshes carry the shape. The two are hashed into
/// separate buckets because a pair that shares its meshes but not its textures
/// is a recolor, and that scores differently from an unrelated pair.
const TEXTURE_EXT: &str = "dds";
const MESH_EXTS: &[&str] = &["ib", "buf"];
pub(crate) const PARTIAL_HASH_THRESHOLD_BYTES: u64 = 5 * 1024 * 1024;

#[derive(Debug, Clone, Default)]
pub(crate) struct HashProfile {
    pub file_hashes: BTreeMap<String, String>,
    pub texture_samples: BTreeMap<String, String>,
    pub mesh_hashes: BTreeMap<String, String>,
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn hash_snapshot(snapshot: &ModSnapshot) -> Result<HashProfile, ScannerError> {
    hash_snapshot_with_identity_mode(snapshot, false)
}

fn hash_snapshot_with_identity_mode(
    snapshot: &ModSnapshot,
    require_full_identity: bool,
) -> Result<HashProfile, ScannerError> {
    let empty = HashMap::new();
    hash_snapshot_with_cache(snapshot, &empty, require_full_identity, None)?
        .map(|(profile, _)| profile)
        .ok_or_else(|| ScannerError::Io("Hashing cancelled".to_string()))
}

pub(crate) fn hash_snapshot_with_cache(
    snapshot: &ModSnapshot,
    cache: &HashMap<String, CachedFileHash>,
    require_full_identity: bool,
    cancel_flag: Option<&AtomicBool>,
) -> Result<Option<(HashProfile, Vec<CachedFileHashUpdate>)>, ScannerError> {
    let mut profile = HashProfile::default();
    let mut cache_updates = Vec::new();

    for file in &snapshot.files {
        if cancel_flag.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
            return Ok(None);
        }

        let is_texture = file.extension == TEXTURE_EXT;
        let use_sample =
            is_texture && file.size_bytes > PARTIAL_HASH_THRESHOLD_BYTES && !require_full_identity;
        let path_key = exact_location_key_for_path(&file.abs_path);
        let cached_entry = cache.get(&path_key).filter(|entry| {
            file.modified_ns != 0
                && entry.modified_ns == file.modified_ns
                && entry.file_size == file.size_bytes
        });

        let mut newly_hashed_partial: Option<String> = None;
        let mut newly_hashed_full: Option<String> = None;

        let identity_hash = if use_sample {
            if let Some(cached) = cached_entry.and_then(|entry| entry.partial_blake3.as_ref()) {
                cached.clone()
            } else {
                let computed = partial_blake3_hash(&file.abs_path)?;
                newly_hashed_partial = Some(computed.clone());
                computed
            }
        } else if let Some(cached) = cached_entry.and_then(|entry| entry.full_blake3.as_ref()) {
            cached.clone()
        } else {
            let computed = full_blake3_hash(&file.abs_path)?;
            newly_hashed_full = Some(computed.clone());
            computed
        };

        profile
            .file_hashes
            .insert(file.rel_path.clone(), identity_hash.clone());

        if is_texture {
            let sample_hash = if use_sample {
                identity_hash.clone()
            } else if file.size_bytes > PARTIAL_HASH_THRESHOLD_BYTES {
                if let Some(cached) = cached_entry.and_then(|entry| entry.partial_blake3.as_ref()) {
                    cached.clone()
                } else {
                    let sampled = partial_blake3_hash(&file.abs_path)
                        .unwrap_or_else(|_| identity_hash.clone());
                    newly_hashed_partial = Some(sampled.clone());
                    sampled
                }
            } else {
                identity_hash.clone()
            };
            profile
                .texture_samples
                .insert(file.rel_path.clone(), sample_hash);
        } else if MESH_EXTS.contains(&file.extension.as_str()) {
            profile
                .mesh_hashes
                .insert(file.rel_path.clone(), identity_hash);
        }

        if file.modified_ns != 0 && (newly_hashed_partial.is_some() || newly_hashed_full.is_some())
        {
            cache_updates.push(CachedFileHashUpdate {
                path_key,
                file_size: file.size_bytes,
                modified_ns: file.modified_ns,
                partial_blake3: newly_hashed_partial,
                full_blake3: newly_hashed_full,
            });
        }
    }

    Ok(Some((profile, cache_updates)))
}

pub(super) fn full_blake3_hash(path: &Path) -> Result<String, ScannerError> {
    let file = File::open(path)?;
    // blake3's own reader does the buffering; an 8 KiB hand-rolled loop is
    // below the 16 KiB the multi-threaded fast path needs.
    let mut hasher = blake3::Hasher::new();
    hasher.update_reader(file)?;
    Ok(hasher.finalize().to_string())
}

pub(super) fn partial_blake3_hash(path: &Path) -> Result<String, ScannerError> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    let mut hasher = blake3::Hasher::new();
    let mut head = [0_u8; 1024];
    let head_len = file.read(&mut head)?;
    hasher.update(&head[..head_len]);

    if size > 1024 {
        file.seek(SeekFrom::End(-1024))?;
        let mut tail = [0_u8; 1024];
        let tail_len = file.read(&mut tail)?;
        hasher.update(&tail[..tail_len]);
    }

    Ok(hasher.finalize().to_string())
}
