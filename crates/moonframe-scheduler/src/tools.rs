use {
    super::*,
    store::{RETAIN, fields, limit},
};

impl Store<'_> {
    // Version 1 shared pages and replay keys across roles. Leave old entries
    // in place until their original expiry. Callers still verify the grant
    // through the page tag or the grant-specific request key.
    fn cached(&self, kind: &str, key: &str) -> Result<Option<V>> {
        let entry = self.find(kind, key)?;
        if entry.is_none()
            && let Some(legacy) = kind.strip_prefix("receiver_")
        {
            return self.find(legacy, key);
        }
        Ok(entry)
    }

    fn page_kind(name: &str) -> &'static str {
        if name == "receiver_pending" {
            "receiver_page"
        } else {
            "page"
        }
    }

    // serde_json's preserve_order feature can be enabled by another crate.
    // Pagination and retries must not depend on the order of object keys.
    fn page_filter(a: &V) -> V {
        let mut filter = a.clone();
        filter["cursor"] = V::Null;
        filter["limit"] = V::Null;
        filter
    }

    fn page_tag(grant: &str, name: &str, a: &V) -> String {
        let mut filter = Self::page_filter(a);
        filter.sort_all_objects();
        digest(format!("{grant}:{name}:{filter}"))
    }

    fn verify_page(stored: &V, grant: &str, name: &str, args: &V) -> Result<()> {
        if stored["tag"] == Self::page_tag(grant, name, args) {
            return Ok(());
        }
        // Live cursors written before normalization retain the original tag.
        let filter = Self::page_filter(args);
        ensure!(
            stored["tag"] == digest(format!("{grant}:{name}:{filter}")),
            "denied"
        );
        Ok(())
    }

    // A client can fetch the same page twice. Keep one immutable snapshot,
    // with an offset in the cursor rather than copying its tail on every read.
    pub fn page(&self, grant: &str, name: &str, a: &V, items: Vec<V>) -> Result<V> {
        let size = limit(a) as usize;
        let mut out = json!({"items":items.get(..size).unwrap_or(&items)});
        if items.len() <= size {
            return Ok(out);
        }
        let key = id();
        let tag = Self::page_tag(grant, name, a);
        let kind = Self::page_kind(name);
        self.check_capacity(kind)?;
        self.put(
            kind,
            &key,
            &json!({"tag":tag,"items":items}),
            Some(self.now + 300),
        )?;
        out["next_cursor"] = json!(format!("{key}.{size}"));
        Ok(out)
    }

    // History is append-only. An indexed seek keeps even years of minute
    // schedules out of memory. Delivery status is live at the time of read.
    fn runs(&self, grant: &str, a: &V) -> Result<V> {
        let job = text(a, "job_id");
        self.get("job", job)?;
        let mut bound = i64::MAX;
        if let Some(cursor) = a["cursor"].as_str() {
            let c = self.get("cursor", cursor)?;
            Self::verify_page(&c, grant, "schedule_runs", a)?;
            bound = number(&c, "bound");
        }
        let mut q = self.db.prepare_cached(
            "SELECT seq,body FROM records WHERE scope=? AND kind='run'
             AND json_extract(body,'$.job_id')=? AND seq<? ORDER BY seq DESC LIMIT ?",
        )?;
        let mut rows = q.query(params![self.scope, job, bound, limit(a) + 1])?;
        let mut items = vec![];
        let mut out = json!({});
        while let Some(row) = rows.next()? {
            if items.len() as i64 == limit(a) {
                let key = id();
                let tag = Self::page_tag(grant, "schedule_runs", a);
                self.check_capacity("cursor")?;
                self.put(
                    "cursor",
                    &key,
                    &json!({"tag":tag,"bound":bound}),
                    Some(self.now + 300),
                )?;
                out["next_cursor"] = json!(key);
                break;
            }
            bound = row.get(0)?;
            let run: V = serde_json::from_str(&row.get::<_, String>(1)?)?;
            let mut deliveries = vec![];
            if let Some(key) = run["delivery_ids"][0].as_str()
                && let Some(d) = self.find("delivery", key)?
            {
                deliveries.push(fields(&d, "delivery_id state deadline reason"));
            }
            items.push(json!({"run":run,"deliveries":deliveries}));
        }
        out["items"] = V::Array(items);
        Ok(out)
    }

    /// A job as a list has it: with when it last ran, so that a page of jobs
    /// need not read each one's history.
    fn listed(&self, job: &V) -> Result<V> {
        let mut summary = jobs::summary(job);
        let last: Option<Option<String>> = self
            .db
            .prepare_cached(
                "SELECT json_extract(body,'$.finished_at') FROM records WHERE scope=? AND kind='run'
                 AND json_extract(body,'$.job_id')=? ORDER BY seq DESC LIMIT 1",
            )?
            .query_row(params![self.scope, text(job, "job_id")], |row| row.get(0))
            .optional()?;
        if let Some(last) = last.flatten() {
            summary["last_at"] = json!(last);
        }
        Ok(summary)
    }

    fn list(&self, grant: &str, name: &str, a: &V) -> Result<V> {
        let items = match name {
            "schedule_actions" => jobs::actions().as_array().context("invalid")?.clone(),
            "schedule_list" => self
                .rows("job")?
                .iter()
                .filter(|j| a["state"].is_null() || a["state"] == j["state"])
                .map(|j| self.listed(j))
                .collect::<Result<_>>()?,
            _ => bail!("unsupported"),
        };
        self.page(grant, name, a, items)
    }

    pub fn call(&self, grant: &str, current: &str, name: &str, a: &V) -> Result<V> {
        if name == "schedule_events" {
            return self.events(a, grant);
        }
        if name == "schedule_runs" {
            return self.runs(grant, a);
        }
        if let Some(cursor) = a["cursor"].as_str() {
            let (key, offset) = cursor.split_once('.').context("invalid")?;
            let start = offset
                .parse::<usize>()
                .map_err(|_| anyhow::anyhow!("invalid"))?;
            let snapshot = self
                .cached(Self::page_kind(name), key)?
                .context("not_found")?;
            Self::verify_page(&snapshot, grant, name, a)?;
            let items = snapshot["items"].as_array().context("invalid")?;
            ensure!(start < items.len(), "invalid");
            let end = (start + limit(a) as usize).min(items.len());
            let mut out = json!({"items":items[start..end]});
            if end < items.len() {
                out["next_cursor"] = json!(format!("{key}.{end}"));
            }
            if name == "schedule_actions" {
                self.targets(&mut out, grant, current)?;
            }
            return Ok(out);
        }
        // Reads never enter the replay cache, even if a future schema
        // permits an optional request ID on a read.
        match name {
            "schedule_get" => return self.detail(text(a, "job_id")),
            "schedule_review" => {
                return Ok(jobs::shown(self.get("review", text(a, "review_id"))?));
            },
            "schedule_list" => return self.list(grant, name, a),
            "schedule_actions" => {
                let mut page = self.list(grant, name, a)?;
                self.targets(&mut page, grant, current)?;
                return Ok(page);
            },
            "receiver_pending" | "receiver_status" => return self.receiver(name, a, grant),
            _ => {},
        }
        let receiver = name.starts_with("receiver_");
        let kind = if receiver {
            "receiver_request"
        } else {
            "request"
        };
        let cache_key = digest(format!("{grant}/{name}/{}", text(a, "request_id")));
        let mut normalized = a.clone();
        normalized.sort_all_objects();
        let fingerprint = digest(normalized.to_string());
        if let Some(cached) = self.cached(kind, &cache_key)? {
            // Honor replay keys issued by builds that preserved insertion order.
            ensure!(
                cached["hash"] == fingerprint || cached["hash"] == digest(a.to_string()),
                "request_reused"
            );
            if name == "receiver_authorize" {
                let d = self.get("delivery", text(a, "delivery_id"))?;
                ensure!(
                    d["state"] == DeliveryState::Authorized && number(&d, "start_end") > self.now,
                    "expired"
                );
                self.get("binding", text(a, "binding_id"))?;
                return Ok(
                    json!({"dispatch_id":d["dispatch_id"],"start_by":d["start_by"],"delivery":d["delivery"],"result":d["payload"]}),
                );
            }
            if matches!(name, "receiver_accept" | "receiver_claim") {
                let d = self.get("delivery", text(a, "delivery_id"))?;
                ensure!(
                    d["lease_id"].is_string()
                        && cached["lease_id"] == d["lease_id"]
                        && number(&d, "lease_end") > self.now,
                    "stale_lease"
                );
            }
            return Ok(cached["response"].clone());
        }
        ensure!(a["request_id"].is_string(), "invalid");
        self.check_capacity(kind)?;
        let data = if receiver {
            self.receiver(name, a, grant)?
        } else {
            jobs::shown(self.propose(name, a, current)?)
        };
        let mut cache = json!({"hash":fingerprint});
        if name != "receiver_authorize" {
            cache["response"] = data.clone();
        }
        if name == "receiver_claim" {
            cache["lease_id"] = data["lease_id"].clone()
        }
        if name == "receiver_accept" {
            cache["lease_id"] = a["lease_id"].clone()
        }
        self.put(kind, &cache_key, &cache, Some(self.now + RETAIN + 86400))?;
        Ok(data)
    }

    pub fn detail(&self, key: &str) -> Result<V> {
        let j = self.get("job", key)?;
        Ok(json!({"job":jobs::summary(&j),"plan":j["plan"]}))
    }

    fn targets(&self, page: &mut V, grant: &str, current: &str) -> Result<()> {
        page["subscription_id"] = json!(self.stream(grant));
        page["api_version"] = json!("1");
        page["streams"] = self.stream_sources()?;
        let Some(receiver) = self.find("receiver", "host")? else {
            page["targets"] = json!([]);
            return Ok(());
        };
        let mut targets = vec![];
        for b in self.rows("binding")? {
            if !current.is_empty() && b["binding_id"] != current {
                continue;
            }
            let target = if current.is_empty() {
                text(&b, "binding_id")
            } else {
                "current"
            };
            targets.push(json!({
                "target": target,
                "label": b["label"],
                "modes": receiver["modes"],
                "background": receiver["background"]
            }));
        }
        page["targets"] = V::Array(targets);
        Ok(())
    }

    fn operator_list(&self, kind: &str, args: &V) -> Result<V> {
        let mut q = self.db.prepare(
            "SELECT body FROM records WHERE scope=? AND kind=?
             AND (?!='review' OR json_extract(body,'$.status')='pending')
             ORDER BY seq DESC LIMIT 20 OFFSET ?",
        )?;
        let offset = number(args, "offset").max(0);
        let items = q
            .query_map(params![self.scope, kind, kind, offset], |r| {
                r.get::<_, String>(0)
            })?
            .map(|s| Ok(serde_json::from_str::<V>(&s?)?))
            .collect::<Result<Vec<_>>>()?;
        Ok(V::Array(items))
    }

    // A receiver can restart between authorization and its first receipt.
    // Read both sides of the transition to an unknown outcome atomically.
    fn guarded_handles(&self) -> Result<V> {
        let mut q = self.db.prepare_cached(
            "SELECT json_extract(body,'$.handle') FROM records
             WHERE scope=?1 AND kind='binding' AND key IN (
               SELECT key FROM records WHERE scope=?1 AND kind='hold'
               UNION ALL
               SELECT json_extract(body,'$.binding_id') FROM records
               WHERE scope=?1 AND kind='delivery'
                 AND json_extract(body,'$.state') IN ('authorized','started')
             )",
        )?;
        let handles = q.query_map([self.scope], |r| r.get::<_, String>(0))?;
        Ok(json!(handles.collect::<rusqlite::Result<Vec<_>>>()?))
    }

    /// Local operator channel only, never listed to an MCP client.
    pub fn admin(&self, operation: &str, a: &V) -> Result<V> {
        let key = text(a, "id");
        match operation {
            "grant" => {
                let role = Role::grant(text(a, "role")).context("invalid")?;
                let current = text(a, "current");
                if !current.is_empty() {
                    self.get("binding", current)?;
                }
                let token = format!("{}{}", id(), id());
                let hash = digest(&token);
                self.db
                    .execute("INSERT INTO grants VALUES(?,?,?,?)", params![
                        hash, self.scope, role, current
                    ])?;
                Ok(json!({"token":token,"grant_id":hash}))
            },
            "revoke" => {
                self.db.execute(
                    "DELETE FROM grants WHERE scope=? AND token=? AND role!=?",
                    params![self.scope, key, Role::Admin],
                )?;
                Ok(json!({"revoked":true}))
            },
            "reviews" => self.operator_list("review", a),
            "review" => self.get("review", key),
            "approve" | "decline" => self.decide(key, operation == "approve"),
            "guards" => self.guarded_handles(),
            "holds" => Ok(json!(self.rows("hold")?)),
            "release_hold" => {
                let binding = text(a, "binding_id");
                let hold = self.get("hold", binding)?;
                ensure!(hold["delivery_id"] == key, "conflict");
                self.delete("hold", binding)?;
                self.event("delivery.updated", &hold)?;
                Ok(json!({"released":true}))
            },
            "inbox" => self.operator_list("inbox", a),
            "publish" | "snapshot" => {
                ensure!(
                    !key.is_empty()
                        && key.len() <= 128
                        && key
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-')),
                    "invalid"
                );
                ensure!(
                    a["result"].is_object() && a["result"].to_string().len() <= 32768,
                    "invalid"
                );
                // Publishers without their own monotonic clock can commit a
                // full snapshot. Equal content must survive refresh and restart
                // without causing another wake.
                let mut snapshot;
                let a = if operation == "snapshot" {
                    let old = self.find("source", key)?;
                    if let Some(old) = &old
                        && old["result"] == a["result"]
                    {
                        return Ok(json!({"source":key,"version":old["version"]}));
                    }
                    let last = old.or(self.find("withdrawn", key)?);
                    snapshot = a.clone();
                    snapshot["version"] =
                        json!(last.as_ref().map_or(1, |v| number(v, "version") + 1));
                    &snapshot
                } else {
                    a
                };
                let version = number(a, "version");
                ensure!((1..=9007199254740991).contains(&version), "invalid");
                if let Some(old) = self.find("source", key)? {
                    ensure!(
                        number(&old, "version") < version
                            || (old["version"] == version && old["result"] == a["result"]),
                        "conflict"
                    );
                }
                if let Some(previous) = self.find("withdrawn", key)? {
                    ensure!(version > number(&previous, "version"), "conflict");
                    self.delete("withdrawn", key)?;
                }
                self.put("source", key, &fields(a, "result version"), None)?;
                Ok(json!({"source":key,"version":version}))
            },
            "streams" => self.set_streams(a),
            "stream" => self.publish_event(a),
            "withdraw" => {
                self.withdraw(key)?;
                Ok(json!({"removed":true}))
            },
            _ if operation.starts_with("jobs_") => self.plugin_jobs(operation, a),
            _ => bail!("unsupported"),
        }
    }
}
