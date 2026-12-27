//! Bounded in-memory LRU cache for `ModProfile`, keyed by canonical root + game type +
//! fast filesystem fingerprint (INI & DDS mtime/size hash) so repeated Studio/3D/BodyShape
//! queries reuse one single-pass inspection and auto-invalidate whenever a file changes.

use super::types::ModProfile;
use crate::modules::games::api::domain::models::GameType;
use lru::LruCache;
use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

const MAX_CACHED_PROFILES: usize = 64;

fn profile_cache() -> &'static Mutex<LruCache<String, Arc<ModProfile>>> {
    static CACHE: OnceLock<Mutex<LruCache<String, Arc<ModProfile>>>> = OnceLock::new();
    CACHE.get_or_init(|| {
        Mutex::new(LruCache::new(
            NonZeroUsize::new(MAX_CACHED_PROFILES).expect("nonzero cache cap"),
        ))
    })
}

pub(super) fn make_cache_key(
    canonical_root: &Path,
    game_type: GameType,
    fingerprint: &str,
) -> String {
    format!(
        "{:?}::{}::{}",
        game_type,
        canonical_root.to_string_lossy().to_ascii_lowercase(),
        fingerprint
    )
}

pub(super) fn get_cached(key: &str) -> Option<Arc<ModProfile>> {
    let mut guard = profile_cache().lock().ok()?;
    guard.get(key).cloned()
}

pub(super) fn put_cached(key: String, profile: Arc<ModProfile>) {
    if let Ok(mut guard) = profile_cache().lock() {
        guard.put(key, profile);
    }
}

/// Invalidates cached `ModProfile` entries for `mod_root` (or the entire cache if `None`).
/// Call after any Apply, Revert, or Variant write inside a mod folder.
pub fn invalidate_mod_profile_cache(mod_root: Option<&Path>) {
    super::uv_projection::invalidate_uv_anatomy_cache(mod_root);
    let Ok(mut guard) = profile_cache().lock() else {
        return;
    };
    let Some(root) = mod_root else {
        guard.clear();
        return;
    };
    let needle = root
        .canonicalize()
        .unwrap_or_else(|_| root.to_path_buf())
        .to_string_lossy()
        .to_ascii_lowercase();
    let stale_keys: Vec<String> = guard
        .iter()
        .filter(|&(k, _)| k.contains(&needle))
        .map(|(k, _)| k.clone())
        .collect();
    for k in stale_keys {
        guard.pop(&k);
    }
}

/// Single authoritative cache-invalidation facade for any on-disk write inside a mod folder
/// (Glossy Skin apply/revert, Body Shape apply/revert, Studio Variants save/delete).
/// Prevents mutators from forgetting sibling caches (`mod_profile`, `uv_projection`,
/// `glossy_skin` light scan, `body_shape` position scan, and `body_shape` preview cache).
pub fn invalidate_mod_caches(mod_root: Option<&Path>) {
    invalidate_mod_profile_cache(mod_root);
    crate::modules::library::application::glossy_skin::detector::invalidate_scan_targets_light_cache(
        mod_root,
    );
    crate::modules::library::application::body_shape::detector::invalidate_scan_position_targets_cache(
        mod_root,
    );
    crate::modules::library::application::body_shape::deformer::invalidate_preview_cache_only();
}
