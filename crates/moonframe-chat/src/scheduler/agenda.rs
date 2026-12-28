//! When things run, in the user's own time: Luau has no clock or time zone.
//! Nothing here counts down, so an idle page never needs to be sent again
//! before midnight, when the page asks for the new day's.
use {
    super::*,
    chrono::{DateTime, Days, Local, NaiveTime, TimeZone, Utc},
};

const WEEK: u64 = 7;
/// Closer together than this, a day of the week shows a job once.
const OFTEN: i64 = 8 * 3600;

fn moment<Z: TimeZone>(at: DateTime<Utc>, zone: &Z) -> V
where
    Z::Offset: std::fmt::Display,
{
    let at = at.with_timezone(zone);
    json!({
        "day":at.format("%Y-%m-%d").to_string(),
        "date":at.format("%b %-d").to_string(),
        "weekday":at.format("%a").to_string(),
        "time":at.format("%-I:%M").to_string(),
        "half":at.format("%p").to_string(),
    })
}

fn parsed(time: &V) -> Option<DateTime<Utc>> {
    let at = DateTime::parse_from_rfc3339(time.as_str()?).ok()?;
    Some(at.with_timezone(&Utc))
}

fn local(time: &V) -> V {
    parsed(time).map_or(V::Null, |at| moment(at, &Local))
}

/// Today and the six days after it.
fn days<Z: TimeZone>(now: &DateTime<Z>) -> Vec<V> {
    (0..WEEK)
        .filter_map(|n| now.date_naive().checked_add_days(Days::new(n)))
        .map(|day| {
            json!({
                "id":day.format("%Y-%m-%d").to_string(),
                "label":day.format("%A, %B %-d").to_string(),
                "short":day.format("%a").to_string(),
                "number":day.format("%-d").to_string(),
            })
        })
        .collect()
}

/// A job's runs within the week that starts at `now`, oldest first.
fn week<Z: TimeZone>(job: &V, now: &DateTime<Z>) -> Vec<V>
where
    Z::Offset: std::fmt::Display,
{
    let zone = now.timezone();
    let Some(first) = parsed(&job["next_at"]) else {
        return vec![];
    };
    let Some(end) = now
        .date_naive()
        .checked_add_days(Days::new(WEEK))
        .and_then(|day| {
            zone.from_local_datetime(&day.and_time(NaiveTime::MIN))
                .earliest()
        })
    else {
        return vec![];
    };
    let mut until = end.timestamp();
    if let Some(expires) = parsed(&job["expires_at"]) {
        until = until.min(expires.timestamp() + 1);
    }
    let every = job["plan"]["trigger"]["seconds"].as_i64();
    if let Some(seconds) = every.filter(|seconds| (1..OFTEN).contains(seconds)) {
        let from = first.with_timezone(&zone).date_naive();
        return from
            .iter_days()
            .take(WEEK as usize)
            .take_while(|day| {
                // The day's first run, which may come after the last there is.
                let start = zone.from_local_datetime(&day.and_time(NaiveTime::MIN));
                start.earliest().is_some_and(|start| {
                    let before = (start.timestamp() - first.timestamp()).max(0);
                    let runs = (before + seconds - 1) / seconds;
                    first.timestamp() + runs * seconds < until
                })
            })
            .map(|day| json!({"day":day.format("%Y-%m-%d").to_string(),"often":true}))
            .collect();
    }
    moonframe_scheduler::upcoming(&job["plan"], first.timestamp(), until, 32)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|at| DateTime::from_timestamp(at, 0))
        .map(|at| moment(at, &zone))
        .collect()
}

impl Worker {
    /// Adds each job's plan, last run and times, and the days they fall on.
    pub(super) fn agenda(&mut self, rpc: &mut Rpc, data: &mut V) -> Result<()> {
        let now = Local::now();
        data["days"] = json!(days(&now));
        let jobs = data["jobs"].as_array_mut().context("Missing jobs")?;
        self.plans
            .retain(|id, _| jobs.iter().any(|j| j["job_id"] == **id));
        for job in jobs {
            let id = string(job, "job_id")?.to_owned();
            job["plan"] = self.plan(rpc, &id, &job["revision"])?;
            if let Some(binding) = job["plan"]["delivery"]["target"].as_str() {
                let chat = self.target(binding).ok();
                let state = lock(&self.shared);
                job["cwd"] = json!(chat.as_deref().and_then(|id| Some(&state.chat(id)?.cwd)));
                job["chat"] = json!(chat);
            }
            job["last"] = local(&job["last_at"]);
            job["next"] = local(&job["next_at"]);
            job["ends"] = local(&job["expires_at"]);
            job["week"] = json!(week(job, &now));
        }
        for r in data["reviews"].as_array_mut().into_iter().flatten() {
            r["expires"] = local(&r["expires_at"]);
            r["next"] = local(&r["next_times"][0]);
            // Where it would go, for a week that shows it before it is approved.
            if r["operation"] == "create" {
                let job = json!({"next_at":r["next_times"][0],"plan":r["plan"]});
                r["week"] = json!(week(&job, &now));
            }
        }
        for item in data["runs"].as_array_mut().into_iter().flatten() {
            let run = &mut item["run"];
            run["due"] = local(&run["due_at"]);
        }
        for item in data["inbox"].as_array_mut().into_iter().flatten() {
            item["at"] = local(&item["time"]);
        }
        Ok(())
    }

