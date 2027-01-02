//! Run now, Pause, Resume and Delete on the guarded page: the person's own
//! decisions, so they need no second one. What an agent asks for never comes
//! this way.
use super::*;

const CHANGED: &str =
    "The chat is no longer as you approved it for this schedule. Approve the request to resume it.";

const TAKEN_OVER: &str = "These events now come from another plugin than the one you approved. Approve the request if you want them from this one.";

/// What went wrong, for the person who clicked: the scheduler answers with the
/// words of its protocol.
pub(super) fn plainly(op: &str, error: &anyhow::Error) -> String {
    let why = error.to_string();
    let Some(code) = why.strip_prefix("Scheduler: ") else {
        return why;
    };
    match (code, op) {
        ("conflict", "save") => {
            "This schedule changed while you were editing it. Save again to replace it with yours."
        },
        // The click was on what the page showed before a change.
        ("conflict", _) => "This schedule has just changed. Look at it and try again.",
        ("invalid", "resume") => "This schedule has no runs left, so it cannot be resumed.",
        ("invalid", "save") => {
            "The scheduler cannot use this schedule. Check when it runs, and that it does before it stops."
        },
        ("not found", _) => "This is no longer there.",
        ("rate limited", _) => "The scheduler has too much waiting. Try again in a few minutes.",
        ("busy" | "offline", _) => "The scheduler is busy. Try again in a moment.",
        _ => "The scheduler could not do this.",
    }
    .into()
}

impl Worker {
    /// Does what was clicked, and says what the person still has to do.
    pub(super) fn act(&self, rpc: &mut Rpc, op: &str, m: &V) -> Result<Option<&'static str>> {
        let r = rpc.call(
            &format!("schedule_{op}"),
            json!({"request_id":request(),"job_id":m["job_id"],"if_revision":m["revision"]}),
        )?;
        self.settle_own(&r, |_| {
            // Resuming approves the chat's agent, model and mode anew. If they
            // are not those approved before, the review stays, to be read.
            (op == "resume" && !self.as_approved(&r)).then_some(CHANGED)
        })
    }

    /// Approves what the person has just asked for themselves. If `unsure`
    /// gives a reason, the review waits for them instead, only once. One that
    /// fails leaves nothing behind.
    pub(super) fn settle_own(
        &self,
        r: &V,
        unsure: impl Fn(&V) -> Option<&'static str>,
    ) -> Result<Option<&'static str>> {
        let done = self.pin(r).and_then(|pin| {
            let taken_over = self.taken_over(r)?.then_some(TAKEN_OVER);
            if let Some(why) = taken_over.or_else(|| pin.as_ref().and_then(&unsure)) {
                if self.waits_already(r)? {
                    self.home.admin("decline", json!({"id":r["review_id"]}))?;
                }
                return Ok(Some(why));
            }
            self.settle(r, pin)?;
            Ok(None)
        });
        if done.is_err() {
            let _ = self.home.admin("decline", json!({"id":r["review_id"]}));
        }
        done
    }

    /// Whether `r`, once approved, reads a plugin's events from then on.
    pub(super) fn reads_events_anew(&self, r: &V) -> bool {
        let source = r["plan"]["action"]["input"]["source"].as_str();
        matches!(r["operation"].as_str(), Some("create" | "edit" | "resume"))
            && source.is_some_and(|source| source.starts_with("event:"))
    }

    /// Whether approving `r` would let the schedule read another plugin's events
    /// than it may now. That is not told with the answer to a request, which
    /// an agent could have made.
    fn taken_over(&self, r: &V) -> Result<bool> {
        if r["operation"] == "create" || !self.reads_events_anew(r) {
            return Ok(false);
        }
        let reviews = self.home.admin("reviews", json!({}))?;
        let kept = reviews.as_array().into_iter().flatten();
        let mut kept = kept.filter(|kept| kept["review_id"] == r["review_id"]);
        Ok(kept.next().context("Missing review")?["taken_over"] == true)
    }

    /// Whether another review that asks for the same waits for the person.
    fn waits_already(&self, r: &V) -> Result<bool> {
        let reviews = self.home.admin("reviews", json!({}))?;
        Ok(reviews.as_array().into_iter().flatten().any(|other| {
            other["review_id"] != r["review_id"]
                && ["job_id", "revision", "operation", "plan"]
                    .iter()
                    .all(|key| other[key] == r[key])
        }))
    }

    /// Whether the chat a job wakes is still as it was approved: for the
    /// revision it has or, as pausing makes one of its own, the one before.
    pub(super) fn as_approved(&self, r: &V) -> bool {
        let Some(revision) = r["revision"].as_u64() else {
            return false;
        };
        let pin = [Some(revision), revision.checked_sub(1)]
            .into_iter()
            .flatten()
            .find_map(|n| {
                let path = self.pin_path(&json!({"job_id":r["job_id"],"revision":n}));
                read(&path.ok()?).ok()
            });
        let Some(pin) = pin else {
            return false;
        };
        let Some(chat) = pin["chat"].as_str() else {
            return false;
        };
        pin["kind"] != "wake_conversation"
            || turn::identity(&lock(&self.shared), chat, Some(&pin)).is_ok()
    }
}
