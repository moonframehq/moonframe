//! `ui.browser`'s `block` (hosts) and `hide` (selectors by site).

use super::*;

/// `block`: hosts, such as `"doubleclick.net"`.
pub(super) struct BlockedHosts(pub(super) Vec<String>);

impl Read for BlockedHosts {
    fn read(value: &Value, cx: &Cx) -> Result<Self, Error> {
        let names = strings(
            value,
            cx,
            MAX_BLOCKED_HOSTS,
            MAX_HOST,
            || cx.fail(format!("more than {MAX_BLOCKED_HOSTS} hosts")),
            |at| at.fail(format!("not a host name: longer than {MAX_HOST} bytes")),
        )?;
        let mut hosts: Vec<String> = Vec::with_capacity(names.len());
        let mut seen = std::collections::HashSet::with_capacity(names.len());
        for (index, name) in names.into_iter().enumerate() {
            let host = name.to_ascii_lowercase();
            if !is_host(&host) {
                return Err(cx.index(index + 1).fail(format!(
                    "`{name}` is not a host name such as `ads.example.com`"
                )));
            }
            if seen.insert(host.clone()) {
                hosts.push(host);
            }
        }
        Ok(Self(hosts))
    }
}

/// `hide`: `{ ["*"] = { ".ad-slot" }, ["news.example"] = { "#cookie-dock" } }`,
/// selectors on every site (`"*"`) or on a site and its subdomains.
pub(super) struct Hidden(pub(super) Vec<(Option<String>, Vec<String>)>);

impl Read for Hidden {
    fn read(value: &Value, cx: &Cx) -> Result<Self, Error> {
        let mut sites: Vec<(Option<String>, Vec<String>)> = Vec::new();
        let (mut count, mut seen) = (0, 0);
        let visited = crate::read::visit_map(
            value,
            || cx.fail("hide maps a site (or \"*\") to its selectors"),
            |name, selectors| {
                // More sites than selectors can only be empty ones.
                seen += 1;
                if seen > MAX_HIDDEN {
                    return Err(cx.fail(format!("more than {MAX_HIDDEN} sites")));
                }
                let at = cx.quoted(&name);
                let site = if name == "*" {
                    None
                } else {
                    let site = name.to_ascii_lowercase();
                    if !is_host(&site) {
                        return Err(
                            at.fail("a site is a host name such as `news.example`, or \"*\"")
                        );
                    }
                    Some(site)
                };
                let selectors = strings(
                    &selectors,
                    &at,
                    MAX_HIDDEN - count,
                    MAX_SELECTOR,
                    || cx.fail(format!("more than {MAX_HIDDEN} selectors")),
                    |at| at.fail(SELECTOR),
                )?;
                for (index, selector) in selectors.iter().enumerate() {
                    if selector.trim().is_empty()
                        || selector.len() > MAX_SELECTOR
                        || selector.contains(['{', '}'])
                    {
                        return Err(at.index(index + 1).fail(SELECTOR));
                    }
                }
                count += selectors.len();
                if count > MAX_HIDDEN {
                    return Err(cx.fail(format!("more than {MAX_HIDDEN} selectors")));
                }
                if !selectors.is_empty() {
                    sites.push((site, selectors));
                }
                Ok(())
            },
        )?;
        if !visited {
            return Err(cx.fail("hide maps a site (or \"*\") to its selectors"));
        }
        // Tables have no order; a stable one keeps the lists' key stable.
        sites.sort_by(|(a, _), (b, _)| a.cmp(b));
        Ok(Self(sites))
    }
}

/// The longest selector `hide` takes, in bytes.
const MAX_SELECTOR: usize = 1024;
/// What a selector must be.
const SELECTOR: &str = "a CSS selector, of at most 1024 bytes, without braces";
/// The longest host name, in bytes.
const MAX_HOST: usize = 253;

/// The strings of the list `value`, at most `most` of them, each measured
/// before it is copied out of Luau: a huge list a mod hands over is refused
/// before any of it is copied, and a long string before it is.
fn strings(
    value: &Value,
    cx: &Cx,
    most: usize,
    longest: usize,
    too_many: impl FnOnce() -> Error,
    too_long: impl Fn(&Cx) -> Error,
) -> Result<Vec<String>, Error> {
    // The items as Luau values: references, nothing copied yet.
    let items = Vec::<Value>::read(value, cx)?;
    if items.len() > most {
        return Err(too_many());
    }
    let mut texts = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let at = cx.index(index + 1);
        if let Value::String(text) = item
            && text.as_bytes().len() > longest
        {
            return Err(too_long(&at));
        }
        texts.push(String::read(item, &at)?);
    }
    Ok(texts)
}

/// A host name: labels of a-z, 0-9 and `-`, joined by dots.
fn is_host(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_HOST
        && name.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        })
}
