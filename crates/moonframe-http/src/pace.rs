//! Waiting when a service says to.

use {
    crate::{Account, Error, Layer, Next, Request, Response},
    std::{
        collections::HashMap,
        sync::{Mutex, PoisonError},
        time::{Duration, Instant, SystemTime, UNIX_EPOCH},
    },
};

/// How long to wait when the service does not say.
const DEFAULT: Duration = Duration::from_secs(60);
/// However long it says: a wrong clock must not stop an account for a day.
const LONGEST: Duration = Duration::from_secs(60 * 60);

/// Which requests wait together: an account's, to one part of a service, by
/// the first name in the path. A service often counts them apart (GitHub's
/// `/search`), and says which only once asked.
type Part = (Option<Account>, String);

/// Once a service turned a request away for asking too often (429, or a 403
/// that says so), nothing like it is sent until the time it gave:
/// [`Error::Limited`] comes at once instead, also for that first one. It
/// never waits or sends again itself.
#[derive(Default)]
pub struct Pace(Mutex<HashMap<Part, Instant>>);

impl Layer for Pace {
    fn handle(&self, request: Request, next: Next) -> Result<Response, Error> {
        let part = part(&request);
        let now = Instant::now();
        if let Some(until) = self.lock().get(&part).filter(|until| **until > now) {
            return Err(Error::Limited(until.duration_since(now)));
        }
        let response = next.run(request)?;
        let Some(wait) = asks_to_wait(&response, SystemTime::now()) else {
            return Ok(response);
        };
        let now = Instant::now();
        let mut waits = self.lock();
        waits.retain(|_, until| *until > now);
        waits.insert(part, now + wait);
        Err(Error::Limited(wait))
    }
}

impl Pace {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<Part, Instant>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn part(request: &Request) -> Part {
    let origin = request.origin();
    let path = request.url.get(origin.len()..).unwrap_or_default();
    let first = path
        .trim_start_matches('/')
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    (
        request.extensions.get::<Account>().copied(),
        format!("{origin}/{first}"),
    )
}

/// How long `response` says to wait, if it was turned away for asking too
/// often.
pub(crate) fn asks_to_wait(response: &Response, now: SystemTime) -> Option<Duration> {
    let number = |name: &str| response.header(name)?.trim().parse::<u64>().ok();
    let after = number("retry-after").map(Duration::from_secs);
    let spent = number("x-ratelimit-remaining") == Some(0);
    match response.status {
        429 => {},
        // Else it is this account's to see or not: waiting changes nothing.
        403 if after.is_some() || spent => {},
        _ => return None,
    }
    let reset = || {
        let at = UNIX_EPOCH.checked_add(Duration::from_secs(number("x-ratelimit-reset")?))?;
        Some(at.duration_since(now).unwrap_or_default())
    };
    let wait = after
        .or_else(|| spent.then(reset).flatten())
        .unwrap_or(DEFAULT);
    Some(wait.clamp(Duration::from_secs(1), LONGEST))
}
