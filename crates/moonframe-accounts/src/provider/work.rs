//! Work off the provider's thread: a request to a service, whose answer
//! comes back as an event and wakes the provider.

use {
    super::{Accounts, Event},
    crate::fetch::Fetch,
    moonframe_providers::Handle,
    std::sync::{Arc, Mutex, PoisonError},
};

type Work = Box<dyn FnOnce() + Send>;
/// Runs work on a thread of its own, or says why it can't.
pub(crate) type Spawn = fn(Work) -> std::io::Result<()>;

pub(super) fn thread(work: Work) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("moonframe-accounts".to_owned())
        .spawn(work)
        .map(drop)
}

impl Accounts {
    /// Runs `job`, whose event always comes: when no thread starts, as one
    /// whose request failed, so nothing waits on it for ever.
    pub(super) fn spawn(&self, host: &Handle, job: impl FnOnce(&Fetch) -> Event + Send + 'static) {
        let job = Arc::new(Mutex::new(Some(job)));
        let (kept, fetch) = (job.clone(), self.fetch.clone());
        let (sender, waker) = (self.sender.clone(), host.clone());
        let take =
            |job: &Mutex<Option<_>>| job.lock().unwrap_or_else(PoisonError::into_inner).take();
        let started = (self.spawns)(Box::new(move || {
            if let Some(job) = take(&job) {
                // The provider may be gone.
                let _ = sender.send(job(&fetch));
                waker.wake();
            }
        }));
        if let Err(error) = started
            && let Some(job) = take(&kept)
        {
            tracing::error!("accounts: cannot start a thread: {error}");
            let failed: Fetch = Arc::new(move |_, _, _, _| {
                Err(format!("the app could not start the request: {error}"))
            });
            let _ = self.sender.send(job(&failed));
            host.wake();
        }
    }
}
