pub mod base_assets;
pub mod head_anchor;
pub mod mesh_decoder;
pub mod resolver;
pub mod snapshot_cache;
pub mod texture_cache;
pub mod types;

pub use base_assets::{
    augment_manifest_with_base_assets, base_assets_cache_root, clear_base_assets_cache,
    get_base_assets_cache_stats, import_face_from_frame_dump, resolve_effective_base_assets_dir,
    BaseAssetsCacheStats, FrameDumpImportResult, BASE_ASSET_PREFIX, CACHED_BASE_ASSET_PREFIX,
    CROSS_MOD_ASSET_PREFIX,
};
pub use head_anchor::solve_head_anchor;
pub use resolver::{profile_for_game, read_mod_3d_buffer_bytes, resolve_mod_3d_manifest};
pub use snapshot_cache::{
    get_cached_snapshot_path, save_cached_snapshot, snapshot_cache_key, MAX_SNAPSHOT_BYTES,
};
pub use texture_cache::{resolve_mod_3d_texture_preview_path, texture_cache_key};
pub use types::*;

/// Evicts oldest files matching `extension` in `dir` until total size is within `max_bytes`.
pub(super) fn prune_lru_cache(
    dir: &std::path::Path,
    extension: &str,
    max_bytes: u64,
) -> Result<(), std::io::Error> {
    let mut entries: Vec<(std::path::PathBuf, u64, std::time::SystemTime)> = Vec::new();
    let mut total = 0_u64;
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some(extension) {
            continue;
        }
        let meta = entry.metadata()?;
        let modified = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
        total += meta.len();
        entries.push((path, meta.len(), modified));
    }
    if total <= max_bytes {
        return Ok(());
    }
    entries.sort_by_key(|(_, _, modified)| *modified);
    for (path, size, _) in entries {
        if total <= max_bytes {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(size);
        }
    }
    Ok(())
}
