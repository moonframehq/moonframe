//! Reads the app's own Rust makes with an account, such as the `events`
//! provider's of GitHub's runs. No window and no agent gets here: the user
//! asked for these as they connected what needs them, in Settings. They are
//! held to the service's paths as every request is, can change nothing, and
//! no token leaves this crate.

use {
    super::{Accounts, Asker, Event},
    crate::service::{Call, Method, Need, find},
    moonframe_providers::Handle,
    serde_json::Value,
    std::{
        collections::BTreeSet,
        sync::{Mutex, MutexGuard, PoisonError, mpsc::Sender},
    },
};

/// What a service answered.
pub struct Read {
    pub status: u16,
    pub body: Value,
}

pub(crate) type Told = Box<dyn FnOnce(Result<Value, String>) + Send>;

/// The provider that runs, and the accounts it is signed in to.
struct Running {
    /// Tells it from one that took its place.
    number: u64,
    events: Sender<Event>,
    host: Handle,
    signed_in: BTreeSet<String>,
}

static RUNNING: Mutex<Option<Running>> = Mutex::new(None);

fn running() -> MutexGuard<'static, Option<Running>> {
    RUNNING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether the user is signed in to `service`, by its id.
pub fn signed_in(service: &str) -> bool {
    let running = running();
    (running.as_ref()).is_some_and(|running| running.signed_in.contains(service))
}

/// Reads `path` of `service` with the user's account, off this thread. `told`
/// hears the answer once, or why there is none, and must only pass it on.
pub fn read(
    service: &str,
    path: &str,
    told: impl FnOnce(Result<Read, String>) + Send + 'static,
) -> Result<(), String> {
    let (events, host) = {
        let running = running();
        let running = running.as_ref().ok_or("the app has no accounts")?;
        (running.events.clone(), running.host.clone())
    };
    let told = move |answer: Result<Value, String>| {
        told(answer.map(|mut answer| {
            Read {
                status: answer["status"]
                    .as_u64()
                    .and_then(|status| u16::try_from(status).ok())
                    .unwrap_or_default(),
                body: answer["body"].take(),
            }
        }));
    };
    let event = Event::Inside {
        service: service.to_owned(),
        path: path.to_owned(),
        told: Box::new(told),
    };
    events
        .send(event)
        .map_err(|_| "the accounts stopped".to_owned())?;
    host.wake();
    Ok(())
}

impl Accounts {
    /// Who asks as the app itself: no mod has this name.
    const APP: &str = "";

    pub(super) fn serve_inside(&mut self, host: &Handle) {
        static NUMBERS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        self.number = NUMBERS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        *running() = Some(Running {
            number: self.number,
            events: self.sender.clone(),
            host: host.clone(),
            signed_in: BTreeSet::new(),
        });
        self.say_signed_in();
    }

    /// Keeps [`signed_in`] as it is.
    pub(super) fn say_signed_in(&self) {
        if let Some(running) = running().as_mut()
            && running.number == self.number
            && !running.signed_in.iter().eq(self.record.accounts.keys())
        {
            running.signed_in = self.record.accounts.keys().cloned().collect();
        }
    }

    pub(super) fn end_inside(&self) {
        let mut running = running();
        if (running.as_ref()).is_some_and(|running| running.number == self.number) {
            *running = None;
        }
    }

    pub(super) fn inside(&mut self, host: &Handle, service: &str, path: String, told: Told) {
        let asker = Asker::Inside(told);
        let Some(service) = find(service) else {
            Self::answer(host, asker, Err(format!("no account `{service}`")));
            return;
        };
        let call = Call {
            method: Method::Get,
            path,
            body: None,
        };
        match service.need(&call) {
            Ok(Need::Read) => self.request(host, Self::APP, service, call, asker),
            Ok(Need::Change(_)) => {
                Self::answer(host, asker, Err("the app only reads".to_owned()));
            },
            Err(error) => Self::answer(host, asker, Err(error)),
        }
    }
}
