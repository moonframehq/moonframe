//! A thread that asks Telegram for what was written to the bot.
//!
//! What came is taken off Telegram's list before it is acted on: if the app
//! ends in between, a message is lost, and never done twice.

use {
    super::{
        api::{Call, Fault, HOLDS},
        trouble,
    },
    secrecy::SecretString,
    serde_json::{Value, json},
    std::{
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        thread,
        time::Duration,
    },
};

/// Failures in a row before the user is told.
const PATIENCE: u32 = 3;
const LONGEST: Duration = Duration::from_secs(30);

#[derive(Debug, PartialEq)]
pub(super) enum News {
    Messages(Vec<Value>),
    /// The token is taken no more. Nothing follows.
    Revoked,
    /// Why nothing is heard for now, or that all is well again.
    Trouble(Option<String>),
}

/// Listens until dropped; a question on its way then ends unheard.
pub(super) struct Listening(Arc<AtomicBool>);

impl Drop for Listening {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

impl Listening {
    pub(super) fn start(
        call: Call,
        token: SecretString,
        news: impl Fn(News) + Send + 'static,
    ) -> Option<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        thread::Builder::new()
            .name("telegram-listen".to_owned())
            .spawn(move || {
                run(
                    &call,
                    &token,
                    &news,
                    &|| stopped.load(Ordering::Acquire),
                    &|wait| {
                        // Woken by a drop within the second.
                        let mut left = wait;
                        while !left.is_zero() && !stopped.load(Ordering::Acquire) {
                            let nap = left.min(Duration::from_secs(1));
                            thread::sleep(nap);
                            left -= nap;
                        }
                    },
                );
            })
            .inspect_err(|error| tracing::warn!("telegram: cannot listen: {error}"))
            .ok()?;
        Some(Self(stop))
    }
}

pub(super) fn run(
    call: &Call,
    token: &SecretString,
    news: &dyn Fn(News),
    stopped: &dyn Fn() -> bool,
    sleep: &dyn Fn(Duration),
) {
    let mut next = None;
    let mut failures = 0;
    let mut told = false;
    while !stopped() {
        match batch(call, token, &mut next, stopped) {
            Ok(messages) => {
                failures = 0;
                if std::mem::take(&mut told) {
                    news(News::Trouble(None));
                }
                if !messages.is_empty() {
                    news(News::Messages(messages));
                }
            },
            Err(Fault::Refused) => {
                news(News::Revoked);
                return;
            },
            Err(fault) => {
                failures += 1;
                if failures >= PATIENCE
                    && !told
                    && let Some(why) = trouble(&fault)
                {
                    told = true;
                    news(News::Trouble(Some(why)));
                }
                sleep(match fault {
                    Fault::Later(wait) => wait,
                    _ => Duration::from_secs(1 << failures.min(5)).min(LONGEST),
                });
            },
        }
    }
}

/// The messages there are, once Telegram will not tell them again.
fn batch(
    call: &Call,
    token: &SecretString,
    next: &mut Option<i64>,
    stopped: &dyn Fn() -> bool,
) -> Result<Vec<Value>, Fault> {
    let ask = |offset: Option<i64>, holds: u64, limit: u32| {
        let args = json!({
            "offset": offset, "timeout": holds, "limit": limit, "allowed_updates": ["message"],
        });
        call(token, "getUpdates", &args)
    };
    let updates = ask(*next, HOLDS, 100)?;
    let updates = updates.as_array().cloned().unwrap_or_default();
    let Some(last) = updates
        .iter()
        .filter_map(|one| one["update_id"].as_i64())
        .max()
    else {
        return Ok(Vec::new());
    };
    // Left for whoever listens next.
    if stopped() {
        return Ok(Vec::new());
    }
    // Asking from the one after the last takes these off the list.
    ask(Some(last + 1), 0, 1)?;
    *next = Some(last + 1);
    let messages = updates.into_iter().map(|mut one| one["message"].take());
    Ok(messages.filter(Value::is_object).collect())
}
