//! Share limits under the tracker rules: a limit whose action stops a
//! torrent is refused while it could stop one before its trackers'
//! minimum, and a limit reached on a torrent still owing seed time or
//! ratio is held, not acted on. Super seeding never stops one.

use {
    super::{Index, Policies, Rule},
    crate::{format, model::Torrent},
};

/// Limits in force: ratio, seeding minutes, inactive minutes; below 0 none.
pub(crate) type Limits = (f64, i64, i64);

/// The points where `limits` could first fire on `t`, as the torrent it
/// would be then: ratio and seed time only grow on a complete torrent, so
/// each limit fires no earlier than where it stands now.
fn firing_points(t: &Torrent, (ratio, minutes, inactive): Limits) -> Vec<Torrent> {
    let mut points = Vec::new();
    if ratio >= 0.0 {
        points.push(Torrent {
            ratio: ratio.max(t.ratio),
            ..t.clone()
        });
    }
    for limit in [minutes, inactive] {
        if limit >= 0 {
            points.push(Torrent {
                seeding_time: (limit * 60).max(t.seeding_time),
                ..t.clone()
            });
        }
    }
    points
}

/// Whether `rule`, unmet at any of `points`, would be broken there.
fn broken(rule: Rule, points: &[Torrent]) -> bool {
    points.iter().any(|p| rule.unmet(p))
}

impl Index<'_> {
    /// Why stopping `t` at `limits` would break a tracker's rule, if it
    /// would: the hosts and what each asks.
    pub(crate) fn stops_early(&self, t: &Torrent, limits: Limits) -> Option<String> {
        if t.private == Some(false) {
            return None;
        }
        let points = firing_points(t, limits);
        let hosts = self.hosts.get(t.hash.as_str());
        let mut owed: Vec<String> = hosts
            .into_iter()
            .flatten()
            .filter(|h| t.private == Some(true) || self.policies.rules.contains_key(*h))
            .filter(|h| broken(self.rule(h), &points))
            .map(|h| format!("{h} needs {}", self.rule(h).target(false)))
            .collect();
        if hosts.is_none() && t.private == Some(true) && broken(Rule::default(), &points) {
            owed.push(format!(
                "its tracker needs {}",
                Rule::default().target(false)
            ));
        }
        (!owed.is_empty()).then(|| owed.join(", "))
    }

    /// How a torrent's share limit stands, for the review: the limits, and
    /// whether one is reached but held by its trackers' rules.
    pub(crate) fn share_note(&self, t: &Torrent) -> String {
        let (ratio, minutes, inactive) = t.limits;
        let mut parts = Vec::new();
        if ratio >= 0.0 {
            parts.push(format!("{}×", format::ratio(ratio)));
        }
        if minutes >= 0 {
            parts.push(format::duration(minutes * 60));
        }
        if inactive >= 0 {
            parts.push(format!("{} idle", format::duration(inactive * 60)));
        }
        if parts.is_empty() {
            return "—".to_owned();
        }
        let reached =
            (ratio >= 0.0 && t.ratio >= ratio) || (minutes >= 0 && t.seeding_time >= minutes * 60);
        let held = if reached && t.progress >= 1.0 && self.risk(t) {
            " · held: tracker minimum not met"
        } else {
            ""
        };
        format!("{}{held}", parts.join(" or "))
    }
}

impl Policies {
    /// Why global limits that stop torrents would stop one before a
    /// tracker's minimum, if they would: tested on a torrent just
    /// complete, against every rule and the default one for private
    /// trackers.
    pub(crate) fn global_stops_early(&self, limits: Limits) -> Option<String> {
        let fresh = Torrent {
            private: Some(true),
            progress: 1.0,
            ..Torrent::default()
        };
        let points = firing_points(&fresh, limits);
        let set = self.snapshot();
        let mut owed: Vec<String> = set
            .rules
            .iter()
            .filter(|(_, rule)| broken(**rule, &points))
            .map(|(host, rule)| format!("{host} needs {}", rule.target(false)))
            .collect();
        if broken(Rule::default(), &points) {
            owed.push(format!(
                "private trackers need {} by default",
                Rule::default().target(false)
            ));
        }
        (!owed.is_empty()).then(|| owed.join(", "))
    }
}
