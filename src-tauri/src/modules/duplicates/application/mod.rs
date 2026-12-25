pub mod cold_storage;
pub mod junk_orphans;
pub mod ntfs_compress;
pub mod scan;
pub mod space_explorer;

pub use scan::*;
pub mod dedup;

use crate::shared::errors::AppError;
use crate::shared::path_key::exact_location_key_for_path;
use sqlx::SqlitePool;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Loads a canonicalized map of `location_key -> (mod_id, is_safe)` for a game,
/// resolving both relative and absolute DB `folder_path` entries against `mods_root`.
pub async fn load_mod_path_map(
    db: &SqlitePool,
    mods_root: &Path,
    game_id: &str,
) -> Result<HashMap<String, (String, bool)>, AppError> {
    let mut conn = db.acquire().await?;
    let mod_rows = crate::modules::library::api::sqlite::mods::get_all_mods_id_and_paths_tx(
        &mut conn, game_id,
    )
    .await?;
    drop(conn);

    Ok(mod_rows
        .into_iter()
        .map(|(id, folder_path, is_safe)| {
            let abs = folder_path.resolve(mods_root);
            (exact_location_key_for_path(&abs), (id, is_safe))
        })
        .collect())
}

/// Resolves canonical paths of all unsafe (`is_safe = 0`) mods for Safe Mode guards.
pub async fn load_unsafe_mod_roots(
    db: &SqlitePool,
    mods_root: &Path,
    game_id: &str,
    safe_mode_active: bool,
) -> HashSet<PathBuf> {
    let mut out = HashSet::new();
    if !safe_mode_active {
        return out;
    }
    let Ok(mut conn) = db.acquire().await else {
        return out;
    };
    let rows = crate::modules::library::api::sqlite::mods::get_all_mods_id_and_paths_tx(
        &mut conn, game_id,
    )
    .await
    .unwrap_or_default();
    for (_id, folder_path, is_safe) in rows {
        if is_safe {
            continue;
        }
        let abs = folder_path.resolve(mods_root);
        if let Ok(canon) = abs.canonicalize() {
            out.insert(canon);
        }
    }
    out
}
