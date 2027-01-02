//! Jobs of plugins: times at which the app sends a plugin a message. They are
//! the operator's alone (`jobs_*` on the admin channel), for the app, which
//! knows who asks and what the user allowed. No agent's tool reaches them,
//! and they start no agent.
//!
//! Nothing here sets the service's timer. A run matters only while the app is
//! open to do it, so [`Store::take`] works out what is due when the app asks,
//! and tells it when to ask again.
use {
    super::*,
    moonkit_schedule::{Claim, Missed, Phase, State, Timing, Trigger, UnixMillis},
    rusqlite::Row,
    store::RETAIN,
};

/// How long a plugin has to end a run.
pub(super) const RUN_SECONDS: i64 = 600;
/// How long after each failed attempt the next comes. After the last there is
/// none.
pub(super) const RETRY_AFTER: &[i64] = &[60, 300, 900, 3600];
/// How often a run is begun at most.
const ATTEMPTS: usize = RETRY_AFTER.len() + 1;
const MAX_NAME: usize = 64;
const MAX_DATA: usize = 16 * 1024;
const MAX_ERROR: usize = 300;
/// Jobs a mod may have.
const MAX_JOBS: i64 = 32;
/// Those of a plugin that may still run, whatever mods it brings, and rows kept
/// of it, with those that are over or deleted. One plugin can't use up the
/// room of the others.
pub(super) const MAX_THEIRS: i64 = 50;
pub(super) const MAX_ROWS: i64 = 250;
/// Jobs that may still run, of all plugins: the user sees each of them.
pub(super) const MAX_LIVE: i64 = 200;
/// Deleted ones shown to the user, the newest first: each was deleted by hand.
pub(super) const MAX_DELETED: i64 = 1000;
/// Runs handed out at once, which with their data fit one answer.
const MAX_TAKEN: usize = 32;
pub(super) const RUNS_KEPT: i64 = 20;
/// Those over fill what the live ones leave. All of it fits one message to a
/// mod, which has 10,000 values, and one answer, which has 1 MiB.
const RUNS_LISTED: i64 = 3;
/// A run this late says so.
const LATE: i64 = 60;

/// Whose message it is.
struct Owner<'a> {
    /// The plugin's package, as another plugin may have its name.
    plugin: &'a str,
    module: &'a str,
}

struct Job {
    seq: i64,
    plan: V,
    state: PluginJobState,
    paused: bool,
    next: Option<i64>,
}

/// A job that may still run: it has times to come, or a run is not over.
const LIVE: &str = "(j.state='active' OR (j.state='done' AND EXISTS
    (SELECT 1 FROM plugin_runs r WHERE r.job=j.seq AND r.at IS NOT NULL)))";
const JOB: &str = "seq,plan,state,paused,next";
/// A job whose runs may be handed out: neither paused nor withheld.
const RUNS: &str =
    "j.scope=?1 AND j.paused=0 AND j.withheld IS NULL AND j.state IN ('active','done')";

fn job(row: &Row<'_>) -> rusqlite::Result<(i64, String, String, bool, Option<i64>)> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
    ))
}

impl Job {
    fn read(row: (i64, String, String, bool, Option<i64>)) -> Result<Self> {
        let (seq, plan, state, paused, next) = row;
        Ok(Self {
            seq,
            plan: serde_json::from_str(&plan)?,
            state: PluginJobState::parse(&state).context("invalid")?,
            paused,
            next,
        })
    }
}

fn required<'a>(a: &'a V, key: &str) -> Result<&'a str> {
    let value = text(a, key);
    ensure!(!value.is_empty() && value.len() <= 512, "invalid");
    Ok(value)
}

fn owner(a: &V) -> Result<Owner<'_>> {
    Ok(Owner {
        plugin: required(a, "plugin")?,
        module: required(a, "mod")?,
    })
}

fn name(a: &V) -> Result<&str> {
    let name = text(a, "name");
    let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.');
    ensure!(
        (1..=MAX_NAME).contains(&name.len()) && name.bytes().all(plain),
        "invalid"
    );
    Ok(name)
}

