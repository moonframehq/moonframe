//! The `env` native provider: reads the variables from its `secrets` as it
//! starts, on its own thread, shares them for launches, publishes what may
//! be shown of them, and takes the page's changes.

use {
    crate::{
        forget, share,
        var::{MAX_VARS, Scope, Var, check_name, check_value, dotenv, is_risky},
    },
    moonframe_core::Data,
    moonframe_providers::{Handle, Mods, Native, to_json},
    secrecy::{ExposeSecret as _, SecretString},
    serde_json::{Value, json},
    std::sync::atomic::{AtomicU64, Ordering},
};

/// The secret the record is kept as.
const NAME: &str = "env";

/// Most bytes the record takes as the secrets store keeps it, a JSON string
/// in an object: the store keeps 64 KiB a provider, its name and braces in.
const MAX_KEPT: usize = 64 * 1024 - 256;

/// Tells provider instances apart, so one stopping never takes back what a
/// newer one shared.
static INSTANCES: AtomicU64 = AtomicU64::new(1);

pub fn native() -> Box<dyn Native> {
    Box::new(Env::new(None))
}

/// Where the record is.
pub(crate) trait Keep: Send {
    fn load(&self) -> Result<Option<SecretString>, String>;
    fn save(&self, record: &SecretString) -> Result<(), String>;
}

/// The provider's own secrets.
struct Secrets(Handle);

impl Keep for Secrets {
    fn load(&self) -> Result<Option<SecretString>, String> {
        let answer = self
            .0
            .host_call("secrets", "get", &json!({ "name": NAME }).to_string())?;
        let answer: Value =
            serde_json::from_str(&answer).map_err(|_| "secrets: no answer".to_owned())?;
        Ok(answer["value"]
            .as_str()
            .map(|text| SecretString::from(text.to_owned())))
    }

    fn save(&self, record: &SecretString) -> Result<(), String> {
        let args = json!({ "name": NAME, "value": record.expose_secret() });
        self.0
            .host_call("secrets", "set", &args.to_string())
            .map(drop)
    }
}

pub(crate) struct Env {
    /// This instance, for [`share`] and [`forget`].
    owner: u64,
    keep: Option<Box<dyn Keep>>,
    pub(crate) vars: Vec<Var>,
    next: u64,
    /// Why the record could not be read; it is then never written over.
    unread: Option<String>,
    /// Why the last change is not saved: the next launch would not know it.
    unsaved: Option<String>,
    editors: Mods,
    published: Value,
}

impl Env {
    /// `keep` stands in for the provider's own secrets.
    pub(crate) fn new(keep: Option<Box<dyn Keep>>) -> Self {
        Self {
            owner: INSTANCES.fetch_add(1, Ordering::Relaxed),
            keep,
            vars: Vec::new(),
            next: 1,
            unread: None,
            unsaved: None,
            editors: Mods::default(),
            published: Value::Null,
        }
    }

    pub(crate) fn load(&mut self) {
        let Some(keep) = &self.keep else {
            return;
        };
        let kept = match keep.load() {
            Ok(kept) => kept,
            Err(error) => {
                self.unread = Some(error);
                return;
            },
        };
        self.unread = None;
        let Some(kept) = kept else {
            return;
        };
        let Ok(kept) = serde_json::from_str::<Value>(kept.expose_secret()) else {
            self.unread = Some("the saved variables can't be read".to_owned());
            return;
        };
        self.vars = kept["vars"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Var::from_kept)
            .collect();
        let highest = self.vars.iter().map(|var| var.id).max().unwrap_or(0);
        self.next = kept["next"].as_u64().unwrap_or(1).max(highest + 1);
    }

    /// Shares the change for launches, and keeps it.
    fn changed(&mut self) {
        share(self.owner, &self.vars);
        self.unsaved = self.save().err();
        if let Some(error) = &self.unsaved {
            tracing::warn!("env: not saved: {error}");
        }
    }

