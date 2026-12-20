//! Non-blocking `tracing_subscriber::Layer` writing PII-redacted single-line
//! log events to Moonmail's rotating file logger via a dedicated background
//! worker thread so the UI/window thread never performs file I/O or waits on a
//! file lock.

use {
    super::{redact::Redactor, rotating::RotatingFile},
    std::{
        fmt::{self, Write as _},
        path::PathBuf,
        sync::{
            Arc,
            atomic::{AtomicU64, Ordering},
            mpsc::{self, SyncSender, TrySendError},
        },
        thread,
    },
    tracing::{Event, Subscriber, field::Field},
    tracing_subscriber::{EnvFilter, Layer, layer::Context, registry::LookupSpan},
};

/// Default file log filter when neither `MOONMAIL_FILE_LOG` nor `RUST_LOG` is set.
const DEFAULT_FILE_FILTER: &str = "info,moonmail=info,moonframe=info";
/// Bounded queue depth between emitters and the background log writer thread.
const CHANNEL_CAPACITY: usize = 512;

enum LogCommand {
    Line(String),
    #[cfg(test)]
    Flush(mpsc::Sender<()>),
}

/// Tracing layer that formats and redacts each event in memory and submits it
/// via a non-blocking bounded channel to a dedicated `moonmail-log-writer`
/// worker thread owning [`RotatingFile`].
struct RedactingFileLayer {
    sender: SyncSender<LogCommand>,
    dropped: Arc<AtomicU64>,
    redactor: Redactor,
}

impl RedactingFileLayer {
    fn spawn(writer: RotatingFile, redactor: Redactor) -> Self {
        let (sender, receiver) = mpsc::sync_channel::<LogCommand>(CHANNEL_CAPACITY);
        let dropped = Arc::new(AtomicU64::new(0));
        let worker_dropped = Arc::clone(&dropped);
        let _ = thread::Builder::new()
            .name("moonmail-log-writer".to_owned())
            .spawn(move || {
                // Blocks on `recv()` with zero polling or timers when idle.
                while let Ok(command) = receiver.recv() {
                    let lost = worker_dropped.swap(0, Ordering::Relaxed);
                    if lost > 0 {
                        let _ = writer.write_line(&format!(
                            "WARN moonmail::diagnostics: dropped {lost} log lines due to full queue"
                        ));
                    }
                    match command {
                        LogCommand::Line(line) => {
                            let _ = writer.write_line(&line);
                        },
                        #[cfg(test)]
                        LogCommand::Flush(ack) => {
                            let _ = ack.send(());
                        },
                    }
                }
            });
        Self {
            sender,
            dropped,
            redactor,
        }
    }

    #[cfg(test)]
    fn flush(&self) {
        let (tx, rx) = mpsc::channel();
        if self.sender.send(LogCommand::Flush(tx)).is_ok() {
            let _ = rx.recv();
        }
    }
}

/// Build a filtered [`moonframe::LogLayer`] ready to pass to
/// `Moonframe::log_layer`.
pub(crate) fn layer(logs_dir: PathBuf) -> moonframe::LogLayer {
    let filter = EnvFilter::try_from_env("MOONMAIL_FILE_LOG")
        .or_else(|_| EnvFilter::try_from_default_env())
        .unwrap_or_else(|_| EnvFilter::new(DEFAULT_FILE_FILTER));
    let file = RotatingFile::new(logs_dir);
    Box::new(RedactingFileLayer::spawn(file, Redactor::new()).with_filter(filter))
}

struct FieldCollector {
    message: Option<String>,
    fields: Vec<(String, String)>,
}

impl FieldCollector {
    fn new() -> Self {
        Self {
            message: None,
            fields: Vec::new(),
        }
    }

    fn push(&mut self, field: &Field, value: String) {
        if field.name() == "message" {
            self.message = Some(value);
        } else {
            self.fields.push((field.name().to_owned(), value));
        }
    }
}

impl tracing::field::Visit for FieldCollector {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.push(field, value.to_owned());
    }

    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.push(field, format!("{value:?}"));
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.push(field, value.to_string());
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.push(field, value.to_string());
    }

    fn record_f64(&mut self, field: &Field, value: f64) {
        self.push(field, format!("{value:.3}"));
    }

    fn record_bool(&mut self, field: &Field, value: bool) {
        self.push(field, value.to_string());
    }
}

fn format_event(event: &Event<'_>) -> String {
    let meta = event.metadata();
    let timestamp = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ");
    let mut collector = FieldCollector::new();
    event.record(&mut collector);

    let mut line = String::with_capacity(128);
    let _ = write!(line, "{timestamp} {:<5} {}:", meta.level(), meta.target());
    if let Some(message) = collector.message {
        let _ = write!(line, " {message}");
    }
    for (name, value) in collector.fields {
        let _ = write!(line, " {name}={value}");
    }
    line
}

impl<S> Layer<S> for RedactingFileLayer
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        let raw = format_event(event);
        let redacted = self.redactor.redact_line(&raw);
        if let Err(TrySendError::Full(_)) = self.sender.try_send(LogCommand::Line(redacted)) {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use {
        super::*,
        std::fs,
        tracing_subscriber::{Registry, layer::SubscriberExt as _},
    };

    #[test]
    fn layer_redacts_and_writes_asynchronously_without_blocking() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let writer = RotatingFile::new(dir.path());
        let active_path = writer.active_path();
        let layer = RedactingFileLayer::spawn(writer, Redactor::with_home("/Users/alice"));
        let flush_sender = layer.sender.clone();
        let subscriber = Registry::default().with(layer);

        tracing::subscriber::with_default(subscriber, || {
            tracing::info!(
                account = "alice@example.com",
                mail_password = "hunter'sword",
                url = "https://alice:hunter2@imap.example.org:993/INBOX?token=secret999",
                path = "/Users/alice/Library/Application Support/moonmail/archive.sqlite3",
                "sync failed with Bearer ya29.secret_oauth_token_1234567890"
            );
        });

        let (tx, rx) = mpsc::channel();
        let _ = flush_sender.send(LogCommand::Flush(tx));
        let _ = rx.recv();

        let contents = fs::read_to_string(&active_path)?;
        assert!(contents.contains("INFO"), "{contents}");
        assert!(
            contents.contains("https://imap.example.org:993/[REDACTED]"),
            "{contents}"
        );
        assert!(
            contents.contains("~/Library/Application Support/moonmail/archive.sqlite3"),
            "{contents}"
        );
        assert!(!contents.contains("alice@example.com"), "{contents}");
        assert!(!contents.contains("hunter'sword"), "{contents}");
        assert!(!contents.contains("hunter2"), "{contents}");
        assert!(!contents.contains("secret999"), "{contents}");
        assert!(!contents.contains("ya29.secret_oauth_token"), "{contents}");
        assert!(!contents.contains("/Users/alice"), "{contents}");
        Ok(())
    }

    #[test]
    fn flush_helper_synchronizes_worker() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let writer = RotatingFile::new(dir.path());
        let active_path = writer.active_path();
        let layer = RedactingFileLayer::spawn(writer, Redactor::with_home("/Users/alice"));
        let _ = layer
            .sender
            .try_send(LogCommand::Line("hello diagnostics".to_owned()));
        layer.flush();
        assert!(fs::read_to_string(active_path)?.contains("hello diagnostics"));
        Ok(())
    }
}
