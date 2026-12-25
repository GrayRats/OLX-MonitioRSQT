//! Helpers to decide whether a URL or endpoint points to this computer
//! or the local network. Used to label an AI configuration as
//! "offline / fully local".

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Extract the lower-cased host part of an http/https URL, of a
/// "host:port" string, or of a bare "host" without scheme.
///
/// Strips the scheme, userinfo (`user:pass@`), port, path, query and
/// fragment. IPv6 literals in brackets are unwrapped:
/// `http://[::1]:8090/v1` yields `"::1"`.
///
/// Returns `None` for an empty string or an empty host.
pub fn host_of(url: &str) -> Option<String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Strip the scheme ("scheme://") if present.
    let mut rest = trimmed;
    if let Some(idx) = trimmed.find("://") {
        rest = &trimmed[idx + 3..];
    }

    // Cut path, query and fragment.
    if let Some(i) = rest.find(['/', '?', '#']) {
        rest = &rest[..i];
    }

    // Strip userinfo ("user:pass@" or "user@").
    if let Some(at) = rest.rfind('@') {
        rest = &rest[at + 1..];
    }

    let host = if rest.starts_with('[') {
        // Bracketed IPv6 literal: host is what's inside the brackets.
        let close = rest.find(']')?;
        &rest[1..close]
    } else if let Some(colon) = rest.rfind(':') {
        // Strip the port, if the remainder is the authority part only.
        // Only strip when what follows the colon is digits or empty
        // (avoids mangling odd inputs).
        let port = &rest[colon + 1..];
        if port.is_empty() || port.chars().all(|c| c.is_ascii_digit()) {
            &rest[..colon]
        } else {
            rest
        }
    } else {
        rest
    };

    let host = host.trim().to_ascii_lowercase();
    if host.is_empty() {
        None
    } else {
        Some(host)
    }
}

/// Returns `true` when `host` refers to this computer or the local
/// network: localhost names, mDNS/LAN names (`.local`, `.lan`,
/// `.internal`), private/link-local IPv4 ranges and loopback/link-local/
/// unique-local IPv6 ranges. No DNS lookups are performed.
pub fn is_local_host(host: &str) -> bool {
    let host = host.trim().to_ascii_lowercase();
    if host.is_empty() {
        return false;
    }

    // Host names: localhost and common local suffixes.
    if host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.ends_with(".lan")
        || host.ends_with(".internal")
    {
        return true;
    }

    // IP literals (accept optional brackets around IPv6).
    let literal = host
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(&host);
    let Ok(ip) = literal.parse::<IpAddr>() else {
        return false;
    };

    match ip {
        IpAddr::V4(v4) => is_local_ipv4(v4),
        IpAddr::V6(v6) => is_local_ipv6(v6),
    }
}

/// Returns `true` when `url` points to this computer or the local network:
/// the result of [`host_of`] followed by [`is_local_host`]. Returns `false`
/// when the URL has no extractable host.
pub fn is_local_endpoint(url: &str) -> bool {
    host_of(url)
        .as_deref()
        .is_some_and(is_local_host)
}

/// Local IPv4 ranges: 127.0.0.0/8, 10.0.0.0/8, 172.16.0.0/12,
/// 192.168.0.0/16, 169.254.0.0/16 and 0.0.0.0.
fn is_local_ipv4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 127
        || o[0] == 10
        || (o[0] == 172 && (16..=31).contains(&o[1]))
        || (o[0] == 192 && o[1] == 168)
        || (o[0] == 169 && o[1] == 254)
        || ip == Ipv4Addr::UNSPECIFIED // 0.0.0.0
}

/// Local IPv6 ranges: ::1 (loopback), fe80::/10 (link-local) and
/// fc00::/7 (unique local).
fn is_local_ipv6(ip: Ipv6Addr) -> bool {
    if ip == Ipv6Addr::LOCALHOST {
        return true;
    }
    let seg = ip.segments();
    // fe80::/10 — first ten bits equal 0b1111_1110_1000_00.
    let link_local = (seg[0] >> 6) == (0xFE80 >> 6);
    // fc00::/7 — first seven bits are 1111_110 (0xFC or 0xFD prefix).
    let unique_local = (seg[0] & 0xFE00) == 0xFC00;
    link_local || unique_local
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_of_urls() {
        assert_eq!(host_of("http://127.0.0.1:11434").as_deref(), Some("127.0.0.1"));
        assert_eq!(host_of("http://[::1]:8090/v1").as_deref(), Some("::1"));
        assert_eq!(
            host_of("https://user:pw@Example.COM:8443/a?b#c").as_deref(),
            Some("example.com")
        );
        assert_eq!(host_of("localhost:1234").as_deref(), Some("localhost"));
        assert_eq!(host_of("  http://host/x  ").as_deref(), Some("host"));
        assert_eq!(host_of(""), None);
        assert_eq!(host_of("http://"), None);
        assert_eq!(host_of("   ").as_deref(), None);
        // Bare host without scheme or port.
        assert_eq!(host_of("my-server").as_deref(), Some("my-server"));
        // Uppercase is folded to lower case.
        assert_eq!(host_of("HTTP://LOCALHOST:80").as_deref(), Some("localhost"));
    }

    #[test]
    fn is_local_host_positive() {
        let positive = [
            "localhost",
            "foo.localhost",
            "myhost.local",
            "printer.lan",
            "db.internal",
            "127.0.0.1",
            "127.10.20.30",
            "10.0.0.1",
            "10.255.255.254",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.20",
            "169.254.5.5",
            "0.0.0.0",
            "::1",
            "fe80::1",
            "febf::abcd",
            "fc00::1",
            "fd12:3456::1",
        ];
        for host in positive {
            assert!(is_local_host(host), "expected local: {host}");
        }
    }

    #[test]
    fn is_local_host_negative() {
        let negative = [
            "api.openai.com",
            "localhost.example.com",
            "192.169.1.1",
            "172.32.0.1",
            "172.15.255.255",
            "8.8.8.8",
            "11.0.0.1",
            "192.168.1",
            "2001:db8::1",
            "",
            "   ",
        ];
        for host in negative {
            assert!(!is_local_host(host), "expected NOT local: {host:?}");
        }
    }

    #[test]
    fn is_local_endpoint_cases() {
        assert!(is_local_endpoint("http://localhost:11434"));
        assert!(is_local_endpoint("http://192.168.1.20:1234/v1"));
        assert!(!is_local_endpoint("https://api.openai.com/v1"));
        assert!(!is_local_endpoint(""));
    }
}