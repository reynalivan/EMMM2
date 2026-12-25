//! Pure main-frame navigation allowlist for embedded browser tabs.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BrowserNavigationMode {
    #[default]
    General,
    GameBananaStrict,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavigationDecision {
    Allow,
    OpenExternal,
    Block,
}

fn is_gamebanana_host(host_lower: &str) -> bool {
    host_lower == "gamebanana.com" || host_lower.ends_with(".gamebanana.com")
}

/// Evaluate whether an embedded WebView navigation should stay inside the tab,
/// open externally in the OS default browser, or be blocked outright.
pub fn evaluate_navigation(mode: BrowserNavigationMode, url: &tauri::Url) -> NavigationDecision {
    if url.as_str().eq_ignore_ascii_case("about:blank") {
        return NavigationDecision::Allow;
    }
    let scheme = url.scheme();
    if scheme != "http" && scheme != "https" {
        return NavigationDecision::Block;
    }
    if mode == BrowserNavigationMode::General {
        return NavigationDecision::Allow;
    }
    if scheme != "https" {
        return NavigationDecision::OpenExternal;
    }

    let Some(host) = url.host_str() else {
        return NavigationDecision::Block;
    };
    let host_lower = host.to_ascii_lowercase();
    if is_gamebanana_host(&host_lower)
        || host_lower == "challenges.cloudflare.com"
        || host_lower == "recaptcha.google.com"
        || (host_lower == "www.google.com"
            && url.path().to_ascii_lowercase().starts_with("/recaptcha"))
    {
        return NavigationDecision::Allow;
    }

    NavigationDecision::OpenExternal
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(raw: &str) -> tauri::Url {
        tauri::Url::parse(raw).unwrap()
    }

    #[test]
    fn strict_mode_allows_gamebanana_and_captcha_frames_only() {
        for ok in [
            "about:blank",
            "https://gamebanana.com/mods/12345",
            "https://files.gamebanana.com/mods/test.zip",
            "https://challenges.cloudflare.com/turnstile/v0/api.js",
            "https://recaptcha.google.com/recaptcha/api2/anchor",
            "https://www.google.com/recaptcha/api.js",
        ] {
            assert_eq!(
                evaluate_navigation(BrowserNavigationMode::GameBananaStrict, &parse(ok)),
                NavigationDecision::Allow,
                "expected Allow for {ok}"
            );
        }

        for ext in [
            "https://evil-gamebanana.com/mods/1",
            "https://gamebanana.com.evil.test/login",
            "https://example.com/",
            "https://www.google.com/search?q=mods",
        ] {
            assert_eq!(
                evaluate_navigation(BrowserNavigationMode::GameBananaStrict, &parse(ext)),
                NavigationDecision::OpenExternal,
                "expected OpenExternal for {ext}"
            );
        }

        for bad in [
            "javascript:alert(1)",
            "file:///C:/Windows/win.ini",
            "data:text/html,hi",
        ] {
            assert_eq!(
                evaluate_navigation(BrowserNavigationMode::GameBananaStrict, &parse(bad)),
                NavigationDecision::Block,
                "expected Block for {bad}"
            );
        }
    }

    #[test]
    fn general_mode_preserves_http_and_blocks_non_http_schemes() {
        assert_eq!(
            evaluate_navigation(
                BrowserNavigationMode::General,
                &parse("https://example.com")
            ),
            NavigationDecision::Allow
        );
        assert_eq!(
            evaluate_navigation(BrowserNavigationMode::General, &parse("file:///C:/test")),
            NavigationDecision::Block
        );
    }
}
