use {
    super::{
        CredentialStore, Keychain, KeychainError, SERVICE, lock_dir, lock_record, record_kind,
    },
    secrecy::{ExposeSecret, SecretString},
    std::fs::File,
};

pub(super) const ITEM_NOT_FOUND: i32 = -25300;
pub(super) const INTERACTION_NOT_ALLOWED: i32 = -25308;

pub(super) fn failed(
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

impl CredentialStore for Keychain {
    type Error = KeychainError;
    type Guard = File;

    fn lock(&self, account: &str) -> Result<Self::Guard, Self::Error> {
        lock_record(&lock_dir()?, account).map_err(Into::into)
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
            secret.expose_secret().as_bytes(),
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
