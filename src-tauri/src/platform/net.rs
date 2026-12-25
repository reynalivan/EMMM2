//! Shared fail-closed DNS validation and IP-pinned outbound HTTP helpers.

use crate::shared::errors::AppError;
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

/// Returns true for loopback, private, link-local, unspecified, broadcast,
/// multicast, CGNAT, documentation, benchmarking, reserved, NAT64, 6to4,
/// Teredo, site-local, IPv4-compatible, ULA, and IPv4-mapped disallowed addresses.
pub fn is_disallowed_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let octets = v4.octets();
            let is_this_network = octets[0] == 0;
            let is_cgnat = octets[0] == 100 && (octets[1] & 0b1100_0000) == 64;
            let is_ietf_protocol = octets[0] == 192 && octets[1] == 0 && octets[2] == 0;
            let is_test_net_1 = octets[0] == 192 && octets[1] == 0 && octets[2] == 2;
            let is_benchmarking = octets[0] == 198 && (octets[1] == 18 || octets[1] == 19);
            let is_test_net_2 = octets[0] == 198 && octets[1] == 51 && octets[2] == 100;
            let is_test_net_3 = octets[0] == 203 && octets[1] == 0 && octets[2] == 113;
            let is_reserved_future = octets[0] >= 240;
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || is_this_network
                || is_cgnat
                || is_ietf_protocol
                || is_test_net_1
                || is_benchmarking
                || is_test_net_2
                || is_test_net_3
                || is_reserved_future
        }
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_disallowed_ip(IpAddr::V4(mapped));
            }
            let segs = v6.segments();
            let is_ula = (segs[0] & 0xfe00) == 0xfc00;
            let is_link_local = (segs[0] & 0xffc0) == 0xfe80;
            let is_site_local = (segs[0] & 0xffc0) == 0xfec0;
            let is_documentation = segs[0] == 0x2001 && segs[1] == 0x0db8;
            let is_teredo = segs[0] == 0x2001 && segs[1] == 0x0000;
            let is_6to4 = segs[0] == 0x2002;
            let is_nat64_well_known = segs[0] == 0x0064
                && segs[1] == 0xff9b
                && segs[2] == 0
                && segs[3] == 0
                && segs[4] == 0
                && segs[5] == 0;
            let is_nat64_local = segs[0] == 0x0064 && segs[1] == 0xff9b && segs[2] == 0x0001;
            let is_ipv4_compatible = segs[0] == 0
                && segs[1] == 0
                && segs[2] == 0
                && segs[3] == 0
                && segs[4] == 0
                && segs[5] == 0;
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || is_ula
                || is_link_local
                || is_site_local
                || is_documentation
                || is_teredo
                || is_6to4
                || is_nat64_well_known
                || is_nat64_local
                || is_ipv4_compatible
        }
    }
}

/// Normalizes a URL host string by trimming trailing DNS root dots and stripping IPv6 brackets.
pub fn normalize_host(host: &str) -> &str {
    host.trim_end_matches('.')
        .trim_start_matches('[')
        .trim_end_matches(']')
}

