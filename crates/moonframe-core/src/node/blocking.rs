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

    /// A name for these lists, the same across launches and different
    /// whenever they change: a hash of them (FNV-1a), in hex.
    pub fn key(&self) -> String {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        let mut eat = |bytes: &[u8]| {
            for byte in bytes {
                hash ^= u64::from(*byte);
                hash = hash.wrapping_mul(0x0100_0000_01b3);
            }
            // A separator no host or selector holds.
            hash ^= 0xff;
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        };
        for host in &self.hosts {
            eat(host.as_bytes());
        }
        eat(b"\0hide");
        for (site, selectors) in &self.hide {
            eat(site.as_deref().unwrap_or("*").as_bytes());
            for selector in selectors {
                eat(selector.as_bytes());
            }
        }
        format!("{hash:016x}")
    }
}
