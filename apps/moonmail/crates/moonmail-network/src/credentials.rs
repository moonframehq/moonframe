use {
    fs2::FileExt,
    secrecy::SecretString,
    sha2::{Digest, Sha256},
    std::{
        error::Error,
        ffi::OsString,
        fs::{File, OpenOptions},
        path::{Path, PathBuf},
    },
};

#[cfg(any(target_os = "windows", test))]
mod chunking;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;

pub(crate) const SERVICE: &str = "dev.moonmail.account";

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
    #[cfg(target_os = "linux")]
    #[error("Linux Secret Service operation failed")]
    Linux(#[from] oo7::Error),
    #[cfg(target_os = "linux")]
    #[error(
        "Linux Secret Service is unavailable or locked; ensure a keyring daemon (such as GNOME Keyring or KWallet) is running and unlocked"
    )]
    SecretServiceUnavailable,
    #[cfg(target_os = "windows")]
    #[error("Windows Credential Manager operation failed")]
    Windows(#[from] keyring::Error),
    #[cfg(any(target_os = "windows", test))]
    #[error("stored credential chunk manifest is damaged")]
    CorruptChunk,
    #[error("stored credential is invalid UTF-8")]
    Utf8(#[from] std::string::FromUtf8Error),
    #[error("persistent account credentials are not supported on this platform")]
    Unsupported,
    #[error("credential lock file operation failed")]
    Io(#[from] std::io::Error),
}

pub(crate) fn lock_record(root: &Path, account: &str) -> std::io::Result<File> {
    std::fs::create_dir_all(root)?;
    let hash = account_hash(account);
    let name = format!("{hash}.lock");
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join(name))?;
    file.try_lock_exclusive()?;
    // Never unlink lock files: a new inode would allow concurrent holders.
    Ok(file)
}

pub(crate) fn account_hash(account: &str) -> String {
    let mut digest = Sha256::new();
    digest.update(SERVICE.as_bytes());
    digest.update([0]);
    digest.update(account.as_bytes());
    digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// What a log may say about a credential record: never an account's address.
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows", test))]
pub(crate) fn record_kind(account: &str) -> &str {
    if account.starts_with("oauth-client:") {
        account
    } else {
        "account"
    }
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows", test))]
fn non_empty_env(get: &impl Fn(&str) -> Option<OsString>, key: &str) -> Option<PathBuf> {
    get(key)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows", test))]
pub(crate) fn resolve_lock_dir(
    os: &str,
    get: impl Fn(&str) -> Option<OsString>,
) -> Option<PathBuf> {
    match os {
        "macos" => non_empty_env(&get, "HOME")
            .map(|home| home.join("Library/Application Support/moonmail/credential-locks")),
        "windows" => non_empty_env(&get, "LOCALAPPDATA")
            .or_else(|| non_empty_env(&get, "APPDATA"))
            .or_else(|| {
                non_empty_env(&get, "USERPROFILE").map(|home| home.join("AppData").join("Local"))
            })
            .or_else(|| non_empty_env(&get, "HOME").map(|home| home.join("AppData").join("Local")))
            .map(|base| base.join("moonmail").join("credential-locks")),
        _ => non_empty_env(&get, "XDG_DATA_HOME")
            .or_else(|| non_empty_env(&get, "HOME").map(|home| home.join(".local/share")))
            .map(|base| base.join("moonmail").join("credential-locks")),
    }
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
pub(crate) fn lock_dir() -> std::io::Result<PathBuf> {
    resolve_lock_dir(std::env::consts::OS, |key| std::env::var_os(key)).ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::NotFound, "user data directory is unset")
    })
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
impl CredentialStore for Keychain {
    type Error = KeychainError;
    type Guard = File;
    fn lock(&self, _account: &str) -> Result<Self::Guard, Self::Error> {
        Err(KeychainError::Unsupported)
    }
    fn load(&self, _account: &str) -> Result<Option<SecretString>, Self::Error> {
        Err(KeychainError::Unsupported)
    }
    fn save(&self, _account: &str, _secret: &SecretString) -> Result<(), Self::Error> {
        Err(KeychainError::Unsupported)
    }
    fn delete(&self, _account: &str) -> Result<(), Self::Error> {
        Err(KeychainError::Unsupported)
    }
}

#[cfg(test)]
#[path = "credential_tests.rs"]
mod tests;
