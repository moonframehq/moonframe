//! Grafana's alerts: the webhook of a contact point, the annotations it
//! writes of each change, and the list of what fires now.

use {
    crate::{
        event::{Event, Heard, State},
        source::{Ask, Pulled, Since, short, text},
        time,
    },
    serde_json::{Map, Value, json},
};

/// ntfy fills this in from the webhook's JSON; [`unpack`] reads it. It refuses
/// what comes out over 4 KB, so the first dozen alerts go and the rest are
/// counted: those are read back.
pub const TEMPLATE: &str = concat!(
    "g1\t{{.externalURL}}\t{{len .alerts}}{{range $i, $a := .alerts}}{{if lt $i 12}}\n",
    "{{.status}}\t{{.startsAt}}\t{{.endsAt}}\t{{.fingerprint}}",
    "{{range $k, $v := .labels}}{{if ne $k \"grafana_folder\"}}\tl:{{$k}}={{$v}}{{end}}{{end}}",
    "{{range $k, $v := .values}}\tv:{{$k}}={{$v}}{{end}}",
    "{{if .annotations.summary}}\ts:{{trunc 120 .annotations.summary}}{{end}}{{end}}{{end}}"
);
/// The most annotations read at once.
const PAGE: usize = 1000;

/// The webhook's JSON again, as far as it was sent.
pub fn unpack(said: &str) -> Value {
    let mut lines = said.lines();
    let head: Vec<&str> = lines.next().unwrap_or("").split('\t').collect();
    let mut alerts: Vec<Value> = Vec::new();
    for line in lines {
        if !line.starts_with("firing\t") && !line.starts_with("resolved\t") {
            continue;
        }
        let parts: Vec<&str> = line.split('\t').collect();
        let part = |at: usize| parts.get(at).copied().unwrap_or("");
        let (mut labels, mut values, mut summary) = (Map::new(), Map::new(), "");
        for part in parts.iter().skip(4) {
            if let Some((key, value)) = part
                .strip_prefix("l:")
                .and_then(|part| part.split_once('='))
            {
                labels.insert(key.to_owned(), json!(value));
            } else if let Some((key, value)) = part
                .strip_prefix("v:")
                .and_then(|part| part.split_once('='))
            {
                values.insert(key.to_owned(), json!(value.parse::<f64>().ok()));
            } else if let Some(text) = part.strip_prefix("s:") {
                summary = text;
            }
        }
        alerts.push(json!({
            "status": part(0), "startsAt": part(1), "endsAt": part(2), "fingerprint": part(3),
            "labels": labels, "values": values, "annotations": { "summary": summary },
        }));
    }
    let sent: usize = head
        .get(2)
        .and_then(|count| count.parse().ok())
        .unwrap_or(0);
    json!({
        "externalURL": head.get(1), "truncatedAlerts": sent.saturating_sub(alerts.len()), "alerts": alerts,
    })
}

/// What an alert is called among the others of its rule, by the labels people
/// use for it, else by all it has. Several may be called the same: [`key`].
fn member(labels: &Map<String, Value>) -> Option<String> {
    const NAMES: &[&str] = &[
        "instance",
        "host",
        "hostname",
        "nodename",
        "device",
        "friendly_name",
        "entity",
        "pod",
        "service",
        "name",
    ];
    let named = NAMES.iter().find_map(|name| labels.get(*name)?.as_str());
    if let Some(name) = named.filter(|name| !name.is_empty()) {
        const PARTS: &[&str] = &["mountpoint", "container", "disk", "device"];
        let part = PARTS.iter().find_map(|part| labels.get(*part)?.as_str());
        let part = part.filter(|part| *part != name).unwrap_or("");
        return Some(short(&format!("{name} {part}"), 60));
    }
    let rest: Vec<&str> = labels
        .iter()
        .filter(|(key, _)| {
            !matches!(key.as_str(), "alertname" | "grafana_folder" | "severity")
                && !key.starts_with("__")
        })
        .filter_map(|(_, value)| value.as_str())
        .collect();
    Some(short(&rest.join(" "), 60)).filter(|rest| !rest.is_empty())
}

