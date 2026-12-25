//! Discover's shared, network-only EasyList engine and filter-list cache.
//!
//! The engine deliberately never receives cookies or page content. It only
//! evaluates request metadata supplied by the native WebView2 callback.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

use adblock::lists::{ParseOptions, RuleTypes};
use adblock::request::Request;
use adblock::{Engine, FilterSet};
use base64::{engine::general_purpose, Engine as _};
use futures_util::StreamExt;
use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter, Manager};

use crate::modules::browser::adapters::sqlite::browser;
use crate::shared::errors::BrowserError;

pub(super) const EASYLIST_URL: &str = "https://easylist.to/easylist/easylist.txt";
pub(super) const EASYPRIVACY_URL: &str = "https://easylist.to/easylist/easyprivacy.txt";
const FILTER_HOST: &str = "easylist.to";
const MAX_FILTER_BYTES: usize = 5 * 1024 * 1024;
pub(super) const UPDATE_INTERVAL_SECONDS: i64 = 7 * 24 * 60 * 60;
const SETTING_ENABLED: &str = "adblock_enabled";
pub(super) const SETTING_LAST_SUCCESS: &str = "adblock_last_success_at";
const SETTING_EASYLIST_ETAG: &str = "adblock_easylist_etag";
const SETTING_EASYLIST_MODIFIED: &str = "adblock_easylist_last_modified";
const SETTING_EASYLIST_FILE: &str = "adblock_easylist_file";
const SETTING_EASYPRIVACY_ETAG: &str = "adblock_easyprivacy_etag";
const SETTING_EASYPRIVACY_MODIFIED: &str = "adblock_easyprivacy_last_modified";
const SETTING_EASYPRIVACY_FILE: &str = "adblock_easyprivacy_file";
const MAX_BASE64_SELECTION_CHARS: usize = 64_000;
const MAX_BASE64_DECODED_BYTES: usize = 48_000;

const BUNDLED_EASYLIST: &str = include_str!("../../../../../../../resources/adblock/easylist.txt");
const BUNDLED_EASYPRIVACY: &str =
    include_str!("../../../../../../../resources/adblock/easyprivacy.txt");

pub(super) fn decode_base64_text(selection: &str) -> Option<String> {
    let mut normalized = String::with_capacity(selection.len().min(MAX_BASE64_SELECTION_CHARS));
    for character in selection.chars() {
        if character.is_ascii_whitespace() {
            continue;
        }
        if !matches!(character, 'A'..='Z' | 'a'..='z' | '0'..='9' | '+' | '/' | '-' | '_' | '=') {
            return None;
        }
        if normalized.len().saturating_add(1) > MAX_BASE64_SELECTION_CHARS {
            return None;
        }
        normalized.push(character);
    }

    if normalized.len() < 4 {
        return None;
    }

    for engine in [
        &general_purpose::STANDARD,
        &general_purpose::STANDARD_NO_PAD,
        &general_purpose::URL_SAFE,
        &general_purpose::URL_SAFE_NO_PAD,
    ] {
        let Ok(decoded) = engine.decode(&normalized) else {
            continue;
        };
        if decoded.len() > MAX_BASE64_DECODED_BYTES {
            return None;
        }
        if let Ok(text) = String::from_utf8(decoded) {
            return Some(text);
        }
    }

    None
}

/// Process-wide state shared by every Discover child webview.
pub struct BrowserAdblockState {
    enabled: AtomicBool,
    engine: RwLock<Option<Arc<Engine>>>,
    initialization_lock: tokio::sync::Mutex<()>,
    update_in_flight: AtomicBool,
}

impl Default for BrowserAdblockState {
    fn default() -> Self {
        Self {
            enabled: AtomicBool::new(true),
            engine: RwLock::new(None),
            initialization_lock: tokio::sync::Mutex::new(()),
            update_in_flight: AtomicBool::new(false),
        }
    }
}

impl BrowserAdblockState {
    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    pub fn set_enabled_in_memory(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
    }

    /// Match one network request. Invalid URLs are never blocked.
    pub fn should_block(&self, url: &str, source_url: &str, resource_type: &str) -> bool {
        if !self.is_enabled() {
            return false;
        }
        let Ok(request) = Request::new(url, source_url, resource_type, "") else {
            return false;
        };
        self.engine
            .read()
            .ok()
            .and_then(|engine| engine.as_ref().cloned())
            .is_some_and(|engine| engine.check_network_request(&request).should_block())
    }

