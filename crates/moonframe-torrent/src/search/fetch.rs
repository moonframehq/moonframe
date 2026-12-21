//! Requests to indexers, each on a thread of its own, never on the
//! provider's. An indexer outside this computer and its network is asked
//! only while the default route is the VPN guard's, so it never sees the
//! home address.

use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    sync::mpsc,
    thread,
    time::Duration,
};

/// The most an answer may weigh.
const LIMIT: u64 = 16 * 1024 * 1024;
/// Redirects followed by hand (a download may end at a magnet).
const REDIRECTS: usize = 4;

/// How the guard lets Riptide's own requests out: `None` with it off, else
/// the names of the VPN interface the default route must be (none through
/// a SOCKS5 proxy, which Riptide's requests cannot use).
pub(crate) type Exit = Option<Vec<String>>;

/// What an address answered.
#[derive(Debug)]
pub(crate) enum Answer {
    Body(Vec<u8>),
    /// A download that redirected to a magnet link.
    Magnet(String),
}

/// Ask `url` on a thread; the answer comes on the receiver, as text safe
/// to show when it fails (it never holds the address, which may hold a
/// key). Only with `local` may it, or a redirect, reach this computer or
/// its network: an indexer elsewhere must not steer Riptide there.
pub(crate) fn spawn(
    url: String,
    exit: Exit,
    local: bool,
) -> mpsc::Receiver<Result<Answer, String>> {
    let (tx, rx) = mpsc::channel();
    let started = thread::Builder::new().name("riptide-search".into()).spawn({
        let tx = tx.clone();
        move || {
            let _ = tx.send(get(&url, &exit, local));
        }
    });
    if started.is_err() {
        let _ = tx.send(Err("could not start the request".to_owned()));
    }
    rx
}

/// Why a request was refused: a remote indexer's link led here.
const LED_HERE: &str = "an indexer elsewhere pointed to this computer or its network";

fn get(url: &str, exit: &Exit, local: bool) -> Result<Answer, String> {
    let config = ureq::Agent::config_builder()
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(20)))
        // Never a proxy from the environment: the resolver would check the
        // proxy's address, not the indexer's, and the route would be its.
        .proxy(None)
        .build();
    // The addresses checked are the ones connected to: a name cannot
    // resolve to one address for the check and another for the request.
    let agent = ureq::Agent::with_parts(
        config,
        ureq::unversioned::transport::DefaultConnector::default(),
        Guarded { local },
    );
    let mut url = url.to_owned();
    for _ in 0..=REDIRECTS {
        if !local && host_nearby(&url) {
            return Err(LED_HERE.to_owned());
        }
        allowed(&url, exit)?;
        let mut response = agent.get(&url).call().map_err(|e| match e {
            ureq::Error::Io(io) if io.to_string() == LED_HERE => LED_HERE.to_owned(),
            e => crate::format::mask_addresses(&e.to_string()),
        })?;
        let status = response.status();
        if status.is_redirection() {
            let next = response
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| format!("HTTP {} without a destination", status.as_u16()))?;
            if next.to_ascii_lowercase().starts_with("magnet:") {
                return Ok(Answer::Magnet(next.to_owned()));
            }
            url = absolute(&url, next);
            continue;
        }
        if !status.is_success() {
            return Err(format!("HTTP {}", status.as_u16()));
        }
        return response
            .body_mut()
            .with_config()
            .limit(LIMIT)
            .read_to_vec()
            .map(Answer::Body)
            .map_err(|e| crate::format::mask_addresses(&e.to_string()));
    }
    Err("too many redirects".to_owned())
}

/// `next` from a Location header, made absolute against `from`.
fn absolute(from: &str, next: &str) -> String {
    if next.contains("://") {
        return next.to_owned();
    }
    let Some((scheme, rest)) = from.split_once("://") else {
        return next.to_owned();
    };
    let authority = rest.split(['/', '?']).next().unwrap_or(rest);
    if next.starts_with('/') {
        format!("{scheme}://{authority}{next}")
    } else {
        let folder = from.rsplit_once('/').map_or(from, |(folder, _)| folder);
        format!("{folder}/{next}")
    }
}

/// Whether `url` may be asked now; why not otherwise.
pub(crate) fn allowed(url: &str, exit: &Exit) -> Result<(), String> {
    let uri = url
        .parse::<ureq::http::Uri>()
        .map_err(|_| "not an address".to_owned())?;
    if !matches!(uri.scheme_str(), Some("http" | "https")) {
        return Err("only http and https addresses can be searched".to_owned());
    }
    let host = uri.host().unwrap_or("");
    if nearby(host) {
        return Ok(());
    }
    let Some(names) = exit else {
        return Ok(());
    };
    if names.is_empty() {
        return Err(
            "the VPN guard goes through a proxy: only an indexer on this computer or its network can be asked"
                .to_owned(),
        );
    }
    match crate::vpn::default_route() {
        Some(route) if names.contains(&route) => Ok(()),
        _ => Err("waiting for the VPN: the default route does not go through it".to_owned()),
    }
}

/// Whether `url`'s host is [`nearby`].
pub(crate) fn host_nearby(url: &str) -> bool {
    url.parse::<ureq::http::Uri>()
        .ok()
        .and_then(|uri| uri.host().map(nearby))
        .unwrap_or(false)
}

