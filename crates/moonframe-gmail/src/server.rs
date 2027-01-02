//! Where the mail comes from, and which of its folders are kept.

use moonmail_network::{Account, Error, LoginSecret, Provider, RemoteFolder, Result, RustImap};

type Connect = dyn Fn(&Account, &LoginSecret) -> Result<RustImap> + Send + Sync;

pub(crate) struct Server {
    account: fn(&str) -> Result<Account>,
    /// Signs in as well: a password is tried by connecting.
    connect: Box<Connect>,
    keeps: fn(&RemoteFolder) -> bool,
}

impl Server {
    pub fn gmail() -> Self {
        Self {
            account: |email| Account::preset(Provider::Google, email),
            connect: Box::new(RustImap::connect),
            // Each message once, whatever its labels, but neither Spam nor
            // Trash. Named in the user's language, so told by its role:
            // Moonmail calls Gmail's All Mail the archive.
            keeps: |folder| folder.role == Some(moonmail_core::MailboxRole::Archive),
        }
    }

    /// Gmail's own choice of folders, at another address.
    #[cfg(test)]
    pub fn gmail_at(account: fn(&str) -> Result<Account>, connect: Box<Connect>) -> Self {
        Self {
            account,
            connect,
            ..Self::gmail()
        }
    }

    #[cfg(test)]
    pub fn new(
        account: fn(&str) -> Result<Account>,
        connect: Box<Connect>,
        keeps: fn(&RemoteFolder) -> bool,
    ) -> Self {
        Self {
            account,
            connect,
            keeps,
        }
    }

    /// The account of `email`, which nothing here can write to.
    pub fn account(&self, email: &str) -> Result<Account> {
        let mut account = (self.account)(email)?;
        account.read_only = true;
        Ok(account)
    }

    pub fn connect(&self, account: &Account, secret: &LoginSecret) -> Result<RustImap> {
        // The one place a connection is made.
        if account.can_write() {
            return Err(Error::Invalid("the account must be a read-only one"));
        }
        (self.connect)(account, secret)
    }

    pub fn keeps(&self, folder: &RemoteFolder) -> bool {
        folder.selectable && (self.keeps)(folder)
    }
}
