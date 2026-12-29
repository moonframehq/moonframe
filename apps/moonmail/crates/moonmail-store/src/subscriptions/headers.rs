//! RFC 5322 / RFC 8058 unsubscribe header unfolding, parsing, and SSRF validation.

use {
    super::{
        ExtractedSubscription, KEY_LIMIT, MailtoUnsubscribe, NAME_LIMIT, SenderKind,
        UnsubscribeMethod,
    },
    std::net::{IpAddr, Ipv4Addr, Ipv6Addr},
};

const HEADER_LIMIT: usize = 256 * 1024;
const MAX_UNSUBSCRIBE_HEADER: usize = 4096;
const MAX_URL_LEN: usize = 8192;

/// Extract subscription & unsubscribe metadata from raw RFC 5322 headers only.
/// Captures messages carrying `List-Id` or a usable `List-Unsubscribe` header.
pub fn extract_subscription(
    raw: &[u8],
    fallback_sender: &str,
    fallback_address: &str,
) -> Option<ExtractedSubscription> {
    let list_id = crate::lists::extract(raw);
    let (raw_unsub, raw_post) = unfold_unsubscribe_headers(raw);
    let (one_click_url, one_click_host, web_url, mailto) =
        parse_unsubscribe_headers(raw_unsub.as_deref(), raw_post.as_deref());
    let method = match (&one_click_url, &web_url, &mailto) {
        (Some(_), _, _) => UnsubscribeMethod::OneClick,
        (_, Some(_), _) => UnsubscribeMethod::Web,
        (_, _, Some(_)) => UnsubscribeMethod::Mailto,
        _ => UnsubscribeMethod::None,
    };
    let (sender_kind, sender_key, display_name) = match list_id {
        Some(list) => (SenderKind::List, list.id, list.name),
        None => {
            (method != UnsubscribeMethod::None).then_some(())?;
            let addr = crate::archive::canonical_address(fallback_address.trim());
            let bad =
                addr.is_empty() || addr.len() > KEY_LIMIT || addr.chars().any(char::is_control);
            (!bad).then_some(())?;
            let clean = fallback_sender.trim();
            let name = if !clean.is_empty() && !clean.chars().any(char::is_control) {
                clean.chars().take(NAME_LIMIT).collect()
            } else {
                addr.clone()
            };
            (SenderKind::Sender, addr, name)
        },
    };
    Some(ExtractedSubscription {
        sender_key,
        sender_kind,
        display_name,
        method,
        one_click_url,
        one_click_host,
        web_url,
        mailto,
    })
}

fn unfold_unsubscribe_headers(raw: &[u8]) -> (Option<String>, Option<String>) {
    let (mut unsub, mut post, mut active) = (None::<Vec<u8>>, None::<Vec<u8>>, 0u8);
    for line in raw[..raw.len().min(HEADER_LIMIT)].split(|b| *b == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.is_empty() {
            break;
        }
        if matches!(line.first(), Some(b' ' | b'\t')) {
            let target = match active {
                1 => unsub.as_mut(),
                2 => post.as_mut(),
                _ => None,
            };
            if let Some(buf) = target.filter(|b| b.len() <= MAX_UNSUBSCRIBE_HEADER + 64) {
                buf.push(b' ');
                buf.extend_from_slice(line.trim_ascii());
            }
            continue;
        }
        active = 0;
        let Some(colon) = line.iter().position(|b| *b == b':') else {
            continue;
        };
        let (name, val) = (line[..colon].trim_ascii(), line[colon + 1..].trim_ascii());
        if unsub.is_none() && name.eq_ignore_ascii_case(b"list-unsubscribe") {
            (unsub, active) = (Some(val.to_vec()), 1);
        } else if post.is_none() && name.eq_ignore_ascii_case(b"list-unsubscribe-post") {
            (post, active) = (Some(val.to_vec()), 2);
        }
    }
    let to_str = |v: Vec<u8>| String::from_utf8_lossy(&v).into_owned();
    (unsub.map(to_str), post.map(to_str))
}

type ParsedHeaders = (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<MailtoUnsubscribe>,
);