/// A host on this computer or its own network, asked without the VPN:
/// what it sees is no public address. Only `localhost` and literal
/// addresses count: a name such as `nas.local` could resolve anywhere.
pub(crate) fn nearby(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    host.parse::<IpAddr>().is_ok_and(nearby_ip)
}

/// An address on this computer or a network of its own: loopback, private,
/// link-local, carrier-grade NAT, unspecified or broadcast, and IPv6's
/// local ranges and IPv4 addresses inside IPv6.
pub(crate) fn nearby_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => private_v4(ip),
        IpAddr::V6(ip) => ip
            .to_ipv4_mapped()
            .map_or_else(|| private_v6(ip), private_v4),
    }
}

fn private_v4(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || a == 0
        || (a == 100 && (64..128).contains(&b))
}

/// Anything but global unicast (2000::/3) is near; so is an IPv4 address
/// carried inside one (NAT64, 6to4, Teredo, the old `::a.b.c.d`) that is.
fn private_v6(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    let bits = ip.to_bits();
    let low = |shift: u32| Ipv4Addr::from_bits((bits >> shift) as u32);
    let compatible = s[..6].iter().all(|x| *x == 0);
    let nat64 = s[0] == 0x64 && s[1] == 0xff9b && (s[2..6] == [0; 4] || s[2] == 1);
    let carried = if compatible || nat64 {
        Some(low(0))
    } else if s[0] == 0x2002 {
        Some(low(80))
    } else if s[0] == 0x2001 && s[1] == 0 {
        // Teredo: the client's address, inverted.
        Some(Ipv4Addr::from_bits(!(bits as u32)))
    } else {
        None
    };
    (s[0] & 0xe000) != 0x2000 && carried.is_none()
        || ip.is_loopback()
        || ip.is_unspecified()
        || carried.is_some_and(private_v4)
}

/// The system's resolver, keeping only the addresses this request may
/// reach: without `local`, none on this computer or its network.
#[derive(Debug)]
struct Guarded {
    local: bool,
}

impl ureq::unversioned::resolver::Resolver for Guarded {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &ureq::config::Config,
        timeout: ureq::unversioned::transport::NextTimeout,
    ) -> Result<ureq::unversioned::resolver::ResolvedSocketAddrs, ureq::Error> {
        use ureq::unversioned::resolver::DefaultResolver;
        let found = DefaultResolver::default().resolve(uri, config, timeout)?;
        if self.local {
            return Ok(found);
        }
        let mut kept = self.empty();
        for address in found.iter().filter(|a| !nearby_ip(a.ip())) {
            kept.push(*address);
        }
        if kept.is_empty() {
            return Err(ureq::Error::Io(std::io::Error::other(LED_HERE)));
        }
        Ok(kept)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn nearby_hosts_are_this_computer_and_its_network() {
        for host in ["localhost", "127.0.0.1", "192.168.1.4", "10.0.0.2", "[::1]"] {
            assert!(nearby(host), "{host}");
        }
        for host in ["8.8.8.8", "prowlarr.example.com", "nas.local"] {
            assert!(!nearby(host), "{host}");
        }
    }

    #[test]
    fn a_remote_indexer_waits_for_the_guard() {
        assert!(allowed("http://localhost:9696/api", &Some(Vec::new())).is_ok());
        assert!(allowed("https://indexer.example.com/api", &None).is_ok());
        assert!(allowed("https://indexer.example.com/api", &Some(Vec::new())).is_err());
        assert!(
            allowed(
                "https://indexer.example.com/api",
                &Some(vec!["no-such-interface0".to_owned()])
            )
            .is_err()
        );
        assert!(allowed("ftp://localhost/api", &None).is_err());
    }

    #[test]
    fn only_a_local_indexer_may_lead_to_this_computer() {
        let refused = get("http://127.0.0.1:9/torrent", &None, false).unwrap_err();
        assert!(refused.contains("pointed to this computer"), "{refused}");
        // A name that is not literal is checked where it resolves.
        let refused = get("http://localhost.:9/torrent", &None, false).unwrap_err();
        assert_eq!(refused, LED_HERE);
        for ip in [
            "0.0.0.0",
            "::",
            "::ffff:127.0.0.1",
            "::ffff:10.1.2.3",
            "::127.0.0.1",
            "100.100.1.1",
            "fd00::1",
        ] {
            assert!(nearby_ip(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "64:ff9b::7f00:1",
            "2002:c0a8:101::1",
            "fec0::1",
            "ff02::1",
            "2001:0:0:0:0:0:f5ff:fffe",
        ] {
            assert!(nearby_ip(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "8.8.8.8",
            "2001:4860::8888",
            "::ffff:8.8.8.8",
            "64:ff9b::808:808",
            "2002:808:808::1",
        ] {
            assert!(!nearby_ip(ip.parse().unwrap()), "{ip}");
        }
        assert!(host_nearby("http://192.168.1.2:9696/api"));
        assert!(!host_nearby("https://indexer.example.com/api"));
    }

    #[test]
    fn redirects_resolve_against_where_they_came_from() {
        assert_eq!(absolute("http://h:1/a/b?x", "/c"), "http://h:1/c");
        assert_eq!(absolute("http://h/a/b", "c"), "http://h/a/c");
        assert_eq!(absolute("http://h/a", "https://o/x"), "https://o/x");
    }
}
