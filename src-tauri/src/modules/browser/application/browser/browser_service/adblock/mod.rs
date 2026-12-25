//! Discover's shared, network-only EasyList engine and filter-list cache.

mod lists;
pub use lists::*;

use crate::shared::errors::BrowserError;
use tauri::AppHandle;

/// Attach the platform interceptor after the child exists but before it leaves
/// `about:blank`. Other platforms keep the persistent profile and UI toggle,
/// but do not advertise WebView2-equivalent network interception.
pub fn attach_native_request_filter(
    webview: &tauri::Webview,
    app: &AppHandle,
    label: &str,
) -> Result<(), BrowserError> {
    #[cfg(target_os = "windows")]
    {
        native_windows::attach(webview, app, label)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (webview, app, label);
        Ok(())
    }
}

/// Clear cookies plus DOM-backed site data for the shared Discover profile.
pub async fn clear_cookies_and_site_data(app: &AppHandle, label: &str) -> Result<(), BrowserError> {
    #[cfg(target_os = "windows")]
    {
        native_windows::clear_profile_data(app, label, native_windows::ClearKind::SiteData).await
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (app, label);
        Err(BrowserError::InvalidSetting(
            "separate Discover data clearing is only available on Windows".to_string(),
        ))
    }
}

/// Clear only the shared Discover profile's disk cache, preserving cookies and
/// site-storage tokens used for login persistence.
pub async fn clear_cache(app: &AppHandle, label: &str) -> Result<(), BrowserError> {
    #[cfg(target_os = "windows")]
    {
        native_windows::clear_profile_data(app, label, native_windows::ClearKind::Cache).await
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (app, label);
        Err(BrowserError::InvalidSetting(
            "separate Discover data clearing is only available on Windows".to_string(),
        ))
    }
}

#[cfg(target_os = "windows")]
mod native_windows {
    use std::sync::{Arc, Mutex};

