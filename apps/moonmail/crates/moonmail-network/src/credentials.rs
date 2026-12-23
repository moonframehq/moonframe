use {
    secrecy::SecretString,
    sha2::{Digest, Sha256},
    std::{
        error::Error,
        fs::{File, OpenOptions},
        path::Path,
    },
};

const SERVICE: &str = "dev.moonmail.account";
#[cfg(target_os = "macos")]
const ITEM_NOT_FOUND: i32 = -25300;
#[cfg(target_os = "macos")]
const INTERACTION_NOT_ALLOWED: i32 = -25308;

/// Credentials and their exclusion guard share the same identity scope.
/// `Auth` holds the guard over the entire read/refresh/write or revoke sequence.
/// Every store instance addressing the same record must contend on the same lock,
/// even when used by different archives or processes. Dropping Guard releases it.
pub trait CredentialStore {
    type Error: Error + Send + Sync + 'static;
    type Guard;
    fn lock(&self, account: &str) -> Result<Self::Guard, Self::Error>;
    fn load(&self, account: &str) -> Result<Option<SecretString>, Self::Error>;
    fn save(&self, account: &str, secret: &SecretString) -> Result<(), Self::Error>;
    fn delete(&self, account: &str) -> Result<(), Self::Error>;
}

/// The system's own secret store: the macOS Keychain, the Linux Secret
/// Service (GNOME Keyring, KWallet, KeePassXC) or Windows Credential Manager.
#[derive(Clone, Copy, Default)]
pub struct Keychain;

#[derive(Debug, thiserror::Error)]
pub enum KeychainError {
    #[cfg(target_os = "macos")]
    #[error("macOS Keychain operation failed")]
    Mac(#[from] security_framework::base::Error),
    /// A process outside the login session, as under SSH or a terminal
    /// multiplexer's server, cannot reach the Keychain or ask to unlock it.
    #[cfg(target_os = "macos")]
    #[error(
        "macOS Keychain is unavailable from this background session; open Moonmail from Finder or a Terminal window, or with `just run`"
    )]
    NoLoginSession,
    #[cfg(target_os = "macos")]
    #[error("stored credential is invalid UTF-8")]
    Utf8(#[from] std::string::FromUtf8Error),
    #[cfg(target_os = "linux")]
    #[error(
        "No desktop keyring is running. Start GNOME Keyring, KWallet or KeePassXC, then try again"
    )]
    NoKeyring,
    #[cfg(not(target_os = "macos"))]
    #[error("The system keyring could not be used. Unlock it and try again")]
    Keyring(#[source] herdr_credentials::Error),
    #[error("credential lock file operation failed")]
    Io(#[from] std::io::Error),
}

fn lock_record(root: &Path, account: &str) -> std::io::Result<File> {
    std::fs::create_dir_all(root)?;
    let mut digest = Sha256::new();
    digest.update(SERVICE.as_bytes());
    digest.update([0]);
    digest.update(account.as_bytes());
    let hash: String = digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let name = format!("{hash}.lock");
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join(name))?;
    // Unlike fs2 this says `WouldBlock` on Windows too when the lock is held.
    file.try_lock()?;
    // Never unlink lock files: a new inode would allow concurrent holders.
    Ok(file)
}

/// One lock folder for every archive, whichever one a process opened.
fn lock_shared(account: &str) -> Result<File, KeychainError> {
    let root = moonmail_store::data_dir("moonmail")?.join("credential-locks");
    Ok(lock_record(&root, account)?)
}

#[cfg(test)]
#[path = "credential_tests.rs"]
mod tests;

/// What a log may say about a Keychain record: never an account's address.
fn record_kind(account: &str) -> &str {
    if account.starts_with("oauth-client:") {
        account
    } else {
        "account"
    }
}

#[cfg(target_os = "macos")]
fn failed(
    operation: &'static str,
    account: &str,
    error: security_framework::base::Error,
) -> KeychainError {
    tracing::warn!(
        operation,
        record = record_kind(account),
        code = error.code(),
        %error,
        "Keychain operation failed"
    );
    if error.code() == INTERACTION_NOT_ALLOWED {
        KeychainError::NoLoginSession
    } else {
        error.into()
    }
}

#[cfg(target_os = "macos")]
impl CredentialStore for Keychain {
    type Error = KeychainError;
    type Guard = File;
    fn lock(&self, account: &str) -> Result<Self::Guard, Self::Error> {
        lock_shared(account)
    }
    fn load(&self, account: &str) -> Result<Option<SecretString>, Self::Error> {
        match security_framework::passwords::get_generic_password(SERVICE, account) {
            Ok(bytes) => {
                tracing::debug!(record = record_kind(account), "Keychain record loaded");
                Ok(Some(String::from_utf8(bytes)?.into()))
            },
            Err(error) if error.code() == ITEM_NOT_FOUND => {
                tracing::debug!(record = record_kind(account), "Keychain record not found");
                Ok(None)
            },
            Err(error) => Err(failed("load", account, error)),
        }
    }
    fn save(&self, account: &str, secret: &SecretString) -> Result<(), Self::Error> {
        security_framework::passwords::set_generic_password(
            SERVICE,
            account,
            secrecy::ExposeSecret::expose_secret(secret).as_bytes(),
        )
        .map_err(|error| failed("save", account, error))?;
        tracing::debug!(record = record_kind(account), "Keychain record saved");
        Ok(())
    }
    fn delete(&self, account: &str) -> Result<(), Self::Error> {
        match security_framework::passwords::delete_generic_password(SERVICE, account) {
            Ok(()) => Ok(()),
            Err(error) if error.code() == ITEM_NOT_FOUND => Ok(()),
            Err(error) => Err(failed("delete", account, error)),
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn keyring_failed(
    operation: &'static str,
    account: &str,
    error: herdr_credentials::Error,
) -> KeychainError {
    tracing::warn!(
        operation,
        record = record_kind(account),
        ?error,
        "Keyring operation failed"
    );
    #[cfg(target_os = "linux")]
    if matches!(error, herdr_credentials::Error::SecretServiceUnavailable) {
        return KeychainError::NoKeyring;
    }
    KeychainError::Keyring(error)
}

#[cfg(not(target_os = "macos"))]
impl CredentialStore for Keychain {
    type Error = KeychainError;
    type Guard = File;
    fn lock(&self, account: &str) -> Result<Self::Guard, Self::Error> {
        lock_shared(account)
    }
    fn load(&self, account: &str) -> Result<Option<SecretString>, Self::Error> {
        herdr_credentials::keyring_read(SERVICE, account)
            .map_err(|error| keyring_failed("load", account, error))
    }
    fn save(&self, account: &str, secret: &SecretString) -> Result<(), Self::Error> {
        herdr_credentials::keyring_save(SERVICE, "Moonmail account", Some(secret), account)
            .map_err(|error| keyring_failed("save", account, error))
    }
    fn delete(&self, account: &str) -> Result<(), Self::Error> {
        herdr_credentials::keyring_save(SERVICE, "Moonmail account", None, account)
            .map_err(|error| keyring_failed("delete", account, error))
    }
}
