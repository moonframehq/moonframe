//! A repeating item is the next occurrence, with the same id and details.
//! Checking it advances one interval from its scheduled date. Remember the
//! intended day so Jan 31 → Feb 28 → Mar 31 survives reopening the file.

use {
    crate::values::truthy,
    chrono::{Datelike, Days, Months, NaiveDate},
    serde_json::{Map, Value, json},
};

pub(super) fn configure(item: &mut Map<String, Value>, msg: &Value, moved: bool) -> bool {
    if item.get("habit").is_some_and(truthy)
        || item.get("kind").and_then(Value::as_str) == Some("note")
    {
        return false;
    }
    let cadence = msg.get("recurrence").and_then(Value::as_str);
    if moved
        || cadence.is_some_and(|new| Some(new) != item.get("recurrence").and_then(Value::as_str))
    {
        item.remove("repeat_day");
    }
    if !item.contains_key("date") || cadence == Some("none") {
        return item.remove("recurrence").is_some();
    }
    let Some(rule @ ("daily" | "weekly" | "monthly")) = cadence else {
        return false;
    };
    item.insert("recurrence".into(), json!(rule));
    true
}

pub(super) fn advance(item: &mut Map<String, Value>) -> Option<()> {
    let rule = item.get("recurrence")?.as_str()?;
    let date = item.get("date")?.as_str()?.parse::<NaiveDate>().ok()?;
    let next = match rule {
        "daily" => date.checked_add_days(Days::new(1))?,
        "weekly" => date.checked_add_days(Days::new(7))?,
        "monthly" => {
            let anchor = item
                .get("repeat_day")
                .and_then(Value::as_u64)
                .and_then(|day| u32::try_from(day).ok())
                .unwrap_or(date.day());
            let month = date.checked_add_months(Months::new(1))?;
            item.insert("repeat_day".into(), json!(anchor));
            month.with_day(anchor).unwrap_or(month)
        },
        _ => return None,
    };
    if next.year() > 9999 {
        return None;
    }
    item.insert("date".into(), json!(next.to_string()));
    item.insert("done".into(), json!(false));
    Some(())
}
