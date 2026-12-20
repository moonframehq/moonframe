//! `moonmail watch`: stream durable arrival events from `mail_events` as
//! newline-delimited JSON so external OpenCode scripts, daemons, or webhooks
//! can react to new mail without polling search or opening the GUI.
use {
    anyhow::{Context, Result, bail},
    moonmail_core::MailRepository,
    moonmail_store::{Archive, MailEvent},
    std::{io::Write, path::Path, time::Duration},
};

#[derive(Clone, Debug)]
pub struct WatchOptions {
    pub after: Option<i64>,
    pub mailbox: Option<String>,
    pub account: Option<String>,
    pub query: Option<String>,
    pub include_initial: bool,
    pub once: bool,
    pub interval: Duration,
}

impl Default for WatchOptions {
    fn default() -> Self {
        Self {
            after: None,
            mailbox: None,
            account: None,
            query: None,
            include_initial: false,
            once: false,
            interval: Duration::from_millis(500),
        }
    }
}

pub fn parse_args(args: &[String]) -> Result<WatchOptions> {
    let mut opts = WatchOptions::default();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--help" | "-h" => bail!(
                "Usage: moonmail watch [--after ID] [--mailbox ID|NAME] [--account EMAIL] [--query QUERY] [--include-initial] [--once] [--interval-ms N]"
            ),
            "--after" => {
                let raw = iter.next().context("`--after` needs an integer event ID")?;
                opts.after = Some(raw.parse::<i64>().context("`--after` must be an integer")?);
            },
            "--mailbox" => {
                opts.mailbox = Some(
                    iter.next()
                        .context("`--mailbox` needs a folder ID or name")?
                        .clone(),
                );
            },
            "--account" => {
                opts.account = Some(
                    iter.next()
                        .context("`--account` needs an email address")?
                        .clone(),
                );
            },
            "--query" => {
                opts.query = Some(
                    iter.next()
                        .context("`--query` needs a search condition")?
                        .clone(),
                );
            },
            "--include-initial" => opts.include_initial = true,
            "--once" => opts.once = true,
            "--interval-ms" => {
                let raw = iter.next().context("`--interval-ms` needs milliseconds")?;
                let ms = raw
                    .parse::<u64>()
                    .context("`--interval-ms` must be a positive integer")?
                    .clamp(50, 60_000);
                opts.interval = Duration::from_millis(ms);
            },
            other => bail!("Unknown watch flag `{other}`"),
        }
    }
    Ok(opts)
}

/// Stream matching arrival events as JSONL to `output`.
pub fn run(root: &Path, opts: &WatchOptions, mut output: impl Write) -> Result<usize> {
    let archive = Archive::open(root)?;
    let mailbox_id =
        resolve_mailbox_id(&archive, opts.mailbox.as_deref(), opts.account.as_deref())?;
    let predicate = opts
        .query
        .as_deref()
        .filter(|q| !q.trim().is_empty())
        .map(moonmail_search::parse_query)
        .transpose()?;

    let mut cursor = match opts.after {
        Some(after) => after,
        None if opts.once => 0,
        None => archive.latest_mail_event_id()?,
    };
    let mut last_version = -1i64;
    let mut emitted = 0usize;

    loop {
        let version = archive.data_version()?;
        if version != last_version {
            last_version = version;
            loop {
                let events = archive.mail_events_after(
                    cursor,
                    mailbox_id,
                    opts.account.as_deref(),
                    opts.include_initial,
                    200,
                )?;
                if events.is_empty() {
                    break;
                }
                for event in &events {
                    cursor = event.id;
                    if let Some(pred) = &predicate
                        && !event_matches(&archive, event, pred)?
                    {
                        continue;
                    }
                    serde_json::to_writer(&mut output, event)?;
                    output.write_all(b"\n")?;
                    emitted += 1;
                }
                output.flush()?;
                if events.len() < 200 {
                    break;
                }
            }
        }
        if opts.once {
            return Ok(emitted);
        }
        std::thread::sleep(opts.interval);
    }
}

fn resolve_mailbox_id(
    archive: &Archive,
    mailbox: Option<&str>,
    account: Option<&str>,
) -> Result<Option<i64>> {
    let Some(raw) = mailbox else {
        return Ok(None);
    };
    if let Ok(id) = raw.parse::<i64>() {
        return Ok(Some(id));
    }
    let found = archive
        .mailboxes()?
        .into_iter()
        .find(|b| {
            b.name.eq_ignore_ascii_case(raw)
                && account.is_none_or(|acc| b.account.eq_ignore_ascii_case(acc))
        })
        .with_context(|| format!("No folder matching `{raw}`"))?;
    Ok(Some(found.id))
}

fn event_matches(
    archive: &Archive,
    event: &MailEvent,
    predicate: &moonmail_core::MailPredicate,
) -> Result<bool> {
    let (matches, _) = archive.preview_entry_rule(event.mailbox_id, Some(predicate), 100)?;
    Ok(matches.iter().any(|row| row.id == event.message_id))
}

#[cfg(test)]
mod tests {
    use {super::*, moonmail_store::FileBlobs};

    #[test]
    fn watch_emits_jsonl_and_advances_cursor() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut archive = Archive::open(dir.path())?;
        moonmail_store::seed_demo(&mut archive, &FileBlobs::new(dir.path()))?;
        drop(archive);

        let mut buf = Vec::new();
        let opts = WatchOptions {
            after: Some(0),
            include_initial: true,
            once: true,
            ..Default::default()
        };
        let count = run(dir.path(), &opts, &mut buf)?;
        assert!(count > 0);
        let text = String::from_utf8(buf)?;
        let lines: Vec<serde_json::Value> = text
            .lines()
            .map(serde_json::from_str)
            .collect::<std::result::Result<_, _>>()?;
        assert_eq!(lines.len(), count);
        let last_id = lines.last().and_then(|v| v["id"].as_i64()).unwrap_or(0);
        assert!(last_id > 0);

        // Resuming from the last cursor emits zero duplicates.
        let mut buf2 = Vec::new();
        let count2 = run(
            dir.path(),
            &WatchOptions {
                after: Some(last_id),
                include_initial: true,
                once: true,
                ..Default::default()
            },
            &mut buf2,
        )?;
        assert_eq!(count2, 0);
        Ok(())
    }
}
