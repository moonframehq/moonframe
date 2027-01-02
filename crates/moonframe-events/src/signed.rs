//! Reading a service with the account the user is signed in to. The `accounts`
//! provider makes the request: no token comes here.

use {
    serde_json::{Value, json},
    std::sync::{Mutex, mpsc::Sender},
};

pub(crate) trait SignedIn: Send {
    /// Whether the user is signed in to it.
    fn ready(&self) -> bool;
    /// Asks for `path`. What it says comes back as an answer of the host's
    /// `http` would, with `tag`.
    fn read(&self, path: &str, tag: &str) -> Result<(), String>;
}

/// No account.
pub(crate) struct Nobody;

impl SignedIn for Nobody {
    fn ready(&self) -> bool {
        false
    }

    fn read(&self, _path: &str, _tag: &str) -> Result<(), String> {
        Err("not signed in".to_owned())
    }
}

/// The user's account of `service`, whose answers go to `told`.
pub(crate) struct Account {
    pub service: &'static str,
    pub told: Mutex<Sender<Value>>,
    pub wake: moonframe_providers::Handle,
}

impl SignedIn for Account {
    fn ready(&self) -> bool {
        moonframe_accounts::signed_in(self.service)
    }

    fn read(&self, path: &str, tag: &str) -> Result<(), String> {
        let told = (self.told.lock()).map_err(|_| "it stopped")?.clone();
        let (tag, wake) = (tag.to_owned(), self.wake.clone());
        moonframe_accounts::read(self.service, path, move |answer| {
            let said = match answer {
                Ok(read) => json!({ "tag": tag, "status": read.status, "body": read.body }),
                Err(error) => json!({ "tag": tag, "error": error }),
            };
            let _ = told.send(said);
            wake.wake();
        })
    }
}
