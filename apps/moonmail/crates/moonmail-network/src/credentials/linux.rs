use {
    super::{
        CredentialStore, Keychain, KeychainError, SERVICE, lock_dir, lock_record, record_kind,
    },
    secrecy::{ExposeSecret, SecretString},
    std::fs::File,
};

const LABEL: &str = "Moonmail credential";

fn attributes(account: &str) -> [(&'static str, &str); 2] {
    [("service", SERVICE), ("account", account)]
}

fn failed(operation: &'static str, account: &str, error: oo7::Error) -> KeychainError {
    tracing::warn!(
        operation,
        record = record_kind(account),
        %error,
        "Linux Secret Service operation failed"
    );
    match error {
        oo7::Error::DBus(
            oo7::dbus::Error::Service(oo7::dbus::ServiceError::IsLocked(_))
            | oo7::dbus::Error::Dismissed
            | oo7::dbus::Error::NotFound(_)
            | oo7::dbus::Error::ZBus(_),
        ) => KeychainError::SecretServiceUnavailable,
        other => KeychainError::Linux(other),
    }
}

async fn open_keyring() -> Result<oo7::Keyring, oo7::Error> {
    let keyring = oo7::Keyring::new().await?;
    if keyring.is_locked().await? {
        keyring.unlock().await?;
    }
    Ok(keyring)
}

impl CredentialStore for Keychain {
    type Error = KeychainError;
    type Guard = File;

    fn lock(&self, account: &str) -> Result<Self::Guard, Self::Error> {
        lock_record(&lock_dir()?, account).map_err(Into::into)
    }

    fn load(&self, account: &str) -> Result<Option<SecretString>, Self::Error> {
        let attrs = attributes(account);
        let bytes = futures_lite::future::block_on(async {
            let keyring = open_keyring().await?;
            let items = keyring.search_items(&attrs).await?;
            let Some(item) = items.into_iter().next() else {
                return Ok(None);
            };
            let secret = item.secret().await?;
            Ok(Some(secret.as_bytes().to_vec()))
        })
        .map_err(|error| failed("load", account, error))?;
        match bytes {
            Some(raw) => {
                tracing::debug!(
                    record = record_kind(account),
                    "Linux Secret Service record loaded"
                );
                Ok(Some(String::from_utf8(raw)?.into()))
            },
            None => {
                tracing::debug!(
                    record = record_kind(account),
                    "Linux Secret Service record not found"
                );
                Ok(None)
            },
        }
    }

    fn save(&self, account: &str, secret: &SecretString) -> Result<(), Self::Error> {
        let attrs = attributes(account);
        let payload = oo7::Secret::text(secret.expose_secret());
        futures_lite::future::block_on(async {
            let keyring = open_keyring().await?;
            keyring.create_item(LABEL, &attrs, payload, true).await
        })
        .map_err(|error| failed("save", account, error))?;
        tracing::debug!(
            record = record_kind(account),
            "Linux Secret Service record saved"
        );
        Ok(())
    }

    fn delete(&self, account: &str) -> Result<(), Self::Error> {
        let attrs = attributes(account);
        futures_lite::future::block_on(async {
            let keyring = open_keyring().await?;
            keyring.delete(&attrs).await
        })
        .map_err(|error| failed("delete", account, error))?;
        Ok(())
    }
}