/// Which alert of its rule it is, by all its labels: the webhook, the records
/// and the list of what fires have the same ones, but number it differently.
fn key(labels: &Map<String, Value>) -> Option<String> {
    let mut all: Vec<(&str, &str)> = labels
        .iter()
        .filter(|(name, _)| {
            !matches!(name.as_str(), "alertname" | "grafana_folder") && !name.starts_with("__")
        })
        .filter_map(|(name, value)| Some((name.as_str(), value.as_str()?)))
        .collect();
    all.sort_unstable();
    (!all.is_empty()).then(|| crate::keys::digest(&format!("{all:?}")))
}

/// The number the alert is about. A rule's last step is a 0 or a 1 that says
/// whether it is over its line.
fn value(values: &Value) -> Option<f64> {
    let all: Vec<f64> = values
        .as_object()?
        .values()
        .filter_map(Value::as_f64)
        .collect();
    let telling = all.iter().find(|one| **one != 0.0 && **one != 1.0);
    telling.or(all.first()).copied()
}

fn link(base: &str, rule: &str) -> Option<String> {
    let base = base.trim_end_matches('/');
    base.starts_with("http").then(|| {
        format!(
            "{base}/alerting/list?search={}",
            crate::engine::encoded(rule)
        )
    })
}

fn alert(one: &Value, state: State, at: u64, base: &str) -> Event {
    let empty = Map::new();
    let labels = one["labels"].as_object().unwrap_or(&empty);
    let rule = labels
        .get("alertname")
        .and_then(Value::as_str)
        .unwrap_or("Alert");
    let word = if state.is_bad() {
        "firing"
    } else {
        "resolved"
    };
    let began = time::parse(text(one, "startsAt")).unwrap_or(0);
    let id = format!("g:{}:{began}:{word}", text(one, "fingerprint"));
    let mut event = Event::new(id, at, state, short(rule, 120));
    event.member = member(labels);
    event.key = key(labels);
    event.value = value(&one["values"]);
    let summary = text(&one["annotations"], "summary");
    event.percent = summary.contains('%');
    event.text = short(summary, 200);
    event.url = link(base, rule);
    event
}

/// A webhook's alerts.
pub fn events(body: &Value, heard: u64) -> Vec<Event> {
    let base = text(body, "externalURL");
    let all = body["alerts"].as_array().into_iter().flatten();
    all.map(|one| {
        let firing = text(one, "status") == "firing";
        let (state, when) = if firing {
            (State::Fire, "startsAt")
        } else {
            (State::Ok, "endsAt")
        };
        let at = time::parse(text(one, when))
            .filter(|at| *at > 0)
            .unwrap_or(heard);
        let mut event = alert(one, state, at.min(heard), base);
        event.seen = heard;
        event
    })
    .collect()
}

pub fn ask(since: &Since<'_>) -> Option<Ask> {
    changes(since, since.now)
}

/// The changes up to `to`, the newest first.
fn changes(since: &Since<'_>, to: u64) -> Option<Ask> {
    let base = since.source.base.as_ref()?;
    Some(Ask {
        step: "changes".to_owned(),
        url: format!(
            "{base}/api/annotations?type=alert&limit={PAGE}&from={}000&to={to}999",
            since.from
        ),
        signed: true,
    })
}

fn active(since: &Since<'_>) -> Option<Ask> {
    let base = since.source.base.as_ref()?;
    Some(Ask {
        step: "active".to_owned(),
        url: format!(
            "{base}/api/alertmanager/grafana/api/v2/alerts?active=true&silenced=true&inhibited=true"
        ),
        signed: true,
    })
}

