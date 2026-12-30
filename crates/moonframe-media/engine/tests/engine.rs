//! The engine as an app drives it: real files (made by the `ffmpeg` command,
//! skipped without it), messages on stdin, state on stdout, and frames read
//! back from the ring.

#![allow(clippy::unwrap_used, clippy::expect_used, unsafe_code)]

use {
    moonframe_frames::Reader,
    serde_json::{Value, json},
    std::{
        io::{BufRead, BufReader, Write},
        path::{Path, PathBuf},
        process::{Child, ChildStdin, Command, Stdio},
        sync::mpsc::{self, Receiver},
        thread,
        time::{Duration, Instant},
    },
};

const ENGINE: &str = env!("CARGO_BIN_EXE_moonframe-media-engine");

/// A folder of test files: a test pattern with a 440 Hz tone, and a red
/// picture with an 880 Hz one. None without `ffmpeg`.
fn fixtures(name: &str) -> Option<PathBuf> {
    let dir = std::env::temp_dir().join(format!("moonframe-media-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let make = |file: &str, video: &str, tone: u32, seconds: u32| {
        Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
            ])
            .arg(format!("{video}:duration={seconds}"))
            .args(["-f", "lavfi", "-i"])
            .arg(format!(
                "sine=frequency={tone}:duration={seconds}:sample_rate=48000"
            ))
            .args([
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-shortest",
            ])
            .arg(dir.join(file))
            .status()
    };
    let made = make("pattern.mp4", "testsrc2=size=320x180:rate=25", 440, 6)
        .and_then(|_| make("red.mp4", "color=c=red:size=160x90:rate=25", 880, 4));
    match made {
        Ok(status) if status.success() => Some(dir),
        Ok(_) => {
            // No libx264: VideoToolbox's encoder then.
            let status = Command::new("sh")
                .arg("-c")
                .arg(format!(
                    "cd '{}' && ffmpeg -hide_banner -loglevel error -y -f lavfi -i testsrc2=size=320x180:rate=25:duration=6 -f lavfi -i sine=frequency=440:duration=6:sample_rate=48000 -c:v h264_videotoolbox -c:a aac -shortest pattern.mp4 && ffmpeg -hide_banner -loglevel error -y -f lavfi -i color=c=red:size=160x90:rate=25:duration=4 -f lavfi -i sine=frequency=880:duration=4:sample_rate=48000 -c:v h264_videotoolbox -c:a aac -shortest red.mp4",
                    dir.display()
                ))
                .status()
                .ok()?;
            status.success().then_some(dir)
        },
        Err(_) => {
            eprintln!("no ffmpeg command: skipped");
            None
        },
    }
}

fn document(dir: &Path) -> Value {
    json!({
        "fps": 25, "width": 320, "height": 180, "sample_rate": 48000,
        "media": {
            "m1": { "path": dir.join("pattern.mp4") },
            "m2": { "path": dir.join("red.mp4") },
        },
        "tracks": [
            { "id": "V2", "kind": "video", "clips": [
                { "id": "o1", "media": "m2", "start": 1.0, "in": 0.0, "duration": 1.0 } ] },
            { "id": "V1", "kind": "video", "clips": [
                { "id": "v1", "media": "m1", "start": 0.0, "in": 2.0, "duration": 3.0 } ] },
            { "id": "A1", "kind": "audio", "gain_db": -6, "clips": [
                { "id": "a1", "media": "m1", "start": 0.0, "in": 2.0, "duration": 3.0 } ] },
            { "id": "A2", "kind": "audio", "muted": true, "clips": [
                { "id": "a2", "media": "m2", "start": 0.0, "in": 0.0, "duration": 3.0 } ] },
        ],
    })
}

struct Engine {
    child: Child,
    input: ChildStdin,
    lines: Receiver<Value>,
    state: Value,
}

