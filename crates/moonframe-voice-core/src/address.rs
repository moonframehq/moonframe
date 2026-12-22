//! Where a service of the user's own may be: HTTPS anywhere, and plain
//! HTTP only as near as the app allows. The key goes with every request, so
//! it never crosses the public internet in clear text.

use std::net::IpAddr;

/// How near a plain-HTTP service must be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalHttp {
    /// HTTPS only.
    Never,
    /// This machine: `localhost`, `127.0.0.0/8`, `::1`.
    Loopback,
    /// This machine or its own network: also private IPv4, IPv6 unique-local
    /// addresses, and `.local` / `.localhost` names.
    Network,
}

/// The base of an API at `address`, or `None` when it is not one a key may
/// go to: no credentials in it (they belong in a header, where logs never
/// carry them), a host, and HTTPS unless `local` allows plain HTTP to it.
pub fn service_base(address: &str, local: LocalHttp) -> Option<url::Url> {
    let mut url = url::Url::parse(address.trim()).ok()?;
    if !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    let host = url.host_str().filter(|host| !host.is_empty())?.to_owned();
    url.set_fragment(None);
    url.set_query(None);
    let allowed = match url.scheme() {
        "https" => true,
        "http" => match local {
            LocalHttp::Never => false,
            LocalHttp::Loopback => loopback_host(&host),
            LocalHttp::Network => local_host(&host),
        },
        _ => false,
    };
    allowed.then_some(url)
}

/// `host` without the brackets of an IPv6 address or a trailing dot.
fn bare(host: &str) -> &str {
    host.strip_prefix('[')
        .unwrap_or(host)
        .trim_end_matches(']')
        .trim_end_matches('.')
}

/// Whether `host` names this machine.
pub fn loopback_host(host: &str) -> bool {
    let host = bare(host);
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<IpAddr>()
            .is_ok_and(|address| address.is_loopback())
}

/// Whether `host` names this machine or one on its own network: loopback, a
/// private IPv4 range, or an IPv6 unique-local address. Link-local is left
/// out of both families: `169.254.169.254` is a cloud's metadata service,
/// not a speech server.
pub fn local_host(host: &str) -> bool {
    let host = bare(host);
    let lower = host.to_ascii_lowercase();
    if lower == "localhost" || lower.ends_with(".localhost") || lower.ends_with(".local") {
        return true;
    }
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(address)) => address.is_loopback() || address.is_private(),
        Ok(IpAddr::V6(address)) => {
            address.is_loopback() || address.segments()[0] & 0xfe00 == 0xfc00
        },
        Err(_) => false,
    }
}

/// `base` with `path` after its own path, as `{base}/{path}`.
pub(crate) fn join(base: &url::Url, path: &str) -> url::Url {
    let mut url = base.clone();
    let joined = format!(
        "{}/{}",
        url.path().trim_end_matches('/'),
        path.trim_start_matches('/')
    );
    url.set_path(&joined);
    url
}
