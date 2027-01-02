//! A plugin's message as the service's plan.

use {
    chrono::{DateTime, SecondsFormat},
    moonframe_providers::from_json,
    serde_json::{Value, json},
};

const DAYS: &[&str] = &["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
const MAX_NAME: usize = 64;
/// What a job carries, as JSON.
const MAX_DATA: usize = 15 * 1024;

/// `{ name, trigger, missed, data }`. `zone` is this computer's, for a time of
/// day that names none.
pub(super) fn read(message: &Value, zone: &str) -> Result<Value, String> {
    let name = name(&message["schedule"])?;
    let missed = match message.get("missed").map(Value::as_str) {
        None | Some(Some("once")) => "latest",
        Some(Some("skip")) => "skip",
        Some(_) => return Err("`missed` is \"once\" or \"skip\"".to_owned()),
    };
    let data = message.get("data").unwrap_or(&Value::Null);
    if data.to_string().len() > MAX_DATA {
        return Err(format!("`data` takes more than {} KB", MAX_DATA / 1024));
    }
    // The very message a run comes in, which has limits of its own: how deep
    // `data` is, and how much is in it.
    let run = json!({ "name": name, "run": "", "due": 1, "attempt": 1, "late": 1, "data": data });
    from_json(&telling("", &run)).map_err(|error| format!("`data`: {error}"))?;
    Ok(json!({
        "name": name, "trigger": trigger(message, zone)?, "missed": missed, "data": data,
    }))
}

/// The message that tells the mods of `plugin` of a run.
pub(super) fn telling(plugin: &str, run: &Value) -> Value {
    json!({ "plugin": plugin, "msg": { "job": run } })
}

pub(super) fn name(value: &Value) -> Result<&str, String> {
    let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.');
    value
        .as_str()
        .filter(|name| (1..=MAX_NAME).contains(&name.len()) && name.bytes().all(plain))
        .ok_or_else(|| format!("a job's name is 1 to {MAX_NAME} of a-z, A-Z, 0-9, - _ ."))
}

fn trigger(message: &Value, zone: &str) -> Result<Value, String> {
    let times = ["every", "daily", "at"];
    let given: Vec<&str> = (times.into_iter())
        .filter(|key| !message[key].is_null())
        .collect();
    let [kind] = given[..] else {
        return Err("a job has one of `every`, `daily` and `at`".to_owned());
    };
    if kind != "daily" && !(message["days"].is_null() && message["zone"].is_null()) {
        return Err("`days` and `zone` go with `daily`".to_owned());
    }
    let whole = || {
        let number = message[kind].as_f64().filter(|n| n.is_finite());
        number.map(|n| n.ceil() as i64)
    };
    match kind {
        "every" => {
            let seconds = whole().filter(|seconds| (60..=2_592_000).contains(seconds));
            let seconds = seconds.ok_or("`every` is from 60 seconds to 30 days")?;
            Ok(json!({ "kind": "every", "seconds": seconds }))
        },
        "at" => {
            let at = whole().and_then(|at| DateTime::from_timestamp(at, 0));
            let at = at.ok_or("`at` is a time in unix seconds")?;
            Ok(json!({ "kind": "at", "at": at.to_rfc3339_opts(SecondsFormat::Secs, true) }))
        },
        _ => {
            let time = message["daily"].as_str().filter(|time| clock(time));
            let time = time.ok_or("`daily` is a time of day, as \"09:00\"")?;
            let zone = message["zone"].as_str().unwrap_or(zone);
            Ok(json!({
                "kind": "calendar", "time": time, "zone": zone, "days": days(&message["days"])?,
            }))
        },
    }
}

fn clock(time: &str) -> bool {
    let digits = |part: &str, most: u8| {
        part.len() == 2
            && part.bytes().all(|b| b.is_ascii_digit())
            && part.parse::<u8>().is_ok_and(|n| n < most)
    };
    time.split_once(':')
        .is_some_and(|(hours, minutes)| digits(hours, 24) && digits(minutes, 60))
}

/// In the week's order, each once, so the same days are the same plan.
fn days(value: &Value) -> Result<Value, String> {
    if value.is_null() {
        return Ok(json!("daily"));
    }
    let wrong = || format!("`days` lists some of {}", DAYS.join(", "));
    let given = value.as_array().filter(|days| !days.is_empty());
    let given = given.ok_or_else(wrong)?;
    if given
        .iter()
        .any(|day| !DAYS.iter().any(|known| day == known))
    {
        return Err(wrong());
    }
    let days: Vec<&&str> = (DAYS.iter())
        .filter(|day| given.iter().any(|one| one == **day))
        .collect();
    Ok(json!(days))
}

/// The service's word for a refusal, for the plugin's author.
pub(super) fn refusal(problem: &str, action: &str) -> String {
    let code = problem.strip_prefix("Scheduler: ").unwrap_or(problem);
    let why = match (action, code) {
        ("schedule", "denied") => {
            "the user deleted this job: only they can allow it again, in Schedules"
        },
        ("schedule" | "allow", "full") => "all plugins together have as many jobs as there can be",
        ("schedule", "expired") => "`at` has passed",
        ("schedule", "invalid") => "no such time: look at `zone`",
        ("schedule" | "allow", "rate limited") => "a mod has 32 jobs at most, and a plugin 50",
        ("done" | "failed", "not found") => "no such run",
        _ => return problem.to_owned(),
    };
    why.to_owned()
}