/// `Disk used {alertname=Disk used, instance=build-1} - A=95.000000`, as Grafana
/// writes a change: its labels.
fn labels(said: &str, rule: &str) -> Map<String, Value> {
    let rest = said.strip_prefix(rule).unwrap_or(said);
    let inside = rest
        .split_once('{')
        .and_then(|(_, rest)| rest.rsplit_once("} - "))
        .map_or("", |(inside, _)| inside);
    let named = |pair: &str| {
        let name = pair.split_once('=').map_or("", |(name, _)| name);
        !name.is_empty() && (name.bytes()).all(|one| one.is_ascii_alphanumeric() || one == b'_')
    };
    let mut pairs: Vec<String> = Vec::new();
    for part in inside.split(", ") {
        // A comma in a value is no end of it.
        match pairs.last_mut().filter(|_| !named(part)) {
            Some(last) => last.push_str(&format!(", {part}")),
            None => pairs.push(part.to_owned()),
        }
    }
    let pairs = pairs.iter().filter_map(|pair| pair.split_once('='));
    pairs
        .map(|(key, value)| (key.to_owned(), json!(value)))
        .collect()
}

/// An annotation's event, unless it changed nothing one would be told of.
fn change(one: &Value, base: &str) -> Option<Event> {
    let (new, before) = (text(one, "newState"), text(one, "prevState"));
    let bad = |state: &str| {
        ["Alerting", "Error", "NoData"]
            .iter()
            .any(|bad| state.starts_with(bad))
    };
    let state = match (bad(new), bad(before)) {
        (true, false) => State::Fire,
        (false, true) if new.starts_with("Normal") => State::Ok,
        _ => return None,
    };
    let said = text(one, "text");
    let rule = match text(one, "alertName") {
        "" => said.split(" {").next().unwrap_or("Alert"),
        name => name,
    };
    let mut labels = labels(said, rule);
    labels.insert("alertname".to_owned(), json!(rule));
    let as_alert = json!({ "labels": labels, "values": one["data"]["values"] });
    let mut event = alert(&as_alert, state, one["time"].as_u64()? / 1000, base);
    event.id = format!("a:{}", one["id"]);
    event.heard = Heard::Pull;
    if new.starts_with("NoData") || new.starts_with("Error") {
        event.text = if new.starts_with("Error") {
            "the rule could not be worked out"
        } else {
            "no data"
        }
        .to_owned();
    }
    Some(event)
}

pub fn pulled(since: &Since<'_>, step: &str, body: &Value) -> Result<Pulled, String> {
    let base = since.source.base.as_deref().unwrap_or("");
    let all = body
        .as_array()
        .ok_or("Grafana's answer could not be read.")?;
    if step == "changes" {
        let oldest = all
            .iter()
            .filter_map(|one| one["time"].as_u64())
            .min()
            .unwrap_or(0)
            / 1000;
        // A full page whose times do not go back would be asked for again.
        let more = all.len() >= PAGE && oldest > since.from && oldest < since.now;
        return Ok(Pulled {
            events: all.iter().filter_map(|one| change(one, base)).collect(),
            next: if more {
                changes(since, oldest)
            } else {
                active(since)
            },
            ..Pulled::default()
        });
    }
    let events: Vec<Event> = all
        .iter()
        .filter_map(|one| {
            let mut one = one.clone();
            if let Some(values) = one["annotations"]["__values__"].as_str() {
                one["values"] = serde_json::from_str(values).unwrap_or(Value::Null);
            }
            let at = time::parse(text(&one, "startsAt"))?;
            let mut event = alert(&one, State::Fire, at, base);
            (event.seen, event.heard) = (since.now, Heard::Pull);
            Some(event)
        })
        .collect();
    Ok(Pulled {
        active: Some(
            events
                .iter()
                .map(|one| (one.thing.clone(), one.who().map(str::to_owned)))
                .collect(),
        ),
        events,
        ..Pulled::default()
    })
}
