//! Mail kept outside a server: Maildir, msgvault and imported files.

use crate::provider::*;

impl Mail {
    pub(super) fn attach_maildir(&mut self, message: &Data) -> Result<()> {
        let Some(Data::List(paths)) = message.get("paths") else {
            bail!("Choose a Maildir folder")
        };
        anyhow::ensure!(paths.len() == 1, "Choose one Maildir root");
        let path = PathBuf::from(paths[0].as_str().context("Invalid Maildir path")?);
        let writer = self.writer_handle()?;
        self.launch(move |root, _| crate::live_maildir::attach_with_writer(&root, &path, &writer))?;
        self.status = "Connecting live Maildir…".into();
        Ok(())
    }

    pub(super) fn remove_msgvault(&mut self, message: &Data) -> Result<()> {
        let text = |key| {
            message
                .get(key)
                .and_then(Data::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let account = text("account");
        let writer = self.writer_handle()?;
        self.launch(move |_, _| {
            writer.write_high_labeled("remove_msgvault", move |archive| {
                archive.remove_msgvault(&account)
            })?;
            Ok(())
        })?;
        self.status = "Removing msgvault account…".into();
        Ok(())
    }

    pub(super) fn restore_msgvault(&mut self) -> Result<()> {
        let writer = self.writer_handle()?;
        self.launch(move |_, _| {
            writer.write_high_labeled("forget_removed_msgvault", |archive| {
                archive.forget_removed_msgvault()
            })?;
            let database = crate::msgvault::locate()
                .context("No msgvault archive found in $MSGVAULT_HOME or ~/.msgvault")?;
            crate::msgvault::detect_with_writer(&database, &writer)?;
            Ok(())
        })?;
        self.status = "Looking for msgvault accounts…".into();
        Ok(())
    }

    pub(super) fn import_mail(&mut self, message: &Data) -> Result<()> {
        let Some(Data::List(paths)) = message.get("paths") else {
            bail!("Choose a mail file or directory");
        };
        anyhow::ensure!(paths.len() == 1, "Choose one mail source");
        let path = PathBuf::from(paths[0].as_str().context("Invalid import path")?);
        let writer = self.writer_handle()?;
        self.launch(move |root, _| {
            crate::mail_import::from_path_with_writer(&path, &root, writer)?;
            Ok(())
        })?;
        self.status = "Importing local mail…".into();
        Ok(())
    }
}