fn parse_unsubscribe_headers(list_unsub: Option<&str>, post: Option<&str>) -> ParsedHeaders {
    let (mut oc_url, mut oc_host, mut web, mut mailto) = (None, None, None, None);
    let Some(header) = list_unsub.filter(|v| v.len() <= MAX_UNSUBSCRIBE_HEADER) else {
        return (oc_url, oc_host, web, mailto);
    };
    let oc_ok = post.is_some_and(|v| v.trim().eq_ignore_ascii_case("List-Unsubscribe=One-Click"));
    for entry in header.split('<').skip(1) {
        let Some((raw_entry, _)) = entry.split_once('>') else {
            continue;
        };
        let value: String = raw_entry.chars().filter(|c| !c.is_whitespace()).collect();
        if value
            .get(..7)
            .is_some_and(|s| s.eq_ignore_ascii_case("mailto:"))
        {
            mailto = mailto.or_else(|| parse_mailto(&value));
            continue;
        }
        let Some(url) = validate_external_url(&value) else {
            continue;
        };
        if oc_ok
            && oc_url.is_none()
            && let Some((target, host)) = validate_one_click_url(&url)
        {
            (oc_url, oc_host) = (Some(target), Some(host));
        }
        web = web.or(Some(url));
    }
    (oc_url, oc_host, web, mailto)
}

fn percent_decode(input: &str, plus_as_space: bool) -> Option<String> {
    let (bytes, mut out, mut i) = (input.as_bytes(), Vec::with_capacity(input.len()), 0);
    while i < bytes.len() {
        match bytes[i] {
            b'+' if plus_as_space => {
                out.push(b' ');
                i += 1;
            },
            b'%' if i + 2 < bytes.len() => {
                let hi = (bytes[i + 1] as char).to_digit(16)?;
                let lo = (bytes[i + 2] as char).to_digit(16)?;
                out.push(((hi << 4) | lo) as u8);
                i += 3;
            },
            b => {
                out.push(b);
                i += 1;
            },
        }
    }
    String::from_utf8(out).ok()
}

fn valid_bare_address(address: &str) -> bool {
    const EXTRA: &[u8] = b"!#$%&'*+-/=?^_`{|}~.";
    let Some((local, domain)) = address.split_once('@') else {
        return false;
    };
    !address.is_empty()
        && address.len() <= 254
        && address.is_ascii()
        && !address.bytes().any(|b| b <= 0x20 || b == 0x7f)
        && !local.is_empty()
        && !domain.is_empty()
        && !domain.contains('@')
        && !local.starts_with('.')
        && !local.ends_with('.')
        && !local.contains("..")
        && local
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || EXTRA.contains(&b))
        && domain.split('.').all(|l| {
            !l.is_empty()
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

fn parse_mailto(value: &str) -> Option<MailtoUnsubscribe> {
    (value.len() <= MAX_URL_LEN && !value.chars().any(char::is_control)).then_some(())?;
    let rest = value.get(7..)?;
    let no_frag = rest.split_once('#').map_or(rest, |(h, _)| h);
    let (raw_path, raw_query) = no_frag
        .split_once('?')
        .map_or((no_frag, None), |(p, q)| (p, Some(q)));
    let to = percent_decode(raw_path, false)?
        .split(',')
        .next()?
        .trim()
        .to_owned();
    valid_bare_address(&to).then_some(())?;
    let mut out = MailtoUnsubscribe {
        to,
        subject: "unsubscribe".into(),
        body: String::new(),
    };
    for pair in raw_query
        .unwrap_or_default()
        .split('&')
        .filter(|p| !p.is_empty())
    {
        let (rk, rv) = pair.split_once('=').unwrap_or((pair, ""));
        let (Some(k), Some(v)) = (percent_decode(rk, true), percent_decode(rv, true)) else {
            continue;
        };
        let clean: String = v
            .chars()
            .filter(|c| *c == '\n' || !c.is_control())
            .take(2000)
            .collect();
        match k.to_ascii_lowercase().as_str() {
            "subject" => out.subject = clean.replace('\n', " "),
            "body" => out.body = clean,
            _ => {},
        }
    }
    Some(out)
}

/// Mirror `remote_images::public_ip` across private, loopback, link-local,
/// CGNAT, multicast, and documentation ranges.
fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !(a == 0
                || a == 10
                || a == 127
                || a >= 224
                || (a == 100 && (64..128).contains(&b))
                || (a == 169 && b == 254)
                || (a == 172 && (16..32).contains(&b))
                || (a == 192
                    && (b == 168 || (b == 0 && matches!(c, 0 | 2)) || (b == 88 && c == 99)))
                || (a == 198 && (matches!(b, 18 | 19) || (b == 51 && c == 100)))
                || (a == 203 && b == 0 && c == 113))
        },
        IpAddr::V6(ip) => {
            let [a, b, ..] = ip.segments();
            (0x2000..0x4000).contains(&a)
                && a != 0x2002
                && !(a == 0x2001 && (b < 0x200 || b == 0xdb8))
                && !(a == 0x3fff && b < 0x1000)
        },
    }
}

