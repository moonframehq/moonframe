//! Real Cabinet browser and filesystem provider, immutable grant, real WAV
//! codec and a recording test sink. No display or physical device is needed.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use {
    moonframe_audio::{
        AudioBackend, BitDepth, CaptureStream, DeviceInfo, PlaybackStream, PreviewPlayer,
        encode_wav,
    },
    moonframe_core::{AppLayer, Data, Roots, Workspace},
    moonframe_desktop::{
        AdmittedInput, BytesSource, CommandHandler, CommandSpec, DesktopClient, Error, Invocation,
        MAX_BYTES, ObjectRef, Registry, Reporter, RequestId, State,
    },
    moonframe_fs::offer::{Error as OfferError, WavOffer},
    moonframe_providers::{Event, Handle, from_json},
    serde_json::json,
    std::{
        fs,
        io::Read,
        path::Path,
        sync::{Arc, Mutex, mpsc},
        time::{Duration, Instant},
    },
};

/// Select the first file with the same keyboard action as Cabinet. Use only
/// the completed listing emitted by Native, including its private row metadata.
fn selected(dir: &Path) -> (Workspace, String) {
    let (tx, rx) = mpsc::channel();
    let settings = from_json(&json!({
        "start": dir,
        "writers": ["browser"],
        "file_exchange": "browser",
    }))
    .unwrap();
    let host = Handle::new(
        "fs",
        dir,
        settings,
        Arc::new(move |event| {
            if let Event::Published { data, .. } = event {
                let _ = tx.send(data);
            }
        }),
    );
    let mut provider = moonframe_fs::native();
    provider.start(&host).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let (snapshot, ticket) = loop {
        let snapshot = rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap();
        let Some(listing) = snapshot
            .get("directories")
            .and_then(|d| d.get(dir.to_str().unwrap()))
        else {
            continue;
        };
        if listing.get("partial").and_then(Data::as_bool) != Some(false) {
            continue;
        }
        let Some(Data::VirtualList(rows)) = listing.get("entries") else {
            continue;
        };
        let Some(first) = rows.get(0) else {
            continue;
        };
        let id = first.get("id").and_then(Data::as_str).unwrap();
        let ticket = format!("{}.1.{id}", rows.revision());
        break (snapshot, ticket);
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let roots = Roots::bundled(root.join("app"), vec![], AppLayer {
        path: root.join("examples/cabinet"),
        keep: vec![],
    });
    let mut ws = Workspace::open_with(roots, false, None);
    ws.set_host("fs", snapshot);
    ws.send("browser", "browser", "move-down".into());
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    (ws, ticket)
}

#[derive(Default)]
struct Player(Mutex<Vec<Vec<f32>>>);
struct Ended;

impl PlaybackStream for Ended {
    fn playhead_frame(&self) -> usize {
        0
    }

    fn levels(&self) -> Vec<f32> {
        vec![]
    }

    fn set_looping(&self, _: bool) {}

    fn finished(&self) -> bool {
        true
    }

    fn problem(&self) -> Option<String> {
        None
    }

    fn stop(self: Box<Self>) {}
}

impl AudioBackend for Player {
    fn list_inputs(&self) -> Vec<DeviceInfo> {
        vec![]
    }

    fn start_record(&self, _: Option<&str>) -> Result<Box<dyn CaptureStream>, String> {
        panic!("preview must never request capture")
    }

    fn start_play(
        &self,
        mut channels: Vec<Vec<f32>>,
        rate: u32,
        from: usize,
        to: usize,
        looping: bool,
    ) -> Result<Box<dyn PlaybackStream>, String> {
        assert_eq!(channels.len(), 1);
        assert_eq!(
            (rate, from, to, looping),
            (48_000, 0, channels[0].len(), false)
        );
        self.0.lock().unwrap().push(channels.remove(0));
        Ok(Box::new(Ended))
    }
}

impl CommandHandler for Player {
    fn start(&self, input: AdmittedInput, reporter: Reporter) -> Result<(), Error> {
        let mut bytes = Vec::new();
        input
            .open()?
            .read_to_end(&mut bytes)
            .map_err(|_| Error::Denied)?;
        let player = PreviewPlayer::start_owned(self, bytes).map_err(|_| Error::DeviceFailed)?;
        assert!(reporter.running());
        assert!(player.finished().unwrap());
        assert!(reporter.complete());
        Ok(())
    }
}

fn wav(sample: f32) -> Vec<u8> {
    encode_wav(&[vec![sample; 32_768]], 48_000, BitDepth::Float32).unwrap()
}

#[test]
fn captured_selection_survives_navigation_and_same_name_replacement() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap();
    let name = "Pacific.wav";
    let path = dir.join(name);
    fs::write(&path, wav(0.25)).unwrap();
    fs::write(dir.join("Zephyr.wav"), wav(0.5)).unwrap();
    let (mut ws, ticket) = selected(&dir);
    assert!(matches!(
        WavOffer::selected(&ws, "other", &ticket),
        Err(OfferError::Denied)
    ));
    let offer = WavOffer::selected(&ws, "browser", &ticket).unwrap();
    let object = ObjectRef::wav("cabinet", "fs", &offer.revision().to_string()).unwrap();
    ws.send("browser", "browser", "move-down".into());
    assert!(matches!(
        WavOffer::selected(&ws, "browser", &ticket),
        Err(OfferError::Stale)
    ));
    let source = BytesSource::wav(name, offer.snapshot(MAX_BYTES, || false).unwrap()).unwrap();
    fs::write(path, wav(-0.75)).unwrap();

    let registry = Registry::new();
    let client = registry.client();
    let sink = Arc::new(Player::default());
    let player = registry
        .register("player", CommandSpec::play_wav(), sink.clone())
        .unwrap();
    let _grant = registry
        .offer(&client, &player, object.clone(), Arc::new(source))
        .unwrap();
    let [offer] = client.discover(&object).unwrap().try_into().unwrap();
    let mut call = Invocation {
        request: RequestId::random(),
        target: offer.target,
        object: Some(object),
    };
    let id = client.invoke(call.clone()).unwrap();
    assert_eq!(client.invoke(call.clone()), Ok(id));
    assert_eq!(
        client.watch(id, 0).unwrap().recv().unwrap().state,
        State::Completed
    );
    call.request = RequestId::random();
    assert_eq!(client.invoke(call), Err(Error::Denied));
    assert_eq!(sink.0.lock().unwrap().as_slice(), [vec![0.25; 32_768]]);
}

#[test]
fn replacement_during_authorization_and_cancellation_mid_read_fail_closed() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap();
    let file = dir.join("Pacific.wav");
    fs::write(&file, wav(0.25)).unwrap();
    let (ws, ticket) = selected(&dir);
    let selected = || WavOffer::selected(&ws, "browser", &ticket).unwrap();
    let mut checks = 0;
    let result = selected().snapshot(MAX_BYTES, || {
        checks += 1;
        checks == 3
    });
    assert_eq!(result, Err(OfferError::Cancelled));
    let pending = selected();
    fs::rename(&file, dir.join("before.wav")).unwrap();
    fs::write(file, wav(-0.75)).unwrap();
    assert_eq!(
        pending.snapshot(MAX_BYTES, || false),
        Err(OfferError::Stale)
    );
}
