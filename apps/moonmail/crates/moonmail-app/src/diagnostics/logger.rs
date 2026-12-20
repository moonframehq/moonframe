//! `tracing_subscriber::Layer` writing PII-redacted single-line log events to
//! Moonmail's rotating file logger.

use {
    super::{redact::Redactor, rotating::RotatingFile},
    std::{
        fmt::{self, Write as _},
        path::PathBuf,
        sync::Arc,
    },
    tracing::{Event, Subscriber, field::Field},
    tracing_subscriber::{EnvFilter, Layer, layer::Context, registry::LookupSpan},
};

/// Default file log filter when neither `MOONMAIL_FILE_LOG` nor `RUST_LOG` is set.
pub const DEFAULT_FILE_FILTER: &str = "info,moonmail=info,moonframe=info";

/// Tracing layer that formats every event onto one line, runs it through
/// [`Redactor::redact_line`], and appends it to [`RotatingFile`].
pub struct RedactingFileLayer {
    writer: Arc<RotatingFile>,
    redactor: Redactor,
}

impl RedactingFileLayer {
    pub fn new(writer: Arc<RotatingFile>, redactor: Redactor) -> Self {
        Self { writer, redactor }
    }
}

/// Build a filtered [`moonframe::LogLayer`] ready to pass to
/// `Moonframe::log_layer`.
pub fn layer(logs_dir: PathBuf) -> moonframe::LogLayer {
    let filter = EnvFilter::try_from_env("MOONMAIL_FILE_LOG")
        .or_else(|_| EnvFilter::try_from_default_env())
        .unwrap_or_else(|_| EnvFilter::new(DEFAULT_FILE_FILTER));
    let file = Arc::new(RotatingFile::new(logs_dir));
    Box::new(RedactingFileLayer::new(file, Redactor::new()).with_filter(filter))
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
        let _ = self.writer.write_line(&redacted);
    }
}

/// Convenience helper for installing a scoped subscriber in tests.
#[cfg(test)]
fn test_registry(writer: Arc<RotatingFile>, redactor: Redactor) -> impl Subscriber + Send + Sync {
    use tracing_subscriber::{Registry, layer::SubscriberExt as _};
    Registry::default().with(RedactingFileLayer::new(writer, redactor))
}

#[cfg(test)]
mod tests {
    use {super::*, std::fs};

    #[test]
    fn layer_redacts_emails_tokens_urls_and_paths_before_disk_write() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let file = Arc::new(RotatingFile::new(dir.path()));
        let subscriber = test_registry(Arc::clone(&file), Redactor::with_home("/Users/alice"));

        tracing::subscriber::with_default(subscriber, || {
            tracing::info!(
                account = "alice@example.com",
                url = "https://alice:hunter2@imap.example.org:993/INBOX?token=secret999",
                path = "/Users/alice/Library/Application Support/moonmail/archive.sqlite3",
                "sync failed with Bearer ya29.secret_oauth_token_1234567890"
            );
        });

        let contents = fs::read_to_string(file.active_path())?;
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
        assert!(!contents.contains("hunter2"), "{contents}");
        assert!(!contents.contains("secret999"), "{contents}");
        assert!(!contents.contains("ya29.secret_oauth_token"), "{contents}");
        assert!(!contents.contains("/Users/alice"), "{contents}");
        Ok(())
    }
}
