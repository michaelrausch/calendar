//! Which servers the CalDAV client may talk to.
//!
//! When people can type in any CalDAV URL, the server is being told where to
//! connect, so a hostile user could point it at things only the server can
//! reach: cloud metadata (`169.254.169.254`), databases, admin pages on
//! localhost or the private network. [`HostPolicy::PublicOnly`] stops that:
//!
//! - only `http(s)` URLs, without credentials in them;
//! - IP-literal hosts must be public addresses;
//! - names are resolved by [`PublicResolver`], which drops every non-public
//!   address, and the connection uses the addresses it checked, so a name can't
//!   be re-pointed between the check and the connection (DNS rebinding);
//! - every redirect is checked the same way.
//!
//! The owner's own server (often on the private network) uses
//! [`HostPolicy::Any`].

use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::Arc,
};

use reqwest::{
    dns::{Addrs, Name, Resolve, Resolving},
    redirect,
};
use url::{Host, Url};

use super::Error;

/// Where a CalDAV client is allowed to connect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostPolicy {
    /// Anywhere; for servers the instance owner configured themselves.
    Any,
    /// Only public internet hosts.
    PublicOnly,
}

const MAX_REDIRECTS: usize = 5;

/// Whether `url` may be requested under `policy`. Names are not resolved here
/// (the client's resolver does that); this covers the scheme, credentials and
/// IP literals.
pub fn check_url(url: &Url, policy: HostPolicy) -> Result<(), Error> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err(refused("only http and https calendar servers are supported"));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(refused("put the username and password in their own fields, not in the URL"));
    }
    if policy == HostPolicy::Any {
        return Ok(());
    }
    match url.host() {
        None => Err(refused("the URL has no host")),
        Some(Host::Ipv4(ip)) => public(IpAddr::V4(ip)),
        Some(Host::Ipv6(ip)) => public(IpAddr::V6(ip)),
        Some(Host::Domain(name)) => {
            let name = name.trim_end_matches('.').to_ascii_lowercase();
            let local = name == "localhost"
                || name.ends_with(".localhost")
                || name.ends_with(".local")
                || name.ends_with(".internal")
                || name.ends_with(".lan")
                || !name.contains('.');
            if local {
                Err(refused("that address is on a private network"))
            } else {
                Ok(())
            }
        }
    }
}

fn public(ip: IpAddr) -> Result<(), Error> {
    if is_public_ip(ip) {
        Ok(())
    } else {
        Err(refused("that address is on a private network"))
    }
}

fn refused(why: &str) -> Error {
    Error::Refused(why.to_owned())
}

/// A globally routable address: not loopback, private, link-local, shared
/// (CGNAT), documentation, multicast, unspecified, or an IPv4 address in IPv6
/// clothing that is any of those.
pub fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => public_v4(ip),
        IpAddr::V6(ip) => {
            if let Some(v4) = ip.to_ipv4_mapped() {
                return public_v4(v4);
            }
            let s = ip.segments();
            !(ip.is_unspecified()
                || ip.is_loopback()
                || ip.is_multicast()
                || s[0] & 0xfe00 == 0xfc00 // unique local, fc00::/7
                || s[0] & 0xffc0 == 0xfe80 // link-local, fe80::/10
                || s[0] == 0x2001 && s[1] == 0x0db8 // documentation
                || s[0] == 0x0064 && s[1] == 0xff9b // NAT64 well-known prefix
                || matches!(ip, Ipv6Addr::LOCALHOST))
        }
    }
}

fn public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_multicast()
        || a == 0 // "this network"
        || a == 100 && (64..128).contains(&b) // shared address space, 100.64.0.0/10
        || a == 192 && b == 0 && c == 0 // IETF protocol assignments
        || a == 192 && b == 0 && c == 2 // documentation
        || a == 198 && (b == 18 || b == 19) // benchmarking
        || a == 198 && b == 51 && c == 100 // documentation
        || a == 203 && b == 0 && c == 113 // documentation
        || a >= 240) // reserved
}

/// A DNS resolver that only ever returns public addresses.
pub struct PublicResolver;

impl Resolve for PublicResolver {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let host = name.as_str().to_owned();
            let all: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 0)).await?.collect();
            let allowed: Vec<SocketAddr> = all.iter().copied().filter(|a| is_public_ip(a.ip())).collect();
            if allowed.is_empty() {
                let why = if all.is_empty() { "doesn't resolve" } else { "is on a private network" };
                return Err(format!("{host} {why}").into());
            }
            Ok(Box::new(allowed.into_iter()) as Addrs)
        })
    }
}

/// A `reqwest` client builder that enforces `policy` on connections and
/// redirects. With `follow_redirects` off, redirects are returned as they are.
pub fn client_builder(policy: HostPolicy, follow_redirects: bool) -> reqwest::ClientBuilder {
    let redirects = if follow_redirects {
        redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() >= MAX_REDIRECTS {
                attempt.error("too many redirects")
            } else if let Err(e) = check_url(attempt.url(), policy) {
                attempt.error(e.to_string())
            } else {
                attempt.follow()
            }
        })
    } else {
        redirect::Policy::none()
    };
    let builder = reqwest::Client::builder().redirect(redirects);
    match policy {
        HostPolicy::Any => builder,
        HostPolicy::PublicOnly => builder.dns_resolver(Arc::new(PublicResolver)),
    }
}

