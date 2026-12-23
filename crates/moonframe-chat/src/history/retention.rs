//! How long chats stay: for good, unless the user picked a number of days and
//! confirmed how many chats that deletes. From then on the old ones go once
//! at each launch and once a day.

use {
    super::db::{Db, Fault, Result, sql, time},
    rusqlite::params,
    serde_json::{Value, json},
    std::collections::HashSet,
};

const DAY: u64 = 24 * 60 * 60 * 1000;
/// The days the user may pick; 0 is for good.
const CHOICES: [u64; 4] = [0, 30, 90, 365];
/// How far the clock may go since anything was last heard of before the first
/// look that finds it so deletes nothing: it may be the clock that is wrong.
const LEAP: u64 = 32 * DAY;

/// What the user picked.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Keep {
    pub(super) days: u64,
    /// Favorites stay however old.
    pub(super) favorites: bool,
    /// So do chats in a folder.
    pub(super) filed: bool,
}

impl Keep {
    /// `{ days, favorites, filed }`, whole: what is left out is not guessed.
    pub(super) fn read(message: &Value) -> Result<Self> {
        let on = |key: &str| {
            let on = message.get(key).and_then(Value::as_bool);
            on.ok_or_else(|| Fault::from(format!("`{key}` is true or false")))
        };
        let days = message.get("days").and_then(Value::as_f64);
        let days = CHOICES
            .into_iter()
            .find(|choice| days == Some(*choice as f64))
            .ok_or("`days` is 0, 30, 90 or 365")?;
        Ok(Self {
            days,
            favorites: on("favorites")?,
            filed: on("filed")?,
        })
    }

    pub(super) fn value(self) -> Value {
        json!({ "days": self.days, "favorites": self.favorites, "filed": self.filed })
    }
}

impl Db {
    pub(super) fn keep(&self) -> Result<Keep> {
        let on = |name: &str| Ok::<_, Fault>(self.setting(name)?.is_none_or(|on| on != 0));
        Ok(Keep {
            days: self.setting("keep_days")?.map_or(0, time),
            favorites: on("keep_favorites")?,
            filed: on("keep_filed")?,
        })
    }

    pub(super) fn set_keep(&self, keep: Keep, now: u64) -> Result<()> {
        self.whole(|db| {
            db.set("keep_days", sql(keep.days))?;
            db.set("keep_favorites", keep.favorites.into())?;
            db.set("keep_filed", keep.filed.into())?;
            db.set("looked", sql(now))
        })
    }

    /// The chats `keep` lets go at `now`, but those `busy`.
    pub(super) fn old(
        &self,
        keep: Keep,
        now: u64,
        busy: &HashSet<String>,
    ) -> Result<Vec<(i64, String)>> {
        if keep.days == 0 {
            return Ok(Vec::new());
        }
        let mut old: Vec<(i64, String)> = self.all(
            "SELECT n, id FROM chats
             WHERE aged < ? AND NOT (? AND favorite = 1) AND NOT (? AND folder IS NOT NULL)",
            params![
                sql(now.saturating_sub(keep.days * DAY)),
                keep.favorites,
                keep.filed
            ],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        old.retain(|(_, id)| !busy.contains(id));
        Ok(old)
    }

    /// Whether the clock can be believed at `now`, as old chats are looked
    /// for. After a long time with nothing heard it can't be the first time.
    pub(super) fn settled(&self, now: u64) -> Result<bool> {
        let looked = self.setting("looked")?.map_or(0, time);
        let aged = self.one("SELECT max(aged) FROM chats", [], |row| {
            row.get::<_, Option<i64>>(0)
        })?;
        let heard = looked.max(aged.flatten().map_or(0, time));
        self.set("looked", sql(now))?;
        Ok(now <= heard.saturating_add(LEAP))
    }
}
