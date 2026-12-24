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
//! on the main thread. The writer's queue is bounded: should the file fall
//! behind, records are dropped, never waited on, and the trace says how many.
//! The file is a JSON array left open, as the format allows, so a trace cut
//! short by a crash or a kill still opens, and quitting waits briefly for
//! what is queued ([`flush`]).

use {
    serde_json::{Map, Value, json},
    std::{
        cell::Cell,
        fmt::Debug,
        fs::File,
        io::{self, BufWriter},
        path::PathBuf,
        sync::{
            Arc, OnceLock,
            atomic::{AtomicU64, Ordering},
            mpsc::{self, Receiver, SyncSender, TrySendError},
        },
        time::{Duration, Instant},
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

/// Records queued for the writer, beyond which more are dropped.
const QUEUE: usize = 1 << 16;

/// How long quitting waits for the writer.
const FLUSH_WAIT: Duration = Duration::from_secs(1);

/// The writer's queue, for [`flush`].
static WRITER: OnceLock<SyncSender<Record>> = OnceLock::new();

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
    let (sender, receiver) = mpsc::sync_channel(QUEUE);
    let layer = TraceLayer::new(sender.clone());
    let (origin, dropped) = (layer.origin, layer.dropped.clone());
    std::thread::Builder::new()
        .name("moonframe-trace".to_owned())
        .spawn(move || write(BufWriter::new(file), &receiver, origin, &dropped))
        .ok()?;
    let _ = WRITER.set(sender);
    Some(layer.with_filter(filter()))
}

fn filter() -> Targets {
    Targets::new()
        .with_target("moonframe::span", LevelFilter::TRACE)
        .with_target("moonframe::perf", LevelFilter::DEBUG)
}

/// Waits, at most [`FLUSH_WAIT`], for what was traced so far to reach the
/// file, as the app quits: the writer thread does not outlive the process.
pub(crate) fn flush() {
    let Some(sender) = WRITER.get() else {
        return;
    };
    let deadline = Instant::now() + FLUSH_WAIT;
    let (done, written) = mpsc::sync_channel(1);
    let mut record = Record::Flush(done);
    loop {
        match sender.try_send(record) {
            Ok(()) => break,
            Err(TrySendError::Full(again)) if Instant::now() < deadline => {
                record = again;
                std::thread::sleep(Duration::from_millis(1));
            },
            Err(_) => return,
        }
    }
    let _ = written.recv_timeout(deadline.saturating_duration_since(Instant::now()));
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
    /// Answered once everything queued before it is in the file.
    Flush(SyncSender<()>),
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
    sender: SyncSender<Record>,
    /// Where the trace's clock starts: before any span, so none is clipped.
    origin: Instant,
    /// Records the full queue turned away.
    dropped: Arc<AtomicU64>,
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

/// Microseconds from `origin` to `at`, the format's unit.
fn micros(origin: Instant, at: Instant) -> f64 {
    at.saturating_duration_since(origin).as_secs_f64() * 1e6
}

impl TraceLayer {
    fn new(sender: SyncSender<Record>) -> Self {
        Self {
            sender,
            origin: Instant::now(),
            dropped: Arc::default(),
        }
    }

    fn now(&self, at: Instant) -> f64 {
        micros(self.origin, at)
    }

    /// Queues `record` without waiting: a full queue drops and counts it.
    fn send(&self, record: Record) {
        if self.sender.try_send(record).is_err() {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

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
                self.send(Record::Thread {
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
        self.send(Record::Instant {
            name: fields
                .message
                .unwrap_or_else(|| event.metadata().name().to_owned()),
            thread: self.thread(),
            at: self.now(Instant::now()),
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
        let start = self.now(open.started);
        self.send(Record::Span {
            name: span.metadata().name(),
            target: span.metadata().target(),
            thread: open.thread,
            start,
            duration: self.now(ended) - start,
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
        Record::Flush(_) => Vec::new(),
    }
}

/// Writes each record as it comes, flushing whenever the queue empties,
/// until every sender is gone. Records `dropped` by a full queue are noted
/// in the trace; a failed write ends it and says so on stderr.
fn write(
    mut out: impl io::Write,
    receiver: &Receiver<Record>,
    origin: Instant,
    dropped: &AtomicU64,
) {
    if let Err(error) = write_all(&mut out, receiver, origin, dropped) {
        eprintln!("MOONFRAME_TRACE: stopped recording: {error}");
    }
}

fn write_all(
    out: &mut impl io::Write,
    receiver: &Receiver<Record>,
    origin: Instant,
    dropped: &AtomicU64,
) -> io::Result<()> {
    out.write_all(b"[\n")?;
    out.flush()?;
    let mut noted = 0;
    while let Ok(first) = receiver.recv() {
        let mut waiting = Vec::new();
        for record in std::iter::once(first).chain(receiver.try_iter()) {
            if let Record::Flush(done) = record {
                waiting.push(done);
                continue;
            }
            for event in events(record) {
                writeln!(out, "{event},")?;
            }
        }
        let lost = dropped.load(Ordering::Relaxed);
        if lost > noted {
            if noted == 0 {
                eprintln!("MOONFRAME_TRACE: the file fell behind; dropping records");
            }
            noted = lost;
            let note = json!({
                "name": format!("trace: {lost} records dropped"), "cat": "moonframe::trace",
                "ph": "i", "s": "g", "pid": 1, "tid": 0, "ts": micros(origin, Instant::now()),
            });
            writeln!(out, "{note},")?;
        }
        out.flush()?;
        for done in waiting {
            let _ = done.try_send(());
        }
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, std::sync::Mutex, tracing_subscriber::layer::SubscriberExt as _};

    #[derive(Clone, Default)]
    struct Shared(Arc<Mutex<Vec<u8>>>);

    impl io::Write for Shared {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// Records what `run` traces and returns the trace's events, read back
    /// as the viewer would, closing the open array first.
    fn trace(run: impl FnOnce()) -> Vec<Value> {
        trace_queued(QUEUE, run)
    }

    /// The same, through a queue of `capacity` the writer drains only after.
    fn trace_queued(capacity: usize, run: impl FnOnce()) -> Vec<Value> {
        let (sender, receiver) = mpsc::sync_channel(capacity);
        let layer = TraceLayer::new(sender);
        let (origin, dropped) = (layer.origin, layer.dropped.clone());
        let subscriber = tracing_subscriber::registry().with(layer.with_filter(filter()));
        tracing::subscriber::with_default(subscriber, run);
        read(&receiver, origin, &dropped)
    }

    fn read(receiver: &Receiver<Record>, origin: Instant, dropped: &AtomicU64) -> Vec<Value> {
        let out = Shared::default();
        write(out.clone(), receiver, origin, dropped);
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

    #[test]
    fn the_first_span_keeps_its_time() {
        let events = trace(|| {
            let _first = moonframe_core::span!("first").entered();
            std::thread::sleep(Duration::from_millis(3));
        });
        let first = named(&events, "first");
        assert!(first["dur"].as_f64().unwrap() >= 3000., "{first}");
    }

    #[test]
    fn a_full_queue_drops_records_and_the_trace_says_so() {
        let events = trace_queued(2, || {
            for _ in 0..6 {
                drop(moonframe_core::span!("busy").entered());
            }
        });
        let note = events
            .iter()
            .find(|e| e["cat"] == "moonframe::trace")
            .unwrap_or_else(|| panic!("no drop note in {events:#?}"));
        let dropped: u64 = note["name"]
            .as_str()
            .unwrap()
            .split(' ')
            .nth(1)
            .unwrap()
            .parse()
            .unwrap();
        assert!(dropped >= 4, "{note}");
    }

    #[test]
    fn a_flush_is_answered_once_what_came_before_is_written() {
        let (sender, receiver) = mpsc::sync_channel(4);
        let (done, written) = mpsc::sync_channel(1);
        let name = "before".to_owned();
        sender.send(Record::Thread { thread: 1, name }).unwrap();
        sender.send(Record::Flush(done)).unwrap();
        drop(sender);
        let events = read(&receiver, Instant::now(), &AtomicU64::new(0));
        assert!(written.try_recv().is_ok());
        assert_eq!(events[0]["args"]["name"], "before");
    }

    #[test]
    fn a_failed_write_stops_the_writer() {
        struct Full;
        impl io::Write for Full {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::Error::other("disk full"))
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let (sender, receiver) = mpsc::sync_channel(1);
        // Never dropped: only the failure can end the writer.
        let _sender = sender;
        write(Full, &receiver, Instant::now(), &AtomicU64::new(0));
    }
}
