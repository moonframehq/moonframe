//! The feeds followed and their entries, in SQLite.

use {
    crate::{
        fetch::Validators,
        parse::{self, Feed, MOST},
    },
    rusqlite::{Connection, OptionalExtension as _, Result, params},
    serde_json::{Value, json},
    std::{path::Path, time::Duration},
};

/// Feeds followed at once: what is shared stays within what a provider may.
pub(crate) const MAX_FEEDS: usize = 100;
/// Entries shared, over all feeds, and starred ones beside them. Every mod
/// that reads them takes them in on the window's thread, within a frame
/// (`feed_reader_cost` in moonframe-core).
const SHARED: usize = 300;
const STARRED: usize = 100;
/// The longest a feed that fails goes unasked.
const DAY: i64 = 24 * 3600;

/// The schema, a step for each version: only ever add one.
const MIGRATIONS: &[&str] = &["
CREATE TABLE feeds (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    url TEXT NOT NULL UNIQUE,
    given TEXT,
    title TEXT NOT NULL,
    site TEXT,
    etag TEXT,
    modified TEXT,
    due INTEGER NOT NULL,
    failures INTEGER NOT NULL DEFAULT 0,
    error TEXT
);
CREATE TABLE entries (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    feed INTEGER NOT NULL REFERENCES feeds(id) ON DELETE CASCADE,
    guid TEXT NOT NULL,
    title TEXT NOT NULL,
    author TEXT,
    link TEXT,
    time INTEGER NOT NULL,
    excerpt TEXT NOT NULL,
    html TEXT NOT NULL,
    read INTEGER NOT NULL DEFAULT 0,
    starred INTEGER NOT NULL DEFAULT 0,
    UNIQUE (feed, guid)
);
CREATE INDEX newest ON entries (feed, time DESC, id DESC);
"];

pub(crate) struct Store(Connection);

/// A feed to ask.
#[derive(Clone, Debug)]
pub(crate) struct Due {
    pub(crate) id: i64,
    pub(crate) url: String,
    pub(crate) known: Validators,
}

impl Store {
    pub(crate) fn open(path: &Path) -> std::result::Result<Self, String> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
        }
        private(path).map_err(|error| format!("cannot open the feeds: {error}"))?;
        Connection::open(path)
            .and_then(Self::ready)
            .map_err(|error| format!("cannot open the feeds: {error}"))
    }

    fn ready(mut db: Connection) -> Result<Self> {
        db.busy_timeout(Duration::from_secs(5))?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "foreign_keys", true)?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let version: u32 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
        for (step, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
            tx.execute_batch(sql)?;
            tx.pragma_update(None, "user_version", step as i64 + 1)?;
        }
        tx.commit()?;
        Ok(Self(db))
    }

    /// Follows `feed`; its id. One followed already is only brought up to
    /// date.
    pub(crate) fn add(
        &mut self,
        url: &str,
        feed: &Feed,
        validators: &Validators,
        now: i64,
        due: i64,
    ) -> std::result::Result<i64, String> {
        let known: Option<i64> = self
            .0
            .query_row("SELECT id FROM feeds WHERE url = ?1", [url], |row| {
                row.get(0)
            })
            .optional()
            .map_err(told)?;
        let id = match known {
            Some(id) => id,
            None => {
                let count: u32 = self
                    .0
                    .query_row("SELECT count(*) FROM feeds", [], |row| row.get(0))
                    .map_err(told)?;
                if count as usize >= MAX_FEEDS {
                    return Err(format!(
                        "You follow {MAX_FEEDS} feeds, the most there can be"
                    ));
                }
                self.0
                    .execute(
                        "INSERT INTO feeds (url, title, due) VALUES (?1, ?2, ?3)",
                        params![url, feed.title, due],
                    )
                    .map_err(told)?;
                self.0.last_insert_rowid()
            },
        };
        self.update(id, feed, validators, now, due).map_err(told)?;
        Ok(id)
    }

    /// Takes in what a feed gave: new entries come unread, known ones keep
    /// what the user did with them, and old ones the feed dropped go.
    pub(crate) fn update(
        &mut self,
        id: i64,
        feed: &Feed,
        validators: &Validators,
        now: i64,
        due: i64,
    ) -> Result<()> {
        let tx = self.0.transaction()?;
        let there = tx.execute(
            "UPDATE feeds SET title = ?2, site = ?3, etag = ?4, modified = ?5, due = ?6,
                failures = 0, error = NULL WHERE id = ?1",
            params![
                id,
                feed.title,
                feed.site,
                validators.etag,
                validators.modified,
                due
            ],
        )?;
        // Removed while it was being fetched.
        if there == 0 {
            return Ok(());
        }
        {
            let mut put = tx.prepare(
                "INSERT INTO entries (feed, guid, title, author, link, time, excerpt, html)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT (feed, guid) DO UPDATE SET title = ?3, author = ?4, link = ?5,
                    excerpt = ?7, html = ?8",
            )?;
            // Oldest first, so of entries as old as each other the feed's
            // first has the newest id.
            for item in feed.items.iter().rev() {
                // One dated ahead would stay on top until its day came.
                let time = item.time.unwrap_or(now).min(now);
                put.execute(params![
                    id,
                    item.guid,
                    item.title,
                    item.author,
                    item.link,
                    time,
                    item.excerpt,
                    item.html
                ])?;
            }
        }
        let current: Vec<&str> = feed.items.iter().map(|item| item.guid.as_str()).collect();
        tx.execute(
            "DELETE FROM entries WHERE feed = ?1 AND starred = 0
                AND guid NOT IN (SELECT value FROM json_each(?2))
                AND id NOT IN (SELECT id FROM entries WHERE feed = ?1
                    ORDER BY time DESC, id DESC LIMIT ?3)",
            params![id, json!(current).to_string(), MOST as i64],
        )?;
        tx.commit()
    }

    /// Nothing changed at a feed.
    pub(crate) fn same(&self, id: i64, due: i64) -> Result<()> {
        self.0.execute(
            "UPDATE feeds SET due = ?2, failures = 0, error = NULL WHERE id = ?1",
            params![id, due],
        )?;
        Ok(())
    }

    /// A feed failed: it waits twice as long each time, up to a day.
    pub(crate) fn failed(&self, id: i64, error: &str, now: i64, every: i64) -> Result<()> {
        let failures: Option<u32> = self
            .0
            .query_row("SELECT failures FROM feeds WHERE id = ?1", [id], |row| {
                row.get(0)
            })
            .optional()?;
        let wait = every
            .saturating_mul(1 << failures.unwrap_or(0).min(10))
            .min(DAY);
        self.0.execute(
            "UPDATE feeds SET due = ?2, failures = failures + 1, error = ?3 WHERE id = ?1",
            params![id, now + wait, error],
        )?;
        Ok(())
    }

    /// The feeds to ask by `now`; all of them when `all`.
    pub(crate) fn due(&self, now: i64, all: bool) -> Result<Vec<Due>> {
        self.0
            .prepare_cached(
                "SELECT id, url, etag, modified FROM feeds WHERE due <= ?1 OR ?2 ORDER BY due",
            )?
            .query_map(params![now, all], |row| {
                Ok(Due {
                    id: row.get(0)?,
                    url: row.get(1)?,
                    known: Validators {
                        etag: row.get(2)?,
                        modified: row.get(3)?,
                    },
                })
            })?
            .collect()
    }

    /// When the next feed is to be asked, if any is followed.
    pub(crate) fn next(&self) -> Result<Option<i64>> {
        self.0
            .query_row("SELECT min(due) FROM feeds", [], |row| row.get(0))
    }

    /// Notes the address a feed was asked for by, which may lead to its own.
    pub(crate) fn given(&self, id: i64, address: &str) -> Result<()> {
        let sql = "UPDATE feeds SET given = ?2 WHERE id = ?1";
        self.0.execute(sql, params![id, address]).map(drop)
    }

    /// The feed followed at `address`, its own or the one it was given by.
    pub(crate) fn followed(&self, address: &str) -> Result<Option<i64>> {
        let sql = "SELECT id FROM feeds WHERE url = ?1 OR given = ?1";
        self.0
            .query_row(sql, [address], |row| row.get(0))
            .optional()
    }

    pub(crate) fn remove(&self, id: i64) -> Result<bool> {
        Ok(self.0.execute("DELETE FROM feeds WHERE id = ?1", [id])? > 0)
    }

    pub(crate) fn set_read(&self, id: i64, read: bool) -> Result<bool> {
        let sql = "UPDATE entries SET read = ?2 WHERE id = ?1";
        Ok(self.0.execute(sql, params![id, read])? > 0)
    }

    pub(crate) fn star(&self, id: i64, starred: bool) -> Result<bool> {
        let sql = "UPDATE entries SET starred = ?2 WHERE id = ?1";
        Ok(self.0.execute(sql, params![id, starred])? > 0)
    }

    /// Marks every entry read, or one feed's.
    pub(crate) fn read_all(&self, feed: Option<i64>) -> Result<()> {
        self.0.execute(
            "UPDATE entries SET read = 1 WHERE read = 0 AND (?1 IS NULL OR feed = ?1)",
            [feed],
        )?;
        Ok(())
    }

    /// An entry whole, to read.
    pub(crate) fn article(&self, id: i64) -> Result<Option<Value>> {
        self.0
            .query_row(
                "SELECT feed, title, author, link, time, html FROM entries WHERE id = ?1",
                [id],
                |row| {
                    let html: String = row.get(5)?;
                    Ok(json!({
                        "id": id.to_string(),
                        "feed": row.get::<_, i64>(0)?.to_string(),
                        "title": row.get::<_, String>(1)?,
                        "author": row.get::<_, Option<String>>(2)?,
                        "link": row.get::<_, Option<String>>(3)?,
                        "time": row.get::<_, i64>(4)?,
                        "text": crate::text::plain(&html),
                        "html": html,
                    }))
                },
            )
            .optional()
    }

    /// What `app.feeds` holds of the feeds. Each has the same share of the
    /// entries, so a busy one never hides a quiet one, and what is counted
    /// unread is what is shared, so a count matches its list.
    pub(crate) fn shared(&self) -> Result<Value> {
        let mut feeds = self
            .0
            .prepare_cached(
                "SELECT id, url, title, site, error FROM feeds ORDER BY title COLLATE NOCASE, id",
            )?
            .query_map([], |row| {
                let (url, site): (String, Option<String>) = (row.get(1)?, row.get(3)?);
                Ok((
                    row.get::<_, i64>(0)?,
                    0_usize,
                    json!({
                        "id": row.get::<_, i64>(0)?.to_string(),
                        "title": row.get::<_, String>(2)?,
                        "host": parse::host(site.as_deref().unwrap_or(&url)),
                        "site": site.as_deref().and_then(parse::origin),
                        "error": row.get::<_, Option<String>>(4)?,
                    }),
                ))
            })?
            .collect::<Result<Vec<_>>>()?;
        let share = (SHARED / feeds.len().max(1)).min(MOST) as i64;
        let mut starred = 0;
        let mut entries = Vec::new();
        let mut query = self.0.prepare_cached(
            "SELECT id, feed, title, excerpt, author, time, read, starred, place FROM (
                SELECT id, feed, title, excerpt, author, time, read, starred,
                    row_number() OVER (PARTITION BY feed ORDER BY time DESC, id DESC) AS place
                FROM entries)
             WHERE place <= ?1 OR starred ORDER BY time DESC, id DESC",
        )?;
        let mut rows = query.query([share])?;
        while let Some(row) = rows.next()? {
            let (feed, read, star): (i64, bool, bool) = (row.get(1)?, row.get(6)?, row.get(7)?);
            // Only its star brings it.
            if row.get::<_, i64>(8)? > share {
                starred += 1;
                if starred > STARRED {
                    continue;
                }
            }
            if !read && let Some((_, unread, _)) = feeds.iter_mut().find(|(id, ..)| *id == feed) {
                *unread += 1;
            }
            entries.push(json!({
                "id": row.get::<_, i64>(0)?.to_string(),
                "feed": feed.to_string(),
                "title": row.get::<_, String>(2)?,
                "excerpt": row.get::<_, String>(3)?,
                "author": row.get::<_, Option<String>>(4)?,
                "time": row.get::<_, i64>(5)?,
                "read": read,
                "starred": star,
            }));
        }
        let unread: usize = feeds.iter().map(|(_, unread, _)| unread).sum();
        let feeds: Vec<Value> = feeds
            .into_iter()
            .map(|(_, unread, mut feed)| {
                feed["unread"] = unread.into();
                feed
            })
            .collect();
        Ok(json!({ "unread": unread, "feeds": feeds, "entries": entries }))
    }
}

