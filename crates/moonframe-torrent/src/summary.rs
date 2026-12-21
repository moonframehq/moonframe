//! What several checked torrents come to together, for the details pane
//! in place of one torrent's details: sizes, speeds, ratio and how many are
//! in each state.

use {
    crate::{format, model::Torrent},
    serde_json::{Value, json},
    std::collections::BTreeMap,
};

#[derive(Default)]
pub(crate) struct Tally {
    count: usize,
    size: i64,
    done: f64,
    uploaded: i64,
    downloaded: i64,
    down: i64,
    up: i64,
    private: usize,
    risk: usize,
    states: BTreeMap<&'static str, (usize, &'static str)>,
}

impl Tally {
    pub(crate) fn add(&mut self, torrent: &Torrent, risk: bool) {
        self.count += 1;
        self.size += torrent.size;
        #[allow(clippy::cast_precision_loss)]
        let size = torrent.size as f64;
        self.done += size * torrent.progress;
        self.uploaded += torrent.uploaded;
        self.downloaded += torrent.downloaded;
        self.down += torrent.down;
        self.up += torrent.up;
        self.private += usize::from(torrent.private == Some(true));
        self.risk += usize::from(risk);
        let (label, _, tone) = torrent.look();
        self.states.entry(label).or_insert((0, tone)).0 += 1;
    }

    /// `{ count, general = { { label, value } }, states = { { label, count,
    /// tone } } }`, or null for fewer than two.
    pub(crate) fn json(&self) -> Value {
        if self.count < 2 {
            return Value::Null;
        }
        #[allow(clippy::cast_precision_loss)]
        let ratio = if self.downloaded > 0 {
            self.uploaded as f64 / self.downloaded as f64
        } else {
            0.0
        };
        #[allow(clippy::cast_precision_loss)]
        let progress = if self.size > 0 {
            self.done / self.size as f64
        } else {
            1.0
        };
        let general = [
            ("Torrents", self.count.to_string()),
            ("Size", format::size(self.size)),
            ("Progress", format!("{:.1}%", progress * 100.0)),
            (
                "Speeds",
                format!(
                    "↓ {} · ↑ {}",
                    format::speed(self.down),
                    format::speed(self.up)
                ),
            ),
            (
                "Ratio",
                format!(
                    "{} · {} up, {} down",
                    format::ratio(ratio),
                    format::size(self.uploaded),
                    format::size(self.downloaded)
                ),
            ),
            ("Private", format!("{} of {}", self.private, self.count)),
            (
                "Seeding requirements",
                if self.risk == 0 {
                    "None outstanding".to_owned()
                } else {
                    format!("{} outstanding", self.risk)
                },
            ),
        ];
        let mut states: Vec<_> = self.states.iter().collect();
        states.sort_by(|a, b| b.1.0.cmp(&a.1.0).then(a.0.cmp(b.0)));
        json!({
            "count": self.count,
            "general": general.iter().map(|(label, value)| json!([label, value])).collect::<Vec<_>>(),
            "states": states.into_iter().map(|(label, (count, tone))| json!({"label": label, "count": count, "tone": tone})).collect::<Vec<_>>(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_torrents_add_up() {
        let mut tally = Tally::default();
        assert!(tally.json().is_null());
        for state in ["uploading", "stoppedUP"] {
            tally.add(
                &Torrent {
                    size: 1024,
                    progress: 1.0,
                    uploaded: 2048,
                    downloaded: 1024,
                    state: state.to_owned(),
                    ..Torrent::default()
                },
                state == "stoppedUP",
            );
        }
        let out = tally.json();
        assert_eq!(out["count"], 2);
        assert!(out["general"][3][1].as_str().unwrap_or("").contains('↓'));
        assert_eq!(out["states"].as_array().map(Vec::len), Some(2));
        assert_eq!(out["general"][6][1], "1 outstanding");
    }
}
