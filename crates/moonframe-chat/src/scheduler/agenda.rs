//! When things run, in the user's own time: Luau has no clock or time zone.
//! Nothing here counts down, so an idle page never needs to be sent again
//! before midnight, when the page asks for the new day's.
use {
    super::*,
    chrono::{DateTime, Days, Local, NaiveDate, NaiveTime, TimeDelta, TimeZone, Utc},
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

/// When a day starts, in seconds. Where the clocks go forward at midnight
/// itself, it starts later.
fn start<Z: TimeZone>(day: NaiveDate, zone: &Z) -> Option<i64> {
    let midnight = day.and_time(NaiveTime::MIN);
    (0..4).find_map(|half| {
        let at = midnight + TimeDelta::minutes(30 * half);
        Some(zone.from_local_datetime(&at).earliest()?.timestamp())
    })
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
    let after = now.date_naive().checked_add_days(Days::new(WEEK));
    let Some(mut until) = after.and_then(|day| start(day, &zone)) else {
        return vec![];
    };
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
                start(*day, &zone).is_some_and(|start| {
                    let before = (start - first.timestamp()).max(0);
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

/// Whether resuming a job would run nothing: its one time or its end is past.
/// Resuming leaves the end as it was.
fn spent<Z: TimeZone>(job: &V, now: &DateTime<Z>) -> bool {
    [&job["plan"]["trigger"]["at"], &job["expires_at"]]
        .into_iter()
        .filter_map(parsed)
        .any(|at| at <= *now)
}

/// The job a review would make, were it approved now.
fn proposed<Z: TimeZone>(r: &V, now: &DateTime<Z>) -> V {
    let mut job = json!({"next_at":r["next_times"][0],"plan":r["plan"]});
    if let Ok(Some(ttl)) = moonframe_scheduler::wake_seconds(&r["plan"]["delivery"]) {
        let end = now.with_timezone(&Utc) + TimeDelta::seconds(ttl);
        job["expires_at"] = json!(end.to_rfc3339());
    }
    job
}

/// Adds local timestamps to inbox items first, then briefly locks shared chat
/// state only when any item references a chat to attach its `cwd`.
fn populate_inbox(items: &mut [V], shared: &Shared) {
    for item in items.iter_mut() {
        item["at"] = local(&item["time"]);
    }
    if !items.iter().any(|item| item["chat"].is_string()) {
        return;
    }
    let state = lock(shared);
    for item in items {
        if let Some(chat) = item["chat"].as_str() {
            item["cwd"] = json!(state.chat(chat).map(|c| &c.cwd));
        }
    }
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
            job["once"] = form::once(&job["plan"]["trigger"], &Local);
            job["ends"] = local(&job["expires_at"]);
            job["week"] = json!(week(job, &now));
            job["spent"] = json!(spent(job, &now));
        }
        for r in data["reviews"].as_array_mut().into_iter().flatten() {
            r["expires"] = local(&r["expires_at"]);
            r["next"] = local(&r["next_times"][0]);
            // Where it would go, for a week that shows it before it is approved.
            if r["operation"] == "create" {
                r["week"] = json!(week(&proposed(r, &now), &now));
            }
        }
        for item in data["runs"].as_array_mut().into_iter().flatten() {
            let run = &mut item["run"];
            run["due"] = local(&run["due_at"]);
        }
        if let Some(items) = data["inbox"].as_array_mut() {
            populate_inbox(items, &self.shared);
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
    fn a_proposal_shows_no_run_after_its_end() -> Result<()> {
        let now = pacific("2026-12-27T19:00:00-08:00")?;
        let mut review = json!({"next_times":["2026-12-28T03:30:00Z"],"plan":{
            "trigger":{"kind":"every","seconds":1800},
            "delivery":{"kind":"wake_conversation","expires_in":"2h"}}});
        assert_eq!(week(&proposed(&review, &now), &now).len(), 1);
        review["plan"]["delivery"] = json!({"kind":"notify"});
        let runs = week(&proposed(&review, &now), &now);
        assert_eq!(runs.len() as u64, WEEK);
        Ok(())
    }

    #[test]
    fn a_job_past_its_time_or_its_end_is_spent() -> Result<()> {
        let now = pacific("2026-12-27T19:00:00-08:00")?;
        let (past, ahead) = ("2026-12-28T02:00:00Z", "2026-12-28T04:00:00Z");
        for (at, is) in [(past, true), (ahead, false)] {
            let once = json!({"plan":{"trigger":{"kind":"at","at":at}}});
            assert_eq!(spent(&once, &now), is, "once at {at}");
            let wake = json!({"expires_at":at,"plan":{"trigger":{"kind":"every","seconds":600}}});
            assert_eq!(spent(&wake, &now), is, "ends at {at}");
        }
        let endless = json!({"plan":{"trigger":{"kind":"manual"}}});
        assert!(!spent(&endless, &now));
        Ok(())
    }

    #[test]
    fn a_day_without_a_midnight_starts_later() -> Result<()> {
        // Cairo's clocks go from 23:59 on April 29 to 1:00 on April 30, 2027.
        let zone = chrono_tz::Africa::Cairo;
        let missing = NaiveDate::from_ymd_opt(2027, 4, 30).context("day")?;
        let first = start(missing, &zone).context("start")?;
        assert_eq!(first, pacific("2027-04-30T01:00:00+03:00")?.timestamp());
        // The week that ends there, and the one that has it inside.
        for from in ["2027-04-23T12:00:00+02:00", "2027-04-27T12:00:00+02:00"] {
            let now = pacific(from)?.with_timezone(&zone);
            let next = (now + TimeDelta::minutes(5)).to_rfc3339();
            let often = json!({"kind":"every","seconds":600});
            assert_eq!(week(&job(&next, often), &now).len() as u64, WEEK, "{from}");
            let daily =
                json!({"kind":"calendar","days":"daily","time":"13:00","zone":"Africa/Cairo"});
            let next = (now + TimeDelta::hours(1)).to_rfc3339();
            assert_eq!(week(&job(&next, daily), &now).len() as u64, WEEK, "{from}");
        }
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

    #[test]
    fn populate_inbox_sets_local_time_and_cwd_for_live_chats_only() {
        let mut state = crate::State::default();
        state.chats.push(crate::Chat::starting(
            "1-1".into(),
            "shell".into(),
            "claude".into(),
            "/work/live".into(),
        ));
        let shared = std::sync::Arc::new(std::sync::Mutex::new(state));
        let mut items = vec![
            json!({"delivery_id":"d1","time":"2026-12-28T15:00:00Z","chat":"1-1"}),
            json!({"delivery_id":"d2","time":"2026-12-28T16:00:00Z","chat":"missing"}),
            json!({"delivery_id":"d3","time":"2026-12-28T17:00:00Z","title":"Reminder"}),
        ];
        populate_inbox(&mut items, &shared);
        assert!(items[0]["at"].is_object());
        assert_eq!(items[0]["cwd"], "/work/live");
        assert!(items[1]["at"].is_object());
        assert!(items[1]["cwd"].is_null());
        assert!(items[2]["at"].is_object());
        assert!(items[2].get("cwd").is_none());
    }
}
