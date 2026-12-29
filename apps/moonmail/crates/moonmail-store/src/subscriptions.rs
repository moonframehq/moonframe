//! Bulk Unsubscriber: unsubscribe metadata indexing, read-rate scoring, and dispositions.
//!
//! Headers (`List-Id`, `List-Unsubscribe`, `List-Unsubscribe-Post`) are read once
//! at ingest or during bounded resumable backfill over immutable blobs. Aggregation
//! and read-rate scoring run purely on SQLite metadata and never touch bodies.

use {
    crate::{Archive, Error, KeywordRule, Result},
    moonmail_core::{MailPredicate, MailboxRole, MessageId},
    rusqlite::{Transaction, params},
    serde::{Deserialize, Serialize},
    std::net::{IpAddr, Ipv4Addr, Ipv6Addr},
};

const HEADER_LIMIT: usize = 256 * 1024;
const MAX_UNSUBSCRIBE_HEADER: usize = 4096;
const MAX_URL_LEN: usize = 8192;
const NAME_LIMIT: usize = 200;
const KEY_LIMIT: usize = 320;
const STATUS_LIMIT: usize = 64;

/// Effective mailbox role SQL expression matching `correspondents.rs` and `relationships.rs`.
const EFFECTIVE_ROLE: &str = "COALESCE(b.user_role,b.server_role,CASE WHEN lower(b.name) IN ('junk','spam') THEN 'junk' WHEN lower(b.name) IN ('trash','deleted items') THEN 'trash' WHEN b.name='INBOX' COLLATE NOCASE THEN 'inbox' END)";

macro_rules! str_enum {
    ($name:ident { $($variant:ident = $text:literal,)+ }) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($variant,)+ }
        impl $name {
            pub fn as_str(self) -> &'static str { match self { $(Self::$variant => $text,)+ } }
            pub fn parse(v: &str) -> Option<Self> { match v { $($text => Some(Self::$variant),)+ _ => None } }
        }
    };
}