    use tauri::{AppHandle, Emitter, Manager, Url};
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Environment9, ICoreWebView2Profile2, ICoreWebView2_11, ICoreWebView2_13,
        ICoreWebView2_15, COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_DOM_STORAGE,
        COREWEBVIEW2_BROWSING_DATA_KINDS_COOKIES, COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE,
        COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND, COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_IMAGE,
        COREWEBVIEW2_FAVICON_IMAGE_FORMAT_PNG, COREWEBVIEW2_PERMISSION_STATE_DENY,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST,
    };
    use webview2_com::{
        ClearBrowsingDataCompletedHandler, ContextMenuRequestedEventHandler,
        CustomItemSelectedEventHandler, FaviconChangedEventHandler, GetFaviconCompletedHandler,
        NavigationCompletedEventHandler, PermissionRequestedEventHandler,
        SourceChangedEventHandler, WebResourceRequestedEventHandler,
    };
    use windows::core::{w, Interface, BOOL, PWSTR};
    use windows::Win32::System::Com::CoTaskMemFree;

    use super::{decode_base64_text, BrowserAdblockState, BrowserError};

    pub(super) fn attach(
        webview: &tauri::Webview,
        app: &AppHandle,
        label: &str,
    ) -> Result<(), BrowserError> {
        let app_for_requests = app.clone();
        let app_for_favicon = app.clone();
        let app_for_navigation = app.clone();
        let app_for_source_changed = app.clone();
        let app_for_image_preview = app.clone();
        let app_for_base64_decode = app.clone();
        let label_for_favicon = label.to_string();
        let label_for_navigation = label.to_string();
        let label_for_source_changed = label.to_string();
        let label_for_image_preview = label.to_string();
        let label_for_base64_decode = label.to_string();
        webview
            .with_webview(move |native| unsafe {
                let core = native
                    .controller()
                    .CoreWebView2()
                    .map_err(|error| log::warn!("Discover WebView2 core unavailable: {error}"))
                    .ok();
                let Some(core) = core else { return };
                if let Err(error) = core
                    .AddWebResourceRequestedFilter(w!("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)
                {
                    log::warn!("Could not register Discover request filter: {error}");
                    return;
                }
                let environment = native.environment();
                let request_handler =
                    WebResourceRequestedEventHandler::create(Box::new(move |sender, args| {
                        let (Some(sender), Some(args)) = (sender, args) else {
                            return Ok(());
                        };
                        let Ok(request) = args.Request() else {
                            return Ok(());
                        };
                        let Ok(url) = read_uri(|value| request.Uri(value)) else {
                            return Ok(());
                        };
                        let source_url = read_uri(|value| sender.Source(value))
                            .unwrap_or_else(|_| String::new());
                        let mut context = Default::default();
                        if args.ResourceContext(&mut context).is_err() {
                            return Ok(());
                        }
                        let state = app_for_requests.state::<BrowserAdblockState>();
                        if !state.should_block(&url, &source_url, resource_type(context.0)) {
                            return Ok(());
                        }
                        if let Ok(response) = environment.CreateWebResourceResponse(
                            None::<&windows::Win32::System::Com::IStream>,
                            204,
                            w!("No Content"),
                            w!(""),
                        ) {
                            let _ = args.SetResponse(&response);
                        }
                        Ok(())
                    }));
                let mut request_token = 0;
                if let Err(error) =
                    core.add_WebResourceRequested(&request_handler, &mut request_token)
                {
                    log::warn!("Could not attach Discover request handler: {error}");
                }

                // Discover is a browsing surface, not a trusted app origin. Deny
                // sensitive WebView2 permissions unless a later explicit manager
                // adds a per-origin allow decision.
                let permission_handler =
                    PermissionRequestedEventHandler::create(Box::new(|_, args| {
                        if let Some(args) = args {
                            let _ = args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY);
                        }
                        Ok(())
                    }));
                let mut permission_token = 0;
                if let Err(error) =
                    core.add_PermissionRequested(&permission_handler, &mut permission_token)
                {
                    log::warn!("Could not attach Discover permission handler: {error}");
                }

                let navigation_handler =
                    NavigationCompletedEventHandler::create(Box::new(move |sender, args| {
                        let (Some(sender), Some(args)) = (sender, args) else {
                            return Ok(());
                        };
                        let mut success = BOOL(0);
                        if args.IsSuccess(&mut success).is_err() || success.as_bool() {
                            return Ok(());
                        }
                        let mut status = Default::default();
                        let _ = args.WebErrorStatus(&mut status);
                        let url = read_uri(|value| sender.Source(value)).unwrap_or_default();
                        if crate::modules::browser::application::browser::download_handler::is_gamebanana_download_url(&url)
                            || crate::modules::browser::application::browser::download_handler::has_native_download_for_label(&label_for_navigation)
                        {
                            return Ok(());
                        }
                        let _ = app_for_navigation.emit(
                            "browser:navigation-error",
                            serde_json::json!({
                                "label": label_for_navigation,
                                "url": url,
                                "status": status.0,
                            }),
                        );
                        Ok(())
                    }));
                let mut navigation_token = 0;
                if let Err(error) =
                    core.add_NavigationCompleted(&navigation_handler, &mut navigation_token)
                {
                    log::warn!("Could not attach Discover navigation completion handler: {error}");
                }

                let source_changed_handler =
                    SourceChangedEventHandler::create(Box::new(move |sender, _args| {
                        let Some(sender) = sender else {
                            return Ok(());
                        };
                        let url = read_uri(|value| sender.Source(value)).unwrap_or_default();
                        if url.is_empty() || url.eq_ignore_ascii_case("about:blank") {
                            return Ok(());
                        }
                        if crate::modules::browser::application::browser::download_handler::is_gamebanana_download_url(&url)
                            || crate::modules::browser::application::browser::download_handler::has_native_download_for_label(&label_for_source_changed)
                        {
                            return Ok(());
                        }
                        let _ = app_for_source_changed.emit(
                            "browser:url-changed",
                            serde_json::json!({
                                "label": label_for_source_changed,
                                "url": url,
                            }),
                        );
                        Ok(())
                    }));
                let mut source_changed_token = 0;
                if let Err(error) =
                    core.add_SourceChanged(&source_changed_handler, &mut source_changed_token)
                {
                    log::warn!("Could not attach Discover source change handler: {error}");
                }

                if let (Ok(context_menu_core), Ok(context_menu_environment)) = (
                    core.cast::<ICoreWebView2_11>(),
                    native.environment().cast::<ICoreWebView2Environment9>(),
                ) {
                    let context_menu_handler =
                        ContextMenuRequestedEventHandler::create(Box::new(move |_, args| {
                            let Some(args) = args else {
                                return Ok(());
                            };
                            let Ok(target) = args.ContextMenuTarget() else {
                                return Ok(());
                            };
                            let mut target_kind = Default::default();
                            if target.Kind(&mut target_kind).is_err() {
                                return Ok(());
                            }
                            if target_kind != COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_IMAGE {
                                if label_for_base64_decode.starts_with("gb-auth-") {
                                    return Ok(());
                                }
                                let mut has_selection = BOOL(0);
                                if target.HasSelection(&mut has_selection).is_err()
                                    || !has_selection.as_bool()
                                {
                                    return Ok(());
                                }
                                let Ok(selection_text) =
                                    read_uri(|value| target.SelectionText(value))
                                else {
                                    return Ok(());
                                };
                                let Some(decoded_text) = decode_base64_text(&selection_text) else {
                                    return Ok(());
                                };
                                let Ok(menu_items) = args.MenuItems() else {
                                    return Ok(());
                                };
                                let Ok(decode_item) = context_menu_environment
                                    .CreateContextMenuItem(
                                        w!("Decode Base64 text"),
                                        None::<&windows::Win32::System::Com::IStream>,
                                        COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND,
                                    )
                                else {
                                    return Ok(());
                                };
                                let event_app = app_for_base64_decode.clone();
                                let event_label = label_for_base64_decode.clone();
                                let item_handler = CustomItemSelectedEventHandler::create(
                                    Box::new(move |_, _| {
                                        let _ = event_app.emit(
                                            "browser:base64-decoded",
                                            serde_json::json!({
                                                "label": event_label,
                                                "text": decoded_text,
                                            }),
                                        );
                                        Ok(())
                                    }),
                                );
                                let mut item_token = 0;
                                if let Err(error) = decode_item
                                    .add_CustomItemSelected(&item_handler, &mut item_token)
                                {
                                    log::debug!(
                                        "Could not attach Discover Base64 decode action: {error}"
                                    );
                                    return Ok(());
                                }
                                let mut item_count = 0;
                                if menu_items.Count(&mut item_count).is_ok() {
                                    if let Err(error) =
                                        menu_items.InsertValueAtIndex(item_count, &decode_item)
                                    {
                                        log::debug!(
                                            "Could not add Discover Base64 decode action: {error}"
                                        );
                                    }
                                }
                                return Ok(());
                            }
                            let mut has_source_uri = BOOL(0);
                            if target.HasSourceUri(&mut has_source_uri).is_err()
                                || !has_source_uri.as_bool()
                            {
                                return Ok(());
                            }
                            let Ok(image_url) = read_uri(|value| target.SourceUri(value)) else {
                                return Ok(());
                            };
                            let Ok(parsed_url) = Url::parse(&image_url) else {
                                return Ok(());
                            };
                            if !matches!(parsed_url.scheme(), "http" | "https") {
                                return Ok(());
                            }
                            let Ok(menu_items) = args.MenuItems() else {
                                return Ok(());
                            };
                            let Ok(preview_item) = context_menu_environment.CreateContextMenuItem(
                                w!("Open image preview"),
                                None::<&windows::Win32::System::Com::IStream>,
                                COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND,
                            ) else {
                                return Ok(());
                            };
                            let event_app = app_for_image_preview.clone();
                            let event_label = label_for_image_preview.clone();
                            let item_handler =
                                CustomItemSelectedEventHandler::create(Box::new(move |_, _| {
                                    let _ = event_app.emit(
                                        "browser:preview-image",
                                        serde_json::json!({
                                            "label": event_label,
                                            "url": image_url,
                                        }),
                                    );
                                    Ok(())
                                }));
                            let mut item_token = 0;
                            if let Err(error) =
                                preview_item.add_CustomItemSelected(&item_handler, &mut item_token)
                            {
                                log::debug!(
                                    "Could not attach Discover image preview action: {error}"
                                );
                                return Ok(());
                            }
                            let mut item_count = 0;
                            if menu_items.Count(&mut item_count).is_ok() {
                                if let Err(error) =
                                    menu_items.InsertValueAtIndex(item_count, &preview_item)
                                {
                                    log::debug!(
                                        "Could not add Discover image preview action: {error}"
                                    );
                                }
                            }
                            Ok(())
                        }));
                    let mut context_menu_token = 0;
                    if let Err(error) = context_menu_core
                        .add_ContextMenuRequested(&context_menu_handler, &mut context_menu_token)
                    {
                        log::debug!(
                            "Could not attach Discover image preview context menu: {error}"
                        );
                    }
                } else {
                    log::debug!("Discover image-preview context menu is unavailable");
                }

                let Ok(favicon_core) = core.cast::<ICoreWebView2_15>() else {
                    return;
                };
                let favicon_handler =
                    FaviconChangedEventHandler::create(Box::new(move |sender, _| {
                        let Some(sender) = sender else {
                            return Ok(());
                        };
                        let Ok(favicon_core) = sender.cast::<ICoreWebView2_15>() else {
                            return Ok(());
                        };
                        let app = app_for_favicon.clone();
                        let label = label_for_favicon.clone();
                        let completed =
                            GetFaviconCompletedHandler::create(Box::new(move |result, stream| {
                                if result.is_ok() {
                                    if let Some(favicon) =
                                        stream.and_then(|stream| stream_to_data_uri(&stream))
                                    {
                                        let _ = app.emit(
                                    "browser:favicon-changed",
                                    serde_json::json!({ "label": label, "favicon": favicon }),
                                );
                                    }
                                }
                                Ok(())
                            }));
                        let _ = favicon_core
                            .GetFavicon(COREWEBVIEW2_FAVICON_IMAGE_FORMAT_PNG, &completed);
                        Ok(())
                    }));
                let mut favicon_token = 0;
                if let Err(error) =
                    favicon_core.add_FaviconChanged(&favicon_handler, &mut favicon_token)
                {
                    log::debug!("Discover favicon events unavailable: {error}");
                }
            })
            .map_err(BrowserError::from)
    }

    pub(super) enum ClearKind {
        SiteData,
        Cache,
    }

    pub(super) async fn clear_profile_data(
        app: &AppHandle,
        label: &str,
        kind: ClearKind,
    ) -> Result<(), BrowserError> {
        let webview = super::super::tabs::resolve_webview(app, label)?;
        let (sender, receiver) = tokio::sync::oneshot::channel::<Result<(), String>>();
        let sender = Arc::new(Mutex::new(Some(sender)));
        webview
            .with_webview(move |native| unsafe {
                let Ok(core) = native.controller().CoreWebView2() else {
                    complete_clear(&sender, Err("WebView2 core is unavailable".to_string()));
                    return;
                };
                let Ok(profile) = core
                    .cast::<ICoreWebView2_13>()
                    .and_then(|core| core.Profile())
                    .and_then(|profile| profile.cast::<ICoreWebView2Profile2>())
                else {
                    complete_clear(
                        &sender,
                        Err("WebView2 profile data API is unavailable".to_string()),
                    );
                    return;
                };
                let callback_sender = sender.clone();
                let callback = ClearBrowsingDataCompletedHandler::create(Box::new(move |result| {
                    complete_clear(
                        &callback_sender,
                        result
                            .is_ok()
                            .then_some(())
                            .ok_or_else(|| "WebView2 did not clear browser data".to_string()),
                    );
                    Ok(())
                }));
                let data_kinds = match kind {
                    ClearKind::SiteData => {
                        COREWEBVIEW2_BROWSING_DATA_KINDS_COOKIES
                            | COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_DOM_STORAGE
                    }
                    ClearKind::Cache => COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE,
                };
                if let Err(error) = profile.ClearBrowsingData(data_kinds, &callback) {
                    log::warn!("Could not clear Discover profile data: {error}");
                    complete_clear(
                        &sender,
                        Err(format!("WebView2 could not start data clearing: {error}")),
                    );
                }
            })
            .map_err(BrowserError::from)?;
        match tokio::time::timeout(std::time::Duration::from_secs(15), receiver).await {
            Ok(Ok(Ok(()))) => Ok(()),
            Ok(Ok(Err(message))) => Err(BrowserError::Io(message)),
            Ok(Err(_)) => Err(BrowserError::Io(
                "browser data clear callback was dropped".to_string(),
            )),
            Err(_) => Err(BrowserError::Io("browser data clear timed out".to_string())),
        }
    }

    type ClearProfileSender = Arc<Mutex<Option<tokio::sync::oneshot::Sender<Result<(), String>>>>>;

    fn complete_clear(sender: &ClearProfileSender, result: Result<(), String>) {
        if let Some(sender) = sender.lock().ok().and_then(|mut sender| sender.take()) {
            let _ = sender.send(result);
        }
    }

    fn resource_type(context: i32) -> &'static str {
        match context {
            value if value == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT.0 => "document",
            value if value == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET.0 => "stylesheet",
            value if value == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE.0 => "image",
            value if value == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA.0 => "media",
            value if value == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT.0 => "font",
            value if value == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT.0 => "script",
            value if value == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST.0 => {
                "xmlhttprequest"
            }
            value if value == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH.0 => "fetch",
            _ => "other",
        }
    }

    fn read_uri(
        read: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>,
    ) -> windows::core::Result<String> {
        let mut value = PWSTR::null();
        read(&mut value)?;
        let result = unsafe { value.to_string() };
        if !value.is_null() {
            unsafe { CoTaskMemFree(Some(value.0.cast())) };
        }
        Ok(result?)
    }

    fn stream_to_data_uri(stream: &windows::Win32::System::Com::IStream) -> Option<String> {
        const MAX_FAVICON_BYTES: usize = 512 * 1024;
        let mut bytes = Vec::new();
        let mut buffer = [0_u8; 8 * 1024];
        loop {
            let mut read = 0_u32;
            unsafe {
                stream
                    .Read(
                        buffer.as_mut_ptr().cast(),
                        buffer.len() as u32,
                        Some(&mut read),
                    )
                    .ok()
                    .ok()?;
            }
            if read == 0 {
                break;
            }
            let read = read as usize;
            if bytes.len().saturating_add(read) > MAX_FAVICON_BYTES {
                return None;
            }
            bytes.extend_from_slice(&buffer[..read]);
        }
        (!bytes.is_empty()).then(|| {
            format!(
                "data:image/png;base64,{}",
                base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &bytes)
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::browser::adapters::sqlite::browser;
    use adblock::request::Request;
    use lists::{update_is_due, SETTING_LAST_SUCCESS, UPDATE_INTERVAL_SECONDS};

    #[test]
    fn source_validation_requires_the_fixed_https_host() {
        assert!(validate_filter_source(&reqwest::Url::parse(EASYLIST_URL).unwrap()).is_ok());
        assert!(validate_filter_source(
            &reqwest::Url::parse("http://easylist.to/list.txt").unwrap()
        )
        .is_err());
        assert!(validate_filter_source(
            &reqwest::Url::parse("https://example.com/list.txt").unwrap()
        )
        .is_err());
    }

    #[test]
    fn network_engine_matches_ad_rules_without_cosmetic_processing() {
        let engine = build_engine(
            "||ads.example^$script\nexample.com##.ad\n".to_string(),
            "||tracker.example^\n".to_string(),
        );
        let ad = Request::new(
            "https://ads.example/banner.js",
            "https://site.example/article",
            "script",
            "",
        )
        .unwrap();
        let page = Request::new(
            "https://site.example/article",
            "https://site.example/article",
            "document",
            "",
        )
        .unwrap();
        assert!(engine.check_network_request(&ad).filter.is_some());
        assert!(engine.check_network_request(&page).filter.is_none());
    }

    #[tokio::test]
    async fn update_is_due_checks_last_success_setting() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::query("CREATE TABLE browser_settings (key TEXT PRIMARY KEY, value TEXT NOT NULL)")
            .execute(&pool)
            .await
            .unwrap();
        assert!(update_is_due(&pool).await);

        let now = chrono::Utc::now().timestamp();
        browser::set_setting(&pool, SETTING_LAST_SUCCESS, &(now - 60).to_string())
            .await
            .unwrap();
        assert!(!update_is_due(&pool).await);

        browser::set_setting(
            &pool,
            SETTING_LAST_SUCCESS,
            &(now - UPDATE_INTERVAL_SECONDS - 1).to_string(),
        )
        .await
        .unwrap();
        assert!(update_is_due(&pool).await);
    }

    #[test]
    fn decodes_valid_text_base64_selections() {
        assert_eq!(
            decode_base64_text("SGVsbG8gd29ybGQ="),
            Some("Hello world".to_string())
        );
        assert_eq!(
            decode_base64_text("SGVsbG8td29ybGQ"),
            Some("Hello-world".to_string())
        );
    }

    #[test]
    fn ignores_invalid_or_binary_base64_selections() {
        assert_eq!(decode_base64_text("not base64"), None);
        assert_eq!(decode_base64_text("AP8="), None);
    }
}
