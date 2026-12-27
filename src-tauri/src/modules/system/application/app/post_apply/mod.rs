use crate::modules::automation::api::hotkeys::{HotkeyConfig, KeyViewerConfig};
use crate::modules::automation::api::keyviewer::generator;
use crate::modules::automation::api::keyviewer::harvester;
use crate::modules::automation::api::keyviewer::matcher;
use crate::modules::automation::api::keyviewer::models::KeyViewerPanel;
use crate::modules::matching::api::deep_matcher::models::types::{
    RuntimeResourceKind, RuntimeTarget,
};
use crate::modules::reconciliation::api::ActivationAuthority;
use crate::modules::system::domain::mod_path::ModFolderPath;
use crate::modules::workspace::api::is_effectively_enabled_path;
use crate::shared::errors::AppError;
use sha2::{Digest, Sha256};
use sqlx::{QueryBuilder, Row, Sqlite, SqlitePool};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use walkdir::WalkDir;

use super::keyviewer_publication::{
    entrypoint_uses_generation, generation_resources_match, is_content_generation_id,
    is_current_emmm_entrypoint, is_legacy_generation_id, manifest_path, published_artifact_matches,
    read_manifest, select_generation_id, ExpectedKeyViewerResources, KeyViewerManifest,
    KEYVIEWER_MANIFEST_VERSION, KEYVIEWER_RESOURCE_ROOT,
};

#[cfg(test)]
#[path = "runtime_preflight_tests.rs"]
mod runtime_preflight_tests;

static KEYVIEWER_SYNC_LOCKS: OnceLock<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> =
    OnceLock::new();
static KEYVIEWER_SYNC_REVISIONS: OnceLock<Mutex<HashMap<String, RuntimeSyncRevisionState>>> =
    OnceLock::new();
static KEYVIEWER_RUNTIME_SYNC_SNAPSHOTS: OnceLock<Mutex<HashMap<String, RuntimeSyncSnapshot>>> =
    OnceLock::new();
static RUNTIME_PREFLIGHT_CACHE: OnceLock<Mutex<HashMap<String, CachedRuntimePreflight>>> =
    OnceLock::new();
static RUNTIME_PREFLIGHT_CACHE_CLOCK: AtomicU64 = AtomicU64::new(0);
static KEYVIEWER_COMPOSITION_CACHE: OnceLock<Mutex<HashMap<String, CachedGameComposition>>> =
    OnceLock::new();
static KEYVIEWER_COMPOSITION_CACHE_CLOCK: AtomicU64 = AtomicU64::new(0);
const KNOWN_LEGACY_KEYVIEWER_SHA256: &str =
    "8741313bbaaae887483c7b3b6a5e7777d23145754f762efc5beaaa6a636c5579";
const LEGACY_KEYVIEWER_BACKUP_SUFFIX: &str = ".emmm-legacy-backup";

const KEYVIEWER_MIGRATION_JOURNAL_FILE: &str = "duplicate-migration.json";
// A complete per-game composition is required to publish an atomic KeyViewer
// artifact. Bound the number of warm games rather than the number of mods: a
// per-game mod cap makes every incremental update degrade to a full rebuild as
// soon as a large library crosses the threshold it needs the cache most.
const MAX_CACHED_GAMES: usize = 2;
const MAX_CACHED_RUNTIME_PREFLIGHTS: usize = 8;
const MAX_SCOPED_ROOTS: usize = 250;
// In-memory scans use a bounded cadence; filesystem harvests check every mod.
const RUNTIME_SUPERSESSION_CHECK_INTERVAL: usize = 64;

mod composition;
mod composition_cache;
mod composition_scoped;
mod fallback;
mod migration;
pub(crate) mod preflight;
mod preview;
mod publication_helpers;
mod runner;
mod sync_dispatch;
mod sync_state;
mod types;
use composition::*;
use composition_cache::*;
use composition_scoped::*;
use migration::*;

use fallback::*;
use preflight::*;
pub(crate) use preflight::{
    detect_text_renderer_namespace, has_active_debugger_include, invalidate_runtime_preflight_cache,
};
pub use preview::*;
use publication_helpers::*;
pub use runner::*;
pub(crate) use sync_dispatch::*;
pub use sync_state::*;
pub use types::*;

/// Context for post-mutation tasks.
#[derive(Clone)]
pub struct PostApplyContext {
    pub pool: SqlitePool,
    pub game_id: String,
    pub mods_path: PathBuf,
    /// Only the hotkey bindings, not the whole settings blob: post-apply reads
    /// `hotkeys` and nothing else, and this context is cloned on every
    /// mutation — a full `AppSettings` dragged every game, keyword and binding
    /// along with it.
    pub hotkeys: HotkeyConfig,
    /// KeyViewer settings controlling enablement, viewport position, scale, and compact text.
    pub keyviewer: KeyViewerConfig,
    /// Per-game Safe Mode state rendered by the unified overlay banner.
    pub safe_mode: bool,
    /// Optional status overrides (e.g. preset name, folder name) from the mutation source.
    pub status_fields: Option<generator::StatusFields>,
}

#[cfg(test)]
mod tests;