    /// Ensure the local fallback/cache engine exists before a page can navigate.
    pub async fn ensure_loaded(
        &self,
        app: &AppHandle,
        db: &SqlitePool,
    ) -> Result<(), BrowserError> {
        if self.engine.read().is_ok_and(|engine| engine.is_some()) {
            return Ok(());
        }

        let _guard = self.initialization_lock.lock().await;
        if self.engine.read().is_ok_and(|engine| engine.is_some()) {
            return Ok(());
        }

        let enabled = get_enabled(db).await?;
        self.set_enabled_in_memory(enabled);

        let cache_dir = filter_cache_dir(app)?;
        let lists = load_cached_lists(db, &cache_dir)
            .await
            .unwrap_or_else(|| (BUNDLED_EASYLIST.to_owned(), BUNDLED_EASYPRIVACY.to_owned()));
        let engine = tokio::task::spawn_blocking(move || build_engine(lists.0, lists.1))
            .await
            .map_err(|error| BrowserError::Io(format!("ad-block engine task failed: {error}")))?;
        *self
            .engine
            .write()
            .map_err(|_| BrowserError::Io("ad-block engine lock is poisoned".to_string()))? =
            Some(Arc::new(engine));

        if update_is_due(db).await && !self.update_in_flight.swap(true, Ordering::AcqRel) {
            struct UpdateFlagGuard<'a>(&'a AtomicBool);
            impl Drop for UpdateFlagGuard<'_> {
                fn drop(&mut self) {
                    self.0.store(false, Ordering::Release);
                }
            }
            let app = app.clone();
            let db = db.clone();
            tauri::async_runtime::spawn(async move {
                let state = app.state::<BrowserAdblockState>();
                let _flag_guard = UpdateFlagGuard(&state.update_in_flight);
                if let Err(error) = update_filter_lists(state.inner(), &app, &db).await {
                    log::warn!(
                        "Discover ad-block list update failed; keeping the prior list: {error}"
                    );
                    let _ = app.emit("browser:adblock-update-failed", ());
                }
            });
        }

        Ok(())
    }
}

/// Read the persisted toggle. A missing value is an enabled first installation.
pub async fn get_enabled(db: &SqlitePool) -> Result<bool, BrowserError> {
    match browser::get_setting(db, SETTING_ENABLED).await? {
        Some(value) => match value.as_str() {
            "true" => Ok(true),
            "false" => Ok(false),
            _ => Err(BrowserError::InvalidSetting(
                "adblock_enabled must be true or false".to_string(),
            )),
        },
        None => {
            browser::set_setting(db, SETTING_ENABLED, "true").await?;
            Ok(true)
        }
    }
}

pub async fn set_enabled(
    app: &AppHandle,
    db: &SqlitePool,
    enabled: bool,
) -> Result<(), BrowserError> {
    browser::set_setting(db, SETTING_ENABLED, if enabled { "true" } else { "false" }).await?;
    app.state::<BrowserAdblockState>()
        .set_enabled_in_memory(enabled);
    Ok(())
}

pub(super) fn build_engine(easylist: String, easyprivacy: String) -> Engine {
    let network_only = ParseOptions {
        rule_types: RuleTypes::NetworkOnly,
        ..Default::default()
    };
    let mut filters = FilterSet::new(false);
    filters.add_filter_list(easylist, network_only);
    filters.add_filter_list(easyprivacy, network_only);
    Engine::new_with_filter_set(filters)
}

fn filter_cache_dir(app: &AppHandle) -> Result<PathBuf, BrowserError> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|error| BrowserError::Io(format!("Discover profile path unavailable: {error}")))?
        .join("discover")
        .join("adblock");
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Data directory used only by Discover's WebView profile. It intentionally
/// lives outside Tauri's own webview data so clearing browser data cannot
/// affect EMMM's UI storage or app-session state.
pub fn discover_profile_dir(app: &AppHandle) -> Result<PathBuf, BrowserError> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|error| BrowserError::Io(format!("Discover profile path unavailable: {error}")))?
        .join("discover")
        .join("profile");
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn safe_cache_file(cache_dir: &Path, value: &str) -> Option<PathBuf> {
    let candidate = Path::new(value);
    if candidate.components().count() != 1 || candidate.extension().is_none() {
        return None;
    }
    Some(cache_dir.join(candidate))
}

async fn load_cached_lists(db: &SqlitePool, cache_dir: &Path) -> Option<(String, String)> {
    let easylist_name = browser::get_setting(db, SETTING_EASYLIST_FILE)
        .await
        .ok()??;
    let easyprivacy_name = browser::get_setting(db, SETTING_EASYPRIVACY_FILE)
        .await
        .ok()??;
    let easylist_path = safe_cache_file(cache_dir, &easylist_name)?;
    let easyprivacy_path = safe_cache_file(cache_dir, &easyprivacy_name)?;
    let easylist_len = tokio::fs::metadata(&easylist_path).await.ok()?.len();
    let easyprivacy_len = tokio::fs::metadata(&easyprivacy_path).await.ok()?.len();
    if easylist_len > MAX_FILTER_BYTES as u64 || easyprivacy_len > MAX_FILTER_BYTES as u64 {
        return None;
    }
    let easylist = tokio::fs::read_to_string(easylist_path).await.ok()?;
    let easyprivacy = tokio::fs::read_to_string(easyprivacy_path).await.ok()?;
    validate_filter_body(&easylist).ok()?;
    validate_filter_body(&easyprivacy).ok()?;
    Some((easylist, easyprivacy))
}

