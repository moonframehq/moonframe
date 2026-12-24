//! The trace: where time goes, as spans on a timeline.
//!
//! `MOONFRAME_TRACE=/absolute/trace.json` writes every span opened with
//! [`moonframe_core::span!`] (target `moonframe::span`) and every perf log
//! line (`moonframe::perf`) to a file in Chrome's trace event format, which
//! <https://ui.perfetto.dev> and `chrome://tracing` open: one track per
//! thread, spans nested as they ran, and arrows following a flow (a provider
//! dispatch, say) from the thread that started it to the ones that carried
//! it on. Without the variable no layer is added and every span is a
//! disabled callsite.
//!
//! The threads that open spans only time them and hand a record to a writer
//! thread, which turns it into JSON and writes it, so no file work happens
//! on the main thread. The file is a JSON array left open, as the format
//! allows, so a trace cut short by a crash or a kill still opens.

use {
    serde_json::{Map, Value, json},
    std::{
        cell::Cell,
        fmt::Debug,
        fs::File,
        io::BufWriter,
        path::PathBuf,
        sync::{
            OnceLock,
            atomic::{AtomicU64, Ordering},
            mpsc::{self, Receiver, Sender},
        },
        time::Instant,
    },
    tracing::{
        Event, Id, Subscriber,
        field::{Field, Visit},
        span::{Attributes, Record as Values},
    },
    tracing_subscriber::{
        Layer,
        filter::{LevelFilter, Targets},
        layer::Context,
        registry::LookupSpan,
    },
};

/// The layer `MOONFRAME_TRACE` asks for, filtered to spans and perf lines.
pub(crate) fn layer<S>() -> Option<impl Layer<S>>
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    let path = std::env::var_os("MOONFRAME_TRACE")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())?;
    let file = match File::create(&path) {
        Ok(file) => file,
        Err(error) => {
            eprintln!("MOONFRAME_TRACE: cannot write {}: {error}", path.display());
            return None;
        },
    };
    let (sender, receiver) = mpsc::channel();
    std::thread::Builder::new()
        .name("moonframe-trace".to_owned())
        .spawn(move || write(BufWriter::new(file), &receiver))
        .ok()?;
    let filter = Targets::new()
        .with_target("moonframe::span", LevelFilter::TRACE)
        .with_target("moonframe::perf", LevelFilter::DEBUG);
    Some(TraceLayer { sender }.with_filter(filter))
}

/// What a thread hands the writer.
#[derive(Debug)]
enum Record {
    Span {
        name: &'static str,
        target: &'static str,
        thread: u64,
        start: f64,
        duration: f64,
        args: Map<String, Value>,
        flows: Vec<(Flow, u64)>,
    },
    Instant {
        name: String,
        thread: u64,
        at: f64,
        args: Map<String, Value>,
    },
    Thread {
        thread: u64,
        name: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Flow {
    Start,
    Step,
    End,
}

impl Flow {
    fn of(field: &str) -> Option<Self> {
        match field {
            "flow_start" => Some(Self::Start),
            "flow_step" => Some(Self::Step),
            "flow_end" => Some(Self::End),
            _ => None,
        }
    }

    fn phase(self) -> &'static str {
        match self {
            Self::Start => "s",
            Self::Step => "t",
            Self::End => "f",
        }
    }
}

struct TraceLayer {
    sender: Sender<Record>,
}

/// A span still open, kept in its extensions.
struct Open {
    started: Instant,
    thread: u64,
    fields: Fields,
}

#[derive(Default)]
struct Fields {
    args: Map<String, Value>,
    flows: Vec<(Flow, u64)>,
    message: Option<String>,
}

impl Visit for Fields {
    fn record_u64(&mut self, field: &Field, value: u64) {
        if let Some(flow) = Flow::of(field.name()) {
            self.flows.push((flow, value));
        } else {
            self.args.insert(field.name().to_owned(), value.into());
        }
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.args.insert(field.name().to_owned(), value.into());
    }

    fn record_f64(&mut self, field: &Field, value: f64) {
        self.args.insert(field.name().to_owned(), value.into());
    }

