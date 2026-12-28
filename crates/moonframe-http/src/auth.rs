//! Tokens, and putting one on a request where no layer sees it.

use {
    crate::{Error, HeaderName, HeaderValue, Request, Response, Transport},
    secrecy::{ExposeSecret as _, SecretString},
    std::{
        collections::HashMap,
        sync::{
            Arc, Mutex, MutexGuard, PoisonError,
            atomic::{AtomicU64, Ordering},
        },
    },
};

/// Who a request is made as: put it in [`Request::extensions`]. It names a
/// [`Credential`] in a [`Vault`], and says nothing of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Account(u64);

/// A token, and where it may go.
pub struct Credential {
    /// `https://` and the host: it is sent nowhere else.
    pub origin: String,
    pub header: HeaderName,
    /// What goes before the token in that header, such as `Bearer `.
    pub prefix: &'static str,
    pub token: SecretString,
}

/// The tokens in use. It gives none back: only [`Auth`] reads them.
#[derive(Clone, Default)]
pub struct Vault(Arc<Mutex<HashMap<Account, Arc<Credential>>>>);

impl Vault {
    /// Keeps `credential` as long as what it returns lives.
    pub fn keep(&self, credential: Credential) -> Signed {
        // Across vaults: an account of one is nobody in another.
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let account = Account(NEXT.fetch_add(1, Ordering::Relaxed));
        self.lock().insert(account, Arc::new(credential));
        Signed {
            account,
            vault: self.clone(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<Account, Arc<Credential>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A token in a [`Vault`], until this is dropped.
pub struct Signed {
    account: Account,
    vault: Vault,
}

impl Signed {
    pub fn account(&self) -> Account {
        self.account
    }
}

impl Drop for Signed {
    fn drop(&mut self) {
        self.vault.lock().remove(&self.account);
    }
}

/// Puts an [`Account`]'s token on its requests. See [`Client::signed`].
///
/// [`Client::signed`]: crate::Client::signed
pub struct Auth(Vault);

impl Auth {
    pub fn new(vault: Vault) -> Self {
        Self(vault)
    }

    /// A request of no account goes out as it is.
    pub(crate) fn send(
        &self,
        mut request: Request,
        transport: &dyn Transport,
    ) -> Result<Response, Error> {
        let Some(account) = request.extensions.get::<Account>().copied() else {
            return transport.send(request);
        };
        let credential = self.0.lock().get(&account).cloned();
        let credential = credential.ok_or_else(|| Error::Refused("signed out".to_owned()))?;
        // The whole origin, so neither `https://api.example.com.evil.example`
        // nor `https://api.example.com@evil.example` passes for it.
        if request.origin() != credential.origin {
            return Err(Error::Refused(
                "this account's token does not go to that address".to_owned(),
            ));
        }
        let token = credential.token.expose_secret();
        let mut value = HeaderValue::from_str(&format!("{}{token}", credential.prefix))
            .map_err(|_| Error::Refused("the token can't be sent".to_owned()))?;
        value.set_sensitive(true);
        request.headers.insert(credential.header.clone(), value);
        let response = transport.send(request)?;
        // A service that repeats what it was sent would hand it to every layer,
        // and to who asked.
        let repeats = |bytes: &[u8]| {
            !token.is_empty()
                && bytes
                    .windows(token.len())
                    .any(|part| part == token.as_bytes())
        };
        if repeats(&response.body)
            || response
                .headers
                .values()
                .any(|value| repeats(value.as_bytes()))
        {
            return Err(Error::Refused(
                "the answer has the account's token in it".to_owned(),
            ));
        }
        Ok(response)
    }
}