pub(super) async fn update_is_due(db: &SqlitePool) -> bool {
    let Ok(value) = browser::get_setting(db, SETTING_LAST_SUCCESS).await else {
        return true;
    };
    let now = chrono::Utc::now().timestamp();
    value
        .and_then(|timestamp| timestamp.parse::<i64>().ok())
        .is_none_or(|last_success| now.saturating_sub(last_success) >= UPDATE_INTERVAL_SECONDS)
}

pub(super) async fn update_filter_lists(
    state: &BrowserAdblockState,
    app: &AppHandle,
    db: &SqlitePool,
) -> Result<(), BrowserError> {
    let cache_dir = filter_cache_dir(app)?;
    let easylist = fetch_filter(
        EASYLIST_URL,
        browser::get_setting(db, SETTING_EASYLIST_ETAG).await?,
        browser::get_setting(db, SETTING_EASYLIST_MODIFIED).await?,
    )
    .await?;
    let easyprivacy = fetch_filter(
        EASYPRIVACY_URL,
        browser::get_setting(db, SETTING_EASYPRIVACY_ETAG).await?,
        browser::get_setting(db, SETTING_EASYPRIVACY_MODIFIED).await?,
    )
    .await?;

    if easylist.body.is_none() && easyprivacy.body.is_none() {
        browser::set_setting(
            db,
            SETTING_LAST_SUCCESS,
            &chrono::Utc::now().timestamp().to_string(),
        )
        .await?;
        return Ok(());
    }

    let current = load_cached_lists(db, &cache_dir)
        .await
        .unwrap_or_else(|| (BUNDLED_EASYLIST.to_owned(), BUNDLED_EASYPRIVACY.to_owned()));
    let next_easylist = easylist.body.unwrap_or(current.0);
    let next_easyprivacy = easyprivacy.body.unwrap_or(current.1);
    let next_engine = tokio::task::spawn_blocking({
        let easylist = next_easylist.clone();
        let easyprivacy = next_easyprivacy.clone();
        move || build_engine(easylist, easyprivacy)
    })
    .await
    .map_err(|error| BrowserError::Io(format!("ad-block update task failed: {error}")))?;

    let previous_easylist_file = browser::get_setting(db, SETTING_EASYLIST_FILE).await?;
    let previous_easyprivacy_file = browser::get_setting(db, SETTING_EASYPRIVACY_FILE).await?;
    let easylist_file = write_atomic_new_file(&cache_dir, "easylist", &next_easylist).await?;
    let easyprivacy_file =
        match write_atomic_new_file(&cache_dir, "easyprivacy", &next_easyprivacy).await {
            Ok(file) => file,
            Err(error) => {
                let _ = tokio::fs::remove_file(cache_dir.join(&easylist_file)).await;
                return Err(error);
            }
        };
    let commit_result: Result<(), BrowserError> = async {
        let mut transaction = db.begin().await?;
        set_setting_in_transaction(&mut transaction, SETTING_EASYLIST_FILE, &easylist_file).await?;
        set_setting_in_transaction(
            &mut transaction,
            SETTING_EASYPRIVACY_FILE,
            &easyprivacy_file,
        )
        .await?;
        if let Some(value) = easylist.etag.as_deref() {
            set_setting_in_transaction(&mut transaction, SETTING_EASYLIST_ETAG, value).await?;
        }
        if let Some(value) = easylist.last_modified.as_deref() {
            set_setting_in_transaction(&mut transaction, SETTING_EASYLIST_MODIFIED, value).await?;
        }
        if let Some(value) = easyprivacy.etag.as_deref() {
            set_setting_in_transaction(&mut transaction, SETTING_EASYPRIVACY_ETAG, value).await?;
        }
        if let Some(value) = easyprivacy.last_modified.as_deref() {
            set_setting_in_transaction(&mut transaction, SETTING_EASYPRIVACY_MODIFIED, value)
                .await?;
        }
        set_setting_in_transaction(
            &mut transaction,
            SETTING_LAST_SUCCESS,
            &chrono::Utc::now().timestamp().to_string(),
        )
        .await?;
        transaction.commit().await?;
        Ok(())
    }
    .await;
    if let Err(error) = commit_result {
        let _ = tokio::fs::remove_file(cache_dir.join(&easylist_file)).await;
        let _ = tokio::fs::remove_file(cache_dir.join(&easyprivacy_file)).await;
        return Err(error);
    }
    for (previous, current_name) in [
        (previous_easylist_file, &easylist_file),
        (previous_easyprivacy_file, &easyprivacy_file),
    ] {
        if let Some(old_name) = previous.filter(|name| name != current_name) {
            if let Some(safe_path) = safe_cache_file(&cache_dir, &old_name) {
                let _ = tokio::fs::remove_file(safe_path).await;
            }
        }
    }
    *state
        .engine
        .write()
        .map_err(|_| BrowserError::Io("ad-block engine lock is poisoned".to_string()))? =
        Some(Arc::new(next_engine));
    Ok(())
}

