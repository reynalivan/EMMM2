//! Lightweight OS toast notifications for background/tray events.
//!
//! Used instead of spawning the large in-game `hotkey-notice` window when the
//! main window is hidden or minimized, with a short dedupe window to prevent
//! toast bursts during rapid file-watcher reconciles.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager};
use tauri_plugin_notification::NotificationExt;

use crate::modules::settings::api::config::ConfigService;

const DEDUPE_WINDOW: Duration = Duration::from_secs(5);

static LAST_SENT: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();

fn last_sent_map() -> &'static Mutex<HashMap<String, Instant>> {
    LAST_SENT.get_or_init(|| Mutex::new(HashMap::new()))
}

fn should_emit_deduped(
    map: &mut HashMap<String, Instant>,
    dedupe_key: &str,
    now: Instant,
    window: Duration,
) -> bool {
    map.retain(|_, ts| now.saturating_duration_since(*ts) < window);
    if map.contains_key(dedupe_key) {
        return false;
    }
    map.insert(dedupe_key.to_string(), now);
    true
}

pub fn is_main_window_hidden_or_minimized(app: &AppHandle) -> bool {
    let Some(win) = app.get_webview_window("main") else {
        return true;
    };
    !win.is_visible().unwrap_or(true) || win.is_minimized().unwrap_or(false)
}

/// Sends a native OS notification only when OS background notifications are
/// enabled in settings and the main window is hidden or minimized.
pub fn send_background_notice(app: &AppHandle, title: &str, body: &str) {
    let enabled = app
        .try_state::<ConfigService>()
        .is_some_and(|cfg| cfg.get_settings().tray.os_notifications_enabled);
    if !enabled || !is_main_window_hidden_or_minimized(app) {
        return;
    }
    let key = format!("{title}\n{body}");
    let allowed = last_sent_map()
        .lock()
        .map(|mut map| should_emit_deduped(&mut map, &key, Instant::now(), DEDUPE_WINDOW))
        .unwrap_or(true);
    if !allowed {
        return;
    }
    if let Err(err) = app.notification().builder().title(title).body(body).show() {
        log::warn!("Could not display OS background notification: {err}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dedupe_suppresses_identical_notice_within_window() {
        let mut map = HashMap::new();
        let start = Instant::now();
        assert!(should_emit_deduped(
            &mut map,
            "sync-done",
            start,
            DEDUPE_WINDOW
        ));
        assert!(!should_emit_deduped(
            &mut map,
            "sync-done",
            start + Duration::from_secs(2),
            DEDUPE_WINDOW
        ));
        assert!(should_emit_deduped(
            &mut map,
            "sync-done",
            start + Duration::from_secs(6),
            DEDUPE_WINDOW
        ));
    }
}
