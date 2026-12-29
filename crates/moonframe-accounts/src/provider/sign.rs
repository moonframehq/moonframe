//! Signing in and out: a pasted token is tried before it is kept.

use {
    super::{Accounts, Asker, Event},
    crate::{
        fetch::Answer,
        keep::Account,
        service::{Call, Method, Service},
    },
    moonframe_core::Data,
    moonframe_http_cache::Known,
    moonframe_providers::Handle,
    secrecy::SecretString,
};

impl Accounts {
    /// Answers a mod that signs in, as the `sign-in` component hears it.
    pub(super) fn signed(
        host: &Handle,
        asker: Asker,
        action: &str,
        result: Result<Option<String>, String>,
    ) {
        let Asker::Mod { to, id, origin } = asker else {
            return;
        };
        let id = if id == Data::Nil {
            action.into()
        } else {
            id
        };
        let mut told = vec![
            ("reply", id),
            ("action", action.into()),
            ("ok", result.is_ok().into()),
        ];
        match result {
            Ok(Some(login)) => told.push(("login", login.into())),
            Ok(None) => {},
            Err(error) => told.push(("error", error.into())),
        }
        host.send_to_origin(origin, &to, Data::map(told));
    }

    /// A pasted token: tried before it is kept.
    pub(super) fn sign_in(
        &mut self,
        host: &Handle,
        service: &'static Service,
        token: &str,
        asker: Asker,
    ) {
        let token = token.trim();
        let error = if !(8..=4096).contains(&token.len())
            || !token.bytes().all(|byte| byte.is_ascii_graphic())
        {
            Some("that does not look like a token".to_owned())
        } else if self.standing(service).trying.is_some() {
            Some("a sign-in is already under way".to_owned())
        } else {
            if self.unread.is_some() {
                self.load();
            }
            self.unread.clone()
        };
        if let Some(error) = error {
            Self::signed(host, asker, "token", Err(error));
            return;
        }
        let token = SecretString::from(token.to_owned());
        let attempt = self.next();
        let standing = self.standing(service);
        standing.trying = Some((attempt, asker));
        standing.error = None;
        self.spawn(host, move |fetch| {
            let body = service
                .check_body
                .and_then(|body| serde_json::from_str(body).ok());
            let call = Call {
                method: if body.is_some() {
                    Method::Post
                } else {
                    Method::Get
                },
                path: service.check.to_owned(),
                body,
            };
            let result = fetch(service, &call, &token, &Known::default());
            Event::Checked {
                service,
                attempt,
                token,
                result,
            }
        });
    }

    pub(super) fn checked(
        &mut self,
        host: &Handle,
        service: &'static Service,
        attempt: u64,
        token: SecretString,
        result: Result<Answer, String>,
    ) {
        let standing = self.standing(service);
        // Cancelled meanwhile.
        let Some((_, asker)) = standing.trying.take_if(|(at, _)| *at == attempt) else {
            return;
        };
        let result = match result {
            Ok(Answer {
                status: 200, body, ..
            }) => Ok(service.login(&body)),
            Ok(Answer {
                status: 401 | 403, ..
            }) => Err(format!("{} did not take that token", service.name)),
            Ok(Answer { status, .. }) => Err(format!("{} answered {status}", service.name)),
            Err(error) => Err(error),
        };
        let mut another = false;
        let result = result.and_then(|login| {
            let account = Account {
                token,
                login: login.clone(),
            };
            let before = self.record.accounts.insert(service.id.to_owned(), account);
            // What was allowed was of one person's account. A service that
            // does not say whose a token is may have another's.
            let logins = self.record.logins.clone();
            let same = login.is_some() && logins.get(service.id) == login.as_ref();
            match &login {
                Some(login) => {
                    let id = service.id.to_owned();
                    self.record.logins.insert(id, login.clone())
                },
                None => self.record.logins.remove(service.id),
            };
            let grants = self.record.grants.clone();
            another = !same;
            if !same {
                self.record.grants.retain(|(_, id)| id != service.id);
            }
            self.save().map(|()| login).map_err(|error| {
                self.record.grants = grants;
                self.record.logins = logins;
                match before {
                    Some(before) => self.record.accounts.insert(service.id.to_owned(), before),
                    None => self.record.accounts.remove(service.id),
                };
                format!("{} took it, but it can't be kept: {error}", service.name)
            })
        });
        if another && result.is_ok() {
            // A change waiting on the user was for the other account.
            let changes: Vec<u64> = self
                .asks
                .iter()
                .filter(|ask| ask.service.id == service.id && ask.change.is_some())
                .map(|ask| ask.id)
                .collect();
            self.drop_waiting(host, "the user signed in to another account", |one| {
                changes.contains(&one.ask)
            });
        }
        if result.is_ok() {
            self.forget_answers(service);
        }
        let standing = self.standing(service);
        match &result {
            Ok(_) => {
                standing.epoch += 1;
                standing.expired = false;
                standing.error = None;
            },
            Err(error) => standing.error = Some(error.clone()),
        }
        Self::signed(host, asker, "token", result);
    }

    pub(super) fn sign_out(&mut self, host: &Handle, service: &'static Service, asker: Asker) {
        let ended = self.end(host, service);
        Self::signed(host, asker, "sign_out", ended.map(|()| None));
    }

    /// Forgets the account, and who may use it.
    pub(super) fn end(&mut self, host: &Handle, service: &'static Service) -> Result<(), String> {
        self.cancel(host, service);
        let account = self.record.accounts.remove(service.id);
        let grants = self.record.grants.clone();
        self.record.grants.retain(|(_, id)| id != service.id);
        let saved = self.save();
        if saved.is_err() {
            // Still kept, so still signed in.
            if let Some(account) = account {
                self.record.accounts.insert(service.id.to_owned(), account);
            }
            self.record.grants = grants;
        } else {
            let standing = self.standing(service);
            standing.epoch += 1;
            standing.expired = false;
            standing.error = None;
            self.forget_answers(service);
            self.drop_waiting(host, "the user signed out", |one| {
                one.service.id == service.id
            });
        }
        saved
    }

    pub(super) fn cancel(&mut self, host: &Handle, service: &'static Service) {
        if let Some((_, asker)) = self.standing(service).trying.take() {
            let error = "the sign-in was cancelled".to_owned();
            Self::signed(host, asker, "token", Err(error));
        }
    }
}
