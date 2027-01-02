//! Settings approval applies to one saved SSH destination and one page.
//! Never interpret a script in chat.machines as an SSH destination.

use {
    super::*,
    sheprd_client::{
        SavedHost,
        providers::{Error, ManageProviders, Operation},
        relay_host,
    },
    std::sync::OnceLock,
};

fn eligible(host: &SavedHost) -> bool {
    let name = host.target.strip_prefix("ssh://").unwrap_or(&host.target);
    host.enabled
        && name.matches('@').count() <= 1
        && !name.starts_with('@')
        && !name.ends_with('@')
        && !name.ends_with(".sheprd.invalid")
        && !relay_host::is_tunneled_target(&host.target)
        && !name.starts_with('-')
        && !name.is_empty()
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_.-+:@[]%".contains(&c))
}

/// Only the local snapshot carries choices. Browsing performs no SSH calls.
pub(super) fn choices() -> Value {
    Value::Array(
        moonframe_reach::saved()
            .into_iter()
            .filter(eligible)
            .map(|host| json!({"id":host.id, "label":host.label, "target":host.target}))
            .collect(),
    )
}

pub(super) struct Session {
    id: String,
    target: String,
    token: String,
    grant: OnceLock<ManageProviders>,
    revoked: AtomicBool,
}

impl Session {
    fn new(selection: &Value, ticket: &str) -> Option<Self> {
        Some(Self {
            id: selection["id"].as_str()?.to_owned(),
            target: selection["target"].as_str()?.to_owned(),
            token: ticket.into(),
            grant: OnceLock::new(),
            revoked: AtomicBool::new(false),
        })
    }

    fn matches(&self, message: &Value) -> bool {
        let selection = &message["remote"];
        selection["id"] == self.id
            && selection["target"] == self.target
            && selection["token"] == self.token
    }

    fn current(&self, hosts: &[SavedHost]) -> bool {
        !self.revoked.load(Ordering::Acquire)
            && hosts
                .iter()
                .any(|host| eligible(host) && host.id == self.id && host.target == self.target)
    }

    pub(super) fn verify(&self) -> bool {
        if self.current(&moonframe_reach::saved()) {
            return true;
        }
        self.revoke();
        false
    }

    pub(super) fn connect(&self, authorize: bool) -> Result<&ManageProviders, Error> {
        if !self.verify() {
            return Err(Error::UntrustedHost);
        }
        if authorize {
            let grant = ManageProviders::authorize_ssh(&self.target, "simple")?;
            self.grant.set(grant).map_err(|_| Error::UntrustedHost)?;
        }
        let grant = self.grant.get().ok_or(Error::UntrustedHost)?;
        if self.revoked.load(Ordering::Acquire) {
            grant.revoke();
            return Err(Error::UntrustedHost);
        }
        Ok(grant)
    }

    fn revoke(&self) {
        self.revoked.store(true, Ordering::Release);
        if let Some(grant) = self.grant.get() {
            grant.revoke();
        }
    }
}

impl Drop for Management {
    fn drop(&mut self) {
        for session in self.sessions.values() {
            session.revoke();
        }
    }
}

impl Management {
    pub(super) fn close(&mut self, origin: Origin) {
        self.jobs.remove(&origin);
        if let Some(session) = self.sessions.remove(&origin) {
            session.revoke();
        }
    }

    pub(super) fn matches(&self, origin: Origin, message: &Value) -> bool {
        match self.sessions.get(&origin) {
            Some(session) => session.matches(message),
            None => message.get("remote").is_none(),
        }
    }

