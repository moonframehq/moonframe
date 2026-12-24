use {
    super::*,
    store::{RETAIN, fields},
};

pub(super) fn actions() -> V {
    json!([
        {"id":"reminder","version":1,"background":true,"supports_change":false,"permissions":[],
        "input_schema":{"type":"object","additionalProperties":false,"properties":{"message":{"type":"string","minLength":1,"maxLength":512}},"required":["message"]}},
        {"id":"source.latest","version":1,"background":true,"supports_change":true,"permissions":["Read one paired source"],
        "input_schema":{"type":"object","additionalProperties":false,"properties":{"source":{"type":"string","pattern":"^[A-Za-z0-9_-]{1,128}$"}},"required":["source"]}}
    ])
}

fn due(job: &V) -> Option<i64> {
    if job["state"] != "active" {
        return None;
    }
    [job["next"].as_i64(), job["expires"].as_i64()]
        .into_iter()
        .flatten()
        .min()
}

pub(super) fn summary(job: &V) -> V {
    let mut s = fields(job, "job_id revision state");
    s["title"] = job["plan"]["title"].clone();
    if job["state"] == "active"
        && let Some(t) = job["next"].as_i64()
        && job["expires"].as_i64().is_none_or(|end| t <= end)
    {
        s["next_at"] = json!(timestamp(t))
    }
    s
}