    fn plan(&mut self, rpc: &mut Rpc, id: &str, revision: &V) -> Result<V> {
        if let Some((of, plan)) = self.plans.get(id)
            && of == revision
        {
            return Ok(plan.clone());
        }
        let mut detail = rpc.call("schedule_get", json!({"job_id":id}))?;
        let plan = detail["plan"].take();
        // The job may have changed since it was listed: kept as what it is.
        let of = detail["job"]["revision"].take();
        self.plans.insert(id.to_owned(), (of, plan.clone()));
        Ok(plan)
    }
}

#[cfg(test)]
mod tests {
    use {super::*, chrono::FixedOffset};

    fn pacific(at: &str) -> Result<DateTime<FixedOffset>> {
        Ok(DateTime::parse_from_rfc3339(at)?)
    }

    fn job(next: &str, trigger: V) -> V {
        json!({"next_at":next,"plan":{"trigger":trigger}})
    }

    #[test]
    fn times_are_the_users_own() -> Result<()> {
        let now = pacific("2026-12-27T19:00:00-08:00")?;
        let at = parsed(&json!("2026-12-28T04:30:00Z")).context("time")?;
        assert_eq!(
            moment(at, &now.timezone()),
            json!({"day":"2026-12-27","date":"Dec 27","weekday":"Sun","time":"8:30","half":"PM"})
        );
        let days = days(&now);
        assert_eq!(days[0]["id"], "2026-12-27");
        assert_eq!(days[1]["label"], "Monday, December 28");
        assert_eq!(days[6]["number"], "2");
        Ok(())
    }

    #[test]
    fn a_week_holds_the_runs_of_its_seven_days() -> Result<()> {
        let now = pacific("2026-12-27T19:00:00-08:00")?;
        let daily = json!({"kind":"calendar","days":"daily","time":"17:00","zone":"UTC"});
        let mut daily = job("2026-12-28T17:00:00Z", daily);
        let shown = week(&daily, &now);
        let of = |runs: &[V]| runs.iter().map(|r| r["day"].clone()).collect::<Vec<_>>();
        assert_eq!(of(&shown).first(), Some(&json!("2026-12-28")));
        assert_eq!(of(&shown).last(), Some(&json!("2027-01-02")));
        assert_eq!(shown[0]["time"], "9:00");

        // None after its wakes end, nor for a job that will not run.
        daily["expires_at"] = json!("2026-12-29T17:00:00Z");
        assert_eq!(of(&week(&daily, &now)), ["2026-12-28", "2026-12-29"]);
        daily["next_at"] = V::Null;
        assert!(week(&daily, &now).is_empty());
        Ok(())
    }

    #[test]
    fn a_frequent_job_shows_once_a_day() -> Result<()> {
        let now = pacific("2026-12-27T19:00:00-08:00")?;
        let mut often = job(
            "2026-12-28T03:10:00Z",
            json!({"kind":"every","seconds":600}),
        );
        let runs = week(&often, &now);
        assert_eq!(runs.len() as u64, WEEK);
        assert!(runs.iter().all(|r| r["often"] == true));
        often["expires_at"] = json!("2026-12-28T20:00:00Z");
        assert_eq!(week(&often, &now).len(), 2);

        // One that ends after midnight, before it would run again.
        let mut last = job(
            "2026-12-28T07:00:00Z",
            json!({"kind":"every","seconds":6 * 3600}),
        );
        last["expires_at"] = json!("2026-12-28T08:30:00Z");
        assert_eq!(week(&last, &now).len(), 1);
        last["expires_at"] = json!("2026-12-28T13:00:00Z");
        assert_eq!(week(&last, &now).len(), 2);
        Ok(())
    }
}
