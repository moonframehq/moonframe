use {
    super::*,
    store::{RETAIN, fields},
};

const ITEM: &str =
    "delivery_id job_id revision event_id run_id binding_id state deadline turn_id reason";
const DAY: i64 = 86400;

fn before_dispatch(d: &V) -> bool {
    DeliveryState::read(d, "state").is_some_and(DeliveryState::before_dispatch)
}
fn in_flight(d: &V) -> bool {
    DeliveryState::read(d, "state").is_some_and(DeliveryState::in_flight)
}

impl Store<'_> {
    pub fn enqueue(&self, event: &V, key: &str, delivery: &V, result: V) -> Result<()> {
        let mut d = event.clone();
        d["event_id"] = json!(key);
        d["binding_id"] = delivery["target"].clone();
        d["deadline"] = json!(timestamp(self.now + DAY));
        d["payload"] = result;
        d["delivery"] = delivery.clone();
        let state = if delivery["kind"] == "notify" {
            DeliveryState::Completed
        } else if self.find("binding", text(delivery, "target"))?.is_none() {
            DeliveryState::Blocked
        } else {
            DeliveryState::Pending
        };
        self.transition(&mut d, state)?;
        Ok(())
    }

    fn transition(&self, d: &mut V, state: DeliveryState) -> Result<V> {
        d["state"] = state.into();
        if state == DeliveryState::Unknown {
            // Retention must never silently unlock a conversation after an
            // ambiguous submission. Operator reconciliation is independent
            // of the lifetime of the delivery payload.
            self.put(
                "hold",
                text(d, "binding_id"),
                &fields(d, "delivery_id binding_id"),
                None,
            )?;
        }
        let deadline = clock::instant(text(d, "deadline"))?;
        let due = match state {
            DeliveryState::Pending => deadline,
            DeliveryState::Claimed | DeliveryState::Accepted => {
                number(d, "lease_end").min(deadline)
            },
            DeliveryState::Authorized => number(d, "start_end") + 60,
            DeliveryState::Started => {
                number(d, "start_end") + number(&d["delivery"]["limits"], "wall_seconds") + 60
            },
            DeliveryState::Blocked
            | DeliveryState::Canceled
            | DeliveryState::Completed
            | DeliveryState::Expired
            | DeliveryState::Failed
            | DeliveryState::Unknown => {
                d["payload"] = V::Null;
                d["delivery"] = V::Null;
                self.now + RETAIN
            },
        };
        if !matches!(state, DeliveryState::Claimed | DeliveryState::Accepted) {
            d["lease_id"] = V::Null;
        }
        self.put("delivery", text(d, "delivery_id"), d, Some(due))?;
        self.event("delivery.updated", d)?;
        Ok(fields(d, ITEM))
    }

    pub fn timeout(&self, key: &str) -> Result<()> {
        let mut d = self.get("delivery", key)?;
        if before_dispatch(&d) {
            let state = if clock::instant(text(&d, "deadline"))? <= self.now {
                DeliveryState::Expired
            } else {
                DeliveryState::Pending
            };
            self.transition(&mut d, state)?;
        } else if in_flight(&d) {
            self.transition(&mut d, DeliveryState::Unknown)?;
        } else {
            self.delete("delivery", key)?;
        }
        Ok(())
    }

    pub fn cancel_unissued(&self, field: &str, key: &str) -> Result<()> {
        for mut d in self.outstanding()? {
            if d[field] == key && before_dispatch(&d) {
                self.transition(&mut d, DeliveryState::Canceled)?;
            }
        }
        Ok(())
    }

    /// Withdraws the wakes of a job that no conversation has been given yet, as
    /// a newer run of it is about to queue one. Without this, runs refused by
    /// the daily limit would spend the next day's on results long out of date.
    pub fn replace_waiting(&self, job: &str) -> Result<()> {
        for waiting in self.outstanding()? {
            if waiting["job_id"] != job || !before_dispatch(&waiting) {
                continue;
            }
            // `outstanding` leaves out what is delivered, which has the kind.
            let mut d = self.get("delivery", text(&waiting, "delivery_id"))?;
            if d["delivery"]["kind"] != "wake_conversation" {
                continue;
            }
            d["reason"] = json!("Replaced by a newer run");
            self.transition(&mut d, DeliveryState::Canceled)?;
        }
        Ok(())
    }

    fn revoke(&self, key: &str) -> Result<()> {
        self.cancel_unissued("binding_id", key)?;
        self.delete("binding", key)?;
        self.db.execute(
            "DELETE FROM grants WHERE scope=? AND binding=? AND role=? AND binding!=''",
            params![self.scope, key, Role::Agent],
        )?;
        for mut j in self.rows("job")? {
            if j["plan"]["delivery"]["target"] == key && j["state"] == JobState::Active {
                j["state"] = JobState::Attention.into();
                j["revision"] = json!(number(&j, "revision") + 1);
                self.put("job", text(&j, "job_id"), &j, None)?;
                self.event("job.updated", &j)?;
            }
        }
        Ok(())
    }

    pub fn receiver(&self, name: &str, a: &V, grant: &str) -> Result<V> {
        if name == "receiver_register" {
            let mut r = fields(a, "installation_id modes background");
            if let Some(old) = self.find("receiver", "host")? {
                ensure!(old["installation_id"] == a["installation_id"], "denied");
                ensure!(
                    old["modes"] == a["modes"] && old["background"] == a["background"],
                    "conflict"
                );
                r = old;
            } else {
                r["receiver_id"] = json!(id());
                self.put("receiver", "host", &r, None)?;
            }
            return Ok(
                json!({"receiver_id":r["receiver_id"],"subscription_id":self.stream(grant),"api_version":"1"}),
            );
        }
        let receiver = self.get("receiver", "host")?;
        ensure!(receiver["receiver_id"] == a["receiver_id"], "denied");
        match name {
            "receiver_bind" => {
                let handle = text(a, "handle");
                if let Some(old) = self.find("handle", handle)? {
                    ensure!(
                        number(a, "generation") >= number(&old, "generation"),
                        "conflict"
                    );
                    let key = text(&old, "binding_id");
                    if a["generation"] == old["generation"] {
                        self.get("binding", key)?;
                        return Ok(fields(&old, "binding_id"));
                    }
                    self.revoke(key)?;
                }
                ensure!(self.rows("binding")?.len() < 100, "rate_limited");
                let key = id();
                let mut b = fields(a, "handle generation label");
                b["binding_id"] = json!(key);
                self.put("handle", handle, &b, None)?;
                self.put("binding", &key, &b, None)?;
                return Ok(fields(&b, "binding_id"));
            },
            "receiver_revoke" => {
                self.revoke(text(a, "binding_id"))?;
                return Ok(json!({"revoked":true}));
            },
            "receiver_pending" => {
                let mut pending = self
                    .outstanding()?
                    .into_iter()
                    .filter(|d| before_dispatch(d) || in_flight(d))
                    .map(|d| fields(&d, ITEM))
                    .collect::<Vec<_>>();
                pending.reverse();
                return self.page(grant, name, a, pending);
            },
            _ => {},
        }
        let key = text(a, "delivery_id");
        let mut d = self.get("delivery", key)?;
        ensure!(d["binding_id"].is_string(), "not_found");
        if name == "receiver_status" {
            let mut out = fields(&d, "dispatch_id start_by");
            out["item"] = fields(&d, ITEM);
            return Ok(out);
        }
        if name == "receiver_claim" {
            ensure!(d["state"] == DeliveryState::Pending, "busy");
            self.get("binding", text(&d, "binding_id"))?;
            ensure!(self.find("hold", text(&d, "binding_id"))?.is_none(), "busy");
            ensure!(clock::instant(text(&d, "deadline"))? > self.now, "expired");
            let first:String=self.db.query_row(
                "SELECT key FROM records WHERE scope=? AND kind='delivery'
                AND json_extract(body,'$.binding_id')=?
                AND json_extract(body,'$.state') IN ('pending','claimed','accepted','authorized','started')
                ORDER BY seq LIMIT 1",
                params![self.scope,text(&d,"binding_id")],|r|r.get(0))?;
            ensure!(first == key, "busy");
            d["lease_id"] = json!(id());
            d["lease_end"] = json!((self.now + 30).min(clock::instant(text(&d, "deadline"))?));
            let item = self.transition(&mut d, DeliveryState::Claimed)?;
            return Ok(
                json!({"lease_id":d["lease_id"],"lease_until":timestamp(number(&d,"lease_end")),"item":item}),
            );
        }
        if a["lease_id"].is_string() {
            ensure!(
                a["lease_id"] == d["lease_id"] && number(&d, "lease_end") > self.now,
                "stale_lease"
            );
            match name {
                "receiver_accept" if d["state"] == DeliveryState::Claimed => {
                    return self.transition(&mut d, DeliveryState::Accepted);
                },
                "receiver_receipt" => {
                    d["reason"] = a["reason"].clone();
                    let state = DeliveryState::read(a, "state").context("invalid_transition")?;
                    return self.transition(&mut d, state);
                },
                "receiver_authorize" if d["state"] == DeliveryState::Accepted => {
                    return self.authorize(&mut d, a);
                },
                _ => bail!("invalid_transition"),
            }
        }
        ensure!(
            name == "receiver_receipt"
                && a["dispatch_id"].is_string()
                && a["dispatch_id"] == d["dispatch_id"],
            "invalid_transition"
        );
        let state = DeliveryState::read(a, "state").context("invalid_transition")?;
        if d["state"] == state
            && d["turn_id"] == a["turn_id"]
            && d["publication_id"] == a["publication_id"]
            && d["reason"] == a["reason"]
        {
            return Ok(fields(&d, ITEM));
        }
        let wake = d["delivery"]["kind"] == "wake_conversation";
        ensure!(in_flight(&d), "invalid_transition");
        match state {
            DeliveryState::Started => {
                ensure!(
                    wake && d["state"] == DeliveryState::Authorized,
                    "invalid_transition"
                );
                d["turn_id"] = a["turn_id"].clone();
            },
            DeliveryState::Completed if wake => ensure!(
                d["state"] == DeliveryState::Started && a["turn_id"] == d["turn_id"],
                "invalid_transition"
            ),
            DeliveryState::Completed => {
                ensure!(a["publication_id"].is_string(), "invalid_transition");
                d["publication_id"] = a["publication_id"].clone();
            },
            DeliveryState::Failed | DeliveryState::Unknown | DeliveryState::Canceled => {
                ensure!(d["turn_id"] == a["turn_id"], "invalid_transition");
                d["reason"] = a["reason"].clone();
            },
            _ => bail!("invalid_transition"),
        }
        self.transition(&mut d, state)
    }

    fn authorize(&self, d: &mut V, a: &V) -> Result<V> {
        ensure!(clock::instant(text(d, "deadline"))? > self.now, "expired");
        let binding = text(a, "binding_id");
        ensure!(d["binding_id"] == binding, "denied");
        self.get("binding", binding)?;
        let job = self.get("job", text(d, "job_id"))?;
        ensure!(
            job["revision"] == a["if_revision"] && job["revision"] == d["revision"],
            "conflict"
        );
        if d["delivery"]["kind"] == "wake_conversation" {
            let budget = self.find("budget", binding)?.unwrap_or(json!({}));
            let last = number(&budget, "last");
            let count = if last / DAY == self.now / DAY {
                number(&budget, "count")
            } else {
                0
            };
            ensure!(
                count < 10 && (budget["last"].is_null() || self.now - last >= 60),
                "rate_limited"
            );
            self.put(
                "budget",
                binding,
                &json!({"count":count+1,"last":self.now}),
                Some(self.now + DAY),
            )?;
        }
        let end = (self.now + 15).min(clock::instant(text(d, "deadline"))?);
        d["dispatch_id"] = json!(id());
        d["start_end"] = json!(end);
        d["start_by"] = json!(timestamp(end));
        self.transition(d, DeliveryState::Authorized)?;
        Ok(
            json!({"dispatch_id":d["dispatch_id"],"start_by":d["start_by"],"delivery":d["delivery"],"result":d["payload"]}),
        )
    }
}
