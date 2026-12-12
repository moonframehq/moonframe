//! A second demuxer, opened only on first hover. The playback clock,
//! decoder, audio and subtitle state never participate in a preview seek.
use {
    crate::{
        Event, input,
        player::{Shared, lock},
    },
    ffmpeg_next::{
        self as ffmpeg, codec, format::Pixel, frame::Video, media::Type, software::scaling,
    },
    serde_json::{Value, json},
    std::{
        collections::VecDeque,
        env, fs,
        os::unix::fs::DirBuilderExt,
        path::PathBuf,
        sync::{Arc, Mutex, atomic::Ordering, mpsc},
        thread,
        time::{SystemTime, UNIX_EPOCH},
    },
};

#[derive(Default)]
pub struct Previews {
    worker: Option<Worker>,
}

#[derive(Default)]
struct Slot {
    wanted: Option<u64>,
    ready: Option<(u64, PathBuf)>,
}

struct Worker {
    slot: Arc<Mutex<Slot>>,
    wake: mpsc::SyncSender<()>,
    thread: thread::JoinHandle<()>,
}

impl Previews {
    pub fn request(
        &mut self,
        at: Option<u64>,
        file: &str,
        headers: Option<&str>,
        shared: &Arc<Shared>,
        events: &mpsc::Sender<Event>,
    ) {
        if self.worker.is_none() && at.is_some() {
            self.worker = Worker::start(file, headers, shared, events);
        }
        if let Some(worker) = &self.worker {
            lock(&worker.slot).wanted = at;
            // If a wake is pending it will already see the latest request.
            if at.is_some()
                && worker
                    .wake
                    .try_send(())
                    .is_err_and(|e| matches!(e, mpsc::TrySendError::Disconnected(_)))
            {
                self.worker = None;
            }
        }
    }

    pub fn picture(&self) -> Option<Value> {
        let slot = lock(&self.worker.as_ref()?.slot);
        let (at, path) = slot.ready.as_ref()?;
        (slot.wanted == Some(*at)).then(|| json!({"at": at, "path": path}))
    }
}

impl Drop for Previews {
    fn drop(&mut self) {
        // Player has already set stop, interrupting network reads. Let the
        // worker remove its files before the process exits.
        if let Some(worker) = self.worker.take() {
            drop(worker.wake);
            let _ = worker.thread.join();
        }
    }
}

impl Worker {
    fn start(
        file: &str,
        headers: Option<&str>,
        shared: &Arc<Shared>,
        events: &mpsc::Sender<Event>,
    ) -> Option<Self> {
        let (wake, work) = mpsc::sync_channel(1);
        let slot = Arc::new(Mutex::new(Slot::default()));
        let requested = slot.clone();
        let (file, headers, shared, events) = (
            file.to_owned(),
            headers.map(str::to_owned),
            shared.clone(),
            events.clone(),
        );
        let thread = thread::Builder::new()
            .name("preview".into())
            .spawn(move || {
                let Some(mut cache) = Cache::new() else {
                    return;
                };
                let Ok(mut source) = Source::open(&file, headers.as_deref(), &shared) else {
                    return;
                };
                while work.recv().is_ok() && !shared.stop.load(Ordering::Acquire) {
                    let Some(at) = lock(&requested).wanted else {
                        continue;
                    };
                    let current = || {
                        !shared.stop.load(Ordering::Acquire) && lock(&requested).wanted == Some(at)
                    };
                    if let Some(path) = cache.get(at, || source.picture(at, current).ok())
                        && current()
                    {
                        lock(&requested).ready = Some((at, path));
                        let _ = events.send(Event::Preview);
                    }
                }
            })
            .ok()?;
        Some(Self { slot, wake, thread })
    }
}

struct Cache {
    dir: PathBuf,
    _lease: fs::File,
    entries: VecDeque<u64>,
}