/// Validates a user-configured OpenAI-compatible AI base URL.
///
/// Permits plain `http://` only for loopback hosts (`localhost`, `127.0.0.1`, `::1`).
/// Rejects embedded credentials and literal non-loopback disallowed IP ranges.
/// Returns `(parsed_url, is_loopback)`.
pub fn validate_ai_base_url(
    configured_url: Option<&str>,
    default_url: &str,
    label: &str,
) -> Result<(reqwest::Url, bool), AppError> {
    let raw = configured_url
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(default_url);
    let url = reqwest::Url::parse(raw)
        .map_err(|_| AppError::Validation("AI base URL is invalid".to_string()))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(AppError::Validation(format!(
            "{label} must use HTTP or HTTPS"
        )));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(AppError::Validation(format!(
            "{label} must not contain embedded credentials"
        )));
    }
    let host = url
        .host_str()
        .ok_or_else(|| AppError::Validation(format!("{label} must include a host")))?;
    let trimmed_host = normalize_host(host);
    let parsed_ip = trimmed_host.parse::<IpAddr>().ok();
    let is_loopback = trimmed_host.eq_ignore_ascii_case("localhost")
        || parsed_ip.is_some_and(|ip| ip.is_loopback());
    if url.scheme() == "http" && !is_loopback {
        return Err(AppError::Validation(format!(
            "{label} must use HTTPS unless it targets localhost"
        )));
    }
    if !is_loopback {
        if trimmed_host.to_ascii_lowercase().ends_with(".localhost")
            || trimmed_host.to_ascii_lowercase().ends_with(".local")
        {
            return Err(AppError::Security(format!(
                "{label} must not target local hostnames"
            )));
        }
        if let Some(ip) = parsed_ip {
            if is_disallowed_ip(ip) {
                return Err(AppError::Security(format!(
                    "{label} must not target private or reserved IP addresses"
                )));
            }
        }
    }
    Ok((url, is_loopback))
}

/// Builds a single-hop reqwest client for an already-validated AI endpoint.
///
/// Non-loopback endpoints are DNS-validated and IP-pinned to block DNS rebinding
/// from exfiltrating Bearer API keys to internal/non-global addresses.
pub async fn build_ai_http_client(
    endpoint: &reqwest::Url,
    is_loopback: bool,
    timeout: Duration,
    user_agent: &str,
) -> Result<reqwest::Client, AppError> {
    if is_loopback {
        return reqwest::Client::builder()
            .user_agent(user_agent)
            .timeout(timeout)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| AppError::Internal("Could not initialize AI HTTP client".to_string()));
    }
    let host = endpoint
        .host_str()
        .ok_or_else(|| AppError::Validation("AI endpoint is missing host".to_string()))?;
    let host_clean = normalize_host(host);
    let port = endpoint.port_or_known_default().unwrap_or(443);
    let addrs = resolve_public_socket_addrs(host_clean, port).await?;
    build_pinned_http_client(host_clean, &addrs, timeout, user_agent)
}

/// Resolves `host:port` fail-closed: rejects DNS errors, empty answers, and any
/// address matching [`is_disallowed_ip`].
pub async fn resolve_public_socket_addrs(
    host: &str,
    port: u16,
) -> Result<Vec<SocketAddr>, AppError> {
    let host_clean = normalize_host(host);
    if let Ok(ip) = host_clean.parse::<IpAddr>() {
        if is_disallowed_ip(ip) {
            return Err(AppError::Security(
                "Private or loopback IP URLs are not permitted".to_string(),
            ));
        }
        return Ok(vec![SocketAddr::new(ip, port)]);
    }

    let resolved: Vec<SocketAddr> = tokio::net::lookup_host((host_clean, port))
        .await
        .map_err(|err| AppError::Io(format!("Failed to resolve host '{host_clean}': {err}")))?
        .collect();
    if resolved.is_empty() {
        return Err(AppError::Io(format!(
            "No IP addresses resolved for host '{host_clean}'"
        )));
    }
    for addr in &resolved {
        if is_disallowed_ip(addr.ip()) {
            return Err(AppError::Security(
                "Resolved DNS address points to a private or loopback IP".to_string(),
            ));
        }
    }
    Ok(resolved)
}