str_enum!(SenderKind { List = "list", Sender = "sender", });
str_enum!(UnsubscribeMethod { OneClick = "one_click", Web = "web", Mailto = "mailto", None = "none", });

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct MailtoUnsubscribe {
    pub to: String,
    pub subject: String,
    pub body: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ExtractedSubscription {
    pub sender_key: String,
    pub sender_kind: SenderKind,
    pub display_name: String,
    pub method: UnsubscribeMethod,
    pub one_click_url: Option<String>,
    pub one_click_host: Option<String>,
    pub web_url: Option<String>,
    pub mailto: Option<MailtoUnsubscribe>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubscriptionSort {
    #[default]
    Volume,
    LowestReadRate,
    MostRecent,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubscriptionFilter {
    #[default]
    Unhandled,
    RarelyRead,
    All,
    Approved,
    Unsubscribed,
    Done,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SubscriptionQuery {
    pub filter: SubscriptionFilter,
    pub sort: SubscriptionSort,
    pub limit: usize,
}

impl Default for SubscriptionQuery {
    fn default() -> Self {
        Self {
            filter: SubscriptionFilter::Unhandled,
            sort: SubscriptionSort::Volume,
            limit: 200,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SubscriptionSummary {
    pub sender_key: String,
    pub sender_kind: SenderKind,
    pub display_name: String,
    pub account_count: u64,
    pub total: u64,
    pub read_count: u64,
    pub unread_count: u64,
    pub inbox_count: u64,
    pub read_rate_pct: u8,
    pub last_received: i64,
    pub method: UnsubscribeMethod,
    pub one_click_host: Option<String>,
    pub one_click_url: Option<String>,
    pub web_url: Option<String>,
    pub mailto: Option<MailtoUnsubscribe>,
    pub status: Option<String>,
    pub rule_id: Option<i64>,
    pub rarely_read: bool,
    pub latest_message_id: MessageId,
    pub latest_account: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SubscriptionBackfillItem {
    pub message_id: MessageId,
    pub blob: String,
    pub sender: String,
    pub address: String,
}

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

fn parse_numeric_ipv4(host: &str) -> Option<std::result::Result<Ipv4Addr, ()>> {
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

pub(crate) fn record(
    tx: &Transaction<'_>,
    message: i64,
    sub: Option<&ExtractedSubscription>,
) -> Result<()> {
    let Some(sub) = sub else {
        return Ok(());
    };
    let (to, subj, body) = sub.mailto.as_ref().map_or((None, None, None), |m| {
        (
            Some(m.to.as_str()),
            Some(m.subject.as_str()),
            Some(m.body.as_str()),
        )
    });
    tx.execute(
        "INSERT INTO message_unsubscribe(message_id,sender_key,sender_kind,display_name,method,one_click_url,one_click_host,web_url,mailto_to,mailto_subject,mailto_body) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11) ON CONFLICT(message_id) DO UPDATE SET sender_key=excluded.sender_key,sender_kind=excluded.sender_kind,display_name=excluded.display_name,method=excluded.method,one_click_url=excluded.one_click_url,one_click_host=excluded.one_click_host,web_url=excluded.web_url,mailto_to=excluded.mailto_to,mailto_subject=excluded.mailto_subject,mailto_body=excluded.mailto_body",
        params![message, sub.sender_key, sub.sender_kind.as_str(), sub.display_name, sub.method.as_str(), sub.one_click_url, sub.one_click_host, sub.web_url, to, subj, body],
    )?;
    Ok(())
}

impl Archive {
    pub fn record_message_subscription(
        &mut self,
        id: MessageId,
        sub: &ExtractedSubscription,
    ) -> Result<()> {
        let tx = self.connection.transaction()?;
        record(&tx, id.0 as i64, Some(sub))?;
        tx.commit()?;
        Ok(())
    }

    pub fn subscription_backfill_work(
        &self,
        limit: usize,
    ) -> Result<Vec<SubscriptionBackfillItem>> {
        let mut stmt = self.connection.prepare_cached(
            "SELECT m.id,m.blob,m.sender,m.address FROM messages m,subscription_backfill b WHERE m.id>b.cursor AND m.id<=b.upper ORDER BY m.id LIMIT ?1",
        )?;
        Ok(stmt
            .query_map([limit.clamp(1, 500) as i64], |r| {
                Ok(SubscriptionBackfillItem {
                    message_id: MessageId(r.get::<_, i64>(0)? as u64),
                    blob: r.get(1)?,
                    sender: r.get(2)?,
                    address: r.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn subscription_backfill_remaining(&self) -> Result<u64> {
        Ok(self.connection.query_row(
            "SELECT COUNT(*) FROM messages m,subscription_backfill b WHERE m.id>b.cursor AND m.id<=b.upper",
            [],
            |r| r.get::<_, i64>(0),
        )? as u64)
    }

    pub fn record_subscription_backfill(
        &mut self,
        batch: &[(MessageId, Option<ExtractedSubscription>)],
    ) -> Result<()> {
        let Some(last) = batch.iter().map(|(id, _)| id.0 as i64).max() else {
            return Ok(());
        };
        let tx = self.connection.transaction()?;
        for (id, sub) in batch {
            record(&tx, id.0 as i64, sub.as_ref())?;
        }
        tx.execute(
            "UPDATE subscription_backfill SET cursor=MAX(cursor,?1) WHERE id=1",
            [last],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Aggregate subscriptions over live non-Junk/non-Trash messages from SQLite metadata only.
    pub fn subscriptions(&self, query: &SubscriptionQuery) -> Result<Vec<SubscriptionSummary>> {
        self.subscriptions_scoped(query, None, None)
    }

    /// Like [`Self::subscriptions`], restricted in SQL to `allowed_accounts`.
    pub fn subscriptions_for_accounts(
        &self,
        query: &SubscriptionQuery,
        allowed_accounts: &[String],
    ) -> Result<Vec<SubscriptionSummary>> {
        if allowed_accounts.is_empty() {
            return Ok(Vec::new());
        }
        self.subscriptions_scoped(query, Some(allowed_accounts), None)
    }

    /// Look up one subscription summary by `sender_key` across live messages.
    pub fn subscription_by_key(&self, sender_key: &str) -> Result<Option<SubscriptionSummary>> {
        let query = SubscriptionQuery {
            filter: SubscriptionFilter::All,
            sort: SubscriptionSort::Volume,
            limit: 1,
        };
        Ok(self
            .subscriptions_scoped(&query, None, Some(sender_key))?
            .into_iter()
            .next())
    }

    /// Distinct accounts holding live non-Junk/non-Trash messages for `sender_key`.
    pub fn subscription_accounts(&self, sender_key: &str) -> Result<Vec<String>> {
        let sql = format!(
            "SELECT DISTINCT m.account FROM message_unsubscribe u JOIN messages m ON m.id=u.message_id WHERE u.sender_key=?1 AND EXISTS(SELECT 1 FROM occurrences o JOIN mailboxes b ON b.id=o.mailbox_id WHERE o.message_id=m.id AND b.active=1 AND COALESCE({EFFECTIVE_ROLE},'') NOT IN ('junk','trash')) ORDER BY m.account"
        );
        let mut stmt = self.connection.prepare_cached(&sql)?;
        Ok(stmt
            .query_map([sender_key], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    }

    fn subscriptions_scoped(
        &self,
        query: &SubscriptionQuery,
        allowed_accounts: Option<&[String]>,
        sender_key: Option<&str>,
    ) -> Result<Vec<SubscriptionSummary>> {
        let mut clauses = String::new();
        let mut values: Vec<rusqlite::types::Value> = Vec::new();
        if let Some(accounts) = allowed_accounts {
            let placeholders = vec!["?"; accounts.len()].join(",");
            clauses.push_str(&format!(" AND m.account IN ({placeholders})"));
            values.extend(accounts.iter().cloned().map(rusqlite::types::Value::Text));
        }
        if let Some(key) = sender_key {
            clauses.push_str(" AND u.sender_key=?");
            values.push(rusqlite::types::Value::Text(key.to_owned()));
        }
        let sql = format!(
            "WITH live AS (SELECT u.message_id,u.sender_key,u.sender_kind,u.display_name,u.method,u.one_click_url,u.one_click_host,u.web_url,u.mailto_to,u.mailto_subject,u.mailto_body,m.account,COALESCE(NULLIF(m.received_at,0),m.date) AS ts,NOT EXISTS(SELECT 1 FROM occurrences o JOIN mailboxes b ON b.id=o.mailbox_id WHERE o.message_id=m.id AND b.active=1 AND COALESCE({EFFECTIVE_ROLE},'') NOT IN ('junk','trash') AND o.seen=0) AS is_read,EXISTS(SELECT 1 FROM occurrences o JOIN mailboxes b ON b.id=o.mailbox_id WHERE o.message_id=m.id AND b.active=1 AND {EFFECTIVE_ROLE}='inbox') AS in_inbox FROM message_unsubscribe u JOIN messages m ON m.id=u.message_id WHERE EXISTS(SELECT 1 FROM occurrences o JOIN mailboxes b ON b.id=o.mailbox_id WHERE o.message_id=m.id AND b.active=1 AND COALESCE({EFFECTIVE_ROLE},'') NOT IN ('junk','trash')){clauses}), ranked AS (SELECT *,ROW_NUMBER() OVER (PARTITION BY sender_key ORDER BY (method<>'none') DESC,ts DESC,message_id DESC) AS rn FROM live), agg AS (SELECT sender_key,COUNT(DISTINCT account) AS account_count,COUNT(*) AS total,SUM(CASE WHEN is_read THEN 1 ELSE 0 END) AS read_count,SUM(CASE WHEN in_inbox THEN 1 ELSE 0 END) AS inbox_count,MAX(ts) AS last_received FROM live GROUP BY sender_key) SELECT a.sender_key,r.sender_kind,r.display_name,a.account_count,a.total,a.read_count,a.inbox_count,a.last_received,r.method,r.one_click_host,r.one_click_url,r.web_url,r.mailto_to,r.mailto_subject,r.mailto_body,s.status,s.rule_id,r.message_id,r.account FROM agg a JOIN ranked r ON r.sender_key=a.sender_key AND r.rn=1 LEFT JOIN subscription_state s ON s.sender_key=a.sender_key"
        );
        let mut stmt = self.connection.prepare_cached(&sql)?;
        let mut items: Vec<_> = stmt
            .query_map(rusqlite::params_from_iter(values), decode_summary)?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .into_iter()
            .filter(|i| match query.filter {
                SubscriptionFilter::Unhandled => i.status.is_none(),
                SubscriptionFilter::RarelyRead => i.rarely_read,
                SubscriptionFilter::All => true,
                SubscriptionFilter::Approved => i.status.as_deref() == Some("approved"),
                SubscriptionFilter::Unsubscribed => i.status.as_deref() == Some("unsubscribed"),
                SubscriptionFilter::Done => i.status.is_some(),
            })
            .collect();
        items.sort_by(|a, b| match query.sort {
            SubscriptionSort::Volume => b
                .total
                .cmp(&a.total)
                .then(b.unread_count.cmp(&a.unread_count))
                .then(b.last_received.cmp(&a.last_received))
                .then(a.sender_key.cmp(&b.sender_key)),
            SubscriptionSort::LowestReadRate => a
                .read_rate_pct
                .cmp(&b.read_rate_pct)
                .then(b.total.cmp(&a.total))
                .then(b.last_received.cmp(&a.last_received))
                .then(a.sender_key.cmp(&b.sender_key)),
            SubscriptionSort::MostRecent => b
                .last_received
                .cmp(&a.last_received)
                .then(b.total.cmp(&a.total))
                .then(a.sender_key.cmp(&b.sender_key)),
        });
        items.truncate(query.limit.clamp(1, 1000));
        Ok(items)
    }

    pub fn set_subscription_status(
        &mut self,
        sender_key: &str,
        status: Option<&str>,
        rule_id: Option<i64>,
    ) -> Result<()> {
        if sender_key.trim().is_empty()
            || sender_key.len() > KEY_LIMIT
            || sender_key.chars().any(char::is_control)
        {
            return Err(Error::Invalid("Invalid subscription sender key"));
        }
        let Some(status) = status else {
            self.connection.execute(
                "DELETE FROM subscription_state WHERE sender_key=?1",
                [sender_key],
            )?;
            return Ok(());
        };
        if status.trim().is_empty()
            || status.len() > STATUS_LIMIT
            || status.chars().any(char::is_control)
        {
            return Err(Error::Invalid("Invalid subscription status"));
        }
        self.connection.execute(
            "INSERT INTO subscription_state(sender_key,status,updated_at,rule_id) VALUES (?1,?2,unixepoch(),?3) ON CONFLICT(sender_key) DO UPDATE SET status=excluded.status,updated_at=excluded.updated_at,rule_id=excluded.rule_id",
            params![sender_key, status, rule_id],
        )?;
        Ok(())
    }

    pub fn subscription_message_ids(
        &self,
        sender_key: &str,
        inbox_only: bool,
        limit: usize,
    ) -> Result<Vec<MessageId>> {
        let role = match inbox_only {
            true => format!("{EFFECTIVE_ROLE}='inbox'"),
            false => format!("COALESCE({EFFECTIVE_ROLE},'') NOT IN ('junk','trash')"),
        };
        let sql = format!(
            "SELECT m.id FROM message_unsubscribe u JOIN messages m ON m.id=u.message_id WHERE u.sender_key=?1 AND EXISTS(SELECT 1 FROM occurrences o JOIN mailboxes b ON b.id=o.mailbox_id WHERE o.message_id=m.id AND b.active=1 AND {role}) ORDER BY COALESCE(NULLIF(m.received_at,0),m.date) DESC,m.id DESC LIMIT ?2"
        );
        let mut stmt = self.connection.prepare_cached(&sql)?;
        Ok(stmt
            .query_map(params![sender_key, limit.clamp(1, 5000) as i64], |r| {
                Ok(MessageId(r.get::<_, i64>(0)? as u64))
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Create (or re-enable and reuse) a standard folder-entry `KeywordRule`
    /// moving future Inbox messages from `item` into the account's Archive folder.
    pub fn ensure_subscription_archive_rule(&mut self, item: &SubscriptionSummary) -> Result<i64> {
        let inbox = self
            .role_mailbox(&item.latest_account, MailboxRole::Inbox)
            .map_err(|err| match err {
                Error::NotFound => Error::Invalid("No Inbox folder configured for this account"),
                other => other,
            })?;
        let dest = self
            .role_mailbox(&item.latest_account, MailboxRole::Archive)
            .map_err(|err| match err {
                Error::NotFound => {
                    Error::Invalid("Choose an Archive folder role in Move & folders first")
                },
                other => other,
            })?;
        let (source, predicate) = match item.sender_kind {
            SenderKind::List => (
                format!("list:\"{}\"", item.sender_key),
                MailPredicate::List(item.sender_key.clone()),
            ),
            SenderKind::Sender => (
                format!("sender-address:{}", item.sender_key),
                MailPredicate::SenderAddress(item.sender_key.clone()),
            ),
        };
        let rules = self.keyword_rules()?;
        if let Some(existing) = rules
            .iter()
            .find(|r| r.mailbox == inbox && r.destination == Some(dest) && r.predicate == predicate)
        {
            if !existing.enabled {
                let mut enabled = existing.clone();
                enabled.enabled = true;
                self.save_keyword_rule(&enabled)?;
            }
            return Ok(existing.id);
        }
        let rule = KeywordRule {
            id: 0,
            revision: 0,
            mailbox: inbox,
            name: unique_rule_name(&rules, inbox, &item.display_name),
            source,
            predicate,
            destination: Some(dest),
            keyword: String::new(),
            value: false,
            enabled: true,
        };
        self.save_keyword_rule(&rule)
    }
}

fn unique_rule_name(existing: &[KeywordRule], mailbox: i64, display_name: &str) -> String {
    let clean: String = display_name
        .chars()
        .filter(|c| !c.is_control())
        .take(72)
        .collect();
    let base = match clean.trim() {
        "" => "Auto-archive subscription".to_owned(),
        name => format!("Auto-archive: {name}"),
    };
    let taken = |cand: &str| {
        existing
            .iter()
            .any(|r| r.mailbox == mailbox && r.name == cand)
    };
    if !taken(&base) {
        return base;
    }
    for suffix in 2..=999 {
        let candidate = format!("{base} ({suffix})");
        if candidate.len() <= 100 && !taken(&candidate) {
            return candidate;
        }
    }
    format!("Auto-archive {}", uuid::Uuid::new_v4())
}

fn decode_summary(r: &rusqlite::Row<'_>) -> rusqlite::Result<SubscriptionSummary> {
    let (total, read_count) = (r.get::<_, i64>(4)? as u64, r.get::<_, i64>(5)? as u64);
    let read_rate_pct = (read_count * 100 + total / 2)
        .checked_div(total)
        .map_or(0, |pct| pct.min(100) as u8);
    let mailto = r
        .get::<_, Option<String>>(12)?
        .map(|to| -> rusqlite::Result<_> {
            Ok(MailtoUnsubscribe {
                to,
                subject: r
                    .get::<_, Option<String>>(13)?
                    .unwrap_or_else(|| "unsubscribe".into()),
                body: r.get::<_, Option<String>>(14)?.unwrap_or_default(),
            })
        })
        .transpose()?;
    let status: Option<String> = r.get(15)?;
    Ok(SubscriptionSummary {
        sender_key: r.get(0)?,
        sender_kind: SenderKind::parse(&r.get::<_, String>(1)?).unwrap_or(SenderKind::Sender),
        display_name: r.get(2)?,
        account_count: r.get::<_, i64>(3)? as u64,
        total,
        read_count,
        unread_count: total.saturating_sub(read_count),
        inbox_count: r.get::<_, i64>(6)? as u64,
        read_rate_pct,
        last_received: r.get(7)?,
        method: UnsubscribeMethod::parse(&r.get::<_, String>(8)?)
            .unwrap_or(UnsubscribeMethod::None),
        one_click_host: r.get(9)?,
        one_click_url: r.get(10)?,
        web_url: r.get(11)?,
        mailto,
        rarely_read: total >= 3 && read_rate_pct <= 15 && status.is_none(),
        status,
        rule_id: r.get(16)?,
        latest_message_id: MessageId(r.get::<_, i64>(17)? as u64),
        latest_account: r.get(18)?,
    })
}

#[cfg(test)]
mod tests {
    use {
        super::*,
        crate::{FileBlobs, IncomingMessage},
        moonmail_core::BlobStore,
    };

    #[test]
    fn backfill_cursor_advances_durably_in_batches() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let blobs = FileBlobs::new(dir.path());
        let mut archive = Archive::open(dir.path())?;
        let inbox = archive.mailbox("me@example.com", "INBOX")?;
        for i in 1..=5 {
            let raw = format!(
                "From: B{i} <b{i}@lists.example>\r\nTo: me@example.com\r\nSubject: b{i}\r\nMessage-ID: <b{i}@x>\r\nList-Unsubscribe: <https://lists.example/u/{i}>\r\n\r\nBody"
            );
            archive
                .ingest(
                    &moonmail_mime::StalwartParser::default(),
                    &blobs,
                    IncomingMessage {
                        account: "me@example.com",
                        mailbox: inbox,
                        origin: &format!("b{i}"),
                        epoch: 0,
                        uid: None,
                        seen: false,
                        starred: false,
                        received_at: 100 + i,
                        raw: raw.as_bytes(),
                    },
                )
                .map_err(|_| Error::Invalid("ingest failed"))?;
        }
        archive
            .connection
            .execute("DELETE FROM subscription_backfill", [])?;
        let root = dir.path().to_path_buf();
        drop(archive);

        let step = |a: &mut Archive, n: usize| -> Result<usize> {
            let mut batch = Vec::new();
            for w in a.subscription_backfill_work(n)? {
                let raw = blobs
                    .get(&w.blob)
                    .map_err(|_| Error::Invalid("blob missing"))?;
                batch.push((
                    w.message_id,
                    extract_subscription(&raw, &w.sender, &w.address),
                ));
            }
            a.record_subscription_backfill(&batch)?;
            Ok(batch.len())
        };
        let mut a = Archive::open(&root)?;
        assert_eq!(a.subscription_backfill_remaining()?, 5);
        assert_eq!(step(&mut a, 2)?, 2);
        assert_eq!(a.subscription_backfill_remaining()?, 3);
        drop(a);
        let mut a = Archive::open(&root)?;
        assert_eq!(a.subscription_backfill_remaining()?, 3);
        assert_eq!(step(&mut a, 10)?, 3);
        assert_eq!(a.subscription_backfill_remaining()?, 0);
        let q = SubscriptionQuery {
            filter: SubscriptionFilter::All,
            ..Default::default()
        };
        assert_eq!(a.subscriptions(&q)?.len(), 5);
        Ok(())
    }
}