/// Makes the file at `path` the user's alone, as a private feed's address is
/// its password, before SQLite opens it: its WAL takes the same mode.
#[cfg(unix)]
fn private(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path)?
        .set_permissions(std::fs::Permissions::from_mode(0o600))
}

/// The user's own folder keeps it from others there.
#[cfg(not(unix))]
#[expect(clippy::unnecessary_wraps, reason = "as on Unix")]
fn private(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

fn told(error: rusqlite::Error) -> String {
    format!("cannot keep the feed: {error}")
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, crate::parse::Item};

    fn item(guid: &str, time: i64) -> Item {
        Item {
            guid: guid.to_owned(),
            title: format!("Entry {guid}"),
            author: None,
            link: None,
            time: Some(time),
            excerpt: String::new(),
            html: "<p>Hi</p>".to_owned(),
        }
    }

    fn feed(title: &str, items: Vec<Item>) -> Feed {
        Feed {
            title: title.to_owned(),
            site: None,
            items,
        }
    }

    fn store() -> Store {
        Store::ready(Connection::open_in_memory().unwrap()).unwrap()
    }

    #[test]
    fn a_site_is_told_without_what_may_be_a_key() {
        let mut store = store();
        let secret = "https://ada:pass@a.example/private/key.json?token=1";
        // A feed that names itself, or a relative link in it, as its page.
        let mut own = feed("A", vec![]);
        own.site = Some(secret.to_owned());
        store
            .add(secret, &own, &Validators::default(), 0, 0)
            .unwrap();
        let shared = store.shared().unwrap();
        assert_eq!(shared["feeds"][0]["site"], "https://a.example");
        assert_eq!(shared["feeds"][0]["host"], "a.example");
        for part in ["ada", "pass", "private", "token"] {
            assert!(!shared.to_string().contains(part), "{part}");
        }
    }

    fn ids(shared: &Value) -> Vec<String> {
        let entries = shared["entries"].as_array().unwrap();
        entries
            .iter()
            .map(|entry| entry["title"].as_str().unwrap().replace("Entry ", ""))
            .collect()
    }

    #[cfg(unix)]
    #[test]
    fn only_the_user_reads_the_file() {
        use std::os::unix::fs::PermissionsExt as _;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("feeds.sqlite");
        // One made before, open to others, is closed.
        std::fs::write(&path, "").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        let mut store = Store::open(&path).unwrap();
        let none = Validators::default();
        store
            .add("https://a.example/", &feed("A", vec![]), &none, 0, 0)
            .unwrap();
        for name in ["feeds.sqlite", "feeds.sqlite-wal", "feeds.sqlite-shm"] {
            let mode = std::fs::metadata(folder.path().join(name)).unwrap();
            assert_eq!(mode.permissions().mode() & 0o777, 0o600, "{name}");
        }
    }

    #[test]
    fn what_the_user_did_outlives_an_update() {
        let mut store = store();
        let none = Validators::default();
        let first = feed("A", vec![item("2", 20), item("1", 10)]);
        let id = store
            .add("https://a.example/private?key=1", &first, &none, 100, 0)
            .unwrap();
        let shared = store.shared().unwrap();
        assert_eq!(ids(&shared), ["2", "1"]);
        assert_eq!(shared["unread"], 2);
        assert!(
            !shared.to_string().contains("key=1"),
            "a feed's address stays private"
        );

        let entry: i64 = shared["entries"][0]["id"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap();
        assert!(store.set_read(entry, true).unwrap() && store.star(entry, true).unwrap());
        // Dated ahead of now, it goes at now.
        let next = feed("A", vec![item("3", 9999), item("2", 20)]);
        assert_eq!(
            store.add("https://a.example/private?key=1", &next, &none, 100, 0),
            Ok(id)
        );
        let shared = store.shared().unwrap();
        assert_eq!(ids(&shared), ["3", "2", "1"]);
        assert_eq!(shared["entries"][0]["time"], 100);
        assert_eq!(shared["entries"][1]["read"], true);
        assert_eq!(shared["entries"][1]["starred"], true);
        assert_eq!(shared["unread"], 2);

        assert!(store.remove(id).unwrap() && !store.remove(id).unwrap());
        assert!(ids(&store.shared().unwrap()).is_empty());
        store.update(id, &next, &none, 100, 0).unwrap();
        assert!(
            ids(&store.shared().unwrap()).is_empty(),
            "removed while fetched"
        );
    }

    #[test]
    fn old_entries_go_but_for_the_starred() {
        let mut store = store();
        let none = Validators::default();
        let numbered = |from: usize| {
            let items = (from..from + MOST).rev();
            feed("A", items.map(|n| item(&n.to_string(), n as i64)).collect())
        };
        let id = store
            .add("https://a.example/", &numbered(0), &none, 1000, 0)
            .unwrap();
        let star: i64 = store
            .0
            .query_row("SELECT id FROM entries WHERE guid = '3'", [], |row| {
                row.get(0)
            })
            .unwrap();
        store.star(star, true).unwrap();
        store.update(id, &numbered(MOST), &none, 1000, 0).unwrap();
        let shared = store.shared().unwrap();
        assert_eq!(ids(&shared).len(), MOST + 1);
        assert_eq!(ids(&shared).last().unwrap(), "3");
    }

    #[test]
    fn a_quiet_feed_shows_beside_busy_ones() {
        let mut store = store();
        let none = Validators::default();
        for n in 0..MAX_FEEDS {
            let old = if n == 0 {
                0
            } else {
                1000
            };
            let items = (0..MOST)
                .map(|i| item(&i.to_string(), old + i as i64))
                .collect();
            let url = format!("https://{n}.example/");
            store
                .add(&url, &feed(&n.to_string(), items), &none, 5000, 0)
                .unwrap();
        }
        let shared = store.shared().unwrap();
        assert!(ids(&shared).len() <= SHARED);
        assert!(
            shared["feeds"]
                .as_array()
                .unwrap()
                .iter()
                .all(|feed| feed["unread"] == 3)
        );
        // What the app takes from a provider.
        assert!(moonframe_providers::from_json(&shared).is_ok());
        let more = store.add("https://more.example/", &feed("M", vec![]), &none, 0, 0);
        assert!(more.is_err_and(|error| error.contains("the most")));
    }

    #[test]
    fn a_feed_that_fails_waits_longer_each_time() {
        let mut store = store();
        let none = Validators::default();
        let id = store
            .add("https://a.example/", &feed("A", vec![]), &none, 0, 0)
            .unwrap();
        let mut waits = Vec::new();
        for _ in 0..8 {
            store.failed(id, "no", 0, 1800).unwrap();
            waits.push(store.next().unwrap().unwrap() / 1800);
        }
        assert_eq!(waits, [1, 2, 4, 8, 16, 32, 48, 48]);
        assert_eq!(store.shared().unwrap()["feeds"][0]["error"], "no");
        assert!(store.due(0, false).unwrap().is_empty());
        assert_eq!(store.due(0, true).unwrap().len(), 1);
        store.same(id, 7).unwrap();
        assert_eq!(store.shared().unwrap()["feeds"][0]["error"], Value::Null);
    }

    /// On the provider's own threads, never the window's.
    #[test]
    #[ignore = "a timing, run by hand: cargo test --release -p moonframe-feeds full_store_cost -- --ignored --nocapture"]
    fn full_store_cost() {
        use std::time::Instant;
        let folder = tempfile::tempdir().unwrap();
        let mut store = Store::open(&folder.path().join("feeds.sqlite")).unwrap();
        let none = Validators::default();
        let article = "<p>A paragraph with a <a href=\"/link\">link</a> in it.</p>".repeat(100);
        let items: String = (0..MOST)
            .map(|n| format!("<item><guid>{n}</guid><title>Entry {n}</title><description><![CDATA[{article}]]></description></item>"))
            .collect();
        let rss = format!("<rss version=\"2.0\"><channel><title>A</title>{items}</channel></rss>");
        let time = |what: &str, run: &mut dyn FnMut(usize)| {
            let mut times: Vec<f64> = (0..MAX_FEEDS)
                .map(|n| {
                    let start = Instant::now();
                    run(n);
                    start.elapsed().as_secs_f64() * 1e3
                })
                .collect();
            times.sort_by(f64::total_cmp);
            let (median, worst) = (times[MAX_FEEDS / 2], times[MAX_FEEDS - 1]);
            eprintln!("{what}: median {median:.2} ms, worst {worst:.2} ms");
        };
        let url = |n: usize| format!("https://{n}.example/");
        time("reading a feed of 50 articles", &mut |n| {
            parse::feed(rss.as_bytes(), &url(n)).unwrap();
        });
        let read = parse::feed(rss.as_bytes(), "https://a.example/").unwrap();
        time("keeping it", &mut |n| {
            store.add(&url(n), &read, &none, 1000, 0).unwrap();
        });
        time("what is shared, of 100 feeds", &mut |_| {
            assert_eq!(ids(&store.shared().unwrap()).len(), SHARED);
        });
        time("an article opened", &mut |n| {
            store.set_read(n as i64 + 1, true).unwrap();
            store.article(n as i64 + 1).unwrap().unwrap();
        });
    }
}
