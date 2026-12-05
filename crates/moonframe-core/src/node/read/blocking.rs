//! `ui.browser`'s `block` (hosts) and `hide` (selectors by site).

use super::*;

/// `block`: hosts, such as `"doubleclick.net"`.
pub(super) struct BlockedHosts(pub(super) Vec<String>);

impl Read for BlockedHosts {
    fn read(value: &Value, cx: &Cx) -> Result<Self, Error> {
        let names = Vec::<String>::read(value, cx)?;
        if names.len() > MAX_BLOCKED_HOSTS {
            return Err(cx.fail(format!("more than {MAX_BLOCKED_HOSTS} hosts")));
        }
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
        let mut count = 0;
        let visited = crate::read::visit_map(
            value,
            || cx.fail("hide maps a site (or \"*\") to its selectors"),
            |name, selectors| {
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
                let selectors = Vec::<String>::read(&selectors, &at)?;
                for (index, selector) in selectors.iter().enumerate() {
                    if selector.trim().is_empty()
                        || selector.len() > MAX_SELECTOR
                        || selector.contains(['{', '}'])
                    {
                        return Err(at.index(index + 1).fail(format!(
                            "a CSS selector, of at most {MAX_SELECTOR} bytes, without braces"
                        )));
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

/// A host name: labels of a-z, 0-9 and `-`, joined by dots.
fn is_host(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 253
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
