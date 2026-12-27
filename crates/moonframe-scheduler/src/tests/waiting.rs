//! What waits for a conversation that can't be woken yet.
use super::*;

const HOUR: i64 = 3600;
/// Midnight UTC, where a day's budget starts.
const MIDNIGHT: i64 = NOW - NOW % 86400;

struct Chat {
    db: Connection,
    receiver: V,
    binding: V,
    revision: V,
}

impl Chat {
    /// A conversation that the job of `plan`, laid over an hourly reminder,
    /// wakes from `MIDNIGHT` on.
    fn new(plan: &V) -> Result<Self> {
        let db = store::open(Path::new(":memory:"))?;
        let s = at(&db, MIDNIGHT);
        let receiver = s.receiver(
            "receiver_register",
            &json!({"installation_id":"app","modes":["wake_conversation"],"background":true}),
            "g",
        )?["receiver_id"]
            .take();
        let binding = s.receiver(
            "receiver_bind",
            &json!({"receiver_id":receiver,"generation":1,"handle":"c","label":"chat"}),
            "g",
        )?["binding_id"]
            .take();
        s.admin("publish", &json!({"id":"ci","version":1,"result":{"n":1}}))?;
        let mut args = reminder();
        args["plan"]["trigger"] = json!({"kind":"every","seconds":HOUR});
        args["plan"]["delivery"] = json!({"kind":"wake_conversation","when":"success","target":binding,
            "instruction":"wake","mode":"repeat","expires_in":"30d","limits":{"turns":1,"wall_seconds":180}});
        for (key, value) in plan.as_object().context("no plan")? {
            for (field, value) in value.as_object().context("no fields")? {
                args["plan"][key][field] = value.clone();
            }
        }
        let revision = approve(&s, "schedule_propose", &args)?["revision"].take();
        Ok(Self {
            db,
            receiver,
            binding,
            revision,
        })
    }

    fn at(&mut self, now: i64) -> Result<Store<'_>> {
        store::advance(&mut self.db, now)?;
        Ok(at(&self.db, now))
    }

    /// Deliveries in `state`, oldest first.
    fn in_state(&self, state: DeliveryState) -> Result<Vec<V>> {
        let mut found = at(&self.db, MIDNIGHT).rows("delivery")?;
        found.retain(|d| d["state"] == state);
        found.reverse();
        Ok(found)
    }

    /// Authorizes the oldest wake if it waits, as Simple does before it sends
    /// one: the delivery, and the receipt that says its turn started. None
    /// where nothing waits, or the day's wakes are spent.
    fn authorize(&mut self, now: i64) -> Result<Option<(V, V)>> {
        let (receiver, binding, revision) = (
            self.receiver.clone(),
            self.binding.clone(),
            self.revision.clone(),
        );
        let s = self.at(now)?;
        let list = s.receiver("receiver_pending", &json!({"receiver_id":receiver}), "g")?;
        let Some(d) = list["items"].get(0).filter(|d| d["state"] == "pending") else {
            return Ok(None);
        };
        let mut a = json!({"receiver_id":receiver,"delivery_id":d["delivery_id"]});
        a["lease_id"] = s.receiver("receiver_claim", &a, "g")?["lease_id"].take();
        s.receiver("receiver_accept", &a, "g")?;
        a["binding_id"] = binding;
        a["if_revision"] = revision;
        let given = match s.receiver("receiver_authorize", &a, "g") {
            Ok(given) => given,
            Err(error) if error.to_string() == "rate_limited" => return Ok(None),
            Err(error) => return Err(error),
        };
        let started = json!({"receiver_id":receiver,"delivery_id":d["delivery_id"],
            "dispatch_id":given["dispatch_id"],"state":"started","turn_id":"t"});
        Ok(Some((d.clone(), started)))
    }

    /// Wakes the conversation, whose turn ends at once. The hour that wake was
    /// queued in.
    fn wake(&mut self, now: i64) -> Result<Option<i64>> {
        let Some((d, mut receipt)) = self.authorize(now)? else {
            return Ok(None);
        };
        let s = at(&self.db, now);
        s.receiver("receiver_receipt", &receipt, "g")?;
        receipt["state"] = json!("completed");
        s.receiver("receiver_receipt", &receipt, "g")?;
        let queued = clock::instant(text(&d, "deadline"))? - 86400;
        Ok(Some((queued - MIDNIGHT) / HOUR))
    }
}

