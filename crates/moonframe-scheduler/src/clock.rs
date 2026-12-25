use {
    super::*,
    moonkit_schedule::{Days, Missed, State, Timing, Trigger, UnixMillis},
    serde::Deserialize,
};

pub(super) fn instant(s: &str) -> Result<i64> {
    let t = DateTime::parse_from_rfc3339(s).map_err(|_| anyhow::anyhow!("invalid"))?;
    Ok(t.timestamp() + i64::from(t.timestamp_subsec_nanos() > 0))
}

pub(super) fn ttl(delivery: &V) -> Result<Option<i64>> {
    if delivery["kind"] != "wake_conversation" {
        return Ok(None);
    }
    let s = text(delivery, "expires_in");
    let (n, unit) = s.split_at(s.len().checked_sub(1).context("invalid")?);
    let seconds = n.parse::<i64>()?
        * match unit {
            "m" => 60,
            "h" => 3600,
            "d" => 86400,
            _ => bail!("invalid"),
        };
    ensure!((60..=2592000).contains(&seconds), "invalid");
    Ok(Some(seconds))
}

/// A plan's trigger. The catalog checks its shape but not, say, that its zone
/// exists, so callers get the error code `invalid`, with the reason under it.
pub(super) fn trigger(plan: &V) -> Result<Trigger> {
    read(&plan["trigger"]).context("invalid")
}

fn read(v: &V) -> Result<Trigger> {
    Ok(match text(v, "kind") {
        "manual" => Trigger::Manual,
        "at" => Trigger::At {
            at: UnixMillis::from_secs(instant(text(v, "at"))?),
        },
        "every" => {
            let seconds = number(v, "seconds");
            ensure!((60..=2592000).contains(&seconds), "invalid");
            Trigger::every_secs(seconds.unsigned_abs())?
        },
        "calendar" => Trigger::Calendar {
            time: text(v, "time").parse()?,
            days: days(&v["days"])?,
            zone: text(v, "zone").parse()?,
        },
        _ => bail!("invalid"),
    })
}

fn days(v: &V) -> Result<Days> {
    if v == "daily" {
        return Ok(Days::DAILY);
    }
    Ok(Days::deserialize(v)?)
}

/// The first occurrence after `now`, in seconds as jobs keep it.
pub(super) fn next(plan: &V, now: i64) -> Result<Option<i64>> {
    let next = trigger(plan)?.next_after(UnixMillis::from_secs(now), None);
    Ok(next.map(UnixMillis::as_secs))
}

/// Where an active job stands. A run starts and ends in one transaction, so
/// a stored job is never running.
pub(super) fn timing(job: &V) -> Timing {
    let at = |key: &str| job[key].as_i64().map(UnixMillis::from_secs);
    Timing {
        state: State::Active,
        next_at: at("next"),
        running: None,
        expires_at: at("expires"),
    }
}

/// A plan skips an occurrence missed by a minute or more, if it asks to.
pub(super) fn missed(plan: &V) -> Missed {
    if plan["missed"] == "skip" {
        return Missed::Skip { after_ms: 60_000 };
    }
    Missed::Latest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plans_read_as_triggers() -> Result<()> {
        let read = |trigger: V| read(&trigger);
        assert_eq!(read(json!({"kind":"manual"}))?, Trigger::Manual);
        assert_eq!(
            read(json!({"kind":"every","seconds":60}))?,
            Trigger::every_secs(60)?
        );
        // A plan may be precise to less than a second: it waits for the next.
        assert_eq!(
            read(json!({"kind":"at","at":"2026-03-08T09:00:00.2Z"}))?,
            Trigger::At {
                at: UnixMillis::from_secs(instant("2026-03-08T09:00:01Z")?)
            }
        );
        for (days, expected) in [
            (json!("daily"), Days::DAILY),
            (json!(["sun", "sat"]), Days::WEEKENDS),
        ] {
            let plan = json!({"kind":"calendar","zone":"Europe/Paris","time":"02:30","days":days});
            let expected = Trigger::Calendar {
                time: "02:30".parse()?,
                days: expected,
                zone: "Europe/Paris".parse()?,
            };
            assert_eq!(read(plan)?, expected);
        }
        Ok(())
    }

    #[test]
    fn a_calendar_runs_once_a_day_across_clock_changes() -> Result<()> {
        for (time, now, expected) in [
            // 02:30 does not exist that day: it runs when the clocks land, at 03:00.
            ("02:30", "2026-03-08T09:00:00Z", "2026-03-08T10:00:00Z"),
            ("02:30", "2026-03-08T10:00:00Z", "2026-03-09T09:30:00Z"),
            // 01:30 comes twice that day: it runs the first time only.
            ("01:30", "2026-11-01T08:00:00Z", "2026-11-01T08:30:00Z"),
            ("01:30", "2026-11-01T08:30:00Z", "2026-11-02T09:30:00Z"),
        ] {
            let plan = json!({"trigger":{"kind":"calendar","zone":"America/Los_Angeles","time":time,"days":"daily"}});
            assert_eq!(
                next(&plan, instant(now)?)?,
                Some(instant(expected)?),
                "{now}"
            );
        }
        Ok(())
    }

    #[test]
    fn plans_the_catalog_would_refuse_are_errors() {
        for trigger in [
            json!({"kind":"every","seconds":59}),
            json!({"kind":"cron","expr":"0 9 * * *"}),
            json!({"kind":"calendar","zone":"Mars/Olympus","time":"09:00","days":"daily"}),
            json!({"kind":"calendar","zone":"UTC","time":"09:00","days":[]}),
            json!({}),
        ] {
            let error = super::trigger(&json!({"trigger":trigger})).err();
            assert_eq!(error.map(|e| e.to_string()).as_deref(), Some("invalid"));
        }
    }
}
