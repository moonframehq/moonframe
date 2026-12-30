//! Saving the page's own form, for a new schedule or one already there. What
//! the person wrote needs no second approval. A plan keeps all that the form
//! does not show: what it checks, when that counts, and its limits.
use {
    super::*,
    chrono::{DateTime, Local, NaiveDateTime, SecondsFormat, TimeDelta, TimeZone, Utc},
};

const CHANGED: &str =
    "The chat is no longer as you approved it for this schedule. Approve the request to save it.";
/// The longest a reminder's own words may be.
const SHORT: usize = 512;
/// The longest a chat may be woken for, and so how far ahead one time can be.
const LONGEST: i64 = 30;

/// A day and a time of day as an instant, no matter how the clocks change.
fn instant<Z: TimeZone>(day: &str, time: &str, zone: &Z) -> Result<DateTime<Utc>> {
    let at = NaiveDateTime::parse_from_str(&format!("{day} {time}"), "%Y-%m-%d %H:%M")
        .context("Choose a day and a time.")?;
    let at = zone
        .from_local_datetime(&at)
        .earliest()
        .context("The clocks skip that time on that day. Choose another.")?;
    Ok(at.with_timezone(&Utc))
}

/// The day and time of a schedule that runs once, as the form asks for them.
pub(super) fn once<Z: TimeZone>(trigger: &V, zone: &Z) -> V
where
    Z::Offset: std::fmt::Display,
{
    let at = trigger["at"].as_str().map(DateTime::parse_from_rfc3339);
    let Some(Ok(at)) = at else {
        return V::Null;
    };
    let at = at.with_timezone(zone);
    json!({"day":at.format("%Y-%m-%d").to_string(),"time":at.format("%H:%M").to_string()})
}

/// The trigger the form asks for, from `before`, the one it has.
fn trigger<Z: TimeZone>(form: &V, before: &V, wakes: bool, now: &DateTime<Z>) -> Result<V>
where
    Z::Offset: std::fmt::Display,
{
    let wanted = &form["trigger"];
    if wanted["kind"] != "at" {
        return Ok(wanted.clone());
    }
    let zone = now.timezone();
    let (day, time) = (string(wanted, "day")?, string(wanted, "time")?);
    // Left as it was, it keeps the seconds an agent gave it.
    let same = once(before, &zone) == json!({"day":day,"time":time});
    let at = match before["at"].as_str().filter(|_| same) {
        Some(at) => DateTime::parse_from_rfc3339(at)?.with_timezone(&Utc),
        None => instant(day, time, &zone)?,
    };
    let now = now.with_timezone(&Utc);
    ensure!(at > now, "That time is already past. Choose a later one.");
    ensure!(
        !wakes || at <= now + TimeDelta::days(LONGEST),
        "A chat can be asked at most {LONGEST} days ahead. Choose an earlier day."
    );
    Ok(json!({"kind":"at","at":at.to_rfc3339_opts(SecondsFormat::Secs, true)}))
}

/// Puts what the form says in a plan. `target` is the chat's binding, for one
/// that goes to a chat.
fn fill<Z: TimeZone>(
    plan: &mut V,
    form: &V,
    target: Option<String>,
    now: &DateTime<Z>,
) -> Result<()>
where
    Z::Offset: std::fmt::Display,
{
    let kind = string(form, "kind")?;
    let text = string(form, "text")?.trim();
    let title = string(form, "title")?.trim();
    let wakes = kind == "wake_conversation";
    let trigger = trigger(form, &plan["trigger"], wakes, now)?;
    let mut delivery = json!({"kind":kind,"when":plan["delivery"]["when"]});
    if let Some(target) = target {
        delivery["target"] = json!(target);
    }
    if wakes {
        let before = &plan["delivery"];
        let was = |key: &str, default: V| match &before[key] {
            V::Null => default,
            value => value.clone(),
        };
        delivery["instruction"] = json!(text);
        delivery["limits"] = was("limits", json!({"turns":1,"wall_seconds":180}));
        let at = trigger["kind"] == "at";
        delivery["mode"] = match (at, plan["trigger"]["kind"] == "at") {
            (true, _) => json!("once"),
            (false, true) => json!("repeat"),
            (false, false) => was("mode", json!("repeat")),
        };
        delivery["expires_in"] = if at {
            json!(format!("{LONGEST}d"))
        } else {
            form["lasts"].clone()
        };
    }
    if plan["action"]["id"] == "reminder" {
        // An agent can be told more than a reminder holds.
        let fits = !wakes || text.chars().count() <= SHORT;
        let message = form["message"].as_str().map(str::trim);
        let message = message.unwrap_or(if fits {
            text
        } else {
            title
        });
        plan["action"]["input"] = json!({"message":message});
    }
    plan["title"] = json!(title);
    plan["trigger"] = trigger;
    plan["delivery"] = delivery;
    Ok(())
}

