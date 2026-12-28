//! Reads (`GET`), whose answers are kept: a service sends one again only when
//! it changed, and a window can draw what is stored at once.

use {
    super::Accounts,
    crate::{
        fetch::{Answer, As, answer, credential, request},
        keep::pass,
        service::{Call, Need, Service},
    },
    moonframe_http::Signed,
    moonframe_http_cache::{Bounds, Cache, Disk, Scope},
    secrecy::ExposeSecret as _,
    serde_json::{Value, json},
    std::{path::PathBuf, sync::Arc, time::SystemTime},
};

impl Accounts {
    /// Opens where answers are kept, and has the client look there. Without
    /// it, each read brings its whole answer.
    pub(super) fn open_answers(&mut self, at: PathBuf) {
        match Disk::open(at, Bounds::default()) {
            Ok(disk) => {
                let cache = Arc::new(Cache::new(disk));
                // Before the others: what it answers itself is not held back.
                self.client.insert_first("cache", cache.clone());
                self.answers = Some(cache);
            },
            Err(error) => tracing::warn!("accounts: answers are not kept: {error}"),
        }
    }

    /// The name a service's answers are kept under, made with the app's
    /// secret: another app's, signed in to the same service, are not told from
    /// them by their files, nor taken for them.
    fn answers_of(&self, service: &Service) -> String {
        pass(&self.record.secret, &format!("answers {}", service.id))
    }

    /// `call` as the account signed in to `service`: its token is in the
    /// client's vault while the [`Signed`] lives.
    pub(super) fn lend(
        &mut self,
        service: &'static Service,
        call: &Call,
    ) -> Option<(As, Arc<Signed>)> {
        let token = &self.record.accounts.get(service.id)?.token;
        let scope = self.answers.as_ref().map(|cache| Scope {
            server: self.answers_of(service),
            revision: pass(&self.record.secret, token.expose_secret()),
            generation: cache.generation(),
            changes: matches!(service.need(call), Ok(Need::Change(_))),
        });
        let standing = self.standing.entry(service.id).or_default();
        let signed = standing
            .signed
            .get_or_insert_with(|| {
                let kept = self.vault.keep(credential(service, token.clone()));
                Arc::new(kept)
            })
            .clone();
        let account = signed.account();
        Some((As { account, scope }, signed))
    }

    /// What is stored of the answer to `call`, for a `party` that may read
    /// the account; never asks the user or the service.
    pub(super) fn stored(
        &mut self,
        party: &str,
        service: &'static Service,
        call: &Call,
    ) -> Result<Value, String> {
        let granted = self
            .record
            .grants
            .contains(&(party.to_owned(), service.id.to_owned()));
        let by = granted.then(|| self.lend(service, call));
        let found = by.flatten().and_then(|(by, _)| {
            let cache = self.answers.as_ref()?;
            cache.stored(&request(service, call, &by))
        });
        let (kept, checked) = found.ok_or("nothing is stored for that yet")?;
        let age = SystemTime::now().duration_since(checked);
        let mut told = told(answer(kept));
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
    if let Some(tag) = answer.tag {
        told["tag"] = tag.into();
    }
    told
}