/// Whether a process of this number runs, whoever's it is.
fn runs(process: i64) -> bool {
    let process = i32::try_from(process).ok();
    let process = process.and_then(rustix::process::Pid::from_raw);
    process.is_some_and(|process| {
        rustix::process::test_kill_process(process) != Err(rustix::io::Errno::SRCH)
    })
}

/// The first time of a plan that is new. One that is over is refused.
fn first(trigger: &Trigger, now: i64) -> Result<i64> {
    if let Trigger::At { at } = trigger {
        ensure!(at.as_secs() > now - LATE, "expired");
        return Ok(at.as_secs());
    }
    let next = trigger.next_after(UnixMillis::from_secs(now), None);
    Ok(next.context("invalid")?.as_secs())
}

impl Store<'_> {
    pub(super) fn plugin_jobs(&self, operation: &str, a: &V) -> Result<V> {
        let mut out = match operation {
            "jobs_roster" => self.roster(a)?,
            "jobs_schedule" => self.schedule(a)?,
            "jobs_cancel" => self.cancel(a)?,
            "jobs_take" => self.take(a)?,
            "jobs_end" => self.end(a)?,
            "jobs_control" => self.control(a)?,
            "jobs_list" => self.plugin_jobs_listed()?,
            "jobs_deleted" => self.deleted()?,
            _ => bail!("unsupported"),
        };
        out["wake"] = json!(self.soonest()?);
        Ok(out)
    }

    /// The packages that may have jobs now. The others' stop, and are dropped
    /// if they stay away, but for what the user paused or deleted: the plugin
    /// may be back, and their word is kept. `reopen`: the process `app` just
    /// began, so what one before it was doing is not being done. Another copy
    /// of the app may still run, and its runs go on.
    fn roster(&self, a: &V) -> Result<V> {
        ensure!(a["plugins"].is_array(), "invalid");
        let plugins = a["plugins"].to_string();
        self.db.execute(
            "UPDATE plugin_jobs SET withheld=?2 WHERE scope=?1 AND withheld IS NULL
             AND plugin NOT IN (SELECT value FROM json_each(?3))",
            params![self.scope, self.now, plugins],
        )?;
        self.db.execute(
            "UPDATE plugin_jobs SET withheld=NULL WHERE scope=?1 AND withheld IS NOT NULL
             AND plugin IN (SELECT value FROM json_each(?2))",
            params![self.scope, plugins],
        )?;
        // Not one with a run that is not over: it goes on, however long ago.
        self.forget(
            &format!(
                "scope=?1 AND paused=0 AND state!='deleted' AND (withheld<=?2
                 OR (state IN ('done','canceled') AND NOT {LIVE} AND updated<=?2))"
            ),
            params![self.scope, self.now - RETAIN],
        )?;
        if a["reopen"] == true {
            let gone = self.left_behind(a["app"].as_i64())?;
            let last = "state='failed',at=NULL,error='The app quit before it ended.'";
            for (which, end) in [
                ("attempt<?3 AND NOT last", "state='waiting',at=?2"),
                ("(attempt>=?3 OR last)", last),
            ] {
                self.db.execute(
                    &format!(
                        "UPDATE plugin_runs SET {end},updated=?2 WHERE state='running'
                         AND {which}
                         AND job IN (SELECT seq FROM plugin_jobs WHERE scope=?1)
                         AND (app IS NULL OR app IN (SELECT value FROM json_each(?4)))"
                    ),
                    params![self.scope, self.now, ATTEMPTS as i64, gone],
                )?;
            }
        }
        Ok(json!({}))
    }

    /// The processes runs were handed to that do not do them, as JSON: they are
    /// gone, or had the number `app` has now. Where another program got the
    /// number of one that quit, the run is over when its time is.
    fn left_behind(&self, app: Option<i64>) -> Result<String> {
        let mut q = self.db.prepare_cached(
            "SELECT DISTINCT r.app FROM plugin_runs r JOIN plugin_jobs j ON j.seq=r.job
             WHERE j.scope=? AND r.state='running' AND r.app IS NOT NULL",
        )?;
        let mut gone = q
            .query_map([self.scope], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<i64>>>()?;
        gone.retain(|process| Some(*process) == app || !runs(*process));
        Ok(json!(gone).to_string())
    }

    /// Drops the jobs `which` names, with their runs.
    fn forget(&self, which: &str, params: impl rusqlite::Params) -> Result<()> {
        let mut q = self
            .db
            .prepare_cached(&format!("SELECT seq FROM plugin_jobs j WHERE {which}"))?;
        // Read first: which are live depends on the runs.
        let jobs = q
            .query_map(params, |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<i64>>>()?;
        for job in jobs {
            self.db
                .execute("DELETE FROM plugin_runs WHERE job=?", [job])?;
            self.db
                .execute("DELETE FROM plugin_jobs WHERE seq=?", [job])?;
        }
        Ok(())
    }

    fn job_of(&self, by: &Owner<'_>, name: &str) -> Result<Option<Job>> {
        self.db
            .query_row(
                &format!(
                    "SELECT {JOB} FROM plugin_jobs WHERE scope=? AND plugin=? AND mod=? AND name=?"
                ),
                params![self.scope, by.plugin, by.module, name],
                job,
            )
            .optional()?
            .map(Job::read)
            .transpose()
    }

    fn save_plugin_job(&self, job: &Job) -> Result<()> {
        self.db.execute(
            "UPDATE plugin_jobs SET plan=?,state=?,paused=?,next=?,updated=? WHERE seq=?",
            params![
                job.plan.to_string(),
                job.state.as_str(),
                job.paused,
                job.next,
                self.now,
                job.seq
            ],
        )?;
        Ok(())
    }

    fn schedule(&self, a: &V) -> Result<V> {
        let (by, name) = (owner(a)?, name(a)?);
        let plan = json!({"trigger":a["trigger"],"missed":a["missed"],"data":a["data"]});
        ensure!(plan.to_string().len() <= MAX_DATA, "invalid");
        ensure!(
            plan["missed"] == "latest" || plan["missed"] == "skip",
            "invalid"
        );
        let trigger = clock::trigger(&plan)?;
        ensure!(trigger != Trigger::Manual, "invalid");
        let (mut job, changed) = match self.job_of(&by, name)? {
            // Until the user allows it again, whatever it is now.
            Some(old) if old.state == PluginJobState::Deleted => bail!("denied"),
            Some(old) if old.plan == plan && old.state != PluginJobState::Canceled => (old, false),
            // Only what it carries changed: the times stay, and one whose only
            // time is over does not run again.
            Some(old)
                if old.plan["trigger"] == plan["trigger"]
                    && matches!(old.state, PluginJobState::Active | PluginJobState::Done) =>
            {
                (old, true)
            },
            old => {
                let next = Some(first(&trigger, self.now)?);
                let over = !matches!(&old, Some(old) if old.state == PluginJobState::Active);
                if over {
                    self.make_room(&by, old.as_ref().map(|old| old.seq))?;
                }
                let (seq, paused) = match old {
                    Some(old) => {
                        self.start_over(old.seq)?;
                        (old.seq, old.paused)
                    },
                    None => (self.insert_plugin_job(&by, name)?, false),
                };
                let state = PluginJobState::Active;
                let plan = V::Null;
                (
                    Job {
                        seq,
                        plan,
                        state,
                        paused,
                        next,
                    },
                    true,
                )
            },
        };
        if changed {
            job.plan = plan;
            self.save_plugin_job(&job)?;
        }
        Ok(json!({
            "changed": changed,
            "state": V::from(job.state),
            "paused": job.paused,
            "next": job.next,
        }))
    }

    /// Has the runs of the times the job `seq` had come no more: one that
    /// waits for another attempt is over, and one that goes on gets no other.
    fn start_over(&self, seq: i64) -> Result<()> {
        self.db.execute(
            "UPDATE plugin_runs SET state='failed',at=NULL,updated=?2
             WHERE job=?1 AND state='waiting'",
            params![seq, self.now],
        )?;
        self.db.execute(
            "UPDATE plugin_runs SET last=1 WHERE job=?1 AND state='running'",
            [seq],
        )?;
        Ok(())
    }

    fn insert_plugin_job(&self, by: &Owner<'_>, name: &str) -> Result<i64> {
        self.db.execute(
            "INSERT INTO plugin_jobs(scope,plugin,mod,name,plan,state,updated)
             VALUES(?,?,?,?,'null','active',?)",
            params![self.scope, by.plugin, by.module, name, self.now],
        )?;
        Ok(self.db.last_insert_rowid())
    }

    /// Refuses one more job than a mod, its plugin or all of them may have
    /// (`full` for the last), and drops those over that are in its way.
    /// `again` is the one asked for anew, if it is known: it counts as the one
    /// it becomes.
    fn make_room(&self, by: &Owner<'_>, again: Option<i64>) -> Result<()> {
        let count = |which: &str, params: &[&dyn rusqlite::ToSql]| -> Result<i64> {
            let sql = format!(
                "SELECT count(*) FROM plugin_jobs j WHERE scope=?1 AND seq IS NOT ?2 {which}"
            );
            Ok(self.db.query_row(&sql, params, |r| r.get(0))?)
        };
        let all: &[&dyn rusqlite::ToSql] = &[&self.scope, &again];
        let theirs: &[&dyn rusqlite::ToSql] = &[&self.scope, &again, &by.plugin];
        let own: &[&dyn rusqlite::ToSql] = &[&self.scope, &again, &by.plugin, &by.module];
        let active = count("AND plugin=?3 AND mod=?4 AND state='active'", own)?;
        ensure!(active < MAX_JOBS, "rate_limited");
        let live = count(&format!("AND plugin=?3 AND {LIVE}"), theirs)?;
        ensure!(live < MAX_THEIRS, "rate_limited");

        let rows = || count("AND plugin=?3", theirs);
        let over = rows()? - MAX_ROWS;
        if over >= 0 {
            // Not what the user deleted or paused: their word is kept.
            self.forget(
                &format!(
                    "scope=?1 AND seq IS NOT ?2 AND plugin=?3 AND state!='deleted' AND paused=0
                     AND NOT {LIVE}
                     ORDER BY updated,seq LIMIT ?4"
                ),
                params![self.scope, again, by.plugin, over + 1],
            )?;
            ensure!(rows()? < MAX_ROWS, "rate_limited");
        }

        let live = || count(&format!("AND {LIVE}"), all);
        let over = live()? - MAX_LIVE;
        if over >= 0 {
            // A plugin that is off or gone asks again as it is back. What the
            // user paused stays, as that would be lost.
            self.forget(
                &format!(
                    "scope=?1 AND seq IS NOT ?2 AND withheld IS NOT NULL AND paused=0 AND {LIVE}
                     ORDER BY withheld,seq LIMIT ?3"
                ),
                params![self.scope, again, over + 1],
            )?;
            ensure!(live()? < MAX_LIVE, "full");
        }
        Ok(())
    }

    fn cancel(&self, a: &V) -> Result<V> {
        let (by, name) = (owner(a)?, name(a)?);
        let Some(mut job) = self.job_of(&by, name)? else {
            return Ok(json!({"changed":false}));
        };
        // The user's word stays, and there is nothing else to take back.
        if job.state == PluginJobState::Deleted {
            return Ok(json!({"changed":false}));
        }
        if !job.paused {
            self.forget("seq=?1", [job.seq])?;
            return Ok(json!({"changed":true}));
        }
        // Scheduled again, it is still paused: only the user goes on with it.
        self.db
            .execute("DELETE FROM plugin_runs WHERE job=?", [job.seq])?;
        job.state = PluginJobState::Canceled;
        job.next = None;
        self.save_plugin_job(&job)?;
        Ok(json!({"changed":true}))
    }

    /// Every run to do now, each counted as begun by the process `app`.
    fn take(&self, a: &V) -> Result<V> {
        let app = a["app"].as_i64();
        self.time_out()?;
        let mut runs = self.again(app)?;
        let mut q = self.db.prepare_cached(&format!(
            "SELECT {JOB} FROM plugin_jobs j WHERE {RUNS} AND state='active' AND next<=?2
             AND NOT EXISTS (SELECT 1 FROM plugin_runs r WHERE r.job=j.seq AND r.at IS NOT NULL)
             ORDER BY next,seq LIMIT ?3"
        ))?;
        let room = MAX_TAKEN.saturating_sub(runs.len());
        let due = q
            .query_map(params![self.scope, self.now, room as i64], job)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for row in due {
            if let Some(run) = self.begin(Job::read(row)?, app)? {
                runs.push(run);
            }
        }
        let runs = runs
            .into_iter()
            .map(|run| self.told(run))
            .collect::<Result<Vec<_>>>()?;
        Ok(json!({"runs":runs}))
    }

    /// Runs the plugin did not end in time count as failed.
    fn time_out(&self) -> Result<()> {
        let mut q = self.db.prepare_cached(
            "SELECT r.seq,r.attempt FROM plugin_runs r JOIN plugin_jobs j ON j.seq=r.job
             WHERE j.scope=? AND r.state='running' AND r.at<=?",
        )?;
        let late = q
            .query_map(params![self.scope, self.now], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?
            .collect::<rusqlite::Result<Vec<(i64, i64)>>>()?;
        for (seq, attempt) in late {
            self.failed(seq, attempt, "It did not end in time.")?;
        }
        Ok(())
    }

    /// Begins the runs whose next attempt is due.
    fn again(&self, app: Option<i64>) -> Result<Vec<i64>> {
        let mut q = self.db.prepare_cached(&format!(
            "SELECT r.seq FROM plugin_runs r JOIN plugin_jobs j ON j.seq=r.job
             WHERE {RUNS} AND r.state='waiting' AND r.at<=?2 ORDER BY r.at,r.seq LIMIT ?3"
        ))?;
        let runs = q
            .query_map(params![self.scope, self.now, MAX_TAKEN as i64], |r| {
                r.get(0)
            })?
            .collect::<rusqlite::Result<Vec<i64>>>()?;
        for run in &runs {
            self.db.execute(
                "UPDATE plugin_runs SET state='running',attempt=attempt+1,at=?2,updated=?3,
                 app=?4 WHERE seq=?1",
                params![run, self.now + RUN_SECONDS, self.now, app],
            )?;
        }
        Ok(runs)
    }

    /// Begins the newest run `job` missed, or skips it as its plan says.
    fn begin(&self, mut job: Job, app: Option<i64>) -> Result<Option<i64>> {
        let trigger = clock::trigger(&job.plan)?;
        let now = UnixMillis::from_secs(self.now);
        let mut timing = Timing {
            state: State::Active,
            next_at: job.next.map(UnixMillis::from_secs),
            running: None,
            expires_at: None,
        };
        let missed = if job.plan["missed"] == "skip" {
            clock::missed(&job.plan)
        } else {
            Missed::Latest
        };
        let due = match timing.claim(&trigger, missed, now) {
            Claim::Run { scheduled_at } => {
                timing.finish(&trigger, Phase::Scheduled, now);
                Some(scheduled_at.as_secs())
            },
            Claim::Idle | Claim::Skipped { .. } | Claim::Expired => None,
        };
        job.next = timing.next_at.map(UnixMillis::as_secs);
        if timing.state != State::Active {
            job.state = PluginJobState::Done;
        }
        self.save_plugin_job(&job)?;
        let Some(due) = due else {
            return Ok(None);
        };
        self.db.execute(
            "INSERT INTO plugin_runs(run,job,state,due,attempt,at,updated,app)
             VALUES(?,?,'running',?,1,?,?,?)",
            params![id(), job.seq, due, self.now + RUN_SECONDS, self.now, app],
        )?;
        let run = self.db.last_insert_rowid();
        // Here, as every run passes, however those before it ended.
        self.db.execute(
            "DELETE FROM plugin_runs WHERE job=?1 AND at IS NULL AND seq NOT IN
             (SELECT seq FROM plugin_runs WHERE job=?1 ORDER BY seq DESC LIMIT ?2)",
            params![job.seq, RUNS_KEPT],
        )?;
        Ok(Some(run))
    }

    /// What the plugin is told of a run.
    fn told(&self, run: i64) -> Result<V> {
        let (mut told, due, plan) = self.db.query_row(
            "SELECT j.plugin,j.mod,j.name,r.run,r.due,r.attempt,j.plan
             FROM plugin_runs r JOIN plugin_jobs j ON j.seq=r.job WHERE r.seq=?",
            [run],
            |r| {
                let due: i64 = r.get(4)?;
                let told = json!({
                    "plugin": r.get::<_, String>(0)?, "mod": r.get::<_, String>(1)?,
                    "name": r.get::<_, String>(2)?, "run": r.get::<_, String>(3)?,
                    "due": due, "attempt": r.get::<_, i64>(5)?,
                });
                Ok((told, due, r.get::<_, String>(6)?))
            },
        )?;
        let late = self.now - due;
        if late >= LATE {
            told["late"] = json!(late);
        }
        told["data"] = serde_json::from_str::<V>(&plan)?["data"].take();
        Ok(told)
    }

    /// Notes that attempt `attempt` of the run `seq` failed, and when the
    /// next is.
    fn failed(&self, seq: i64, attempt: i64, error: &str) -> Result<()> {
        let plain = |c: char| {
            if c.is_control() {
                ' '
            } else {
                c
            }
        };
        let error: String = error.chars().take(MAX_ERROR).map(plain).collect();
        let again = usize::try_from(attempt - 1)
            .ok()
            .and_then(|attempt| RETRY_AFTER.get(attempt))
            .map(|after| self.now + after);
        let last: bool =
            self.db
                .query_row("SELECT last FROM plugin_runs WHERE seq=?", [seq], |r| {
                    r.get(0)
                })?;
        let again = again.filter(|_| !last);
        let state = match again {
            Some(_) => PluginRunState::Waiting,
            None => PluginRunState::Failed,
        };
        self.db.execute(
            "UPDATE plugin_runs SET state=?2,at=?3,error=?4,updated=?5 WHERE seq=?1",
            params![seq, state.as_str(), again, error, self.now],
        )?;
        Ok(())
    }

    /// The plugin says how a run went. Said again, it changes nothing. A run
    /// done is done, whichever attempt did it; one that failed says which, as a
    /// late word of the one before must not end the one that works on it now.
    fn end(&self, a: &V) -> Result<V> {
        let by = owner(a)?;
        let found = self
            .db
            .query_row(
                "SELECT r.seq,r.state,r.attempt FROM plugin_runs r
                 JOIN plugin_jobs j ON j.seq=r.job
                 WHERE j.scope=? AND j.plugin=? AND j.mod=? AND r.run=? AND j.withheld IS NULL",
                params![self.scope, by.plugin, by.module, text(a, "run")],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get(2)?)),
            )
            .optional()?;
        let (seq, state, attempt) = found.context("not_found")?;
        let state = PluginRunState::parse(&state).context("invalid")?;
        let open = matches!(state, PluginRunState::Running | PluginRunState::Waiting);
        if a["ok"] == true && open {
            self.db.execute(
                "UPDATE plugin_runs SET state='done',at=NULL,error=NULL,updated=?2 WHERE seq=?1",
                params![seq, self.now],
            )?;
        }
        if a["ok"] != true {
            let of = a["attempt"].as_i64().context("invalid")?;
            if of == attempt && state == PluginRunState::Running {
                self.failed(seq, attempt, text(a, "error"))?;
            }
        }
        Ok(json!({}))
    }

    /// What the user does to a job, whoever's it is.
    fn control(&self, a: &V) -> Result<V> {
        let (by, name) = (owner(a)?, name(a)?);
        let mut job = self.job_of(&by, name)?.context("not_found")?;
        let deleted = job.state == PluginJobState::Deleted;
        ensure!(deleted == (text(a, "action") == "allow"), "invalid");
        match text(a, "action") {
            "pause" => job.paused = true,
            "resume" => {
                job.paused = false;
                // What it missed meanwhile is not made up for, but for a job
                // that has no other time.
                let trigger = clock::trigger(&job.plan)?;
                let missed = job.next.is_some_and(|next| next <= self.now);
                if missed && !matches!(trigger, Trigger::At { .. }) {
                    job.next = Some(first(&trigger, self.now)?);
                }
            },
            "delete" => {
                self.db
                    .execute("DELETE FROM plugin_runs WHERE job=?", [job.seq])?;
                job.state = PluginJobState::Deleted;
                job.paused = false;
                job.next = None;
            },
            // Goes on with a job they deleted. One whose only time has passed is
            // forgotten, so that the plugin may ask for another.
            "allow" => {
                let Ok(next) = first(&clock::trigger(&job.plan)?, self.now) else {
                    self.forget("seq=?1", [job.seq])?;
                    return Ok(json!({}));
                };
                self.make_room(&by, Some(job.seq))?;
                job.state = PluginJobState::Active;
                job.next = Some(next);
            },
            _ => bail!("invalid"),
        }
        self.save_plugin_job(&job)?;
        Ok(json!({}))
    }

    /// The jobs the user sees, without what they carry: every one that may
    /// still run, and the newest of those over. Of those they deleted, how many
    /// there are: [`Self::deleted`] has them, as both would not fit one answer.
    fn plugin_jobs_listed(&self) -> Result<V> {
        let mut q = self.db.prepare_cached(&format!(
            "SELECT * FROM (
               SELECT seq,plugin,mod,name,plan,state,paused,next,withheld FROM plugin_jobs j
               WHERE scope=? AND state IN ('active','done')
               ORDER BY {LIVE} DESC,updated DESC,seq LIMIT ?)
             ORDER BY plugin,mod,name"
        ))?;
        let rows = q
            .query_map(params![self.scope, MAX_LIVE], |r| {
                let plan: String = r.get(4)?;
                let row = json!({
                    "plugin": r.get::<_, String>(1)?, "mod": r.get::<_, String>(2)?,
                    "name": r.get::<_, String>(3)?, "state": r.get::<_, String>(5)?,
                    "paused": r.get::<_, bool>(6)?, "next": r.get::<_, Option<i64>>(7)?,
                    "stopped": r.get::<_, Option<i64>>(8)?.is_some(),
                });
                Ok((r.get::<_, i64>(0)?, plan, row))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut jobs = vec![];
        for (seq, plan, mut row) in rows {
            row["trigger"] = serde_json::from_str::<V>(&plan)?["trigger"].take();
            row["runs"] = self.recent(seq)?;
            jobs.push(row);
        }
        let deleted: i64 = self.db.query_row(
            "SELECT count(*) FROM plugin_jobs WHERE scope=? AND state='deleted'",
            [self.scope],
            |r| r.get(0),
        )?;
        Ok(json!({"jobs":jobs,"deleted":deleted}))
    }

    /// Those the user deleted, to allow again.
    fn deleted(&self) -> Result<V> {
        let mut q = self.db.prepare_cached(
            "SELECT plugin,mod,name FROM plugin_jobs WHERE scope=? AND state='deleted'
             ORDER BY updated DESC,seq DESC LIMIT ?",
        )?;
        let jobs = q.query_map(params![self.scope, MAX_DELETED], |r| {
            Ok(json!({
                "plugin": r.get::<_, String>(0)?, "mod": r.get::<_, String>(1)?,
                "name": r.get::<_, String>(2)?,
            }))
        })?;
        let jobs = jobs.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(json!({"jobs":jobs}))
    }

    fn recent(&self, job: i64) -> Result<V> {
        let mut q = self.db.prepare_cached(
            "SELECT due,state,attempt,error FROM plugin_runs WHERE job=? ORDER BY seq DESC LIMIT ?",
        )?;
        let runs = q.query_map(params![job, RUNS_LISTED], |r| {
            Ok(json!({
                "due": r.get::<_, i64>(0)?, "state": r.get::<_, String>(1)?,
                "attempt": r.get::<_, i64>(2)?, "error": r.get::<_, Option<String>>(3)?,
            }))
        })?;
        Ok(V::Array(runs.collect::<rusqlite::Result<_>>()?))
    }

    /// When the app should ask next: a job is due, or an attempt.
    fn soonest(&self) -> Result<Option<i64>> {
        Ok(self.db.query_row(
            &format!(
                "SELECT min(t) FROM (
                   SELECT j.next AS t FROM plugin_jobs j WHERE {RUNS} AND NOT EXISTS
                     (SELECT 1 FROM plugin_runs r WHERE r.job=j.seq AND r.at IS NOT NULL)
                   UNION ALL
                   SELECT r.at FROM plugin_runs r JOIN plugin_jobs j ON j.seq=r.job WHERE {RUNS})"
            ),
            [self.scope],
            |r| r.get(0),
        )?)
    }
}
