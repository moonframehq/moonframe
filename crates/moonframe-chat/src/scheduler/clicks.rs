//! Run now, Pause, Resume and Delete on the guarded page: the person's own
//! decisions, so they need no second one. What an agent asks for never comes
//! this way.
use super::*;

const CHANGED: &str =
    "The chat is no longer as you approved it for this schedule. Approve the request to resume it.";

/// What went wrong, for the person who clicked: the scheduler answers with the
/// words of its protocol.
pub(super) fn plainly(op: &str, error: &anyhow::Error) -> String {
    let why = error.to_string();
    let Some(code) = why.strip_prefix("Scheduler: ") else {
        return why;
    };
    match (code, op) {
        // The click was on what the page showed before a change.
        ("conflict", _) => "This schedule has just changed. Look at it and try again.",
        ("invalid", "resume") => "This schedule has no runs left, so it cannot be resumed.",
        ("invalid", "create") => {
            "The scheduler cannot use this schedule. Check its time and time zone."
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
        let done = self.pin(&r).and_then(|pin| {
            // Resuming approves the chat's agent, model and mode anew. If they
            // are not those approved before, the review stays, to be read.
            if op == "resume" && pin.is_some() && !self.as_approved(&r) {
                if self.waits_already(&r)? {
                    self.home.admin("decline", json!({"id":r["review_id"]}))?;
                }
                return Ok(Some(CHANGED));
            }
            self.settle(&r, pin)?;
            Ok(None)
        });
        if done.is_err() {
            let _ = self.home.admin("decline", json!({"id":r["review_id"]}));
        }
        done
    }

    /// Whether another review that asks for the same waits for the person.
    fn waits_already(&self, r: &V) -> Result<bool> {
        let reviews = self.home.admin("reviews", json!({}))?;
        Ok(reviews.as_array().into_iter().flatten().any(|other| {
            other["review_id"] != r["review_id"]
                && ["job_id", "revision", "operation"]
                    .iter()
                    .all(|key| other[key] == r[key])
        }))
    }

    /// Whether the chat a paused job wakes is still as it was approved, which
    /// was for the revision before the pause.
    fn as_approved(&self, r: &V) -> bool {
        let Some(before) = r["revision"].as_u64().and_then(|n| n.checked_sub(1)) else {
            return false;
        };
        let path = self.pin_path(&json!({"job_id":r["job_id"],"revision":before}));
        let Ok(pin) = path.and_then(|path| read(&path)) else {
            return false;
        };
        let Some(chat) = pin["chat"].as_str() else {
            return false;
        };
        pin["kind"] != "wake_conversation"
            || turn::identity(&lock(&self.shared), chat, Some(&pin)).is_ok()
    }
}