impl Engine {
    fn start(cache: &Path) -> Self {
        let mut child = Command::new(ENGINE)
            .env("MOONFRAME_MEDIA_SILENT", "1")
            .env("MOONFRAME_MEDIA_CACHE", cache)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take().unwrap();
        let output = child.stdout.take().unwrap();
        let (sender, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                let Ok(line) = line else {
                    return;
                };
                if sender.send(serde_json::from_str(&line).unwrap()).is_err() {
                    return;
                }
            }
        });
        Self {
            child,
            input,
            lines,
            state: Value::Null,
        }
    }

    fn send(&mut self, message: Value) {
        writeln!(
            self.input,
            "{}",
            json!({ "from": "test", "message": message })
        )
        .unwrap();
    }

    /// Waits for a line `found` accepts: a publish (the state) or a send.
    fn wait(&mut self, what: &str, found: impl Fn(&Value) -> bool) -> Value {
        let until = Instant::now() + Duration::from_secs(60);
        while Instant::now() < until {
            let Ok(line) = self.lines.recv_timeout(Duration::from_millis(100)) else {
                continue;
            };
            if let Some(state) = line.get("publish") {
                self.state = state.clone();
            }
            if found(&line) {
                return line;
            }
        }
        panic!("waited in vain for {what}; last state {:#}", self.state);
    }

    fn state(&mut self, what: &str, found: impl Fn(&Value) -> bool) -> Value {
        self.wait(what, |line| line.get("publish").is_some_and(&found))["publish"].clone()
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The colour in the middle of the newest frame in `ring`.
fn middle(ring: &str) -> [u8; 3] {
    let reader = Reader::open(ring).unwrap();
    reader
        .read(reader.latest(), |info, pixels, bytes| {
            // SAFETY: `read` hands out `bytes` readable bytes.
            let pixels = unsafe { std::slice::from_raw_parts(pixels, bytes) };
            let at =
                (info.height as usize / 2) * info.stride as usize + (info.width as usize / 2) * 4;
            [pixels[at], pixels[at + 1], pixels[at + 2]]
        })
        .unwrap()
}

fn red(colour: [u8; 3]) -> bool {
    colour[0] > 200 && colour[1] < 60 && colour[2] < 60
}

/// The loudest peak of a file, through the engine's own probe.
fn loudest(file: &Path, cache: &Path) -> (Value, f64) {
    let output = Command::new(ENGINE)
        .args(["probe".as_ref(), file.as_os_str()])
        .env("MOONFRAME_MEDIA_CACHE", cache)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let table: Value = serde_json::from_slice(&output.stdout).unwrap();
    let found = table[file.to_str().unwrap()].clone();
    let peaks: Value = serde_json::from_str(
        &std::fs::read_to_string(found["peaks"]["file"].as_str().unwrap()).unwrap(),
    )
    .unwrap();
    let loudest = peaks["peaks"]
        .as_array()
        .unwrap()
        .iter()
        .skip(20)
        .map(|peak| peak.as_f64().unwrap())
        .fold(0., f64::max);
    (found, loudest)
}

#[test]
fn probes_make_thumbnails_and_peaks() {
    let Some(dir) = fixtures("probe") else {
        return;
    };
    let (found, loudest) = loudest(&dir.join("pattern.mp4"), &dir.join("cache"));
    assert_eq!(found["duration"], json!(6.0));
    assert_eq!(
        (found["width"].clone(), found["height"].clone()),
        (json!(320), json!(180))
    );
    assert_eq!(found["fps"], json!(25.0));
    assert_eq!(
        (found["video"].clone(), found["audio"].clone()),
        (json!(true), json!(true))
    );
    let thumbs = &found["thumbs"];
    assert_eq!(thumbs["count"], json!(3), "one each 2 s");
    let pattern = thumbs["pattern"].as_str().unwrap();
    for index in 0..3 {
        let file = pattern.replace("%02d", &format!("{index:02}"));
        assert!(Path::new(&file).exists(), "{file}");
    }
    assert_eq!(found["peaks"]["count"], json!(600), "100 a second");
    // The tone's amplitude is 1/8.
    assert!((loudest - 0.125).abs() < 0.01, "{loudest}");
}

#[test]
fn plays_composites_and_exports_a_document() {
    let Some(dir) = fixtures("play") else {
        return;
    };
    let mut engine = Engine::start(&dir.join("cache"));
    let mut document = document(&dir);
    engine.send(json!({ "open": document }));
    let state = engine.state("probes", |state| {
        state["files"].as_object().is_some_and(|files| {
            files.len() == 2 && files.values().all(|file| file["pending"] == json!(false))
        })
    });
    assert_eq!(state["duration"], json!(3.0));

    // Paused, a seek draws its frame: V2's red over V1.
    engine.send(json!({ "seek": 1.5 }));
    let written = engine.state("the frame at 1.5", |state| state["playhead"] == json!(1.5))["preview"]["written"].clone();
    engine.state("a frame drawn", |state| {
        state["preview"]["written"] != written || state["preview"]["width"] == json!(320)
    });
    thread::sleep(Duration::from_millis(200));
    assert!(
        red(middle(engine.state["ring"].as_str().unwrap())),
        "{:?}",
        middle(engine.state["ring"].as_str().unwrap())
    );
    engine.send(json!({ "seek": 0.5 }));
    engine.state("the frame at 0.5", |state| state["playhead"] == json!(0.5));
    thread::sleep(Duration::from_millis(200));
    assert!(
        !red(middle(engine.state["ring"].as_str().unwrap())),
        "V1 alone at 0.5"
    );

    // A hidden track shows nothing.
    document["tracks"][0]["hidden"] = json!(true);
    engine.send(json!({ "open": document }));
    engine.send(json!({ "seek": 1.5 }));
    engine.state("the frame at 1.5", |state| state["playhead"] == json!(1.5));
    thread::sleep(Duration::from_millis(200));
    assert!(
        !red(middle(engine.state["ring"].as_str().unwrap())),
        "V2 hidden"
    );
    document["tracks"][0]["hidden"] = json!(false);
    engine.send(json!({ "open": document }));

    // Playing runs the clock on, and stops at the end.
    engine.send(json!("play"));
    engine.state("playing", |state| {
        state["playing"] == json!(true) && state["playhead"].as_f64().unwrap() > 2.
    });
    engine.state("the end", |state| state["playing"] == json!(false));
    assert_eq!(engine.state["playhead"], json!(3.0));

    // A loop plays its range over and over.
    engine.send(json!({ "loop": { "from": 0.5, "to": 1.0 } }));
    engine.send(json!("play"));
    engine.state("looping", |state| state["playing"] == json!(true));
    thread::sleep(Duration::from_millis(1500));
    engine.send(json!("pause"));
    let at = engine.state("paused", |state| state["playing"] == json!(false))["playhead"]
        .as_f64()
        .unwrap();
    assert!((0.5..=1.0).contains(&at), "{at}");
    engine.send(json!({ "loop": false }));

    // Peaks go to the mod that asked.
    let path = dir.join("pattern.mp4");
    engine.send(json!({ "peaks": { "path": path, "rate": 2, "from": 1, "to": 3 } }));
    let reply = engine.wait("peaks", |line| line.get("send").is_some())["send"].clone();
    assert_eq!(reply["to"], json!("test"));
    assert_eq!(reply["msg"]["peaks"]["values"].as_array().unwrap().len(), 4);

    // The export: the movie, with A1 6 dB down and A2 muted.
    let movie = dir.join("out.mp4");
    engine.send(json!({ "export": { "path": movie } }));
    let done = engine.state("the export", |state| {
        state["export"]["state"]
            .as_str()
            .is_some_and(|state| state != "running")
    });
    assert_eq!(
        done["export"]["state"],
        json!("done"),
        "{:#}",
        done["export"]
    );
    let (found, loudest) = loudest(&movie, &dir.join("cache"));
    assert!(
        (found["duration"].as_f64().unwrap() - 3.0).abs() < 0.1,
        "{found:#}"
    );
    assert_eq!(found["video_codec"], json!("h264"));
    assert_eq!(found["audio_codec"], json!("aac"));
    assert!(
        (loudest - 0.0625).abs() < 0.012,
        "-6 dB of 1/8, the muted 880 Hz left out: {loudest}"
    );

    // An export with a file gone fails, and leaves nothing.
    let mut broken = document.clone();
    broken["media"]["m1"]["path"] = json!(dir.join("gone.mp4"));
    engine.send(json!({ "open": broken }));
    let failed_movie = dir.join("failed.mp4");
    engine.send(json!({ "export": { "path": failed_movie } }));
    let failed = engine.state("the failed export", |state| {
        state["export"]["path"] == json!(failed_movie)
            && state["export"]["state"] != json!("running")
    });
    assert_eq!(
        failed["export"]["state"],
        json!("failed"),
        "{:#}",
        failed["export"]
    );
    assert!(!failed_movie.exists());
    assert!(
        std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .all(|entry| !entry.file_name().to_string_lossy().ends_with(".export")),
        "no private folder left"
    );

    // A size past 8K is refused before anything is made.
    engine.send(
        json!({ "export": { "path": dir.join("huge.mp4"), "width": 100_000, "height": 100_000 } }),
    );
    let refused = engine.state("the refusal", |state| state["error"].is_string());
    assert!(
        refused["error"].as_str().unwrap().contains("pixels a side"),
        "{refused:#}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn late_picture_and_sound_keep_their_place() {
    let Some(dir) = fixtures("late") else {
        return;
    };
    // The picture starts 2.5 s in, the sound 1 s in.
    let late = dir.join("late.mp4");
    let status = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(["-itsoffset", "2.5", "-i"])
        .arg(dir.join("pattern.mp4"))
        .args(["-itsoffset", "1", "-i"])
        .arg(dir.join("red.mp4"))
        .args(["-map", "0:v", "-map", "1:a", "-c", "copy"])
        .arg(&late)
        .status()
        .unwrap();
    assert!(status.success());
    let cache = dir.join("cache");
    let (found, _) = loudest(&late, &cache);
    let thumbs = &found["thumbs"];
    let count = thumbs["count"].as_u64().unwrap();
    assert!(
        count >= 4,
        "times before the picture keep their number: {thumbs:#}"
    );
    let pattern = thumbs["pattern"].as_str().unwrap();
    for index in 0..count {
        assert!(
            Path::new(&pattern.replace("%02d", &format!("{index:02}"))).exists(),
            "{index}"
        );
    }
    let peaks: Value = serde_json::from_str(
        &std::fs::read_to_string(found["peaks"]["file"].as_str().unwrap()).unwrap(),
    )
    .unwrap();
    let peaks: Vec<f64> = peaks["peaks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|peak| peak.as_f64().unwrap())
        .collect();
    assert!(
        peaks[..90].iter().all(|peak| *peak < 0.01),
        "silence first: {:?}",
        &peaks[..100]
    );
    assert!(
        peaks[120..200].iter().all(|peak| *peak > 0.1),
        "then the tone: {:?}",
        &peaks[100..200]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A loop is cut to a shorter edit's end, and goes with `close`, so the
/// next edit never plays silence past its own end. No media needed: a
/// title alone gives an edit a length.
#[test]
fn a_loop_never_outlives_its_edit() {
    let cache = std::env::temp_dir().join(format!("moonframe-media-loop-{}", std::process::id()));
    std::fs::create_dir_all(&cache).unwrap();
    let mut engine = Engine::start(&cache);
    let edit = |seconds: f64| {
        json!({ "tracks": [{ "id": "T1", "kind": "title", "clips": [
            { "id": "t", "start": 0, "duration": seconds, "text": "Title" } ] }] })
    };
    engine.send(json!({ "open": edit(4.0) }));
    engine.state("a 4 s edit", |state| state["duration"] == json!(4.0));
    engine.send(json!({ "loop": { "from": 1.0, "to": 3.0 } }));
    engine.state("the loop", |state| {
        state["loop"] == json!({ "from": 1.0, "to": 3.0 })
    });
    // A loop asked past the edit's end is cut to it.
    engine.send(json!({ "loop": { "from": 1.0, "to": 100.0 } }));
    engine.state("a loop held to the edit", |state| {
        state["loop"] == json!({ "from": 1.0, "to": 4.0 })
    });
    engine.send(json!({ "open": edit(2.0) }));
    engine.state("the loop cut to 2 s", |state| {
        state["loop"] == json!({ "from": 1.0, "to": 2.0 })
    });
    engine.send(json!("close"));
    engine.state("no loop after close", |state| {
        state["loop"].is_null() && state["open"] == json!(false)
    });
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn a_clip_plays_by_its_path_while_it_is_watched() {
    let Some(dir) = fixtures("clip") else {
        return;
    };
    let path = dir.join("pattern.mp4");
    let mut engine = Engine::start(&dir.join("cache"));
    engine.send(json!({ "still": { "path": path, "at": 2, "width": 160 } }));
    let reply = engine.wait("a still", |line| line.get("send").is_some());
    let still = &reply["send"]["msg"]["still"];
    assert_eq!(
        (&still["width"], &still["height"], &still["duration"]),
        (&json!(160), &json!(90), &json!(6.0)),
        "{still}"
    );
    assert!(Path::new(still["file"].as_str().unwrap()).is_file());

    engine.send(json!({ "clip": { "path": path, "at": 1, "play": true } }));
    let state = engine.state("playing", |state| state["playing"] == json!(true));
    assert_eq!(
        (&state["clip"], &state["duration"]),
        (&json!(path), &json!(6.0))
    );
    assert!(state["playhead"].as_f64().unwrap() >= 1.);
    // Nobody says they watch it: it stops before its end.
    let state = engine.state("stopped", |state| state["playing"] == json!(false));
    assert!(state["playhead"].as_f64().unwrap() < 5.9, "{state}");

    engine.send(json!({ "clip": { "path": "/nowhere.mp4" } }));
    let state = engine.state("an error", |state| !state["error"].is_null());
    assert_eq!(
        (&state["open"], &state["playing"]),
        (&json!(false), &json!(false))
    );
    engine.send(json!("close"));
    engine.state("closed", |state| state["clip"].is_null());
}

#[test]
fn a_cut_plays_with_its_title_and_exports() {
    let Some(dir) = fixtures("cut") else {
        return;
    };
    let mut engine = Engine::start(&dir.join("cache"));
    let shots = json!([{ "path": dir.join("red.mp4"), "from": 1, "to": 2 }, { "path": dir.join("pattern.mp4"), "from": 3 }]);
    engine.send(json!({ "cut": { "id": "one", "shots": shots, "from": 0.5 } }));
    let state = engine.state("the cut", |state| state["clip"] == json!("one"));
    assert_eq!(state["duration"], json!(4.0), "{state}");
    assert_eq!(state["playhead"], json!(0.5));

    // Edited, it stays where it was; another place is asked for with `at`.
    let titled = json!({ "id": "one", "shots": shots, "from": 0, "titles": [{ "text": "Hello", "at": 0, "length": 3 }], "music": [{ "path": dir.join("pattern.mp4") }] });
    engine.send(json!({ "cut": titled }));
    let mut moved = titled.clone();
    moved["at"] = json!(2);
    engine.send(json!({ "cut": moved }));
    engine.state("moved", |state| state["playhead"] == json!(2.0));

    // Toggled, it plays and stops; another is opened and plays.
    let mut toggled = titled.clone();
    toggled["play"] = json!("toggle");
    engine.send(json!({ "cut": toggled }));
    engine.state("playing", |state| state["playing"] == json!(true));
    engine.send(json!({ "cut": toggled }));
    engine.state("paused", |state| state["playing"] == json!(false));
    let mut other = toggled.clone();
    other["id"] = json!("two");
    engine.send(json!({ "cut": other }));
    engine.state("the other plays", |state| {
        state["clip"] == json!("two") && state["playing"] == json!(true)
    });
    engine.send(json!({ "cut": { "id": "one", "shots": shots, "play": false } }));
    engine.state("back", |state| state["clip"] == json!("one"));

    let out = dir.join("out.mp4");
    engine.send(json!({ "export": { "path": out } }));
    let state = engine.state("the movie", |state| {
        ["done", "failed"].contains(&state["export"]["state"].as_str().unwrap_or_default())
    });
    assert_eq!(state["export"]["state"], json!("done"), "{state}");
    assert!(out.is_file());

    // A fresh one never replaces a file, and says whose it was.
    std::fs::write(&out, "someone else's").unwrap();
    engine.send(json!({ "export": { "path": out, "fresh": true, "id": "me" } }));
    let state = engine.state("the refusal", |state| {
        state["export"]["id"] == json!("me") && state["export"]["state"] != json!("running")
    });
    assert_eq!(state["export"]["state"], json!("failed"), "{state}");
    assert_eq!(std::fs::read(&out).unwrap(), b"someone else's");
    let new = dir.join("new.mp4");
    engine.send(json!({ "export": { "path": new, "fresh": true } }));
    let state = engine.state("the fresh movie", |state| {
        state["export"]["path"] == json!(new) && state["export"]["state"] != json!("running")
    });
    assert_eq!(state["export"]["state"], json!("done"), "{state}");
    assert!(new.is_file());

    engine.send(json!({ "cut": { "id": "one", "shots": [] } }));
    engine.state("an error", |state| {
        state["open"] == json!(false) && !state["error"].is_null()
    });
}

#[test]
fn a_cut_that_fails_leaves_nothing_of_the_last_video() {
    let Some(dir) = fixtures("rejected") else {
        return;
    };
    let mut engine = Engine::start(&dir.join("cache"));
    let (first, second) = (dir.join("pattern.mp4"), dir.join("red.mp4"));
    let open = |engine: &mut Engine| {
        engine.send(json!({ "clip": { "path": first } }));
        engine.state("the clip", |state| {
            state["open"] == json!(true) && state["clip"] == json!(first)
        });
    };
    open(&mut engine);
    // Its files are fine, its title is not: another's video must not stay
    // for the one who asked to save.
    engine.send(json!({ "cut": {
        "id": "bad", "shots": [{ "path": second }], "titles": [{ "text": 7, "at": 0 }],
    } }));
    let state = engine.state("the refusal", |state| state["error"].is_string());
    assert_eq!(state["open"], json!(false), "{state:#}");
    assert_eq!(state["duration"], json!(0.0), "{state:#}");
    // Nor does a seek that comes right after make it skip a cut.
    open(&mut engine);
    engine.send(json!({ "cut": { "id": "good", "shots": [{ "path": second }] }, "seek": 1 }));
    engine.send(json!({ "seek": 2 }));
    let state = engine.state("the last seek", |state| state["playhead"] == json!(2.0));
    assert_eq!(state["clip"], json!("good"), "{state:#}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_is_held_only_for_the_message_that_names_it() {
    let Some(dir) = fixtures("held") else {
        return;
    };
    let dir = dir.canonicalize().unwrap();
    let link = dir.join("link.mp4");
    let point = |to: &str| {
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(dir.join(to), &link).unwrap();
    };
    let mut engine = Engine::start(&dir.join("cache"));
    let held = json!({
        "from": "test",
        "message": { "clip": { "path": link } },
        "real": { link.to_str().unwrap(): dir.join("pattern.mp4") },
    });
    // The link leads elsewhere by the time the engine opens it: the file
    // the app checked plays, under the path the component knows.
    point("red.mp4");
    writeln!(engine.input, "{held}").unwrap();
    let state = engine.state("the checked file", |state| state["open"] == json!(true));
    assert_eq!(state["clip"], json!(link));
    assert_eq!(state["duration"], json!(6.0));
    let file = link.to_str().unwrap();
    engine.state("its probe under that path", |state| {
        state["files"][file]["duration"] == json!(6.0)
    });
    // A mod the app trusts names the same path, and gets what is there.
    engine.send(json!({ "clip": { "path": link } }));
    engine.state("the link's file", |state| {
        state["duration"] == json!(4.0) && state["files"][file]["duration"] == json!(4.0)
    });
    // Another file in the place of the one checked is not opened.
    std::fs::remove_file(dir.join("pattern.mp4")).unwrap();
    std::os::unix::fs::symlink(dir.join("red.mp4"), dir.join("pattern.mp4")).unwrap();
    writeln!(engine.input, "{held}").unwrap();
    let state = engine.state("the refusal", |state| state["error"].is_string());
    assert!(
        state["error"].as_str().unwrap().contains("another file"),
        "{state:#}"
    );
    assert_eq!(state["open"], json!(false));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn frame_stepping_and_variable_playback_rate() {
    let Some(dir) = fixtures("rate-step") else {
        return;
    };
    let mut engine = Engine::start(&dir.join("cache"));
    let file = dir.join("pattern.mp4");
    engine.send(json!({ "clip": { "path": file } }));
    let state = engine.state("clip opened", |state| state["open"] == json!(true));
    assert_eq!(state["fps"], json!(25.0));
    assert_eq!(state["frame"], json!(0));
    assert_eq!(state["rate"], json!(1.0));

    // Step forward twice, then back once: deterministic frame indices and paused.
    engine.send(json!({ "step": 1 }));
    let s1 = engine.state("step +1", |state| state["frame"] == json!(1));
    assert_eq!(s1["playing"], json!(false));
    assert!(
        (s1["playhead"].as_f64().unwrap() - 0.04).abs() < 1e-3,
        "{s1:#}"
    );

    engine.send(json!({ "step": 1 }));
    let s2 = engine.state("step +1 again", |state| state["frame"] == json!(2));
    assert!(
        (s2["playhead"].as_f64().unwrap() - 0.08).abs() < 1e-3,
        "{s2:#}"
    );

    engine.send(json!({ "step": -1 }));
    let s3 = engine.state("step -1", |state| state["frame"] == json!(1));
    assert!(
        (s3["playhead"].as_f64().unwrap() - 0.04).abs() < 1e-3,
        "{s3:#}"
    );

    // 2x playback advances timeline faster than wall-clock time.
    engine.send(json!({ "rate": 2.0 }));
    let r2 = engine.state("rate 2x", |state| state["rate"] == json!(2.0));
    assert_eq!(r2["rate"], json!(2.0));
    let start_at = r2["playhead"].as_f64().unwrap();
    let started = Instant::now();
    engine.send(json!("play"));
    let advanced = engine.state("2x moved 1.0s", |state| {
        state["playhead"].as_f64().unwrap_or(0.) >= start_at + 1.0
    });
    let elapsed = started.elapsed().as_secs_f64();
    assert!(
        elapsed < 0.9,
        "2x playback should cover 1.0s in ~0.5s, took {elapsed:.2}s ({advanced:#})"
    );

    // Stepping while playing pauses on the stepped frame.
    let playing_frame = advanced["frame"].as_i64().unwrap();
    engine.send(json!({ "step": 1 }));
    let stepped = engine.state("step pauses", |state| state["playing"] == json!(false));
    assert!(stepped["frame"].as_i64().unwrap() >= playing_frame);

    // Slow silent rate (0.25x) works and close resets rate to 1.0.
    engine.send(json!({ "rate": 0.25 }));
    engine.state("rate 0.25x", |state| state["rate"] == json!(0.25));
    engine.send(json!("close"));
    let closed = engine.state("closed resets rate", |state| state["open"] == json!(false));
    assert_eq!(closed["rate"], json!(1.0));
    let _ = std::fs::remove_dir_all(&dir);
}
