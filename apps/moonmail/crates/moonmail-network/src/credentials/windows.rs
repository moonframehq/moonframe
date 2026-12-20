use {
    super::{
        CredentialStore, Keychain, KeychainError, SERVICE, account_hash, chunking, lock_dir,
        lock_record, record_kind,
    },
    secrecy::SecretString,
    std::fs::File,
};

struct WindowsManager<'a> {
    account: &'a str,
    username: String,
}

impl<'a> WindowsManager<'a> {
    fn new(account: &'a str) -> Self {
        // Hash the identity so neither target names nor keyring debug logs
        // expose email addresses or exceed Windows's 512-char username limit.
        let username = account_hash(account);
        Self { account, username }
    }

    fn base_target(&self) -> String {
        format!("{SERVICE}:{}", self.username)
    }

    fn entry(&self, target: &str) -> Result<keyring::Entry, KeychainError> {
        keyring::Entry::new_with_target(target, SERVICE, &self.username)
            .map_err(|error| failed("open", self.account, error))
    }
}

fn failed(operation: &'static str, account: &str, error: keyring::Error) -> KeychainError {
    tracing::warn!(
        operation,
        record = record_kind(account),
        %error,
        "Windows Credential Manager operation failed"
    );
    KeychainError::Windows(error)
}

impl chunking::RawStore for WindowsManager<'_> {
    fn read(&self, target: &str) -> Result<Option<Vec<u8>>, KeychainError> {
        match self.entry(target)?.get_secret() {
            Ok(bytes) => Ok(Some(bytes)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(failed("load", self.account, error)),
        }
    }

    fn write(&self, target: &str, bytes: &[u8]) -> Result<(), KeychainError> {
        self.entry(target)?
            .set_secret(bytes)
            .map_err(|error| failed("save", self.account, error))
    }

    fn remove(&self, target: &str) -> Result<(), KeychainError> {
        match self.entry(target)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(failed("delete", self.account, error)),
        }
    }
}

impl CredentialStore for Keychain {
    type Error = KeychainError;
    type Guard = File;

    fn lock(&self, account: &str) -> Result<Self::Guard, Self::Error> {
        lock_record(&lock_dir()?, account).map_err(Into::into)
    }

    fn load(&self, account: &str) -> Result<Option<SecretString>, Self::Error> {
        let store = WindowsManager::new(account);
        let result = chunking::load(&store, &store.base_target())?;
        tracing::debug!(
            record = record_kind(account),
            found = result.is_some(),
            "Windows Credential Manager lookup completed"
        );
        Ok(result)
    }

    fn save(&self, account: &str, secret: &SecretString) -> Result<(), Self::Error> {
        let store = WindowsManager::new(account);
        chunking::save(&store, &store.base_target(), secret)?;
        tracing::debug!(
            record = record_kind(account),
            "Windows Credential Manager record saved"
        );
        Ok(())
    }

    fn delete(&self, account: &str) -> Result<(), Self::Error> {
        let store = WindowsManager::new(account);
        chunking::delete(&store, &store.base_target())
    }
}
