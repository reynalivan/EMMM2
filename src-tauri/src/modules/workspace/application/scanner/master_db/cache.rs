//! The parsed MasterDB, cached per game type, with the user's own aliases
//! folded into the bundled entries.

use crate::shared::errors::ScannerError;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use crate::modules::matching::api::deep_matcher;

static ALIAS_SOURCE_REVISION: AtomicU64 = AtomicU64::new(0);

pub(crate) fn committed_object_removal() {
    ALIAS_SOURCE_REVISION.fetch_add(1, Ordering::AcqRel);
}

fn alias_source_revision() -> u64 {
    ALIAS_SOURCE_REVISION.load(Ordering::Acquire)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackIdentity {
    pub id: String,
    pub version: String,
}

#[derive(Clone)]
struct CachedMasterDb {
    alias_revision: u64,
    pack_identity: Option<PackIdentity>,
    db: Arc<deep_matcher::MasterDb>,
    canonical_db: Arc<deep_matcher::MasterDb>,
}

/// Parsed MasterDB per game type, so a 5 MB JSON is read and parsed once.
#[derive(Default)]
pub struct MasterDbCache {
    state: tokio::sync::RwLock<CacheState>,
    load_lock: tokio::sync::Mutex<()>,
}

#[derive(Default)]
struct CacheState {
    generation: u64,
    entries: HashMap<String, CachedMasterDb>,
}

impl MasterDbCache {
    /// Drop every parsed database so the next scan picks up edited user aliases.
    ///
    /// Clears all game types rather than one: the caller that edits an object
    /// knows its game id, not its game type, and re-parsing costs one JSON read
    /// on the next scan.
    pub async fn invalidate(app: &tauri::AppHandle) {
        use tauri::Manager;
        app.state::<MasterDbCache>().clear().await;
    }

    async fn clear(&self) {
        let mut state = self.state.write().await;
        state.generation = state.generation.wrapping_add(1);
        state.entries.clear();
    }

    #[cfg(test)]
    async fn get_or_load<F, Fut>(
        &self,
        canonical: &str,
        source_revision: impl Fn() -> u64,
        load: F,
    ) -> Result<Arc<deep_matcher::MasterDb>, ScannerError>
    where
        F: Fn() -> Fut,
        Fut: std::future::Future<Output = Result<deep_matcher::MasterDb, ScannerError>>,
    {
        self.get_or_load_with_pack_info(canonical, source_revision, || async {
            let db = load().await?;
            Ok((db, deep_matcher::MasterDb::new(Vec::new()), None))
        })
        .await
        .map(|(db, _, _)| db)
    }

    async fn get_or_load_with_pack_info<F, Fut>(
        &self,
        canonical: &str,
        source_revision: impl Fn() -> u64,
        load: F,
    ) -> Result<
        (
            Arc<deep_matcher::MasterDb>,
            Arc<deep_matcher::MasterDb>,
            Option<PackIdentity>,
        ),
        ScannerError,
    >
    where
        F: Fn() -> Fut,
        Fut: std::future::Future<
            Output = Result<
                (
                    deep_matcher::MasterDb,
                    deep_matcher::MasterDb,
                    Option<PackIdentity>,
                ),
                ScannerError,
            >,
        >,
    {
        loop {
            let alias_revision = source_revision();
            {
                let state = self.state.read().await;
                if source_revision() != alias_revision {
                    continue;
                }
                if let Some(hit) = state
                    .entries
                    .get(canonical)
                    .filter(|cached| cached.alias_revision == alias_revision)
                {
                    return Ok((
                        Arc::clone(&hit.db),
                        Arc::clone(&hit.canonical_db),
                        hit.pack_identity.clone(),
                    ));
                }
            }
            let _single_flight = self.load_lock.lock().await;
            let alias_revision = source_revision();
            let generation = {
                let state = self.state.read().await;
                if source_revision() != alias_revision {
                    continue;
                }
                if let Some(hit) = state
                    .entries
                    .get(canonical)
                    .filter(|cached| cached.alias_revision == alias_revision)
                {
                    return Ok((
                        Arc::clone(&hit.db),
                        Arc::clone(&hit.canonical_db),
                        hit.pack_identity.clone(),
                    ));
                }
                state.generation
            };
            let loaded = load().await;
            let mut state = self.state.write().await;
            // Loading awaits SQLite. Do not publish a read from before an invalidation.
            if state.generation != generation || source_revision() != alias_revision {
                continue;
            }
            let (db, canonical_db, pack_identity) = loaded?;
            let parsed = Arc::new(db);
            let parsed_canonical = Arc::new(canonical_db);
            let entry = CachedMasterDb {
                alias_revision,
                pack_identity,
                db: Arc::clone(&parsed),
                canonical_db: Arc::clone(&parsed_canonical),
            };
            let hit = state
                .entries
                .entry(canonical.to_string())
                .and_modify(|cached| {
                    if cached.alias_revision != alias_revision {
                        *cached = entry.clone();
                    }
                })
                .or_insert(entry);
            return Ok((
                Arc::clone(&hit.db),
                Arc::clone(&hit.canonical_db),
                hit.pack_identity.clone(),
            ));
        }
    }
}

/// The parsed MasterDB for a game type, loading it on first use.
///
/// When the optional catalog pack is not installed, returns an empty database.
/// Import and classification can then continue with source inspection and
/// manual choices instead of failing before the review screen opens.
pub async fn get_cached(
    app: &tauri::AppHandle,
    game_type: i32,
) -> Result<Arc<deep_matcher::MasterDb>, ScannerError> {
    get_cached_with_pack_info(app, game_type)
        .await
        .map(|(db, _)| db)
}

/// Loads the cached MasterDB paired atomically with the catalog pack identity
/// read under the `CatalogUpdateState` read lock.
pub async fn get_cached_with_pack_info(
    app: &tauri::AppHandle,
    game_type: i32,
) -> Result<(Arc<deep_matcher::MasterDb>, Option<PackIdentity>), ScannerError> {
    get_cached_with_pack_and_canonical(app, game_type)
        .await
        .map(|(db, _, pack_identity)| (db, pack_identity))
}

pub async fn get_cached_canonical(
    app: &tauri::AppHandle,
    game_type: i32,
) -> Result<Arc<deep_matcher::MasterDb>, ScannerError> {
    get_cached_with_pack_and_canonical(app, game_type)
        .await
        .map(|(_, canonical_db, _)| canonical_db)
}

pub async fn get_cached_with_pack_and_canonical(
    app: &tauri::AppHandle,
    game_type: i32,
) -> Result<
    (
        Arc<deep_matcher::MasterDb>,
        Arc<deep_matcher::MasterDb>,
        Option<PackIdentity>,
    ),
    ScannerError,
> {
    use tauri::Manager;

    let canonical = crate::modules::games::api::game::schema_loader::normalize_game_type(game_type);
    let cache = app.state::<MasterDbCache>();

    let app_data_dir = app.path().app_data_dir().map_err(|error| {
        ScannerError::Io(format!("failed to resolve app data directory: {error}"))
    })?;
    cache
        .get_or_load_with_pack_info(&canonical, alias_source_revision, || async {
            let dir = app_data_dir.clone();
            let update_lock = app.try_state::<super::CatalogUpdateState>();
            let _read_guard = match &update_lock {
                Some(state) => Some(state.0.read().await),
                None => None,
            };
            let (pack_identity, mut entries) = tokio::task::spawn_blocking(move || {
                super::load_master_db_entries_with_pack_info(&dir, game_type)
            })
            .await
            .map_err(|error| ScannerError::Io(format!("MasterDB load worker failed: {error}")))??;
            drop(_read_guard);
            let aliases = load_user_aliases(&app.state::<sqlx::SqlitePool>(), game_type).await;
            let (db, canonical_db) = tokio::task::spawn_blocking(move || {
                attach_user_aliases(&mut entries, &aliases);
                let canonical_entries = entries
                    .iter()
                    .filter(|entry| entry.entry_kind == deep_matcher::EntryKind::Canonical)
                    .cloned()
                    .collect();
                (
                    deep_matcher::MasterDb::new(entries),
                    deep_matcher::MasterDb::new(canonical_entries),
                )
            })
            .await
            .map_err(|error| ScannerError::Io(format!("MasterDB index worker failed: {error}")))?;
            Ok((db, canonical_db, pack_identity))
        })
        .await
}

/// Aliases the user typed on their own objects, grouped by matched entry key.
///
/// The UI has always let users add aliases to an object's custom skins, but
/// they were written to the `objects` table and never read back by the matcher,
/// so they changed nothing. This is the read half.
async fn load_user_aliases(
    pool: &sqlx::SqlitePool,
    game_type: i32,
) -> HashMap<String, Vec<String>> {
    let blobs =
        match crate::modules::catalog::api::sqlite::object::get_user_alias_blobs(pool, game_type)
            .await
        {
            Ok(rows) => rows,
            Err(error) => {
                log::warn!("user aliases unavailable, matching with bundled aliases only: {error}");
                return HashMap::new();
            }
        };

    let mut grouped: HashMap<String, Vec<String>> = HashMap::new();
    for (entry_key, json) in blobs {
        let skins: Vec<deep_matcher::CustomSkin> = match serde_json::from_str(&json) {
            Ok(parsed) => parsed,
            Err(error) => {
                log::warn!("skipping unreadable custom_skins for entry_key={entry_key}: {error}");
                continue;
            }
        };
        let aliases = skins.into_iter().flat_map(|skin| skin.aliases);
        grouped.entry(entry_key).or_default().extend(aliases);
    }
    grouped
}

/// Fold user aliases into raw entries before matching indexes are constructed.
fn attach_user_aliases(
    entries: &mut [deep_matcher::DbEntry],
    by_entry_key: &HashMap<String, Vec<String>>,
) {
    let mut attached = 0usize;
    for entry in entries {
        let key =
            crate::modules::workspace::application::scanner::sync::helpers::canonical_entry_key(
                &entry.name,
            );
        let Some(aliases) = by_entry_key.get(&key) else {
            continue;
        };

        let known: HashSet<String> = entry
            .custom_skins
            .iter()
            .flat_map(|skin| skin.aliases.iter())
            .map(|alias| alias.trim().to_lowercase())
            .collect();

        let mut fresh: Vec<String> = Vec::new();
        for alias in aliases {
            let normalized = alias.trim().to_lowercase();
            if normalized.is_empty() || known.contains(&normalized) || fresh.contains(alias) {
                continue;
            }
            fresh.push(alias.clone());
        }

        if fresh.is_empty() {
            continue;
        }
        attached += fresh.len();
        entry.custom_skins.push(deep_matcher::CustomSkin {
            name: "User".to_string(),
            aliases: fresh,
            thumbnail_skin_path: None,
            rarity: None,
        });
    }

    // Aliases whose entry key matches nothing bundled are dropped: the matcher
    // can only ever return a bundled entry.
    log::debug!(
        "master_db: attached {attached} user alias(es) from {} keyed object(s)",
        by_entry_key.len()
    );
}

#[cfg(test)]
#[path = "../tests/master_db_cache_tests.rs"]
mod master_db_cache_tests;