impl Cache {
    fn new() -> Option<Self> {
        let root = env::var_os("XDG_CACHE_HOME")
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))?;
        let images = root.join("moonframe/images/matinee");
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&images)
            .ok()?;
        // A force-quit skips Drop. Reclaim only directories left behind
        // by dead workers, never a concurrent player's previews.
        for old in fs::read_dir(&images).ok()?.flatten() {
            if old.file_type().is_ok_and(|kind| kind.is_dir())
                && let Ok(lease) = fs::File::open(old.path().join(".lease"))
                && lease.try_lock().is_ok()
            {
                let _ = fs::remove_dir_all(old.path());
            }
        }
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()?
            .as_nanos();
        let dir = images.join(format!("{}-{nonce}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&dir).ok()?;
        let lease = fs::File::create_new(dir.join(".lease")).ok()?;
        lease.try_lock().ok()?;
        Some(Self {
            dir,
            _lease: lease,
            entries: VecDeque::new(),
        })
    }

    fn get(&mut self, at: u64, render: impl FnOnce() -> Option<Vec<u8>>) -> Option<PathBuf> {
        let path = self.dir.join(format!("{at}.png"));
        if !self.entries.contains(&at) {
            fs::write(&path, render()?).ok()?;
            self.entries.push_back(at);
            if self.entries.len() > 32
                && let Some(old) = self.entries.pop_front()
            {
                let _ = fs::remove_file(self.dir.join(format!("{old}.png")));
            }
        }
        Some(path)
    }
}

impl Drop for Cache {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

struct Source {
    opened: input::Opened,
    video: usize,
    base: f64,
    origin: f64,
    decoder: ffmpeg::decoder::Video,
}

impl Source {
    fn open(
        file: &str,
        headers: Option<&str>,
        shared: &Arc<Shared>,
    ) -> Result<Self, ffmpeg::Error> {
        let opened = input::open(file, headers, shared)?;
        let stream = opened
            .input
            .streams()
            .best(Type::Video)
            .ok_or(ffmpeg::Error::StreamNotFound)?;
        let decoder = codec::context::Context::from_parameters(stream.parameters())?
            .decoder()
            .video()?;
        Ok(Self {
            video: stream.index(),
            base: f64::from(stream.time_base()),
            opened,
            decoder,
            origin: shared.origin(),
        })
    }

    fn picture(&mut self, at: u64, current: impl Fn() -> bool) -> Result<Vec<u8>, ffmpeg::Error> {
        let target = self.origin + at as f64;
        let micros = (target * 1_000_000.) as i64;
        self.opened.input.seek(micros, ..micros)?;
        self.decoder.flush();
        let mut frame = Video::empty();
        // Limit work on malformed streams and abandon obsolete seeks
        // between packets, including while draining delayed frames at EOF.
        for _ in 0..4096 {
            if !current() {
                return Err(ffmpeg::Error::Exit);
            }
            let mut packet = ffmpeg::Packet::empty();
            let eof = match packet.read(&mut self.opened.input) {
                Ok(()) if packet.stream() != self.video => continue,
                Ok(()) => {
                    self.decoder.send_packet(&packet)?;
                    false
                },
                Err(ffmpeg::Error::Eof) => {
                    self.decoder.send_eof()?;
                    true
                },
                Err(error) => return Err(error),
            };
            while self.decoder.receive_frame(&mut frame).is_ok() {
                if frame
                    .timestamp()
                    .is_none_or(|pts| pts as f64 * self.base + 0.001 >= target)
                {
                    return png(&frame);
                }
            }
            if eof {
                break;
            }
        }
        Err(ffmpeg::Error::Eof)
    }
}

fn png(frame: &Video) -> Result<Vec<u8>, ffmpeg::Error> {
    let (w, h) = (frame.width(), frame.height());
    let scale = (192. / f64::from(w.max(1))).min(108. / f64::from(h.max(1)));
    let (width, height) = (
        (f64::from(w) * scale).round() as u32,
        (f64::from(h) * scale).round() as u32,
    );
    let mut rgb = Video::empty();
    scaling::Context::get(
        frame.format(),
        w,
        h,
        Pixel::RGB24,
        width,
        height,
        scaling::Flags::BILINEAR,
    )?
    .run(frame, &mut rgb)?;
    let codec = ffmpeg::encoder::find(codec::Id::PNG).ok_or(ffmpeg::Error::EncoderNotFound)?;
    let mut encoder = codec::context::Context::new_with_codec(codec)
        .encoder()
        .video()?;
    encoder.set_width(width);
    encoder.set_height(height);
    encoder.set_format(Pixel::RGB24);
    encoder.set_time_base((1, 1));
    let mut encoder = encoder.open()?;
    encoder.send_frame(&rgb)?;
    let mut packet = ffmpeg::Packet::empty();
    encoder.receive_packet(&mut packet)?;
    packet
        .data()
        .map(<[u8]>::to_vec)
        .ok_or(ffmpeg::Error::InvalidData)
}
