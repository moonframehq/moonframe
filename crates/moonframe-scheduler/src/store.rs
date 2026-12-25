use super::*;

pub(super) const RETAIN: i64 = 30 * 86400;
pub(super) const REQUEST_LIMIT: i64 = 2048;

pub(super) fn open(path: &Path) -> Result<Connection> {
    let db = Connection::open(path)?;
    let version = db.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))?;
    ensure!(version <= 2, "unsupported database version");
    db.execute_batch("PRAGMA journal_mode=WAL;
    PRAGMA synchronous=FULL;
    CREATE TABLE IF NOT EXISTS grants(token TEXT PRIMARY KEY, scope TEXT, role TEXT, binding TEXT);
    CREATE TABLE IF NOT EXISTS records(
      seq INTEGER PRIMARY KEY, scope TEXT NOT NULL, kind TEXT NOT NULL,
      key TEXT NOT NULL, body TEXT NOT NULL, due INTEGER, UNIQUE(scope,kind,key));
    CREATE INDEX IF NOT EXISTS timer ON records(due) WHERE due IS NOT NULL;
    CREATE INDEX IF NOT EXISTS history ON records(scope,kind,seq);
    CREATE TABLE IF NOT EXISTS events(scope TEXT, n INTEGER, body TEXT, created INTEGER, PRIMARY KEY(scope,n));
    CREATE INDEX IF NOT EXISTS by_job ON records(scope,json_extract(body,'$.job_id'),seq) WHERE kind='run';
    CREATE INDEX IF NOT EXISTS active_delivery ON records(scope,json_extract(body,'$.binding_id'),seq)
        WHERE kind='delivery' AND json_extract(body,'$.state') IN ('pending','claimed','accepted','authorized','started');
    CREATE INDEX IF NOT EXISTS retention ON events(created);
    CREATE TABLE IF NOT EXISTS streams(scope TEXT PRIMARY KEY, n INTEGER NOT NULL);
    ")?;
    if version < 2 {
        // Count existing replay keys too. These records are insert-only until
        // expiry. Keep accounting in the same transaction without scanning a
        // month of receipts on every callback.
        db.execute_batch(
            "BEGIN IMMEDIATE;
        CREATE TABLE cache_usage(scope TEXT, kind TEXT, entries INTEGER NOT NULL,
                                 PRIMARY KEY(scope,kind));
        INSERT INTO cache_usage SELECT scope,kind,count(*) FROM records
            WHERE kind IN ('request','page','cursor') GROUP BY scope,kind;
        CREATE TRIGGER cache_insert AFTER INSERT ON records
            WHEN NEW.kind IN ('request','receiver_request','page','receiver_page','cursor')
            BEGIN
                INSERT INTO cache_usage VALUES(NEW.scope,NEW.kind,1)
                ON CONFLICT(scope,kind) DO UPDATE SET entries=entries+1;
            END;
        CREATE TRIGGER cache_delete AFTER DELETE ON records
            WHEN OLD.kind IN ('request','receiver_request','page','receiver_page','cursor')
            BEGIN
                UPDATE cache_usage SET entries=entries-1 WHERE scope=OLD.scope AND kind=OLD.kind;
            END;
        PRAGMA user_version=2;
        COMMIT;",
        )?;
    }
    Ok(db)
}

/// All helpers run in the caller's transaction on the serialized writer.
pub(super) struct Store<'a> {
    pub db: &'a Connection,
    pub scope: &'a str,
    pub now: i64,
}

pub(super) fn fields(v: &V, names: &str) -> V {
    let mut out = json!({});
    for name in names.split_whitespace() {
        if !v[name].is_null() {
            out[name] = v[name].clone()
        }
    }
    out
}