    fn record_bool(&mut self, field: &Field, value: bool) {
        self.args.insert(field.name().to_owned(), value.into());
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.args.insert(field.name().to_owned(), value.into());
    }

    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        let text = format!("{value:?}");
        if field.name() == "message" {
            self.message = Some(text);
        } else {
            self.args.insert(field.name().to_owned(), text.into());
        }
    }
}

/// Microseconds since the trace began, the format's unit.
fn now(at: Instant) -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    let start = *START.get_or_init(Instant::now);
    at.saturating_duration_since(start).as_secs_f64() * 1e6
}

impl TraceLayer {
    /// This thread's id in the trace, named to the writer on first use.
    fn thread(&self) -> u64 {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        thread_local! {
            static ID: Cell<u64> = const { Cell::new(0) };
        }
        ID.with(|id| {
            if id.get() == 0 {
                id.set(NEXT.fetch_add(1, Ordering::Relaxed));
                let current = std::thread::current();
                let name = current
                    .name()
                    .map_or_else(|| format!("{:?}", current.id()), str::to_owned);
                let _ = self.sender.send(Record::Thread {
                    thread: id.get(),
                    name,
                });
            }
            id.get()
        })
    }
}

impl<S> Layer<S> for TraceLayer
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    fn on_new_span(&self, attrs: &Attributes<'_>, id: &Id, ctx: Context<'_, S>) {
        let Some(span) = ctx.span(id) else {
            return;
        };
        let mut fields = Fields::default();
        attrs.record(&mut fields);
        span.extensions_mut().insert(Open {
            started: Instant::now(),
            thread: self.thread(),
            fields,
        });
    }

    fn on_record(&self, id: &Id, values: &Values<'_>, ctx: Context<'_, S>) {
        if let Some(span) = ctx.span(id)
            && let Some(open) = span.extensions_mut().get_mut::<Open>()
        {
            values.record(&mut open.fields);
        }
    }

    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        let mut fields = Fields::default();
        event.record(&mut fields);
        let _ = self.sender.send(Record::Instant {
            name: fields
                .message
                .unwrap_or_else(|| event.metadata().name().to_owned()),
            thread: self.thread(),
            at: now(Instant::now()),
            args: fields.args,
        });
    }

    fn on_close(&self, id: Id, ctx: Context<'_, S>) {
        let ended = Instant::now();
        let Some(span) = ctx.span(&id) else {
            return;
        };
        let Some(open) = span.extensions_mut().remove::<Open>() else {
            return;
        };
        let start = now(open.started);
        let _ = self.sender.send(Record::Span {
            name: span.metadata().name(),
            target: span.metadata().target(),
            thread: open.thread,
            start,
            duration: now(ended) - start,
            args: open.fields.args,
            flows: open.fields.flows,
        });
    }
}

/// The trace events one record becomes.
fn events(record: Record) -> Vec<Value> {
    const PID: u32 = 1;
    match record {
        Record::Span {
            name,
            target,
            thread,
            start,
            duration,
            args,
            flows,
        } => {
            let mut events = vec![json!({
                "name": name, "cat": target, "ph": "X", "pid": PID, "tid": thread,
                "ts": start, "dur": duration, "args": args,
            })];
            // Inside the slice, so each flow event binds to it.
            events.extend(flows.into_iter().map(|(flow, id)| {
                json!({
                    "name": "flow", "cat": "flow", "ph": flow.phase(), "id": id,
                    "pid": PID, "tid": thread, "ts": start, "bp": "e",
                })
            }));
            events
        },
        Record::Instant {
            name,
            thread,
            at,
            args,
        } => vec![json!({
            "name": name, "cat": "moonframe::perf", "ph": "i", "s": "t",
            "pid": PID, "tid": thread, "ts": at, "args": args,
        })],
        Record::Thread { thread, name } => vec![json!({
            "name": "thread_name", "ph": "M", "pid": PID, "tid": thread,
            "args": { "name": name },
        })],
    }
}