fn parse_numeric_ipv4(host: &str) -> Option<Result<Ipv4Addr, ()>> {
    let trimmed = host.strip_suffix('.').unwrap_or(host);
    let parse_part = |p: &str| -> Option<u64> {
        if let Some(hex) = p.strip_prefix("0x").or_else(|| p.strip_prefix("0X")) {
            return (!hex.is_empty()).then(|| u64::from_str_radix(hex, 16).ok())?;
        }
        if p.len() > 1 && p.starts_with('0') {
            u64::from_str_radix(&p[1..], 8).ok()
        } else {
            p.parse::<u64>().ok()
        }
    };
    let parts: Vec<&str> = (!trimmed.is_empty()).then(|| trimmed.split('.').collect())?;
    parse_part(parts.last()?)?;
    if parts.len() > 4 {
        return Some(Err(()));
    }
    let Some(mut nums) = parts
        .into_iter()
        .map(parse_part)
        .collect::<Option<Vec<_>>>()
    else {
        return Some(Err(()));
    };
    let last = nums.pop()?;
    if last >= (1u64 << (8 * (4 - nums.len()))) || nums.iter().any(|&n| n > 255) {
        return Some(Err(()));
    }
    let addr = nums
        .into_iter()
        .enumerate()
        .fold(last, |a, (i, n)| a + (n << (8 * (3 - i))));
    Some(Ok(Ipv4Addr::from(addr as u32)))
}

fn parse_http_url(value: &str) -> Option<(&'static str, String, Option<u16>, &str)> {
    (value.len() <= MAX_URL_LEN && !value.chars().any(char::is_control)).then_some(())?;
    let (scheme, after) = match value {
        s if s
            .get(..8)
            .is_some_and(|p| p.eq_ignore_ascii_case("https://")) =>
        {
            ("https", &s[8..])
        },
        s if s
            .get(..7)
            .is_some_and(|p| p.eq_ignore_ascii_case("http://")) =>
        {
            ("http", &s[7..])
        },
        _ => return None,
    };
    let split = after.find(['/', '?', '#']).unwrap_or(after.len());
    let (auth, rest) = (&after[..split], &after[split..]);
    (!auth.is_empty() && !auth.contains('@') && !auth.contains('\\')).then_some(())?;
    let (host, port) = if auth.starts_with('[') {
        let close = auth.find(']')?;
        let tail = &auth[close + 1..];
        let port = match tail {
            "" => None,
            t => Some(t.strip_prefix(':')?.parse::<u16>().ok()?),
        };
        (
            format!("[{}]", auth[1..close].parse::<Ipv6Addr>().ok()?),
            port,
        )
    } else {
        let (h, p) = match auth.rsplit_once(':') {
            Some((h, p)) => (h, Some(p.parse::<u16>().ok()?)),
            None => (auth, None),
        };
        let ok = !h.is_empty()
            && !h.contains(':')
            && h.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.');
        ok.then(|| (h.to_ascii_lowercase(), p))?
    };
    Some((scheme, host, port, rest))
}

fn validate_external_url(value: &str) -> Option<String> {
    let (scheme, host, port, rest) = parse_http_url(value)?;
    let def = if scheme == "https" { 443 } else { 80 };
    let port_str = port
        .filter(|p| *p != def)
        .map_or(String::new(), |p| format!(":{p}"));
    let slash = if rest.is_empty() || rest.starts_with(['?', '#']) {
        "/"
    } else {
        ""
    };
    Some(format!("{scheme}://{host}{port_str}{slash}{rest}"))
}

fn validate_one_click_url(value: &str) -> Option<(String, String)> {
    let (scheme, raw_host, port, raw_rest) = parse_http_url(value)?;
    (scheme == "https" && port.is_none_or(|p| p == 443)).then_some(())?;
    let host = if raw_host.starts_with('[') && raw_host.ends_with(']') {
        let ip: Ipv6Addr = raw_host[1..raw_host.len() - 1].parse().ok()?;
        public_ip(IpAddr::V6(ip)).then(|| format!("[{ip}]"))?
    } else if let Some(parsed_v4) = parse_numeric_ipv4(&raw_host) {
        let ip = parsed_v4.ok()?;
        public_ip(IpAddr::V4(ip)).then(|| ip.to_string())?
    } else {
        let d = raw_host.trim_end_matches('.');
        let ok = d.contains('.')
            && !d.ends_with(".localhost")
            && !d.ends_with(".local")
            && d.split('.')
                .all(|l| !l.is_empty() && !l.starts_with('-') && !l.ends_with('-'));
        ok.then_some(raw_host)?
    };
    let rest = raw_rest.split_once('#').map_or(raw_rest, |(h, _)| h);
    let slash = if rest.is_empty() || rest.starts_with('?') {
        "/"
    } else {
        ""
    };
    Some((format!("https://{host}{slash}{rest}"), host))
}