impl Store<'_> {
    // Never evict a live key. Replaying it could repeat a mutation. Keep
    // receiver capacity independent of agent activity, including pagination.
    pub fn check_capacity(&self, kind: &str) -> Result<()> {
        let limit = match kind {
            "request" => REQUEST_LIMIT,
            "receiver_request" => 200_000,
            "page" | "receiver_page" => 64,
            "cursor" => 4096,
            _ => bail!("invalid"),
        };
        ensure!(
            !self
                .db
                .prepare_cached(
                    "SELECT 1 FROM cache_usage WHERE scope=? AND kind=? AND entries>=?"
                )?
                .exists(params![self.scope, kind, limit])?,
            "rate_limited"
        );
        Ok(())
    }

    pub fn find(&self, kind: &str, key: &str) -> Result<Option<V>> {
        let raw = self
            .db
            .query_row(
                "SELECT body FROM records WHERE scope=? AND kind=? AND key=?",
                params![self.scope, kind, key],
                |r| r.get::<_, String>(0),
            )
            .optional()?;
        Ok(raw.map(|s| serde_json::from_str(&s)).transpose()?)
    }

    pub fn get(&self, kind: &str, key: &str) -> Result<V> {
        self.find(kind, key)?.context("not_found")
    }

    pub fn put(&self, kind: &str, key: &str, v: &V, due: Option<i64>) -> Result<()> {
        self.db.execute(
            "INSERT INTO records(scope,kind,key,body,due) VALUES(?,?,?,?,?)
          ON CONFLICT(scope,kind,key) DO UPDATE SET body=excluded.body,due=excluded.due",
            params![self.scope, kind, key, v.to_string(), due],
        )?;
        Ok(())
    }

    pub fn delete(&self, kind: &str, key: &str) -> Result<()> {
        self.db.execute(
            "DELETE FROM records WHERE scope=? AND kind=? AND key=?",
            params![self.scope, kind, key],
        )?;
        Ok(())
    }

    pub fn rows(&self, kind: &str) -> Result<Vec<V>> {
        let mut query = self.db.prepare_cached(
            "SELECT body FROM records WHERE scope=? AND kind=? ORDER BY seq DESC",
        )?;
        let rows = query.query_map([self.scope, kind], |r| r.get::<_, String>(0))?;
        rows.map(|s| Ok(serde_json::from_str(&s?)?)).collect()
    }

    pub fn outstanding(&self) -> Result<Vec<V>> {
        let mut q=self.db.prepare_cached(
            "SELECT json_remove(body,'$.delivery','$.payload') FROM records WHERE scope=? AND kind='delivery'
             AND json_extract(body,'$.state') IN ('pending','claimed','accepted','authorized','started')
             ORDER BY seq DESC")?;
        let rows = q.query_map([self.scope], |r| r.get::<_, String>(0))?;
        rows.map(|s| Ok(serde_json::from_str(&s?)?)).collect()
    }

    pub fn event(&self, topic: &str, value: &V) -> Result<String> {
        let seq: i64 = self.db.query_row(
            "INSERT INTO streams VALUES(?,1) ON CONFLICT(scope) DO UPDATE SET n=n+1 RETURNING n",
            [self.scope],
            |r| r.get(0),
        )?;
        let mut e = fields(
            value,
            "job_id revision run_id review_id delivery_id summary",
        );
        let key = id();
        e["event_id"] = json!(key);
        e["topic"] = json!(topic);
        e["time"] = json!(timestamp(self.now));
        e["sequence"] = json!(seq);
        self.db
            .execute("INSERT INTO events VALUES(?,?,?,?)", params![
                self.scope,
                seq,
                e.to_string(),
                self.now
            ])?;
        Ok(key)
    }

    pub fn latest(&self) -> Result<i64> {
        Ok(self
            .db
            .query_row("SELECT n FROM streams WHERE scope=?", [self.scope], |r| {
                r.get(0)
            })
            .optional()?
            .unwrap_or(0))
    }

    pub fn stream(&self, grant: &str) -> String {
        digest(format!("events/{}/{grant}", self.scope))
    }

    pub fn events(&self, a: &V, grant: &str) -> Result<V> {
        let stream = self.stream(grant);
        ensure!(a["subscription_id"] == stream, "not_found");
        let latest = self.latest()?;
        let first: i64 = self.db.query_row(
            "SELECT coalesce(min(n),?) FROM events WHERE scope=?",
            params![latest + 1, self.scope],
            |r| r.get(0),
        )?;
        let start = if let Some(s) = a["cursor"].as_str() {
            let n = s
                .strip_prefix(&format!("{stream}."))
                .and_then(|n| n.parse::<i64>().ok())
                .context("invalid")?;
            ensure!(n >= first - 1, "cursor_gap");
            ensure!(n <= latest, "invalid");
            n
        } else {
            first - 1
        };
        let mut q = self
            .db
            .prepare("SELECT body FROM events WHERE scope=? AND n>? ORDER BY n LIMIT ?")?;
        let items = q
            .query_map(params![self.scope, start, limit(a)], |r| {
                r.get::<_, String>(0)
            })?
            .map(|s| Ok(serde_json::from_str::<V>(&s?)?))
            .collect::<Result<Vec<_>>>()?;
        let end = start + items.len() as i64;
        Ok(json!({"items":items,"more":end<latest,"cursor":format!("{stream}.{end}")}))
    }

    pub fn tick(&self, kind: &str, key: &str) -> Result<()> {
        match kind {
            "job" => self.fire(key),
            "delivery" => self.timeout(key),
            "review" => {
                let mut r = self.get(kind, key)?;
                if r["status"] == "pending" {
                    r["status"] = json!("expired");
                    self.event("review.updated", &r)?;
                    self.put(kind, key, &r, Some(self.now + RETAIN))
                } else {
                    self.delete(kind, key)
                }
            },
            _ => self.delete(kind, key),
        }
    }
}

pub(super) fn limit(a: &V) -> i64 {
    a["limit"].as_i64().unwrap_or(20)
}

pub(super) fn advance(db: &mut Connection, now: i64) -> Result<Option<i64>> {
    let tx = db.transaction()?;
    let mut changed = false;
    for _ in 0..128 {
        let row = tx
            .query_row(
                "SELECT scope,kind,key FROM records WHERE due<=? ORDER BY due,seq LIMIT 1",
                [now],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                },
            )
            .optional()?;
        let Some((scope, kind, key)) = row else {
            break;
        };
        Store {
            db: &tx,
            scope: &scope,
            now,
        }
        .tick(&kind, &key)?;
        changed = true;
    }
    if changed {
        tx.execute("DELETE FROM events WHERE created<=?", [now - RETAIN])?;
    }
    let due = tx.query_row(
        "SELECT min(due) FROM records WHERE due IS NOT NULL",
        [],
        |r| r.get(0),
    )?;
    tx.commit()?;
    Ok(due)
}