    fn save(&mut self) -> Result<(), String> {
        if let Some(unread) = &self.unread {
            return Err(unread.clone());
        }
        let Some(keep) = &self.keep else {
            return Ok(());
        };
        keep.save(&SecretString::from(self.record()))
    }

    fn record(&self) -> String {
        let vars: Vec<Value> = self.vars.iter().map(Var::to_kept).collect();
        json!({ "vars": vars, "next": self.next }).to_string()
    }

    /// Takes a change made since `before` when the store can keep it all;
    /// puts `before` back when it can't, as a saved change it would lose.
    fn commit(&mut self, before: Vec<Var>) -> Result<(), String> {
        let kept = Value::String(self.record()).to_string().len();
        if kept > MAX_KEPT {
            self.vars = before;
            return Err(format!(
                "the variables would take {} KiB, more than the {} KiB kept; remove some first",
                kept.div_ceil(1024),
                MAX_KEPT / 1024
            ));
        }
        self.changed();
        Ok(())
    }

    pub(crate) fn snapshot(&self) -> Value {
        let vars: Vec<Value> = self.vars.iter().map(Var::shown).collect();
        let mut shown = json!({ "vars": vars });
        if let Some(error) = &self.unsaved {
            shown["unsaved"] = json!(error);
        }
        if let Some(error) = &self.unread {
            shown["unread"] = json!(error);
        }
        shown
    }

    fn publish(&mut self, host: &Handle) {
        let snapshot = self.snapshot();
        if snapshot != self.published {
            host.publish_json(&snapshot);
            self.published = snapshot;
        }
    }

    /// What the page asked; the answer for the mod that asked.
    pub(crate) fn manage(&mut self, message: &Value) -> Option<Value> {
        if message["retry"] == true {
            self.retry();
            return None;
        }
        // What was kept can't be read: a change now would be lost, or
        // would write over it once it can.
        if let Some(unread) = &self.unread {
            let error = format!("{unread}; unlock the keyring and press Try again");
            if message["import"].is_string() {
                return Some(answer_to(message, json!({ "error": error })));
            }
            return message["save"]
                .is_object()
                .then(|| json!({ "error": error }));
        }
        if message["save"].is_object() {
            let before = self.vars.clone();
            let saved = self
                .save_one(&message["save"])
                .and_then(|id| self.commit(before).map(|()| id));
            return Some(match saved {
                Ok(id) => json!({ "saved": id }),
                Err(error) => json!({ "error": error }),
            });
        }
        if let Some(id) = message["delete"].as_u64() {
            let before = self.vars.len();
            self.vars.retain(|var| var.id != id);
            if self.vars.len() != before {
                self.changed();
            }
            return None;
        }
        if let Some(text) = message["import"].as_str() {
            let answer = self.import(text, &message["scope"], message["risky"].as_str());
            return Some(answer_to(message, answer));
        }
        None
    }

    /// Reads what was kept again when it could not be read, as after the
    /// keyring was unlocked; saves again what could not be saved.
    fn retry(&mut self) {
        if self.unread.is_some() {
            self.load();
            share(self.owner, &self.vars);
            return;
        }
        self.changed();
    }

    fn save_one(&mut self, asked: &Value) -> Result<u64, String> {
        let name = asked["name"].as_str().unwrap_or_default().trim().to_owned();
        check_name(&name)?;
        let scope = Scope::from_json(&asked["scope"])?;
        let value = asked["value"].as_str();
        if let Some(value) = value {
            check_value(value)?;
        }
        let secret = asked["secret"].as_bool().unwrap_or(true);
        let id = asked["id"].as_u64();
        let clash = self
            .vars
            .iter()
            .any(|var| Some(var.id) != id && var.name == name && var.scope == scope);
        if clash {
            return Err(format!("{name} is already given there"));
        }
        let id = match id {
            Some(id) => {
                let var = self
                    .vars
                    .iter_mut()
                    .find(|var| var.id == id)
                    .ok_or_else(|| "that variable is gone".to_owned())?;
                // Plain, every mod reads it: only who knows it may show it.
                if var.secret && !secret && value.is_none() {
                    return Err("type its value again to make it plain".to_owned());
                }
                var.name = name;
                var.secret = secret;
                var.scope = scope;
                if let Some(value) = value {
                    var.value = SecretString::from(value.to_owned());
                }
                id
            },
            None => {
                let value = value.ok_or_else(|| "give it a value".to_owned())?;
                self.add(name, value, secret, scope)?
            },
        };
        Ok(id)
    }