/// Build a single-hop reqwest client with automatic redirects disabled and DNS
/// pinned strictly to `addrs`.
pub fn build_pinned_http_client(
    host: &str,
    addrs: &[SocketAddr],
    timeout: Duration,
    user_agent: &str,
) -> Result<reqwest::Client, AppError> {
    let host_clean = normalize_host(host);
    reqwest::Client::builder()
        .user_agent(user_agent)
        .timeout(timeout)
        .redirect(reqwest::redirect::Policy::none())
        .resolve_to_addrs(host_clean, addrs)
        .build()
        .map_err(|err| AppError::Io(format!("Failed to build HTTP client: {err}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_all_iana_non_global_ipv4_and_ipv6_ranges() {
        let disallowed_v4 = [
            "0.0.0.0",
            "0.1.2.3",
            "10.0.0.1",
            "100.64.0.1",
            "100.127.255.254",
            "127.0.0.1",
            "169.254.169.254",
            "172.16.0.1",
            "192.0.0.1",
            "192.0.2.1",
            "192.168.1.1",
            "198.18.0.1",
            "198.19.255.254",
            "198.51.100.1",
            "203.0.113.1",
            "224.0.0.1",
            "240.0.0.1",
            "255.255.255.255",
        ];
        for raw in disallowed_v4 {
            assert!(
                is_disallowed_ip(raw.parse().unwrap()),
                "expected disallowed IPv4: {raw}"
            );
        }

        let disallowed_v6 = [
            "::",
            "::1",
            "::192.0.2.1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "::ffff:198.18.0.1",
            "64:ff9b::1.1.1.1",
            "64:ff9b:1::1",
            "2001::1",
            "2001:db8::1",
            "2002:c000:0201::",
            "fc00::1",
            "fd00::1",
            "fe80::1",
            "fec0::1",
            "ff02::1",
        ];
        for raw in disallowed_v6 {
            assert!(
                is_disallowed_ip(raw.parse().unwrap()),
                "expected disallowed IPv6: {raw}"
            );
        }

        let allowed = [
            "1.1.1.1",
            "8.8.8.8",
            "100.128.0.1",
            "198.20.0.1",
            "2606:4700:4700::1111",
        ];
        for raw in allowed {
            assert!(
                !is_disallowed_ip(raw.parse().unwrap()),
                "expected public IP: {raw}"
            );
        }
    }

    #[test]
    fn validate_ai_base_url_allows_loopback_and_rejects_non_global_literals() {
        assert!(
            validate_ai_base_url(
                Some("http://127.0.0.1:11434/v1"),
                "https://api.openai.com/v1",
                "AI base URL"
            )
            .unwrap()
            .1
        );
        assert!(
            validate_ai_base_url(
                Some("http://localhost:11434/v1"),
                "https://api.openai.com/v1",
                "AI base URL"
            )
            .unwrap()
            .1
        );
        assert!(
            validate_ai_base_url(
                Some("http://[::1]:11434/v1"),
                "https://api.openai.com/v1",
                "AI base URL"
            )
            .unwrap()
            .1
        );
        assert!(
            !validate_ai_base_url(
                Some("https://api.openai.com/v1"),
                "https://api.openai.com/v1",
                "AI base URL"
            )
            .unwrap()
            .1
        );
        assert!(validate_ai_base_url(
            Some("http://api.openai.com/v1"),
            "https://api.openai.com/v1",
            "AI base URL"
        )
        .is_err());
        assert!(validate_ai_base_url(
            Some("https://169.254.169.254/v1"),
            "https://api.openai.com/v1",
            "AI base URL"
        )
        .is_err());
        assert!(validate_ai_base_url(
            Some("https://10.0.0.5/v1"),
            "https://api.openai.com/v1",
            "AI base URL"
        )
        .is_err());
        assert!(validate_ai_base_url(
            Some("https://192.0.2.1/v1"),
            "https://api.openai.com/v1",
            "AI base URL"
        )
        .is_err());
        assert!(validate_ai_base_url(
            Some("https://user:pass@api.openai.com/v1"),
            "https://api.openai.com/v1",
            "AI base URL"
        )
        .is_err());
    }

    #[tokio::test]
    async fn resolve_public_socket_addrs_fails_closed_for_literal_loopback() {
        assert!(resolve_public_socket_addrs("127.0.0.1", 443).await.is_err());
        assert!(resolve_public_socket_addrs("[::1]", 443).await.is_err());
        assert!(resolve_public_socket_addrs("1.1.1.1", 443).await.is_ok());
    }
}
