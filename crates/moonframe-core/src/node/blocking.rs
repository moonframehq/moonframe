//! A `ui.browser`'s content blocking: the hosts whose loads it refuses
//! (each with its subdomains), and the elements it hides by CSS selector,
//! on every site or on one; `blocking = false` turns both off.

/// The most hosts a browser refuses, and the most selectors it hides.
pub const MAX_BLOCKED_HOSTS: usize = 20_000;
pub const MAX_HIDDEN: usize = 5_000;

/// What a browser blocks and hides.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Blocking {
    /// Hosts whose loads are refused, with their subdomains: lowercase,
    /// each once, in the order given.
    pub hosts: Vec<String>,
    /// Selectors hidden on every site (`None`) or on one site and its
    /// subdomains, by site.
    pub hide: Vec<(Option<String>, Vec<String>)>,
}

impl Blocking {
    pub fn is_empty(&self) -> bool {
        self.hosts.is_empty() && self.hide.is_empty()
    }
}
