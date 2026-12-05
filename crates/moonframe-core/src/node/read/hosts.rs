//! Lists of host names a browser takes (`popups`).

use super::*;

/// The most hosts a browser's `popups` names.
const MAX_POPUP_HOSTS: usize = 64;

/// `popups`: host names such as `"accounts.example.com"`, lowercase, each
/// once.
pub(super) struct PopupHosts(pub(super) Vec<String>);

impl Read for PopupHosts {
    fn read(value: &Value, cx: &Cx) -> Result<Self, Error> {
        let names = Vec::<String>::read(value, cx)?;
        if names.len() > MAX_POPUP_HOSTS {
            return Err(cx.fail(format!("more than {MAX_POPUP_HOSTS} hosts")));
        }
        let mut hosts: Vec<String> = Vec::with_capacity(names.len());
        for (index, name) in names.into_iter().enumerate() {
            let host = name.to_ascii_lowercase();
            if !is_host(&host) {
                return Err(cx.index(index + 1).fail(format!(
                    "`{name}` is not a host name such as `accounts.example.com`"
                )));
            }
            if !hosts.contains(&host) {
                hosts.push(host);
            }
        }
        Ok(Self(hosts))
    }
}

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