/// Whether two URLs belong to the same site: the same origin, or hosts under
/// the same registrable domain on the same scheme. Servers such as iCloud send
/// you from `caldav.icloud.com` to `p01-caldav.icloud.com`, and that is fine;
/// a server sending you to an unrelated host is not (we'd be handing it the
/// credentials).
pub fn same_site(a: &Url, b: &Url) -> bool {
    if a.origin() == b.origin() {
        return true;
    }
    if a.scheme() != b.scheme() {
        return false;
    }
    match (a.host(), b.host()) {
        (Some(Host::Domain(x)), Some(Host::Domain(y))) => {
            registrable(&x.to_ascii_lowercase()).is_some_and(|r| Some(r) == registrable(&y.to_ascii_lowercase()))
        }
        _ => false,
    }
}

/// The domain a name is registered under, guessed without a public-suffix list:
/// the last two labels, or three under the common `co.uk`-style second levels.
fn registrable(host: &str) -> Option<String> {
    let labels: Vec<&str> = host.trim_end_matches('.').split('.').collect();
    let n = labels.len();
    if n < 2 {
        return None;
    }
    let two_part_suffix = labels[n - 1].len() == 2
        && matches!(labels[n - 2], "co" | "com" | "org" | "net" | "gov" | "edu" | "ac" | "or" | "ne");
    let keep = if two_part_suffix { 3 } else { 2 };
    (n >= keep).then(|| labels[n - keep..].join("."))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn private_and_special_addresses_are_not_public() {
        for s in [
            "127.0.0.1", "10.1.2.3", "172.16.0.1", "172.31.255.255", "192.168.1.1", "169.254.169.254",
            "100.64.0.1", "100.127.255.255", "0.0.0.0", "0.1.2.3", "224.0.0.1", "255.255.255.255",
            "240.0.0.1", "192.0.2.5", "198.51.100.7", "203.0.113.9", "198.18.0.1",
            "::1", "::", "fe80::1", "fc00::1", "fd12:3456::1", "ff02::1", "2001:db8::1",
            "::ffff:127.0.0.1", "::ffff:10.0.0.1", "::ffff:169.254.169.254", "64:ff9b::7f00:1",
        ] {
            assert!(!is_public_ip(ip(s)), "{s} should not be public");
        }
    }

    #[test]
    fn ordinary_addresses_are_public() {
        for s in ["8.8.8.8", "1.1.1.1", "17.253.144.10", "100.128.0.1", "172.32.0.1", "2606:4700::1111", "::ffff:8.8.8.8"] {
            assert!(is_public_ip(ip(s)), "{s} should be public");
        }
    }

    #[test]
    fn urls_are_checked_by_policy() {
        let check = |u: &str, p| check_url(&Url::parse(u).unwrap(), p);
        use HostPolicy::*;

        assert!(check("https://caldav.example.com/dav/", PublicOnly).is_ok());
        assert!(check("http://93.184.216.34/", PublicOnly).is_ok());

        for bad in [
            "http://127.0.0.1:5232/",
            "http://[::1]/",
            "http://169.254.169.254/latest/meta-data/",
            "http://10.0.0.5/",
            "http://localhost/",
            "http://LOCALHOST./",
            "http://radicale/", // a bare Docker/LAN name
            "http://nas.local/",
            "http://db.internal/",
            "http://2130706433/", // 127.0.0.1 as one number
            "http://0x7f.1/",
            "ftp://example.com/",
            "file:///etc/passwd",
            "https://user:pw@example.com/",
        ] {
            assert!(check(bad, PublicOnly).is_err(), "{bad} should be refused");
        }

        // The owner's own server may be anywhere, but still only http(s), no credentials in the URL.
        assert!(check("http://127.0.0.1:5232/", Any).is_ok());
        assert!(check("http://radicale:5232/", Any).is_ok());
        assert!(check("ftp://example.com/", Any).is_err());
        assert!(check("https://user:pw@example.com/", Any).is_err());
    }

    #[test]
    fn same_site_follows_the_registrable_domain() {
        let site = |a: &str, b: &str| same_site(&Url::parse(a).unwrap(), &Url::parse(b).unwrap());
        assert!(site("https://caldav.icloud.com/", "https://p01-caldav.icloud.com/123/"));
        assert!(site("https://dav.example.com/", "https://dav.example.com/other"));
        assert!(site("https://a.example.co.uk/", "https://b.example.co.uk/"));
        assert!(!site("https://example.com/", "https://evil.com/"));
        assert!(!site("https://example.co.uk/", "https://evil.co.uk/"), "co.uk is not one site");
        assert!(!site("https://caldav.example.com/", "http://p01.example.com/"), "no downgrade to http");
        assert!(!site("https://example.com/", "https://169.254.169.254/"));
    }

    #[tokio::test]
    async fn the_resolver_refuses_names_that_point_at_private_addresses() {
        // `localhost` passes a name check but resolves to loopback; the client must
        // refuse it at connect time, as it would a hostile name pointing inward.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://localhost:{}/", listener.local_addr().unwrap().port());

        let guarded = client_builder(HostPolicy::PublicOnly, true).build().unwrap();
        let err = guarded.get(&url).send().await.unwrap_err();
        assert!(err.is_connect(), "{err:?}");
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(200), listener.accept()).await.is_err(),
            "nothing may have connected"
        );

        let open = client_builder(HostPolicy::Any, true).build().unwrap();
        let (_, accepted) = tokio::join!(
            async {
                // It connects, then waits for a reply that never comes.
                let _ = tokio::time::timeout(std::time::Duration::from_secs(2), open.get(&url).send()).await;
            },
            tokio::time::timeout(std::time::Duration::from_secs(2), listener.accept()),
        );
        assert!(accepted.is_ok(), "the unrestricted client connects");
    }
}