#[test]
fn a_wake_that_starts_is_the_newest_one_due() -> Result<()> {
    let mut chat = Chat::new(&json!({}))?;
    let mut ran = vec![];
    for tick in 1..=72 * 12 {
        if let Some(queued) = chat.wake(MIDNIGHT + tick * 300)? {
            assert_eq!(queued, tick / 12, "a stale wake ran");
            ran.push(queued);
        }
    }
    // Ten a day still, but each on the hour it was due.
    let day = |n: i64| (n * 24..).take(10);
    let expected: Vec<_> = (1..=10).chain(day(1)).chain(day(2)).chain([72]).collect();
    assert_eq!(ran, expected);
    assert!(chat.in_state(DeliveryState::Expired)?.is_empty());
    Ok(())
}

#[test]
fn a_replaced_wake_says_so() -> Result<()> {
    let mut chat = Chat::new(&json!({}))?;
    chat.at(MIDNIGHT + 3 * HOUR)?;
    chat.at(MIDNIGHT + 4 * HOUR)?;
    assert_eq!(chat.in_state(DeliveryState::Pending)?.len(), 1);
    let replaced = chat.in_state(DeliveryState::Canceled)?;
    assert_eq!(replaced.len(), 1);
    assert_eq!(replaced[0]["reason"], "Replaced by a newer run");
    Ok(())
}

#[test]
fn a_wake_the_conversation_may_have_is_left() -> Result<()> {
    // Every minute, so that a newer run comes while one is under way.
    let mut chat = Chat::new(&json!({"trigger":{"seconds":60}}))?;
    let (d, started) = chat
        .authorize(MIDNIGHT + 60)?
        .context("nothing to authorize")?;
    // Its time to start is 15 seconds, and its receipt has 60 more.
    chat.at(MIDNIGHT + 120)?;
    let authorized = chat.in_state(DeliveryState::Authorized)?;
    assert_eq!(authorized.len(), 1);
    assert_eq!(authorized[0]["delivery_id"], d["delivery_id"]);

    at(&chat.db, MIDNIGHT + 120).receiver("receiver_receipt", &started, "g")?;
    chat.at(MIDNIGHT + 180)?;
    let running = chat.in_state(DeliveryState::Started)?;
    assert_eq!(running.len(), 1);
    assert_eq!(running[0]["delivery_id"], d["delivery_id"]);
    // Behind it, the second run's wake gave way to the third's.
    assert_eq!(chat.in_state(DeliveryState::Pending)?.len(), 1);
    assert_eq!(chat.in_state(DeliveryState::Canceled)?.len(), 1);
    Ok(())
}

#[test]
fn each_change_and_each_run_by_hand_waits_its_turn() -> Result<()> {
    let watch = json!({"action":{"id":"source.latest","input":{"source":"ci"}},"delivery":{"when":"changed"}});
    let mut chat = Chat::new(&watch)?;
    for hour in 1..=2 {
        let now = MIDNIGHT + hour * HOUR;
        at(&chat.db, now - 1).admin(
            "publish",
            &json!({"id":"ci","version":hour + 1,"result":{"n":hour + 1}}),
        )?;
        chat.at(now)?;
    }
    let results = |chat: &Chat| -> Result<Vec<V>> {
        let waiting = chat.in_state(DeliveryState::Pending)?;
        Ok(waiting.iter().map(|d| d["payload"]["n"].clone()).collect())
    };
    assert_eq!(results(&chat)?, [2, 3]);

    let chat = Chat::new(&json!({}))?;
    let s = at(&chat.db, MIDNIGHT);
    let mut job = s.rows("job")?.pop().context("no job")?;
    job["plan"]["trigger"] = json!({"kind":"manual"});
    s.put("job", text(&job, "job_id"), &job, None)?;
    for _ in 0..2 {
        approve(
            &s,
            "schedule_run_now",
            &json!({"request_id":id(),"job_id":job["job_id"],"if_revision":job["revision"]}),
        )?;
    }
    assert_eq!(chat.in_state(DeliveryState::Pending)?.len(), 2);
    Ok(())
}
