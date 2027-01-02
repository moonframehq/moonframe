use {
    super::*,
    moonkit_schedule::{Claim, Phase, State, UnixMillis},
    store::{RETAIN, fields},
};

pub(super) fn actions() -> V {
    json!([
        {"id":"reminder","version":1,"background":true,"supports_change":false,"permissions":[],
        "input_schema":{"type":"object","additionalProperties":false,"properties":{"message":{"type":"string","minLength":1,"maxLength":512}},"required":["message"]}},
        {"id":"source.latest","version":1,"background":true,"supports_change":true,"permissions":["Read one paired source"],
        "input_schema":{"type":"object","additionalProperties":false,"properties":{"source":{"type":"string","maxLength":200,"pattern":"^([A-Za-z0-9_-]{1,128}|event:[A-Za-z0-9._:-]+/[A-Za-z0-9._-]+)$",
            "description":"A paired source, or one listed in `streams`: events a plugin publishes"}},"required":["source"]}}
    ])
}

fn due(job: &V) -> Option<i64> {
    if job["state"] != JobState::Active {
        return None;
    }
    [job["next"].as_i64(), job["expires"].as_i64()]
        .into_iter()
        .flatten()
        .min()
}

/// A review as an agent gets it: its `package`, and whether that is another
/// than was approved, are for the app alone.
pub(super) fn shown(mut review: V) -> V {
    if let Some(review) = review.as_object_mut() {
        review.remove("package");
        review.remove("taken_over");
    }
    review
}