impl Worker {
    /// Saves the form, and says what the person still has to do.
    pub(super) fn save_form(&self, rpc: &mut Rpc, form: &V) -> Result<Option<&'static str>> {
        let mut args = json!({"request_id":request()});
        let mut plan = json!({"action":{"id":"reminder","version":1},"delivery":{"kind":"notify","when":"success"}});
        let job = form["job_id"].as_str();
        if let Some(job) = job {
            plan = rpc.call("schedule_get", json!({"job_id":job}))?["plan"].take();
            args["replace"] = json!({"job_id":job,"if_revision":form["revision"]});
        }
        let before = plan["delivery"].clone();
        let mut same = false;
        let mut target = None;
        if form["kind"] != "notify" {
            let chat = string(form, "chat")?;
            let had = before["target"].as_str();
            let had = had.filter(|had| self.target(had).is_ok_and(|id| id == chat));
            same = had.is_some() && before["kind"] == form["kind"];
            target = Some(match had {
                Some(had) => had.to_owned(),
                None => {
                    turn::identity(&lock(&self.shared), chat, None)?;
                    self.home.pair(chat)?
                },
            });
        }
        fill(&mut plan, form, target, &Local::now())?;
        args["plan"] = plan;
        let r = rpc.call("schedule_propose", args)?;
        self.settle_own(&r, |pin| {
            // Choosing a chat approves it as it is now. One that was chosen
            // before and has changed since is shown first.
            let changed = same && pin["kind"] == "wake_conversation" && !self.as_approved(&r);
            changed.then_some(CHANGED)
        })
    }
}

#[cfg(test)]
mod tests {
    use {super::*, chrono::FixedOffset};

    fn now() -> Result<DateTime<FixedOffset>> {
        Ok(DateTime::parse_from_rfc3339("2026-12-27T19:00:00-08:00")?)
    }

    fn once_at(day: &str, time: &str) -> V {
        json!({"kind":"notify","title":"Call","text":"Call.","trigger":{"kind":"at","day":day,"time":time}})
    }

    fn new_plan() -> V {
        json!({"action":{"id":"reminder","version":1},"delivery":{"kind":"notify","when":"success"}})
    }

    #[test]
    fn one_time_is_the_users_own_and_ahead() -> Result<()> {
        let now = now()?;
        let mut plan = new_plan();
        fill(&mut plan, &once_at("2026-12-28", "09:30"), None, &now)?;
        assert_eq!(plan["trigger"]["at"], "2026-12-28T17:30:00Z");
        assert_eq!(
            once(&plan["trigger"], &now.timezone()),
            json!({"day":"2026-12-28","time":"09:30"})
        );
        let past = fill(&mut plan, &once_at("2026-12-27", "18:59"), None, &now);
        assert!(past.is_err_and(|e| e.to_string().contains("already past")));

        // A reminder can be a year away; a wake ends within 30 days.
        let mut far = once_at("2027-12-27", "09:00");
        fill(&mut plan, &far, None, &now)?;
        far["kind"] = json!("wake_conversation");
        let far = fill(&mut plan, &far, Some("b".into()), &now);
        assert!(far.is_err_and(|e| e.to_string().contains("30 days")));
        Ok(())
    }

    #[test]
    fn a_time_the_clocks_skip_is_refused() {
        let zone = chrono_tz::America::Los_Angeles;
        assert!(instant("2027-03-14", "02:30", &zone).is_err());
        assert!(instant("2027-03-14", "03:30", &zone).is_ok());
    }

    #[test]
    fn a_time_left_as_it_was_keeps_its_seconds() -> Result<()> {
        let mut plan = new_plan();
        plan["trigger"] = json!({"kind":"at","at":"2026-12-28T17:30:20Z"});
        fill(&mut plan, &once_at("2026-12-28", "09:30"), None, &now()?)?;
        assert_eq!(plan["trigger"]["at"], "2026-12-28T17:30:20Z");
        Ok(())
    }

    #[test]
    fn an_edit_keeps_what_the_form_does_not_show() -> Result<()> {
        let calendar = json!({"kind":"calendar","days":"daily","time":"09:00","zone":"UTC"});
        let mut plan = json!({"title":"Old","trigger":calendar,"baseline":"include_existing","missed":"skip",
            "action":{"id":"source.latest","version":1,"input":{"source":"simple-feeds"}},
            "delivery":{"kind":"wake_conversation","when":"changed","target":"b","instruction":"Old.",
                "mode":"once","expires_in":"12h","limits":{"turns":1,"wall_seconds":300}}});
        let mut wanted = plan.clone();
        let every = json!({"kind":"every","seconds":7200});
        let form = json!({"kind":"wake_conversation","title":" New ","text":"New.","lasts":"7d","trigger":every});
        fill(&mut plan, &form, Some("b".into()), &now()?)?;
        wanted["title"] = json!("New");
        wanted["trigger"] = every;
        wanted["delivery"]["instruction"] = json!("New.");
        wanted["delivery"]["expires_in"] = json!("7d");
        assert_eq!(plan, wanted);
        Ok(())
    }

    #[test]
    fn a_chat_can_be_told_more_than_a_reminder_holds() -> Result<()> {
        let long = "a".repeat(SHORT + 1);
        let mut form = json!({"kind":"wake_conversation","title":"Long","text":long,"lasts":"7d","trigger":{"kind":"manual"}});
        let mut plan = new_plan();
        fill(&mut plan, &form, Some("b".into()), &now()?)?;
        assert_eq!(plan["action"]["input"]["message"], "Long");
        assert_eq!(plan["delivery"]["instruction"], long);
        assert_eq!(plan["delivery"]["mode"], "repeat");

        // One time wakes once; put back on a rhythm it repeats.
        form["trigger"] = json!({"kind":"at","day":"2026-12-28","time":"09:00"});
        fill(&mut plan, &form, Some("b".into()), &now()?)?;
        assert_eq!(plan["delivery"]["mode"], "once");
        form["trigger"] = json!({"kind":"manual"});
        form["text"] = json!("Short.");
        fill(&mut plan, &form, Some("b".into()), &now()?)?;
        assert_eq!(plan["delivery"]["mode"], "repeat");
        assert_eq!(plan["action"]["input"]["message"], "Short.");
        Ok(())
    }
}
