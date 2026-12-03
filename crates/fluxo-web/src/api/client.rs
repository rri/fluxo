//! OAuth apps, known by their address (API5). An app's `client_id` is its https:// address (or,
//! while it's being built, an address on this computer); there's no registration. What people are
//! shown is the address's origin, so the consent page always says where the token will go.
//!
//! An app may only send people back to its own origin. fluxo never fetches anything from an app's
//! address (no metadata documents), so an app's address can't make the server reach any network.

use url::Url;

/// A valid `client_id`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientId {
    /// The normalized address, which is the stored ID.
    pub id: String,
    /// scheme://host[:port]
    pub origin: String,
    /// An app running on this computer (http://localhost or a loopback address).
    pub local: bool,
}

fn is_loopback_host(host: &str) -> bool {
    host == "localhost" || host == "127.0.0.1" || host == "[::1]"
}

/// Backslashes, control characters or spaces: URL parsers disagree about these
/// (`https://app.example\@evil.example` is the app to some and evil to others), so an address
/// containing them is refused outright.
fn ambiguous(s: &str) -> bool {
    s.chars().any(|c| c == '\\' || c.is_control() || c.is_whitespace())
}

fn origin_of(u: &Url) -> String {
    u.origin().ascii_serialization()
}

/// Checks a `client_id`: an https:// address on a domain name (not an IP address), or http:// on
/// this computer; no user name, password or fragment; at most 300 characters.
pub fn parse_client_id(s: &str) -> Result<ClientId, &'static str> {
    if s.is_empty() || s.len() > 300 {
        return Err("The app's address (client_id) is missing or too long.");
    }
    if ambiguous(s) {
        return Err("The app's address (client_id) can’t contain backslashes or spaces.");
    }
    let u = Url::parse(s).map_err(|_| "The app's address (client_id) isn’t a valid URL.")?;
    if !u.username().is_empty() || u.password().is_some() || u.fragment().is_some() {
        return Err("The app's address (client_id) can’t contain a user name or a #fragment.");
    }
    let host = u.host_str().unwrap_or_default();
    let local = match u.scheme() {
        "https" => match u.host() {
            Some(url::Host::Domain(d)) if !d.ends_with(".localhost") => d == "localhost",
            _ if is_loopback_host(host) => true,
            _ => return Err("The app's address (client_id) must use a domain name, not an IP address."),
        },
        "http" if is_loopback_host(host) => true,
        _ => return Err("The app's address (client_id) must start with https://."),
    };
    Ok(ClientId { id: u.to_string(), origin: origin_of(&u), local })
}

/// Whether `redirect` is an address the app may be sent back to: on the app's own origin (https,
/// or http for an app on this computer), with no fragment or user name.
pub fn redirect_allowed(client: &ClientId, redirect: &str) -> bool {
    if ambiguous(redirect) || redirect.len() > 1000 {
        return false;
    }
    let Ok(r) = Url::parse(redirect) else { return false };
    if r.fragment().is_some() || !r.username().is_empty() || r.password().is_some() {
        return false;
    }
    matches!(r.scheme(), "https" | "http") && origin_of(&r) == client.origin && (r.scheme() == "https" || client.local)
}

/// The host (and port) people are shown: `stats.example.com`.
pub fn host_of(origin: &str) -> String {
    Url::parse(origin)
        .ok()
        .and_then(|u| u.host_str().map(|h| u.port().map_or(h.to_string(), |p| format!("{h}:{p}"))))
        .unwrap_or_else(|| origin.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_ids() {
        let c = parse_client_id("https://stats.example.com").unwrap();
        assert_eq!(c.id, "https://stats.example.com/");
        assert_eq!(c.origin, "https://stats.example.com");
        assert!(!c.local);
        let c = parse_client_id("http://localhost:5173/app").unwrap();
        assert!(c.local);
        assert_eq!(c.origin, "http://localhost:5173");
        for bad in [
            "",
            "stats.example.com",
            "http://stats.example.com/",
            "https://1.2.3.4/",
            "https://[2001:db8::1]/",
            "https://u:p@example.com/",
            "https://example.com/#x",
            "ftp://example.com/",
            "javascript:alert(1)",
            "http://evil.localhost/",
            "https://stats.example.com\\@evil.example/",
        ] {
            assert!(parse_client_id(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn redirects_stay_on_the_apps_origin() {
        let c = parse_client_id("https://stats.example.com/").unwrap();
        assert!(redirect_allowed(&c, "https://stats.example.com/cb"));
        assert!(redirect_allowed(&c, "https://stats.example.com/cb?x=1"));
        for bad in [
            "https://stats.example.com/cb#f",
            "http://stats.example.com/cb",
            "https://evil.example/cb",
            "https://stats.example.com.evil.example/cb",
            "https://stats.example.com:444/cb",
            "http://127.0.0.1:9000/cb",
            "com.example.stats:/cb",
            "https://stats.example.com\\@evil.example/",
            "https://stats.example.com/c b",
            "https://stats.example.com/cb\n",
        ] {
            assert!(!redirect_allowed(&c, bad), "{bad:?}");
        }
        let local = parse_client_id("http://localhost:5173/").unwrap();
        assert!(redirect_allowed(&local, "http://localhost:5173/cb"));
        assert!(!redirect_allowed(&local, "http://localhost:5174/cb"));
        assert!(!redirect_allowed(&local, "http://127.0.0.1:5173/cb"));
    }

    #[test]
    fn look_alike_unicode_hosts_show_as_punycode() {
        let c = parse_client_id("https://\u{0435}xample.com/").unwrap();
        assert!(c.origin.starts_with("https://xn--"), "{}", c.origin);
        assert_eq!(host_of("http://localhost:5173"), "localhost:5173");
    }

    #[test]
    fn nested_blob_urls_are_refused_without_crashing() {
        let deep = format!("{}https://stats.example.com/", "blob:".repeat(20_000));
        assert!(parse_client_id(&deep).is_err());
        let c = parse_client_id("https://stats.example.com/").unwrap();
        assert!(!redirect_allowed(&c, &deep));
    }
}
