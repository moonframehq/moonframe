//! Makes the SSH key for agents: as the first of them asks for one, or as the
//! user does on the Security page.

use {
    super::{Env, Scope},
    crate::{
        SshKey,
        key::{self, Private},
        share, ssh,
    },
};

/// What the variable of the key is called.
const KEY: &str = "AGENT_SSH_KEY";

impl Env {
    /// The SSH key the user asks for before any agent did.
    pub(super) fn make_first_key(&mut self) -> Result<u64, String> {
        if !cfg!(unix) {
            return Err("SSH keys for agents need Unix sockets".into());
        }
        if self.vars.iter().any(|var| var.ssh.is_some()) {
            return Err("There is already an SSH key for agents".into());
        }
        self.make_key()
    }

    /// Makes an SSH key and the variable that names its public half's file,
    /// given everywhere, under a name no other has.
    pub(super) fn make_key(&mut self) -> Result<u64, String> {
        let name = (1..)
            .map(|count| match count {
                1 => KEY.to_owned(),
                _ => format!("{KEY}_{count}"),
            })
            .find(|name| self.vars.iter().all(|var| var.name != *name))
            .ok_or("no name is free")?;
        let (before, unsaved) = (self.vars.clone(), self.unsaved.clone());
        let dir = self.keys.as_ref().ok_or("this app keeps no files")?;
        let keep = self.keep.as_ref().ok_or("this app keeps no secrets")?;
        let private = Private::generate()?;
        let public = private.public();
        let kept_as = key::name(&public).ok_or("the new key can't be read")?;
        keep.set_private(&kept_as, Some(&private.to_kept()))
            .map_err(|error| format!("no key was made: {error}"))?;
        let path = match ssh::write_public(dir, &public) {
            Ok(path) => path,
            Err(error) => {
                let _ = keep.set_private(&kept_as, None);
                return Err(error);
            },
        };
        let added = path
            .to_str()
            .ok_or_else(|| "the key's folder has a name that is not text".to_owned())
            .and_then(|value| self.add(name, value, false, Scope::Everywhere))
            .and_then(|id| {
                if let Some(var) = self.vars.last_mut() {
                    var.ssh = Some(SshKey {
                        public,
                        hosts: Vec::new(),
                        waiting: Vec::new(),
                        within: None,
                    });
                }
                self.commit(before.clone()).map(|()| id)
            });
        // One the next launch would not know must never reach a host: the
        // user would have put it there for nothing.
        let added = match (added, self.unsaved.take()) {
            (Ok(_), Some(error)) => {
                self.vars = before;
                share(self.owner, &self.vars);
                Err(format!(
                    "no key was made, as the app can't save it: {error}"
                ))
            },
            (added, _) => added,
        };
        // As it was before: that is still what is not saved.
        if added.is_err() {
            self.unsaved = unsaved;
            ssh::remove(&path);
            if let Some(Err(error)) =
                (self.keep.as_ref()).map(|keep| keep.set_private(&kept_as, None))
            {
                tracing::warn!("env: a key no host has stays in the keyring: {error}");
            }
        }
        added
    }
}
