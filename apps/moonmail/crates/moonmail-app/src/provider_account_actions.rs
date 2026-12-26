//! Finding, pausing and forgetting accounts.

use {super::actions::text, crate::provider::*};

impl Mail {
    /// Look up an address's mail servers on a thread; `tick` takes the answer.
    pub(super) fn discover_account(&mut self, message: &Data) -> Result<()> {
        anyhow::ensure!(
            self.discovery_job.is_none(),
            "Account discovery is already running"
        );
        let email = text(message, "email").trim().to_owned();
        moonmail_network::validate_address(&email)?;
        self.discovery = None;
        self.discovery_error.clear();
        let (sender, receiver) = mpsc::sync_channel(1);
        let lookup_mx = !self.demo;
        std::thread::Builder::new()
            .name("moonmail-discovery".into())
            .spawn(move || {
                let _ = sender.send(
                    crate::account_setup::discover(&email, lookup_mx)
                        .map_err(|error| format!("{error:#}")),
                );
            })?;
        self.discovery_job = Some(receiver);
        Ok(())
    }

    /// Stop syncing on its own until asked again.
    pub(super) fn pause_sync(&mut self) -> Result<()> {
        self.workers.pause();
        self.preferences.sync_paused = true;
        self.preferences.save(&self.root)?;
        self.status = "Automatic sync paused".into();
        Ok(())
    }

    /// Forget an account: its calendars, its sign-in, then its settings.
    pub(super) fn disconnect_account(&mut self, message: &Data) -> Result<()> {
        let email = text(message, "account");
        let account =
            Account::load_for(&self.root, &email)?.context("Choose a connected account")?;
        anyhow::ensure!(
            !self.demo && self.job.is_none(),
            "Wait for the current operation before disconnecting"
        );
        let disconnect = self.calendar_slot.begin_disconnect(&account.email)?;
        self.evict_calendar_account(&account.email, true)?;
        self.launch(move |root, _| {
            let _disconnect = disconnect;
            Auth::new(Keychain).forget_calendar(account.provider, &account.email)?;
            Auth::new(Keychain).disconnect(&account.email)?;
            Account::remove(&root, &account.email)?;
            Ok(())
        })?;
        Ok(())
    }
}
