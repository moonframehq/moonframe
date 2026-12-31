//! Keep the signing row outside the environment document. Older builds
//! rewrite that document and drop fields they do not understand. Only a
//! deliberate change to this row writes its metadata, under the same lock.

use {
    super::{
        Env, Keep, Question, Scope, SecretString, Value, Var,
        consent::{Body, Field, Gate},
        json, real_folder, share,
    },
    crate::{GpgKey, gpg},
    secrecy::ExposeSecret as _,
    std::path::Path,
};

pub(super) const META: &str = "agent gpg settings";

pub(super) fn load(keep: &dyn Keep) -> Result<Option<Var>, String> {
    if !keep.keyring() {
        return Ok(None);
    }
    let Some(metadata) = keep.private(META)? else {
        return Ok(None);
    };
    let value: Value = serde_json::from_str(metadata.expose_secret())
        .map_err(|_| "Cannot read agent signing settings")?;
    let row = Var::from_kept(&value)
        .filter(|var| {
            let Some(key) = &var.gpg else {
                return false;
            };
            let folder = match &var.scope {
                Scope::Folder(_) => key
                    .within
                    .as_deref()
                    .is_some_and(|path| Path::new(path).is_absolute()),
                _ => key.within.is_none(),
            };
            // Ordinary variables accept a missing kind as "everywhere".
            // A signing permission must have exactly the persisted shape.
            folder
                && value["scope"] == var.scope.to_json()
                && var.ssh.is_none()
                && !var.secret
                && gpg::valid_email(&key.email)
                && gpg::valid_fingerprint(&key.fingerprint)
                && key.fingerprint == var.value.expose_secret()
        })
        .ok_or("Cannot read agent signing settings")?;
    Ok(Some(row))
}

impl Env {
    fn make_gpg(&mut self, email: &str, save: &Value, gate: &mut Gate) -> Result<u64, String> {
        if !cfg!(unix) {
            return Err("Commit signing needs Unix sockets".into());
        }
        if self.vars.iter().any(|var| var.gpg.is_some()) {
            return Err("There is already a GPG key for agents".into());
        }
        let name = "AGENT_GPG_KEY";
        let scope = Scope::from_json(&save["scope"])?;
        self.check_free(None, name, &scope)?;
        let within = match &scope {
            Scope::Folder(folder) => Some(real_folder(folder)?),
            _ => None,
        };
        if self.keep.as_ref().is_none_or(|keep| !keep.keyring()) {
            return Err("Signing requires the system keyring".into());
        }
        if cfg!(target_os = "linux") && save["acknowledge"] != true {
            return Err("Acknowledge that other programs can copy this key on Linux".into());
        }
        if !gpg::valid_email(email) {
            return Err("Enter the email address Git uses for commits".into());
        }
        let note = if cfg!(target_os = "linux") {
            "On Linux, any program running as you can copy the key from the unlocked keyring and sign without approval. Create a dedicated agent key?"
        } else {
            "Create a dedicated key for agent commits? The public key will include this email address."
        };
        gate.check(Question {
            title: "Agent signing key",
            action: "Create signing key",
            note,
            body: Body::Key(vec![
                Field::new("Email", [email]),
                Field::given_to(&scope, within.as_deref()),
            ]),
        })?;
        let (key, secret) = GpgKey::generate(email, within)?;
        let kept_as = key.name();
        let before = self.vars.clone();
        // The row first, then the key it names. Stopped between the two, the
        // row signs nothing and the user can delete it. The other way round
        // would leave a private key that no row names and nothing deletes.
        let saved = self
            .add(name.into(), &key.fingerprint, false, scope)
            .and_then(|id| {
                self.vars.last_mut().ok_or("No key row")?.gpg = Some(key);
                self.persist_gpg(id)?;
                let keep = self.keep.as_ref().ok_or("No keyring")?;
                keep.set_private(&kept_as, Some(&secret))?;
                Ok(id)
            });
        if saved.is_err() {
            self.vars = before;
            self.base.retain(|v| v.gpg.is_none());
            share(self.owner, &self.vars);
            if let Some(keep) = &self.keep {
                // Either may not be there. The key goes first: a row left
                // behind is shown, and deleted from the page.
                let _ = keep.set_private(&kept_as, None);
                let _ = keep.set_private(META, None);
            }
        }
        saved
    }

    fn persist_gpg(&mut self, id: u64) -> Result<(), String> {
        let row = self
            .vars
            .iter()
            .find(|v| v.id == id && v.gpg.is_some())
            .ok_or("Missing signing key")?;
        let keep = self
            .keep
            .as_ref()
            .filter(|k| k.keyring())
            .ok_or("No keyring")?;
        let record = SecretString::from(row.to_kept().to_string());
        keep.set_private(META, Some(&record))?;
        self.base.retain(|v| v.gpg.is_none());
        self.base.push(row.clone());
        self.cancel_signing();
        share(self.owner, &self.vars);
        Ok(())
    }

    pub(super) fn save_row(&mut self, save: &Value, gate: &mut Gate) -> Result<u64, String> {
        if let Some(email) = save["gpg"].as_str() {
            return self.make_gpg(email.trim(), save, gate);
        }
        let before = self.vars.clone();
        let id = self.save_one(save)?;
        if let Some((var, key)) = self
            .vars
            .iter()
            .find(|v| v.id == id)
            .and_then(|v| Some((v, v.gpg.as_ref()?)))
        {
            let question = Question::key(
                "Save permissions",
                "Allow these chats to request signatures with this key?",
                key,
                [
                    Field::new("Variable", [var.name.as_str()]),
                    Field::given_to(&var.scope, var.within()),
                ],
            );
            if let Err(error) = gate.check(question).and_then(|()| self.persist_gpg(id)) {
                self.vars = before;
                return Err(error);
            }
        } else {
            self.commit(before)?;
        }
        Ok(id)
    }

    pub(super) fn export_revocation(&self, id: u64, gate: &mut Gate) -> Result<Value, String> {
        let key = self
            .vars
            .iter()
            .find(|var| var.id == id)
            .and_then(|var| var.gpg.as_ref())
            .ok_or("No such signing key")?;
        let question = Question::key(
            "Copy certificate",
            "This copies a revocation certificate to the system clipboard. Anyone with it can revoke the key. Store it privately. It is cleared from the clipboard after one minute if it is still there.",
            key,
            None,
        );
        // The keyring is read only once the user said so in the dialog.
        gate.check(question)?;
        let copy = self.copy.ok_or("No native signing dialog is available")?;
        let keep = self
            .keep
            .as_ref()
            .filter(|k| k.keyring())
            .ok_or("No keyring")?;
        let secret = keep.private(&key.name())?.ok_or("No private key")?;
        copy(gpg::revocation(&secret, &key.fingerprint)?);
        Ok(json!({"copied":id}))
    }
}