/// Writes each record as it comes, flushing whenever the queue empties,
/// until every sender is gone.
fn write(mut out: impl std::io::Write, receiver: &Receiver<Record>) {
    if out.write_all(b"[\n").and_then(|()| out.flush()).is_err() {
        return;
    }
    while let Ok(first) = receiver.recv() {
        for record in std::iter::once(first).chain(receiver.try_iter()) {
            for event in events(record) {
                if writeln!(out, "{event},").is_err() {
                    return;
                }
            }
        }
        if out.flush().is_err() {
            return;
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        std::sync::{Arc, Mutex},
        tracing_subscriber::layer::SubscriberExt as _,
    };

    #[derive(Clone, Default)]
    struct Shared(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for Shared {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// Records what `run` traces and returns the trace's events, read back
    /// as the viewer would, closing the open array first.
    fn trace(run: impl FnOnce()) -> Vec<Value> {
        let (sender, receiver) = mpsc::channel();
        let filter = Targets::new()
            .with_target("moonframe::span", LevelFilter::TRACE)
            .with_target("moonframe::perf", LevelFilter::DEBUG);
        let subscriber =
            tracing_subscriber::registry().with(TraceLayer { sender }.with_filter(filter));
        tracing::subscriber::with_default(subscriber, run);
        let out = Shared::default();
        write(out.clone(), &receiver);
        let text = String::from_utf8(out.0.lock().unwrap().clone()).unwrap();
        let closed = format!("{}]", text.trim_end().trim_end_matches(','));
        serde_json::from_str(&closed).unwrap()
    }

    fn named<'a>(events: &'a [Value], name: &str) -> &'a Value {
        events
            .iter()
            .find(|event| event["name"] == name)
            .unwrap_or_else(|| panic!("no `{name}` in {events:#?}"))
    }

    #[test]
    fn nested_spans_become_slices_inside_their_parent() {
        let events = trace(|| {
            let _outer = moonframe_core::span!("outer", module = "files").entered();
            let _inner = moonframe_core::span!("inner").entered();
        });
        let (outer, inner) = (named(&events, "outer"), named(&events, "inner"));
        assert_eq!(outer["ph"], "X");
        assert_eq!(outer["args"]["module"], "files");
        assert_eq!(outer["tid"], inner["tid"]);
        let (o, i) = (outer["ts"].as_f64().unwrap(), inner["ts"].as_f64().unwrap());
        let end = |e: &Value| e["ts"].as_f64().unwrap() + e["dur"].as_f64().unwrap();
        assert!(o <= i && end(inner) <= end(outer));
        assert!(events.iter().any(|e| e["ph"] == "M"));
    }

    #[test]
    fn a_flow_links_spans_across_threads() {
        let events = trace(|| {
            drop(moonframe_core::span!("send", flow_start = 7_u64).entered());
            let dispatch = tracing::dispatcher::get_default(Clone::clone);
            std::thread::spawn(move || {
                tracing::dispatcher::with_default(&dispatch, || {
                    drop(moonframe_core::span!("receive", flow_step = 7_u64).entered());
                });
            })
            .join()
            .unwrap();
            let none: Option<u64> = None;
            drop(moonframe_core::span!("apply", flow_end = Some(7_u64), other = none).entered());
        });
        let flows: Vec<_> = events.iter().filter(|e| e["cat"] == "flow").collect();
        let phases: Vec<_> = flows.iter().map(|e| e["ph"].as_str().unwrap()).collect();
        assert_eq!(phases, ["s", "t", "f"]);
        assert!(flows.iter().all(|e| e["id"] == 7));
        assert_ne!(flows[0]["tid"], flows[1]["tid"]);
        assert!(named(&events, "apply")["args"].get("flow_end").is_none());
    }

    #[test]
    fn perf_lines_are_instants_and_other_targets_are_left_out() {
        let events = trace(|| {
            tracing::debug!(target: "moonframe::perf", "frame: built in 3ms");
            tracing::info!(target: "moonframe::other", "not traced");
            drop(tracing::info_span!("untraced").entered());
        });
        assert_eq!(named(&events, "frame: built in 3ms")["ph"], "i");
        assert!(
            events
                .iter()
                .all(|e| e["name"] != "not traced" && e["name"] != "untraced")
        );
    }
}
