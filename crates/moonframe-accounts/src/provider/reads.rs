//! Reads (`GET`), asked with what is stored of their answer, so a service
//! sends one again only when it changed; and what is stored, for a window to
//! draw at once.

use {
    super::Accounts,
    crate::{
        fetch::{Answer, Fetch},
        keep::pass,
        service::{Call, Method, Need, Service},
    },
    moonframe_http_cache::{self as http, Bounds, Cache, Disk, Known},
    secrecy::{ExposeSecret as _, SecretString},
    serde_json::{Value, json},
    std::{path::PathBuf, sync::Arc, time::SystemTime},
};

/// The answers kept, under names made with the app's secret: another app's,
/// signed in to the same service, are not told from them by their files, nor
/// taken for them.
pub(super) struct Reads {
    cache: Option<Arc<Cache>>,
    server: String,
    revision: String,
    /// As the request was let go: a later sign-out keeps its answer out.
    generation: u64,
    change: bool,
}

impl Reads {
    /// Makes `call`, waiting for it.
    pub(super) fn make(
        &self,
        fetch: &Fetch,
        service: &Service,
        call: &Call,
        token: &SecretString,
    ) -> Result<Answer, String> {
        let Some(cache) = &self.cache else {
            return fetch(service, call, token, &Known::default());
        };
        if call.method == Method::Get {
            return cache.get(&self.call(call), |known| fetch(service, call, token, known));
        }
        if !self.change {
            return fetch(service, call, token, &Known::default());
        }
        // Before, for reads made while it runs, and after, for those it
        // overtook: none is joined by one asked once it is done.
        cache.changed(&self.server);
        let answer = fetch(service, call, token, &Known::default());
        cache.changed(&self.server);
        answer
    }

    fn call<'a>(&'a self, call: &'a Call) -> http::Call<'a> {
        http::Call {
            server: &self.server,
            revision: &self.revision,
            address: &call.path,
            generation: self.generation,
        }
    }
}

impl Accounts {
    /// Opens where answers are kept. Without it, each read brings its whole
    /// answer.
    pub(super) fn open_answers(&mut self, at: PathBuf) {
        match Disk::open(at, Bounds::default()) {
            Ok(disk) => self.answers = Some(Arc::new(Cache::new(disk))),
            Err(error) => tracing::warn!("accounts: answers are not kept: {error}"),
        }
    }

    fn answers_of(&self, service: &Service) -> String {
        pass(&self.record.secret, &format!("answers {}", service.id))
    }

    pub(super) fn reads(&self, service: &Service, call: &Call, token: &SecretString) -> Reads {
        Reads {
            cache: self.answers.clone(),
            generation: self.answers.as_ref().map_or(0, |cache| cache.generation()),
            server: self.answers_of(service),
            revision: pass(&self.record.secret, token.expose_secret()),
            change: matches!(service.need(call), Ok(Need::Change(_))),
        }
    }

    /// What is stored of the answer to `call`, for a `party` that may read
    /// the account; never asks the user or the service.
    pub(super) fn stored(
        &self,
        party: &str,
        service: &Service,
        call: &Call,
    ) -> Result<Value, String> {
        let granted = self
            .record
            .grants
            .contains(&(party.to_owned(), service.id.to_owned()));
        let account = self.record.accounts.get(service.id);
        let found = account.filter(|_| granted).and_then(|account| {
            let reads = self.reads(service, call, &account.token);
            reads.cache.as_ref()?.stored(&reads.call(call))
        });
        let (answer, checked) = found.ok_or("nothing is stored for that yet")?;
        let age = SystemTime::now().duration_since(checked);
        let mut told = told(answer);
        told["age"] = age.map_or(0, |age| age.as_secs()).into();
        Ok(told)
    }

    /// Drops the answers of an account: signed out of, or another person's.
    pub(super) fn forget_answers(&self, service: &Service) {
        if let Some(cache) = &self.answers
            && let Err(error) = cache.forget(&self.answers_of(service))
        {
            tracing::warn!(
                "accounts: {}'s answers are still on disk: {error}",
                service.name
            );
        }
    }
}

/// An answer as who asked hears it. Two with the same `tag` are the same.
pub(super) fn told(answer: Answer) -> Value {
    let mut told = json!({ "status": answer.status, "body": answer.body });
    if let Some(tag) = answer.known.etag {
        told["tag"] = tag.into();
    }
    told
}
