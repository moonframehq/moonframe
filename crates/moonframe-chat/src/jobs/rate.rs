//! How often a plugin may ask something of its jobs: the service does one thing
//! at a time, for every plugin and the chats' schedules.

use std::collections::BTreeMap;

/// Messages of a plugin at once, and how many more each second. Each window
/// asks for all its jobs as it opens, 50 at most, and ends their runs.
pub(super) const BURST: i64 = 200;
const PER_SECOND: i64 = 5;

/// What each plugin may still ask, and since when.
#[derive(Default)]
pub(super) struct Rates(BTreeMap<String, (i64, i64)>);

impl Rates {
    /// Takes one from what `plugin` may ask at `now`, in unix seconds.
    pub(super) fn take(&mut self, plugin: &str, now: i64) -> Result<(), String> {
        let (left, at) = (self.0.entry(plugin.to_owned())).or_insert((BURST, now));
        let since = now.saturating_sub(*at).max(0);
        *left = since
            .saturating_mul(PER_SECOND)
            .saturating_add(*left)
            .min(BURST);
        *at = now;
        if *left == 0 {
            return Err(format!(
                "too many messages at once: a plugin sends {PER_SECOND} a second, and up to \
                 {BURST} in a burst"
            ));
        }
        *left -= 1;
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_plugin_that_asks_too_much_waits_and_no_other_does() {
        let mut rates = Rates::default();
        for _ in 0..BURST {
            rates.take("busy", 100).unwrap();
        }
        assert!(rates.take("busy", 100).is_err());
        // A clock set back gives nothing, and takes nothing.
        assert!(rates.take("busy", 50).is_err());
        rates.take("other", 100).unwrap();
        for _ in 0..PER_SECOND {
            rates.take("busy", 51).unwrap();
        }
        assert!(rates.take("busy", 51).is_err());
        for _ in 0..BURST {
            rates.take("busy", 9_999).unwrap();
        }
        assert!(rates.take("busy", 9_999).is_err());
    }
}
