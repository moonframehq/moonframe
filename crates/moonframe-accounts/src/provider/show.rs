//! What the provider shows: `app.accounts`, which every mod reads, and what a
//! change would send, which only the mods that ask the user hear.

use {
    super::Accounts,
    crate::service::{ALL, Call},
    moonframe_connections::shared,
    moonframe_core::Data,
    moonframe_providers::{Handle, from_json},
    serde_json::{Value, json},
    std::collections::BTreeSet,
};

impl Accounts {
    pub(crate) fn snapshot(&self) -> Value {
        let services: Vec<Value> = ALL
            .iter()
            .map(|service| {
                let standing = self.standing.get(service.id);
                let account = self.record.accounts.get(service.id);
                let status = if standing.is_some_and(|one| one.trying.is_some()) {
                    "verifying"
                } else if account.is_some() {
                    "signed_in"
                } else if standing.is_some_and(|one| one.expired) {
                    "expired"
                } else {
                    "signed_out"
                };
                let mut auth = json!({ "status": status });
                if let Some(login) = account.and_then(|account| account.login.as_deref()) {
                    // Every mod reads this, an agent's window too.
                    auth["login"] = json!(masked(login));
                }
                if let Some(error) = standing
                    .and_then(|one| one.error.as_ref())
                    .or(self.unread.as_ref())
                {
                    auth["error"] = json!(error);
                }
                json!({
                    "id": service.id,
                    "name": service.name,
                    "icon": service.icon,
                    "about": service.about,
                    "access": service.access,
                    "methods": service.methods(),
                    "auth": auth,
                })
            })
            .collect();
        let asks: Vec<Value> = self
            .asks
            .iter()
            .map(|ask| {
                json!({
                    "id": ask.id,
                    "party": ask.party,
                    "account": ask.service.id,
                    "kind": if ask.change.is_some() { "change" } else { "access" },
                })
            })
            .collect();
        let pairs = |set: &BTreeSet<(String, String)>| -> Vec<Value> {
            set.iter()
                .map(|(party, service)| json!({ "party": party, "account": service }))
                .collect()
        };
        let mut shown = json!({
            "services": services,
            "asks": asks,
            "grants": pairs(&self.record.grants),
            "denied": pairs(&self.denied),
        });
        if let Some(error) = &self.unsaved {
            shown["unsaved"] = json!(error);
        }
        shown
    }

    /// Each open question, with what a change would send, to the mods that ask
    /// the user.
    /// Only from `tick`, so it reaches them in every window.
    pub(super) fn tell(&mut self, host: &Handle) {
        if !std::mem::take(&mut self.untold) {
            return;
        }
        for ask in &self.asks {
            let mut told = vec![("ask", from_json(&json!(ask.id)).unwrap_or(Data::Nil))];
            if let Some(what) = &ask.change {
                let Some(one) = self.waiting.iter().find(|one| one.ask == ask.id) else {
                    continue;
                };
                told.push(("what", what.as_str().into()));
                told.push(("text", shown(&one.call).into()));
            }
            for shell in &self.shells {
                host.send(shell, Data::map(told.clone()));
            }
        }
    }

    pub(super) fn publish(&mut self, host: &Handle) {
        self.say_signed_in();
        let snapshot = self.snapshot();
        if snapshot != self.published {
            host.publish_json(&snapshot);
            self.published = snapshot;
            shared().changed();
        }
    }
}

/// What a request sends, for the user to read.
pub(super) fn shown(call: &Call) -> String {
    call.body
        .as_ref()
        .and_then(|body| serde_json::to_string_pretty(body).ok())
        .unwrap_or_default()
        .chars()
        .flat_map(|shown| {
            let written = unseen(shown).then(|| shown.escape_unicode());
            let plain = written.is_none().then_some(shown);
            written.into_iter().flatten().chain(plain)
        })
        .collect()
}

/// Characters that show as nothing, or turn the text around them: written
/// out, so what the user reads is what is sent.
fn unseen(shown: char) -> bool {
    matches!(shown, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}')
}

/// `alex@example.com` as `al…@example.com`: enough to know one's own.
pub(crate) fn masked(login: &str) -> String {
    let (name, rest) = match login.split_once('@') {
        Some((name, host)) => (name, format!("@{host}")),
        None => (login, String::new()),
    };
    let start: String = name.chars().take(2).collect();
    format!("{start}…{rest}")
}