async fn set_setting_in_transaction(
    transaction: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    key: &str,
    value: &str,
) -> Result<(), BrowserError> {
    sqlx::query(
        "INSERT INTO browser_settings (key, value) VALUES (?, ?)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
    )
    .bind(key)
    .bind(value)
    .execute(&mut **transaction)
    .await?;
    Ok(())
}

struct FilterResponse {
    body: Option<String>,
    etag: Option<String>,
    last_modified: Option<String>,
}

async fn fetch_filter(
    raw_url: &str,
    etag: Option<String>,
    last_modified: Option<String>,
) -> Result<FilterResponse, BrowserError> {
    let url = reqwest::Url::parse(raw_url)
        .map_err(|error| BrowserError::InvalidUrl(format!("filter source: {error}")))?;
    validate_filter_source(&url)?;

    static FILTER_CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    let client = match FILTER_CLIENT.get() {
        Some(client) => client,
        None => {
            let built = reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(std::time::Duration::from_secs(15))
                .build()
                .map_err(|error| BrowserError::Download(format!("build filter client: {error}")))?;
            FILTER_CLIENT.get_or_init(|| built)
        }
    };
    let mut request = client.get(url);
    if let Some(etag) = etag {
        request = request.header(reqwest::header::IF_NONE_MATCH, etag);
    }
    if let Some(last_modified) = last_modified {
        request = request.header(reqwest::header::IF_MODIFIED_SINCE, last_modified);
    }
    let response = request
        .send()
        .await
        .map_err(|error| BrowserError::Download(format!("fetch filter list: {error}")))?;
    if response.status() == reqwest::StatusCode::NOT_MODIFIED {
        return Ok(FilterResponse {
            body: None,
            etag: None,
            last_modified: None,
        });
    }
    if !response.status().is_success() {
        return Err(BrowserError::Download(format!(
            "filter source returned {}",
            response.status()
        )));
    }
    if response
        .content_length()
        .is_some_and(|length| length as usize > MAX_FILTER_BYTES)
    {
        return Err(BrowserError::Download(
            "filter source exceeded size limit".to_string(),
        ));
    }
    let etag = response
        .headers()
        .get(reqwest::header::ETAG)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let last_modified = response
        .headers()
        .get(reqwest::header::LAST_MODIFIED)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let mut body = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk =
            chunk.map_err(|error| BrowserError::Download(format!("read filter body: {error}")))?;
        if body.len().saturating_add(chunk.len()) > MAX_FILTER_BYTES {
            return Err(BrowserError::Download(
                "filter source exceeded size limit".to_string(),
            ));
        }
        body.extend_from_slice(&chunk);
    }
    let body = String::from_utf8(body)
        .map_err(|_| BrowserError::Download("filter source was not UTF-8".to_string()))?;
    validate_filter_body(&body)?;
    Ok(FilterResponse {
        body: Some(body),
        etag,
        last_modified,
    })
}

pub(super) fn validate_filter_source(url: &reqwest::Url) -> Result<(), BrowserError> {
    let valid_host = url.host_str().is_some_and(|host| {
        crate::platform::net::normalize_host(host).eq_ignore_ascii_case(FILTER_HOST)
    });
    if url.scheme() != "https"
        || !matches!(url.port(), None | Some(443))
        || !url.username().is_empty()
        || url.password().is_some()
        || !valid_host
    {
        return Err(BrowserError::InvalidUrl(
            "filter source must be HTTPS on easylist.to".to_string(),
        ));
    }
    Ok(())
}

fn validate_filter_body(body: &str) -> Result<(), BrowserError> {
    if body.is_empty() || body.len() > MAX_FILTER_BYTES || !body.contains('\n') {
        return Err(BrowserError::Download(
            "filter list content is invalid".to_string(),
        ));
    }
    Ok(())
}

async fn write_atomic_new_file(
    cache_dir: &Path,
    prefix: &str,
    contents: &str,
) -> Result<String, BrowserError> {
    let filename = format!("{prefix}-{}.txt", uuid::Uuid::new_v4());
    let final_path = cache_dir.join(&filename);
    let temp_path = cache_dir.join(format!(".{filename}.tmp"));
    tokio::fs::write(&temp_path, contents).await?;
    tokio::fs::rename(temp_path, final_path).await?;
    Ok(filename)
}
