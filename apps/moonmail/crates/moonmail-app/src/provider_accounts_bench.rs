//! Snapshot and tick time with many connected accounts: `just bench-accounts`.
use {
    crate::provider::*,
    std::time::{Duration, Instant},
};

const SAMPLES: usize = 300;

/// Every account is offline, so no worker connects, and its Trash and Junk
/// have never synced, the case that needs the account's transport.
fn mail_with(root: &std::path::Path, accounts: usize) -> Result<Mail> {
    let mut archive = Archive::open(root)?;
    for index in 0..accounts {
        let mut account = Account::fastmail(&format!("account{index}@example.org"))?;
        account.offline = true;
        account.save(root)?;
        archive.discover_mailboxes(
            &account.email,
            [("INBOX", true), ("Trash", true), ("Junk", true)],
        )?;
        for (name, role) in [("Trash", MailboxRole::Trash), ("Junk", MailboxRole::Junk)] {
            let id = archive.mailbox(&account.email, name)?;
            archive.mailbox_server_role(id, Some(role))?;
        }
    }
    drop(archive);
    let mut mail = Mail::new(root.to_owned(), false);
    mail.initialize()?;
    Ok(mail)
}

#[test]
#[ignore = "a timing, run by `just bench-accounts`"]
fn snapshot_with_many_accounts() -> Result<()> {
    for accounts in [1, 32, 100] {
        let dir = tempfile::tempdir()?;
        let mail = mail_with(dir.path(), accounts)?;
        for _ in 0..20 {
            mail.snapshot()?;
        }
        report(&format!("{accounts:>3} accounts"), || {
            std::hint::black_box(mail.snapshot()?);
            Ok(())
        })?;
    }
    Ok(())
}

/// Nothing is new: a tick that only looks, as most do, and one that also
/// takes the steps due four times a second.
#[test]
#[ignore = "a timing, run by `just bench-accounts`"]
fn tick_with_many_accounts() -> Result<()> {
    for accounts in [1, 32, 100] {
        let dir = tempfile::tempdir()?;
        let mut mail = mail_with(dir.path(), accounts)?;
        let host = Handle::new("mail", dir.path(), Data::Nil, Arc::new(|_| {}));
        for _ in 0..20 {
            mail.last_slow_tick = None;
            mail.tick(&host);
        }
        report(&format!("{accounts:>3} accounts, tick"), || {
            mail.last_slow_tick = Some(Instant::now());
            mail.tick(&host);
            Ok(())
        })?;
        report(&format!("{accounts:>3} accounts, slow tick"), || {
            mail.last_slow_tick = None;
            mail.tick(&host);
            Ok(())
        })?;
    }
    Ok(())
}

/// Prints how long `step` takes.
fn report(name: &str, mut step: impl FnMut() -> Result<()>) -> Result<()> {
    let mut times = Vec::with_capacity(SAMPLES);
    for _ in 0..SAMPLES {
        let start = Instant::now();
        step()?;
        times.push(start.elapsed());
    }
    times.sort_unstable();
    let ms = |time: Duration| time.as_secs_f64() * 1000.0;
    println!(
        "{name}: median {:.4} ms, p95 {:.4} ms",
        ms(times[SAMPLES / 2]),
        ms(times[SAMPLES * 95 / 100])
    );
    Ok(())
}