    fn add(
        &mut self,
        name: String,
        value: &str,
        secret: bool,
        scope: Scope,
    ) -> Result<u64, String> {
        if self.vars.len() >= MAX_VARS {
            return Err(format!("at most {MAX_VARS} variables are kept"));
        }
        let id = self.next;
        self.next += 1;
        self.vars.push(Var {
            id,
            name,
            value: SecretString::from(value.to_owned()),
            secret,
            scope,
        });
        Ok(id)
    }

    /// `risky` says what to do with names a tool may run: `keep` or `leave`
    /// them; else nothing is imported while there are some, and they are
    /// named.
    fn import(&mut self, text: &str, scope: &Value, risky: Option<&str>) -> Value {
        let scope = if scope.is_null() {
            Scope::Everywhere
        } else {
            match Scope::from_json(scope) {
                Ok(scope) => scope,
                Err(error) => return json!({ "imported": 0, "errors": [error] }),
            }
        };
        let before = self.vars.clone();
        let (mut found, mut errors) = dotenv(text);
        match risky {
            Some("keep") => {},
            Some("leave") => found.retain(|(name, _)| !is_risky(name)),
            _ => {
                let mut asks: Vec<&str> = found
                    .iter()
                    .map(|(name, _)| name.as_str())
                    .filter(|name| is_risky(name))
                    .collect();
                asks.sort_unstable();
                asks.dedup();
                if !asks.is_empty() {
                    return json!({ "asks": asks });
                }
            },
        }
        let mut imported = 0;
        for (name, value) in found {
            if let Err(error) = check_value(&value) {
                errors.push(format!("{name}: {error}"));
                continue;
            }
            if let Some(var) = self
                .vars
                .iter_mut()
                .find(|var| var.name == name && var.scope == scope)
            {
                // Kept as a secret, as every imported value is: the line may
                // hold a token the plain one never did.
                var.value = SecretString::from(value);
                var.secret = true;
                imported += 1;
                continue;
            }
            match self.add(name.clone(), &value, true, scope.clone()) {
                Ok(_) => imported += 1,
                Err(error) => errors.push(format!("{name}: {error}")),
            }
        }
        if imported > 0
            && let Err(error) = self.commit(before)
        {
            return json!({ "imported": 0, "errors": [error] });
        }
        json!({ "imported": imported, "errors": errors })
    }
}

/// `answer` with the `request` of the message it is for: the page may have
/// moved on to another import since.
fn answer_to(message: &Value, mut answer: Value) -> Value {
    if !message["request"].is_null() {
        answer["request"] = message["request"].clone();
    }
    answer
}

impl Drop for Env {
    /// The provider was stopped or removed: what it shared goes with it.
    fn drop(&mut self) {
        forget(self.owner);
    }
}

impl Native for Env {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        self.editors = Mods::from_settings(host.settings(), "env");
        if self.keep.is_none() {
            self.keep = Some(Box::new(Secrets(host.clone())));
        }
        self.load();
        if let Some(error) = &self.unread {
            tracing::warn!("env: {error}");
        }
        // Read or not, launches waiting for it go on.
        share(self.owner, &self.vars);
        self.publish(host);
        Ok(())
    }

    fn needs_tick(&self) -> bool {
        false
    }

    fn tick(&mut self, host: &Handle) {
        self.publish(host);
    }

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        if !self.editors.allows(from) {
            return;
        }
        if let Some(answer) = self.manage(&to_json(&message))
            && let Ok(answer) = moonframe_providers::from_json(&answer)
        {
            host.send(from, answer);
        }
        self.publish(host);
    }
}