pub(super) fn summary(job: &V) -> V {
    let mut s = fields(job, "job_id revision state");
    s["title"] = job["plan"]["title"].clone();
    if job["state"] == JobState::Active
        && let Some(t) = job["next"].as_i64()
        && job["expires"].as_i64().is_none_or(|end| t <= end)
    {
        s["next_at"] = json!(timestamp(t))
    }
    if let Some(t) = job["expires"].as_i64() {
        s["expires_at"] = json!(timestamp(t))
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
                let source = text(input, "source");
                // The host publishes only streams something watches, so one
                // may have no snapshot before its first review.
                match plugin_events::stream(source) {
                    Some(stream) => ensure!(self.has_stream(stream)?, "not_found"),
                    None => drop(self.get("source", source)?),
                }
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
        let ttl = clock::ttl(d)?;
        self.validate_target(d, current)?;
        let next = clock::next(p, self.now)?;
        if p["trigger"]["kind"] == "at" {
            ensure!(
                next.is_some() && p["delivery"]["mode"] != "repeat",
                "invalid"
            )
        }
        if let (Some(t), Some(ttl)) = (next, ttl) {
            ensure!(t <= self.now + ttl, "invalid")
        }
        Ok(())
    }

    fn validate_target(&self, d: &mut V, current: &str) -> Result<()> {
        if d["kind"] == "notify" {
            return Ok(());
        }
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
        let operation = if p.is_null() {
            Operation::parse(name.trim_start_matches("schedule_")).context("invalid")?
        } else if target["job_id"].is_string() {
            Operation::Edit
        } else {
            Operation::Create
        };
        let pending:i64=self.db.query_row(
            "SELECT count(*) FROM records WHERE scope=? AND kind='review' AND json_extract(body,'$.status')='pending'",
            [self.scope],|r|r.get(0))?;
        ensure!(pending < 100, "rate_limited");
        let key = id();
        let mut r = json!({"review_id":key,"status":V::from(ReviewStatus::Pending),"operation":V::from(operation),"expires_at":timestamp(self.now+600),
                         "permissions":[],"warnings":[],"similar":[],"next_times":[]});
        let mut approved = None;
        if operation != Operation::Create {
            let j = self.get("job", text(target, "job_id"))?;
            ensure!(
                j["state"] != JobState::Deleted && j["revision"] == target["if_revision"],
                "conflict"
            );
            if operation == Operation::Resume {
                ensure!(j["state"] == JobState::Paused, "conflict")
            }
            if matches!(operation, Operation::Pause | Operation::RunNow) {
                ensure!(j["state"] == JobState::Active, "conflict")
            }
            if !current.is_empty() && j["plan"]["delivery"]["target"].is_string() {
                ensure!(j["plan"]["delivery"]["target"] == current, "denied");
            }
            r["job_id"] = j["job_id"].clone();
            r["revision"] = j["revision"].clone();
            if p.is_null() {
                p = j["plan"].clone()
            }
            approved = Some(j);
        }
        if !matches!(operation, Operation::Delete | Operation::Pause) {
            self.validate_plan(&mut p, current)?;
            let end = clock::ttl(&p["delivery"])?.map(|ttl| self.now + ttl);
            let times = clock::trigger(&p)?
                .upcoming(UnixMillis::from_secs(self.now))
                .map(UnixMillis::as_secs)
                .take_while(|&t| end.is_none_or(|end| t <= end))
                .take(3)
                .map(timestamp)
                .collect::<Vec<_>>();
            r["next_times"] = json!(times);
        }
        let mut permissions = vec![format!("Deliver via {}", text(&p["delivery"], "kind"))];
        if p["action"]["id"] == "source.latest" {
            let source = text(&p["action"]["input"], "source");
            let package = self.package(source)?;
            permissions.push(plugin_events::permission(source, &package));
            if let Some(approved) = approved
                && approved["plan"]["action"] == p["action"]
                && approved["package"] != package
            {
                r["taken_over"] = json!(true);
                r["warnings"] = json!([
                    "These events come from another plugin than the one you approved before."
                ]);
            }
            if package.is_string() {
                r["package"] = package;
            }
        }
        r["permissions"] = json!(permissions);
        let similar: Vec<_> = self
            .rows("job")?
            .into_iter()
            .filter(|j| {
                j["state"] == JobState::Active
                    && j["plan"]["action"] == p["action"]
                    && j["job_id"] != r["job_id"]
            })
            .take(100)
            .map(|j| j["job_id"].clone())
            .collect();
        if !similar.is_empty() {
            let warnings = r["warnings"].as_array_mut().context("invalid")?;
            warnings.push(json!("An active job already uses this action."))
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
        if r["status"] != ReviewStatus::Pending {
            return Ok(r);
        }
        let status = self.apply_review(&mut r, approve)?;
        r["status"] = status.into();
        self.put("review", key, &r, Some(self.now + RETAIN))?;
        self.event("review.updated", &r)?;
        Ok(r)
    }

    fn apply_review(&self, r: &mut V, approve: bool) -> Result<ReviewStatus> {
        if !approve {
            return Ok(ReviewStatus::Declined);
        }
        if self.now >= clock::instant(text(r, "expires_at"))? {
            return Ok(ReviewStatus::Expired);
        }
        let op = Operation::read(r, "operation").context("invalid")?;
        let mut job = if op == Operation::Create {
            json!({"job_id":id(),"revision":0})
        } else {
            self.get("job", text(r, "job_id"))?
        };
        if op != Operation::Create && job["revision"] != r["revision"] {
            return Ok(ReviewStatus::Stale);
        }
        if matches!(op, Operation::Pause | Operation::RunNow) && job["state"] != JobState::Active {
            return Ok(ReviewStatus::Stale);
        }
        let mut plan = r["plan"].clone();
        if !matches!(op, Operation::Pause | Operation::Delete)
            && self.validate_plan(&mut plan, "").is_err()
        {
            return Ok(ReviewStatus::Stale);
        }
        if !matches!(op, Operation::Pause | Operation::Delete | Operation::RunNow) {
            let source = text(&plan["action"]["input"], "source");
            if self.package(source)? != r["package"] {
                return Ok(ReviewStatus::Stale);
            }
            job["package"] = r["package"].clone();
        }
        if op == Operation::RunNow {
            r["run_id"] = json!(self.execute(&mut job, self.now)?);
        } else {
            self.revise_job(&mut job, op, plan)?;
        }
        self.save_job(&job)?;
        r["job_id"] = job["job_id"].take();
        r["revision"] = job["revision"].take();
        Ok(ReviewStatus::Approved)
    }

    fn revise_job(&self, job: &mut V, op: Operation, plan: V) -> Result<()> {
        if op == Operation::Create {
            let count: i64 = self.db.query_row(
                "SELECT count(*) FROM records WHERE scope=? AND kind='job' AND json_extract(body,'$.state')!='deleted'",
                [self.scope], |row| row.get(0)
            )?;
            ensure!(count < 512, "rate_limited");
        } else {
            self.cancel_unissued("job_id", text(job, "job_id"), None)?;
        }
        job["revision"] = json!(number(job, "revision") + 1);
        job["plan"] = plan;
        job["state"] = match op {
            Operation::Pause => JobState::Paused,
            Operation::Delete => JobState::Deleted,
            Operation::Create | Operation::Edit | Operation::Resume | Operation::RunNow => {
                JobState::Active
            },
        }
        .into();
        if job["state"] != JobState::Active {
            return Ok(());
        }
        job["next"] = json!(clock::next(&job["plan"], self.now)?);
        if op == Operation::Resume {
            return Ok(());
        }
        job["expires"] = json!(clock::ttl(&job["plan"]["delivery"])?.map(|ttl| self.now + ttl));
        let plan = &job["plan"];
        job["version"] =
            if plan["action"]["id"] == "source.latest" && plan["baseline"] != "include_existing" {
                self.get("source", text(&plan["action"]["input"], "source"))?["version"].take()
            } else {
                V::Null
            };
        Ok(())
    }

    fn save_job(&self, j: &V) -> Result<()> {
        let timer = if j["state"] == JobState::Deleted {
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
        if j["state"] == JobState::Deleted {
            return self.delete("job", key);
        }
        let trigger = clock::trigger(&j["plan"])?;
        let mut timing = clock::timing(&j);
        let now = UnixMillis::from_secs(self.now);
        match timing.claim(&trigger, clock::missed(&j["plan"]), now) {
            Claim::Idle | Claim::Skipped { .. } => {},
            Claim::Expired => {
                j["state"] = JobState::Expired.into();
                return self.save_job(&j);
            },
            Claim::Run { scheduled_at } => {
                self.execute(&mut j, scheduled_at.as_secs())?;
                timing.finish(&trigger, Phase::Scheduled, now);
            },
        }
        j["next"] = json!(timing.next_at.map(UnixMillis::as_secs));
        // A run that delivered once has disarmed the job already.
        if timing.state == State::Done && j["state"] == JobState::Active {
            j["state"] = JobState::Disarmed.into()
        }
        self.save_job(&j)
    }

    fn run_action(&self, job: &mut V) -> Result<(RunState, V)> {
        let action = &job["plan"]["action"];
        if action["id"] != "source.latest" {
            return Ok((RunState::Unchanged, action["input"].clone()));
        }
        let key = text(&action["input"], "source");
        if let Some(why) = self.taken_over(job, key)? {
            return Ok((RunState::Failed, json!({"error":why})));
        }
        let Some(mut source) = self.find("source", key)? else {
            return Ok((RunState::Failed, json!({"error":self.unavailable(key)?})));
        };
        let changed = job["version"] != source["version"];
        if changed
            && plugin_events::stream(key).is_some()
            && let Some(seen) = job["version"].as_i64()
        {
            source["result"]["new_events"] = json!(number(&source, "version") - seen);
        }
        job["version"] = source["version"].take();
        let state = if changed {
            RunState::Changed
        } else {
            RunState::Unchanged
        };
        Ok((state, source["result"].take()))
    }

    fn execute(&self, j: &mut V, at: i64) -> Result<String> {
        let (state, result) = self.run_action(j)?;
        let p = &j["plan"];
        let d = &p["delivery"];
        let run_id = id();
        let mut run = fields(j, "job_id revision");
        run["state"] = state.into();
        run["run_id"] = json!(run_id);
        run["due_at"] = json!(timestamp(at));
        run["finished_at"] = json!(timestamp(self.now));
        run["delivery_ids"] = json!([]);
        if state == RunState::Failed {
            run["summary"] = result["error"].clone();
        }
        let matches = match text(d, "when") {
            "success" => state != RunState::Failed,
            "failure" => state == RunState::Failed,
            _ => state == RunState::Changed,
        };
        let mut e = fields(&run, "job_id revision run_id");
        let delivery = id();
        if matches {
            e["delivery_id"] = json!(delivery)
        }
        let event = self.event(
            if state == RunState::Changed {
                "action.changed"
            } else {
                "run.finished"
            },
            &e,
        )?;
        if state == RunState::Changed {
            self.event("run.finished", &e)?;
        }
        if matches {
            run["delivery_ids"] = json!([delivery]);
            if d["kind"] == "notify" {
                self.put(
                    "inbox",
                    &delivery,
                    &json!({
                        "delivery_id": delivery,
                        "job_id": run["job_id"],
                        "title": p["title"],
                        "time": timestamp(self.now),
                        "result": result,
                    }),
                    Some(self.now + RETAIN),
                )?;
            }
            // Of the wakes only the clock repeats, the newest is enough: those
            // the daily limit refused would spend the next day's on old
            // results. Distinct changes are distinct news, though, and each
            // run asked for by hand counts.
            if d["kind"] == "wake_conversation"
                && d["when"] != "changed"
                && p["trigger"]["kind"] != "manual"
            {
                let job = text(&run, "job_id");
                self.cancel_unissued("job_id", job, Some("Replaced by a newer run"))?;
            }
            self.enqueue(&e, &event, d, result)?;
            if d["mode"] == "once" {
                j["state"] = JobState::Disarmed.into()
            }
        }
        self.put("run", &run_id, &run, Some(self.now + RETAIN))?;
        Ok(run_id)
    }
}
