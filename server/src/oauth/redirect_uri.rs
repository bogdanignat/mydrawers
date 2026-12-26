//! Where a client may receive its codes.

use url::{Host, Url};

use crate::config::is_loopback;

/// Accepts https, and plain http only on the user's own computer.
pub fn parse(raw: &str) -> Option<Url> {
    // The parser would silently drop spaces and control characters.
    if !raw.bytes().all(|byte| byte.is_ascii_graphic()) {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    let secure = match url.scheme() {
        "https" => true,
        "http" => is_loopback(url.host()),
        _ => false,
    };
    let plain = !has_userinfo(raw) && url.fragment().is_none();
    (secure && plain && fits_in_csp(&url)).then_some(url)
}

/// Also finds an empty one, as in `http://:@localhost`, which `Url` does not show.
fn has_userinfo(raw: &str) -> bool {
    let after_scheme = raw.split_once(':').map_or(raw, |(_, rest)| rest);
    // Like the parser: any number of slashes comes first, and a backslash is one too.
    let authority = after_scheme.trim_start_matches(['/', '\\']);
    let end = authority.find(['/', '\\', '?', '#']);
    authority[..end.unwrap_or(authority.len())].contains('@')
}

/// The origin becomes a part of the page's CSP, where `*` and `;` have a meaning; URLs allow both in
/// a host. CSP has no syntax for IPv6, so the browser would block the way back to the app.
fn fits_in_csp(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(name)) => name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-._".contains(&byte)),
        Some(Host::Ipv4(_)) => true,
        Some(Host::Ipv6(_)) | None => false,
    }
}

pub fn is_registered(registered: &[String], requested: &str) -> bool {
    registered.iter().any(|uri| matches(uri, requested))
}

/// Exact, except for the port on the user's own computer: there, clients listen on any free one.
fn matches(registered: &str, requested: &str) -> bool {
    registered == requested
        || without_port(registered).is_some_and(|parts| without_port(requested) == Some(parts))
}

/// The host and what follows the port, as they are written: the parser would resolve `..` and correct
/// much else. Only for plain http.
fn without_port(raw: &str) -> Option<(&str, &str)> {
    parse(raw)?;
    let rest = raw.strip_prefix("http://")?;
    // The parser also ends the host at a backslash.
    let end = rest.find(['/', '\\', '?']).unwrap_or(rest.len());
    let (authority, path) = rest.split_at(end);
    let host = authority.split(':').next()?;
    Some((host, path))
}

/// Whether it leads to a program on the user's own computer.
pub fn is_local(raw: &str) -> bool {
    parse(raw).is_some_and(|url| is_loopback(url.host()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https_and_loopback_are_accepted() {
        for valid in [
            "https://claude.ai/api/mcp/auth_callback",
            "https://example.com:8443/callback?app=1",
            "https://example.com/@app/callback?to=@",
            "http://localhost/callback",
            "http://127.0.0.1:3118/callback",
        ] {
            assert!(parse(valid).is_some(), "{valid}");
        }
        for invalid in [
            "",
            "/callback",
            "http://example.com/callback",
            "http://localhost.example.com/callback",
            "http://192.168.1.1/callback",
            "http://[::1]/callback",
            "http://[::1]:3118/callback",
            "https://[2606:4700::1111]/callback",
            "https://example.com/callback#top",
            "https://example.com/callback#",
            "https://ana@example.com/callback",
            "https://ana:pass@example.com/callback",
            "http://@localhost/callback",
            "http://:@127.0.0.1:3118/callback",
            "https:@example.com/callback",
            "https:/\\:@example.com/callback",
            "https://example.com/call back",
            "https://example.com/callback\n",
            "https://*/callback",
            "https://*.example.com/callback",
            "https://example.com;sandbox/callback",
            "https://example.com,evil.example/callback",
            "cursor://callback",
            "javascript:alert(1)",
            "data:text/html,x",
        ] {
            assert!(parse(invalid).is_none(), "{invalid}");
        }
    }

    #[test]
    fn only_the_port_of_loopback_can_differ() {
        let web = "https://claude.ai/callback";
        for (registered, requested) in [
            (web, web),
            (
                "http://localhost/callback",
                "http://localhost:3118/callback",
            ),
            ("http://127.0.0.1:1/callback", "http://127.0.0.1:2/callback"),
        ] {
            assert!(matches(registered, requested), "{requested}");
        }
        for (registered, requested) in [
            (web, "https://claude.ai:8443/callback"),
            (web, "https://claude.ai/callback/"),
            (web, "https://claude.ai/callback?a=1"),
            (web, "https://claude.ai/x/../callback"),
            (web, "https://CLAUDE.ai/callback"),
            (web, "http://claude.ai/callback"),
            (
                "https://localhost/callback",
                "https://localhost:3118/callback",
            ),
            ("http://localhost/callback", "http://127.0.0.1/callback"),
            ("http://localhost/callback", "http://localhost:3118/other"),
            (
                "http://localhost/callback",
                "http://localhost:3118/callback?a",
            ),
            ("http://localhost/callback", "https://localhost/callback"),
            ("http://localhost/callback", "http://a@localhost/callback"),
            (
                "http://localhost/callback",
                "http://localhost:3118/x/../callback",
            ),
            (
                "http://localhost/callback",
                "http://localhost:3118/x/%2e%2e/callback",
            ),
            (
                "http://localhost/callback",
                "http://localhost:3118/%2e/callback",
            ),
            (
                "http://localhost/callback",
                "http://localhost:3118\\callback",
            ),
            (
                "http://localhost/callback",
                "http://LOCALHOST:3118/callback",
            ),
            (
                "http://localhost/callback",
                "HTTP://localhost:3118/callback",
            ),
            ("http://127.0.0.1/callback", "http://127.1:3118/callback"),
            (
                "http://localhost/callback",
                "http://localhost:3118@evil.example/callback",
            ),
            (
                "http://example.com/callback",
                "http://example.com:1/callback",
            ),
        ] {
            assert!(!matches(registered, requested), "{requested}");
        }
    }
}