impl Store<'_> {
    fn validate_plan(&self, p: &mut V, current: &str) -> Result<()> {
        let act = &p["action"];
        let input = &act["input"];
        ensure!(
            act["version"] == 1 && input.as_object().is_some_and(|o| o.len() == 1),
            "invalid"
        );
        match text(act, "id") {
            "source.latest" => {
                self.get("source", text(input, "source"))?;
            },
            "reminder" => ensure!(
                (1..=512).contains(&text(input, "message").chars().count()),
                "invalid"
            ),
            _ => bail!("unsupported"),
        }
        let source = act["id"] == "source.latest";
        let d = &mut p["delivery"];
        ensure!(source || d["when"] == "success", "invalid");
        clock::ttl(d)?;
        if d["kind"] != "notify" {
            if d["target"] == "current" {
                d["target"] = json!(current)
            }
            let key = text(d, "target");
            ensure!(current.is_empty() || key == current, "denied");
            self.get("binding", key)?;
            let r = self.get("receiver", "host")?;
            ensure!(
                r["modes"]
                    .as_array()
                    .is_some_and(|m| m.contains(&d["kind"])),
                "unsupported"
            );
        }
        let trigger = &p["trigger"];
        let next = clock::next(trigger, self.now, self.now)?;
        if trigger["kind"] == "at" {
            ensure!(
                next.is_some() && p["delivery"]["mode"] != "repeat",
                "invalid"
            )
        }
        if let (Some(t), Some(ttl)) = (next, clock::ttl(&p["delivery"])?) {
            ensure!(t <= self.now + ttl, "invalid")
        }
        Ok(())
    }

    pub fn propose(&self, name: &str, a: &V, current: &str) -> Result<V> {
        let mut p = match name {
            "schedule_watch" => json!({"title":a["title"],"action":a["action"],
                "trigger":{"kind":"every","seconds":a["interval_seconds"]},"baseline":"from_activation","missed":"latest",
                "delivery":{"kind":"wake_conversation","target":a["target"],"when":"changed","mode":a["mode"],
                            "instruction":a["instruction"],"expires_in":a["expires_in"],"limits":a["limits"]}}),
            "schedule_propose" => a["plan"].clone(),
            _ => V::Null,
        };
        ensure!(p.to_string().len() <= 32768, "invalid");
        let target = if a["replace"].is_object() {
            &a["replace"]
        } else {
            a
        };
        let operation = if !p.is_null() {
            if target["job_id"].is_string() {
                "edit"
            } else {
                "create"
            }
        } else {
            name.trim_start_matches("schedule_")
        };
        let pending:i64=self.db.query_row(
            "SELECT count(*) FROM records WHERE scope=? AND kind='review' AND json_extract(body,'$.status')='pending'",
            [self.scope],|r|r.get(0))?;
        ensure!(pending < 100, "rate_limited");
        let key = id();
        let mut r = json!({"review_id":key,"status":"pending","operation":operation,"expires_at":timestamp(self.now+600),
                         "permissions":[],"warnings":[],"similar":[],"next_times":[]});
        if operation != "create" {
            let j = self.get("job", text(target, "job_id"))?;
            ensure!(
                j["state"] != "deleted" && j["revision"] == target["if_revision"],
                "conflict"
            );
            if operation == "resume" {
                ensure!(j["state"] == "paused", "conflict")
            }
            if matches!(operation, "pause" | "run_now") {
                ensure!(j["state"] == "active", "conflict")
            }
            if !current.is_empty() && j["plan"]["delivery"]["target"].is_string() {
                ensure!(j["plan"]["delivery"]["target"] == current, "denied");
            }
            r["job_id"] = j["job_id"].clone();
            r["revision"] = j["revision"].clone();
            if p.is_null() {
                p = j["plan"].clone()
            }
        }
        if !matches!(operation, "delete" | "pause") {
            self.validate_plan(&mut p, current)?;
            let mut t = self.now;
            let end = clock::ttl(&p["delivery"])?.map(|ttl| self.now + ttl);
            let mut times = vec![];
            for _ in 0..3 {
                let Some(n) = clock::next(&p["trigger"], t, t)? else {
                    break;
                };
                if end.is_some_and(|end| n > end) {
                    break;
                }
                times.push(timestamp(n));
                t = n;
            }
            r["next_times"] = json!(times);
        }
        let mut permissions = vec![format!("Deliver via {}", text(&p["delivery"], "kind"))];
        if p["action"]["id"] == "source.latest" {
            permissions.push(format!("Read {}", text(&p["action"]["input"], "source")))
        }
        r["permissions"] = json!(permissions);
        let similar: Vec<_> = self
            .rows("job")?
            .into_iter()
            .filter(|j| {
                j["state"] == "active"
                    && j["plan"]["action"] == p["action"]
                    && j["job_id"] != r["job_id"]
            })
            .take(100)
            .map(|j| j["job_id"].clone())
            .collect();
        if !similar.is_empty() {
            r["warnings"] = json!(["An active job already uses this action."])
        }
        r["similar"] = json!(similar);
        if p["delivery"]["kind"] == "wake_conversation" {
            r["warnings"].as_array_mut().context("invalid")?.push(json!("One agent turn per wake. Up to 10 per binding per UTC day, at least 60 seconds apart."));
        }
        if let Some(binding) = p["delivery"]["target"].as_str()
            && let Some(target) = self.find("binding", binding)?
        {
            r["permissions"]
                .as_array_mut()
                .context("invalid")?
                .push(json!(format!("Target: {}", text(&target, "label"))));
        }
        r["plan"] = p;
        self.put("review", &key, &r, Some(self.now + 600))?;
        self.event("review.updated", &r)?;
        Ok(r)
    }

    pub fn decide(&self, key: &str, approve: bool) -> Result<V> {
        let mut r = self.get("review", key)?;
        if r["status"] != "pending" {
            return Ok(r);
        }
        let op = text(&r, "operation").to_owned();
        let create = op == "create";
        let job_key = if create {
            id()
        } else {
            text(&r, "job_id").to_string()
        };
        let mut j = if create {
            json!({"job_id":job_key,"revision":0})
        } else {
            self.get("job", &job_key)?
        };
        let mut p = r["plan"].clone();
        r["status"] = if !approve {
            json!("declined")
        } else if self.now >= clock::instant(text(&r, "expires_at"))? {
            json!("expired")
        } else if (!create && j["revision"] != r["revision"])
            || (matches!(op.as_str(), "pause" | "run_now") && j["state"] != "active")
            || (!matches!(op.as_str(), "pause" | "delete")
                && self.validate_plan(&mut p, "").is_err())
        {
            json!("stale")
        } else {
            if create {
                let count:i64=self.db.query_row("SELECT count(*) FROM records WHERE scope=? AND kind='job' AND json_extract(body,'$.state')!='deleted'",[self.scope],|r|r.get(0))?;
                ensure!(count < 512, "rate_limited");
            }
            if op == "run_now" {
                r["run_id"] = json!(self.execute(&mut j, self.now)?);
            } else {
                if !create {
                    self.cancel_unissued("job_id", &job_key)?;
                }
                j["revision"] = json!(number(&j, "revision") + 1);
                j["state"] = json!(match op.as_str() {
                    "pause" => "paused",
                    "delete" => "deleted",
                    _ => "active",
                });
                j["plan"] = p.clone();
                if j["state"] == "active" {
                    if op != "resume" {
                        j["expires"] = json!(clock::ttl(&p["delivery"])?.map(|ttl| self.now + ttl));
                        j["version"] = V::Null;
                        if p["action"]["id"] == "source.latest"
                            && p["baseline"] != "include_existing"
                        {
                            j["version"] = self
                                .get("source", text(&p["action"]["input"], "source"))?["version"]
                                .clone();
                        }
                    }
                    j["next"] = json!(clock::next(&p["trigger"], self.now, self.now)?);
                }
            }
            self.save_job(&j)?;
            r["job_id"] = json!(job_key);
            r["revision"] = j["revision"].clone();
            json!("approved")
        };
        self.put("review", key, &r, Some(self.now + RETAIN))?;
        self.event("review.updated", &r)?;
        Ok(r)
    }

    fn save_job(&self, j: &V) -> Result<()> {
        let timer = if j["state"] == "deleted" {
            Some(self.now + RETAIN)
        } else {
            due(j)
        };
        self.put("job", text(j, "job_id"), j, timer)?;
        self.event("job.updated", j)?;
        Ok(())
    }

    pub fn fire(&self, key: &str) -> Result<()> {
        let mut j = self.get("job", key)?;
        if j["state"] == "deleted" {
            return self.delete("job", key);
        }
        let at = number(&j, "next");
        if j["expires"]
            .as_i64()
            .is_some_and(|t| t < self.now || (t == self.now && at != t))
        {
            j["state"] = json!("expired");
        } else {
            let p = j["plan"].clone();
            if p["missed"] != "skip" || self.now - at < 60 {
                self.execute(&mut j, at)?;
            }
            j["next"] = json!(clock::next(&p["trigger"], at, self.now)?);
            if j["next"].is_null() && j["state"] == "active" {
                j["state"] = json!("disarmed")
            }
        }
        self.save_job(&j)
    }

    fn execute(&self, j: &mut V, at: i64) -> Result<String> {
        let p = j["plan"].clone();
        let d = &p["delivery"];
        let input = &p["action"]["input"];
        let (state, result) = if p["action"]["id"] == "source.latest" {
            match self.find("source", text(input, "source"))? {
                Some(s) => {
                    let changed = j["version"] != s["version"];
                    j["version"] = s["version"].clone();
                    (
                        if changed {
                            "changed"
                        } else {
                            "unchanged"
                        },
                        s["result"].clone(),
                    )
                },
                None => ("failed", json!({"error":"source unavailable"})),
            }
        } else {
            ("unchanged", input.clone())
        };
        let run_id = id();
        let mut run = fields(j, "job_id revision");
        run["state"] = json!(state);
        run["run_id"] = json!(run_id);
        run["due_at"] = json!(timestamp(at));
        run["finished_at"] = json!(timestamp(self.now));
        run["delivery_ids"] = json!([]);
        let matches = match text(d, "when") {
            "success" => state != "failed",
            "failure" => state == "failed",
            _ => state == "changed",
        };
        let mut e = fields(&run, "job_id revision run_id");
        let delivery = id();
        if matches {
            e["delivery_id"] = json!(delivery)
        }
        let event = self.event(
            if state == "changed" {
                "action.changed"
            } else {
                "run.finished"
            },
            &e,
        )?;
        if state == "changed" {
            self.event("run.finished", &e)?;
        }
        if matches {
            run["delivery_ids"] = json!([delivery]);
            if d["kind"] == "notify" {
                self.put(
                    "inbox",
                    &delivery,
                    &json!({"title":p["title"],"time":timestamp(self.now),"result":result}),
                    Some(self.now + RETAIN),
                )?;
            }
            self.enqueue(&e, &event, d, result)?;
            if d["mode"] == "once" {
                j["state"] = json!("disarmed")
            }
        }
        self.put("run", &run_id, &run, Some(self.now + RETAIN))?;
        Ok(run_id)
    }
}