    pub(super) fn route(
        &mut self,
        origin: Origin,
        message: &Value,
        ticket: &str,
        op: &Operation,
        isolated: bool,
    ) -> Result<Option<Arc<Session>>, ()> {
        let snapshot = matches!(op, Operation::Snapshot);
        if message.get("remote").is_none() {
            if snapshot {
                self.close(origin);
            }
            return self.matches(origin, message).then_some(None).ok_or(());
        }
        if isolated
            || matches!(op, Operation::Import { .. } | Operation::Local { .. })
            || matches!(op, Operation::Oauth {draft, ..} if draft.kind == "openai-codex")
        {
            return Err(());
        }
        if message["authorize"] == true {
            if !snapshot || message["remote"]["token"] != ticket {
                return Err(());
            }
            let session = Session::new(&message["remote"], ticket).ok_or(())?;
            self.close(origin);
            self.sessions.insert(origin, Arc::new(session));
        }
        self.sessions
            .get(&origin)
            .filter(|s| s.matches(message))
            .cloned()
            .map(Some)
            .ok_or(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn host(target: &str) -> SavedHost {
        SavedHost {
            id: "fixture".into(),
            label: "Lab".into(),
            enabled: true,
            target: target.into(),
            session: "dev".into(),
        }
    }

    #[test]
    fn enabled_saved_ssh_only_and_removal_or_replacement_breaks_approval() {
        let selection = json!({"id":"fixture","target":"tester@box"});
        let session = Session::new(&selection, "a").unwrap();
        assert!(session.current(&[host("tester@box")]));
        assert!(!session.current(&[]));
        assert!(!session.current(&[host("other@box")]));
        assert!(!session.current(&[SavedHost {
            enabled: false,
            ..host("tester@box")
        }]));
        assert!(eligible(&host("ssh://tester@box:22")));
        for target in [
            "-oProxyCommand=bad",
            "ssh box",
            "user@r-123.sheprd.invalid",
            "wsl.exe -d test",
            "host\ncmd",
        ] {
            assert!(!eligible(&host(target)));
        }
        session.revoke();
        assert!(!session.current(&[host("tester@box")]));
    }

    #[test]
    fn scopes_never_cross_windows_targets_or_requests_and_close_revokes() {
        let a = Origin::from(Some(1));
        let b = Origin::from(Some(2));
        let mut management = Management::default();
        let mut message = json!({"remote":{"id":"fixture","target":"tester@box","token":"a"}});
        let snapshot = Operation::Snapshot;
        assert!(
            management
                .route(a, &message, "a", &snapshot, false)
                .is_err()
        );
        message["authorize"] = json!(true);
        assert!(management.route(a, &message, "a", &snapshot, true).is_err());
        assert!(
            management
                .route(a, &message, "b", &snapshot, false)
                .is_err()
        );
        let active = management
            .route(a, &message, "a", &snapshot, false)
            .unwrap()
            .unwrap();
        message["authorize"] = json!(false);
        assert!(!management.matches(b, &message));
        assert!(management.matches(a, &message));
        let save = Operation::Save {
            revision: 1,
            draft: Default::default(),
        };
        assert!(management.route(a, &json!({}), "b", &save, false).is_err());
        assert!(management.route(b, &message, "b", &save, false).is_err());
        let import = Operation::Import {
            revision: 1,
            kind: "test".into(),
            source: "env:TEST".into(),
            audience: "https://example.invalid".into(),
            alias: "local".into(),
            consent: true,
        };
        assert!(management.route(a, &message, "b", &import, false).is_err());
        let automatic = Operation::Oauth {
            revision: 1,
            draft: sheprd_client::providers::Draft {
                kind: "openai-codex".into(),
                ..Default::default()
            },
        };
        assert!(
            management
                .route(a, &message, "b", &automatic, false)
                .is_err()
        );
        assert!(management.route(a, &message, "b", &save, false).is_ok());
        for field in ["id", "target", "token"] {
            let mut stale = message.clone();
            stale["remote"][field] = json!("changed");
            assert!(!management.matches(a, &stale));
        }
        assert!(
            management
                .route(a, &json!({}), "c", &snapshot, false)
                .unwrap()
                .is_none()
        );
        assert!(!active.current(&[host("tester@box")]));
        assert!(!management.matches(a, &message));
    }
}
