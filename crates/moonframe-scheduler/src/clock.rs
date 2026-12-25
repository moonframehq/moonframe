use {
    super::*,
    chrono::{Datelike, LocalResult, NaiveTime, TimeDelta, TimeZone},
    chrono_tz::Tz,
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

/// Interval occurrences stay anchored to the scheduled instant, even after sleep.
pub(super) fn next(trigger: &V, anchor: i64, after: i64) -> Result<Option<i64>> {
    match text(trigger, "kind") {
        "manual" => Ok(None),
        "at" => Ok(Some(instant(text(trigger, "at"))?).filter(|&t| t > after)),
        "every" => {
            let step = number(trigger, "seconds");
            ensure!((60..=2592000).contains(&step), "invalid");
            Ok(Some(anchor + ((after - anchor).max(0) / step + 1) * step))
        },
        "calendar" => {
            let zone = text(trigger, "zone")
                .parse::<Tz>()
                .map_err(|_| anyhow::anyhow!("invalid"))?;
            let time = NaiveTime::parse_from_str(text(trigger, "time"), "%H:%M")?;
            let today = DateTime::from_timestamp(after, 0)
                .context("invalid")?
                .with_timezone(&zone)
                .date_naive();
            for d in 0..=14 {
                let date = today + TimeDelta::days(d);
                let day = date.weekday().to_string().to_lowercase();
                if trigger["days"]
                    .as_array()
                    .is_some_and(|a| !a.iter().any(|v| v == &day))
                {
                    continue;
                }
                let local = date.and_time(time);
                for minute in 0..=1440 {
                    let at = match zone.from_local_datetime(&(local + TimeDelta::minutes(minute))) {
                        LocalResult::None => continue,
                        LocalResult::Single(t) | LocalResult::Ambiguous(t, _) => t.timestamp(),
                    };
                    if at > after {
                        return Ok(Some(at));
                    }
                    break;
                }
            }
            bail!("invalid")
        },
        _ => bail!("invalid"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn civil_time() -> Result<()> {
        let mut calendar =
            json!({"kind":"calendar","zone":"America/Los_Angeles","time":"02:30","days":"daily"});
        let spring = instant("2026-03-08T09:00:00Z")?;
        assert_eq!(
            next(&calendar, spring, spring)?,
            Some(instant("2026-03-08T10:00:00Z")?)
        );
        calendar["time"] = json!("01:30");
        let fall = instant("2026-11-01T08:30:00Z")?;
        assert_eq!(
            next(&calendar, fall, fall)?,
            Some(instant("2026-11-02T09:30:00Z")?)
        );
        assert_eq!(
            next(&json!({"kind":"every","seconds":60}), 20, 199)?,
            Some(200)
        );
        Ok(())
    }
}
