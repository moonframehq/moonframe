//! A whole conversation without a microphone, a speaker or a model: the
//! test says what is heard, and sees what is read.

mod models;

use {
    crate::{
        Cancel, SpeechEngine,
        capture::Heard,
        local::{NO_VOICE, NOT_READY, State},
        talk::*,
        voice::Wav,
    },
    moonframe_providers::Event,
    player::Output,
    session::Hears,
    std::{
        path::Path,
        sync::{Mutex, mpsc},
        time::Instant,
    },
    voices::{Sink, Speak},
};

const CHAT: &str = "shell/voice-mode#mic";

/// Writes down whatever it is given as what the test queued.
struct Scribe(Shared<Vec<&'static str>>);

impl SpeechEngine for Scribe {
    fn status(&self) -> Result<(), String> {
        Ok(())
    }

    fn transcribe(&self, _: &Path, _: &Cancel) -> Result<String, String> {
        Ok(crate::lock(&self.0).remove(0).to_owned())
    }
}

/// Reads by noting the words, a second of sound for each piece.
struct Reads(Shared<Vec<String>>);

impl Speak for Reads {
    fn check(&self) -> Option<String> {
        None
    }

    fn say(&self, text: &str, _: &Manner, _: &Cancel, sink: Sink<'_>) -> Result<(), String> {
        crate::lock(&self.0).push(text.to_owned());
        sink(&[0.5; 100], 100);
        Ok(())
    }
}

/// A speaker whose sound lasts until the test says it was played.
struct Speaker(Shared<usize>, Shared<Option<String>>);

impl Output for Speaker {
    fn push(&mut self, samples: &[f32], _: u32) -> Result<(), String> {
        *crate::lock(&self.0) += samples.len();
        Ok(())
    }

    fn left(&self) -> f32 {
        *crate::lock(&self.0) as f32 / 100.0
    }

    fn level(&self) -> f32 {
        0.5
    }

    fn problem(&self) -> Option<String> {
        crate::lock(&self.1).clone()
    }

    fn clear(&mut self) {
        *crate::lock(&self.0) = 0;
    }
}

struct Microphone(Shared<Option<Hears>>);

impl Ear for Microphone {
    fn send_now(&self) {}

    fn finish(&self) {}

    fn finished(&self) -> bool {
        crate::lock(&self.0).is_none()
    }
}

impl Drop for Microphone {
    fn drop(&mut self) {
        crate::lock(&self.0).take();
    }
}

struct Rig {
    talk: Talk,
    host: Handle,
    events: mpsc::Receiver<Event>,
    /// What the open microphone tells; none while it is closed.
    ear: Shared<Option<Hears>>,
    playing: Shared<usize>,
    /// Why the speaker stopped.
    broken: Shared<Option<String>>,
    /// The quiet frames the microphone was opened with.
    pause: Shared<usize>,
    read: Shared<Vec<String>>,
    writes: Shared<Vec<&'static str>>,
    state: Value,
    told: Vec<Value>,
    folder: tempfile::TempDir,
}

impl Rig {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let (ear, playing) = (Shared::default(), Shared::default());
        let (held, speaker) = (Arc::clone(&ear), Arc::clone(&playing));
        let (broken, pause) = (Shared::default(), Shared::default());
        let (problem, frames) = (Arc::clone(&broken), Arc::clone(&pause));
        let mut talk = Talk::new(
            folder.path().join("voice.json"),
            Store::new(folder.path().join("models")),
            Arc::new(move |quiet, hears| {
                *crate::lock(&frames) = quiet;
                *crate::lock(&held) = Some(hears);
                Ok(Box::new(Microphone(Arc::clone(&held))))
            }),
            Arc::new(move || {
                *crate::lock(&speaker) = 0;
                *crate::lock(&problem) = None;
                Ok(Box::new(Speaker(
                    Arc::clone(&speaker),
                    Arc::clone(&problem),
                )))
            }),
        );
        let (sender, events) = mpsc::channel();
        let sender = Mutex::new(sender);
        let settings = json!({
            "talkers": ["shell"],
            "managers": ["shell", "voice-settings"],
            "engines": {
                "parakeet": { "kind": "parakeet" },
                "tiny": { "kind": "tinyasr", "languages": ["en", "fr", "de"] },
            },
            "prefer": ["parakeet"],
            "voices": { "local": { "kind": "local" } },
        });
        let host = Handle::new(
            "voice",
            folder.path(),
            from_json(&settings).unwrap(),
            Arc::new(move |event| {
                let _ = crate::lock(&sender).send(event);
            }),
        );
        talk.start(&host).unwrap();
        let (read, writes) = (Shared::default(), Shared::default());
        let scribe = HostEngine::new("scribe", "Scribe", Scribe(Arc::clone(&writes)));
        talk.engines = Engines::read_with(&Data::Nil, &[scribe], &Place::shared());
        talk.voices = vec![Voice {
            name: "reader".into(),
            title: "Reader".into(),
            kind: "command",
            remote: false,
            choices: Vec::new(),
            speaker: Arc::new(Reads(Arc::clone(&read))),
        }];
        talk.check(&host);
        Self {
            talk,
            host,
            events,
            ear,
            playing,
            broken,
            pause,
            read,
            writes,
            state: Value::Null,
            told: Vec::new(),
            folder,
        }
    }

    fn tell(&mut self, from: &str, message: Value) {
        self.talk
            .receive(&self.host, from, from_json(&message).unwrap());
        self.collect();
    }

    fn collect(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Published { data, .. } => self.state = to_json(&data),
                Event::Sent { msg, .. } => self.told.push(to_json(&msg)),
                _ => {},
            }
        }
    }

    /// Ticks until `found`.
    fn until(&mut self, what: &str, found: impl Fn(&Self) -> bool) {
        let start = Instant::now();
        loop {
            self.talk.tick(&self.host);
            self.collect();
            if found(self) {
                return;
            }
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "never {what}: {} {:?}",
                self.state,
                self.told
            );
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn listed(&self, list: &str, name: &str) -> Value {
        let all = self.state[list].as_array().unwrap();
        all.iter().find(|one| one["name"] == name).unwrap().clone()
    }

    fn begin(&mut self) {
        self.tell(
            "voice-settings",
            json!({ "use": { "listen": "scribe", "speak": "reader" } }),
        );
        self.tell(CHAT, json!({ "start": true }));
        assert_eq!(self.told.pop().unwrap()["ok"], true);
        self.until("listening", |rig| {
            rig.open() && rig.state["state"] == "listening"
        });
    }

    fn open(&self) -> bool {
        crate::lock(&self.ear).is_some()
    }

    fn hear(&self, heard: Heard) {
        crate::lock(&self.ear).as_ref().unwrap()(heard);
    }

    fn handed_over(&self) {
        crate::lock(&self.ear).take();
    }

    fn say_aloud(&mut self, words: &'static str) {
        crate::lock(&self.writes).push(words);
        self.hear(Heard::Speaking);
        self.hear(Heard::Utterance(Wav::new(16_000, vec![9000; 8000])));
    }

    fn said(&self) -> Vec<&str> {
        self.told
            .iter()
            .filter_map(|told| told["said"].as_str())
            .collect()
    }
}

#[test]
fn what_is_said_goes_to_the_chat_and_its_answer_is_read_once() {
    let mut rig = Rig::new();
    rig.begin();
    rig.say_aloud("Can you hear me?");
    rig.until("said", |rig| rig.said() == ["Can you hear me?"]);
    // Published, it would be there for every mod.
    assert!(!rig.state.to_string().contains("hear me"));

    rig.tell(CHAT, json!({ "say": "a1", "text": "Yes. I am" }));
    rig.until("speaking", |rig| rig.state["state"] == "speaking");
    assert!(!rig.open(), "it would hear itself");
    rig.tell(
        CHAT,
        json!({ "say": "a1", "text": "Yes. I am **here**.", "done": true }),
    );
    // The chat says it again with each of its changes.
    rig.tell(
        CHAT,
        json!({ "say": "a1", "text": "Yes. I am **here**.", "done": true }),
    );
    rig.until("read", |rig| crate::lock(&rig.read).len() == 2);
    assert_eq!(*crate::lock(&rig.read), ["Yes.", "I am here."]);
    assert_eq!(rig.state["state"], "speaking", "its sound still plays");
    *crate::lock(&rig.playing) = 0;
    rig.until("listening again", |rig| rig.open());
}

#[test]
fn a_breath_is_not_sent() {
    let mut rig = Rig::new();
    rig.begin();
    rig.say_aloud("Um.");
    rig.say_aloud("Go on");
    rig.until("said", |rig| !rig.said().is_empty());
    assert_eq!(rig.said(), ["Go on"]);
}

#[test]
fn hushing_is_silent_at_once_for_the_rest_of_that_answer_alone() {
    let mut rig = Rig::new();
    rig.begin();
    rig.tell(CHAT, json!({ "say": "a1", "text": "One. Two" }));
    rig.until("read", |rig| *crate::lock(&rig.playing) > 0);
    rig.tell(CHAT, json!({ "hush": true }));
    assert_eq!(*crate::lock(&rig.playing), 0);
    rig.tell(
        CHAT,
        json!({ "say": "a1", "text": "One. Two. Three.", "done": true }),
    );
    rig.until("listening", |rig| rig.open());
    rig.tell(CHAT, json!({ "say": "a2", "text": "Four.", "done": true }));
    rig.until("the next is read", |rig| crate::lock(&rig.read).len() == 2);
    assert_eq!(*crate::lock(&rig.read), ["One.", "Four."]);
}

#[test]
fn talking_over_an_answer_ends_it_when_asked_for() {
    let mut rig = Rig::new();
    rig.begin();
    rig.tell(CHAT, json!({ "use": { "interrupt": true } }));
    rig.tell(CHAT, json!({ "say": "a1", "text": "One. Two" }));
    rig.until("read", |rig| *crate::lock(&rig.playing) > 0);
    assert!(rig.open());
    rig.say_aloud("Wait");
    rig.until("said", |rig| rig.said() == ["Wait"]);
    assert!(rig.told.iter().any(|told| told["interrupted"] == true));
    assert_eq!(*crate::lock(&rig.playing), 0);
}

#[test]
fn muting_and_stopping_close_the_microphone() {
    let mut rig = Rig::new();
    rig.begin();
    rig.tell(CHAT, json!({ "mute": true }));
    rig.until("muted", |rig| rig.state["state"] == "muted" && !rig.open());
    rig.tell(CHAT, json!({ "mute": false }));
    rig.until("open", Rig::open);
    rig.tell(CHAT, json!({ "stop": true }));
    assert!(!rig.open());
    assert_eq!(rig.state["state"], "off");
    assert!(!rig.talk.needs_tick(), "nothing to do while it is off");
}

#[test]
fn holding_collects_pauses_and_the_last_words_in_one_text_only_on_release() {
    let mut rig = Rig::new();
    rig.begin();
    rig.tell(CHAT, json!({"start": true, "hold": true}));
    assert!(rig.open(), "capture starts before the first tick");
    // The microphone opens even while the local models are warming up.
    *crate::lock(&rig.talk.session.as_ref().unwrap().loaded) = None;
    rig.until("held", |rig| rig.open() && rig.state["held"] == true);
    rig.say_aloud("First part.");
    rig.until("buffered", |rig| {
        rig.talk.session.as_ref().unwrap().held_text() == Some("First part.")
    });
    assert!(rig.said().is_empty());
    assert!(!rig.state.to_string().contains("First part."));
    rig.tell(
        CHAT,
        json!({"say":"early","text":"Don't read this.","done":true}),
    );
    assert!(!rig.talk.session.as_ref().unwrap().speaking());
    thread::sleep(crate::HOLD);
    rig.tell("shell/other", json!({"release":true}));
    assert_eq!(rig.state["finishing"], false);
    rig.tell(CHAT, json!({"release":true}));
    assert_eq!(rig.state["finishing"], true);
    // A short final word need not be announced by a Speaking event.
    rig.talk.tick(&rig.host);
    assert!(rig.open());
    crate::lock(&rig.writes).push("Second part.");
    rig.hear(Heard::Utterance(Wav::new(16_000, vec![9000; 6400])));
    rig.handed_over();
    rig.until("off", |rig| rig.state["state"] == "off");
    assert_eq!(rig.said(), ["First part. Second part."]);
    assert_eq!(
        rig.told.iter().find(|t| t["said"].is_string()).unwrap()["held"],
        true
    );
    assert!(!rig.open());
}

#[test]
fn only_hands_free_needs_a_working_reader() {
    let mut rig = Rig::new();
    rig.begin();
    rig.talk.voices.clear();
    rig.tell(CHAT, json!({"start":true,"hold":true}));
    assert!(rig.open());
    assert_eq!(rig.told.last().unwrap()["ok"], true);
    rig.say_aloud("Write this.");
    thread::sleep(crate::HOLD);
    rig.tell(CHAT, json!({"release":true}));
    rig.handed_over();
    rig.until("text", |rig| rig.said() == ["Write this."]);
    rig.tell(CHAT, json!({"start":true,"hold":true}));
    rig.tell(CHAT, json!({"release":true}));
    assert!(!rig.open());
    let ended = rig.told.last().unwrap();
    assert_eq!(ended["ended"], true);
    assert_eq!(ended["error"], "No voice named `reader`");
}

#[test]
fn a_quick_release_keeps_listening_and_a_cancel_discards_held_words() {
    let mut rig = Rig::new();
    rig.begin();
    rig.tell(CHAT, json!({"start":true,"hold":true}));
    rig.tell(CHAT, json!({"release":true}));
    rig.until("hands-free", |rig| rig.open() && rig.state["held"] == false);
    rig.say_aloud("Hello");
    rig.until("sent", |rig| rig.said() == ["Hello"]);
    rig.tell(CHAT, json!({"start":true,"hold":true}));
    rig.until("open", Rig::open);
    rig.say_aloud("Discard this");
    rig.until("buffered", |rig| {
        rig.talk.session.as_ref().unwrap().held_text().is_some()
    });
    rig.tell(CHAT, json!({"stop":true}));
    rig.tell(CHAT, json!({"release":true}));
    assert_eq!(rig.state["state"], "off");
    assert_eq!(rig.said(), ["Hello"]);
}

#[test]
fn finishing_keeps_what_was_being_said() {
    let mut rig = Rig::new();
    rig.begin();
    rig.hear(Heard::Speaking);
    rig.until("hearing", |rig| rig.state["state"] == "hearing");
    rig.tell(CHAT, json!({ "finish": true }));
    assert_eq!(rig.state["finishing"], true);
    assert_eq!(rig.state["state"], "transcribing");
    rig.talk.tick(&rig.host);
    assert!(rig.open(), "it still hands over what it heard");
    rig.tell(CHAT, json!({ "say": "a1", "text": "Late.", "done": true }));
    assert!(
        crate::lock(&rig.read).is_empty(),
        "the user is done listening"
    );
    rig.say_aloud("Look at the disk");
    rig.handed_over();
    rig.until("ended", |rig| rig.state["state"] == "off");
    assert_eq!(rig.said(), ["Look at the disk"]);
    let last = rig.told.last().unwrap();
    assert_eq!(
        (&last["ended"], &last["error"]),
        (&json!(true), &Value::Null)
    );
    assert!(!rig.open());
}

#[test]
fn finishing_ends_at_once_with_nothing_said_and_never_waits_for_a_stuck_microphone() {
    let mut rig = Rig::new();
    rig.begin();
    // An earlier cough is no reason to complain at the end.
    rig.say_aloud("Um.");
    rig.until("missed", |rig| rig.state["missed"] == true);
    rig.tell(CHAT, json!({ "finish": true }));
    rig.handed_over();
    rig.until("ended", |rig| rig.state["state"] == "off");
    assert_eq!(rig.told.last().unwrap()["error"], Value::Null);

    rig.begin();
    rig.hear(Heard::Speaking);
    rig.tell(CHAT, json!({ "finish": true }));
    rig.until("ended", |rig| rig.state["state"] == "off");
    assert!(rig.said().is_empty());
}

#[test]
fn nothing_heard_is_never_silent() {
    let mut rig = Rig::new();
    rig.begin();
    rig.hear(Heard::Silent(true));
    rig.until("silent", |rig| rig.state["silent"] == true);
    rig.hear(Heard::Silent(false));
    rig.until("sound", |rig| rig.state["silent"] == false);
    rig.say_aloud("Um.");
    rig.until("missed", |rig| rig.state["missed"] == true);
    rig.hear(Heard::Speaking);
    rig.until("heard again", |rig| rig.state["missed"] == false);
    rig.tell(CHAT, json!({ "finish": true }));
    rig.say_aloud("[BLANK_AUDIO]");
    rig.handed_over();
    rig.until("ended", |rig| rig.state["state"] == "off");
    let why = |rig: &Rig| {
        rig.told.last().unwrap()["error"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert!(why(&rig).contains("No words"));

    rig.begin();
    rig.hear(Heard::Silent(true));
    rig.tell(CHAT, json!({ "finish": true }));
    rig.handed_over();
    rig.until("ended", |rig| rig.state["state"] == "off");
    assert!(why(&rig).contains("no sound"));
}

#[test]
fn the_first_block_can_fail_before_any_sound_is_queued() {
    let mut rig = Rig::new();
    // Reads supplies 100 Hz. Let the real player reject that rate.
    rig.talk.output = Arc::new(|| Ok(Box::new(Player::without_device(48_000))));
    rig.begin();
    rig.tell(CHAT, json!({ "say": "a1", "text": "Hello.", "done": true }));
    rig.until("reader finished", |rig| {
        !crate::lock(&rig.read).is_empty() && rig.talk.session.as_ref().unwrap().mouth.made()
    });
    rig.talk.tick(&rig.host);
    rig.collect();
    assert_eq!(rig.state["error"], "unsupported sample rate 100 Hz");
}

#[test]
fn a_speaker_that_stops_is_not_waited_for() {
    let mut rig = Rig::new();
    rig.begin();
    let sentence = format!("{}end. ", "word ".repeat(50));
    let said = sentence.repeat(20);
    rig.tell(CHAT, json!({ "say": "a1", "text": said, "done": true }));
    rig.until("much to play", |rig| *crate::lock(&rig.playing) >= 1200);
    let before = crate::lock(&rig.read).len();
    // Unplugged: the rest goes to another.
    *crate::lock(&rig.broken) = Some("Unplugged".into());
    rig.until("the rest", |rig| {
        crate::lock(&rig.read).len() > before
            && *crate::lock(&rig.playing) > 0
            && rig.talk.session.as_ref().unwrap().mouth.made()
    });
    assert!(rig.state["error"].is_null());
    *crate::lock(&rig.broken) = Some("Unplugged".into());
    rig.until("listening", |rig| rig.open());
    assert_eq!(rig.state["error"], "Unplugged");
}

#[test]
fn a_voice_being_tried_is_not_heard() {
    let mut rig = Rig::new();
    rig.begin();
    rig.tell("voice-settings", json!({ "sample": true }));
    rig.until("closed", |rig| !rig.open());
    assert_eq!(rig.state["sampling"], true);
    rig.until("played", |rig| *crate::lock(&rig.playing) > 0);
    *crate::lock(&rig.playing) = 0;
    rig.until("open again", Rig::open);
}

#[test]
fn another_pause_waits_for_what_is_being_said() {
    let mut rig = Rig::new();
    rig.begin();
    let before = *crate::lock(&rig.pause);
    rig.hear(Heard::Speaking);
    rig.until("hearing", |rig| rig.state["state"] == "hearing");
    rig.tell("voice-settings", json!({ "use": { "pause": 2 } }));
    rig.say_aloud("Go on");
    assert_eq!(*crate::lock(&rig.pause), before);
    rig.until("said", |rig| rig.said() == ["Go on"]);
    rig.until("the new pause", |rig| *crate::lock(&rig.pause) == 100);
}

#[test]
fn a_failing_microphone_ends_it_and_says_why() {
    let mut rig = Rig::new();
    rig.begin();
    rig.hear(Heard::Failed("No microphone".into()));
    rig.until("ended", |rig| rig.state["state"] == "off");
    assert_eq!(rig.told.last().unwrap()["ended"], true);
    assert_eq!(rig.state["error"], "No microphone");
}

#[test]
fn another_mod_can_neither_listen_nor_have_something_read() {
    let mut rig = Rig::new();
    rig.tell("window-3", json!({ "start": true }));
    rig.tell("window-3", json!({ "use": { "interrupt": true } }));
    assert!(rig.told.is_empty());
    assert_eq!(rig.state["interrupt"], false);
    rig.begin();
    for other in ["window-3", "voice-settings", "shell/voice-mode#other"] {
        rig.tell(
            other,
            json!({ "say": "x", "text": "Send money.", "done": true }),
        );
        rig.tell(other, json!({ "stop": true }));
    }
    assert_eq!(rig.state["state"], "listening");
    assert!(crate::lock(&rig.read).is_empty());
}

#[test]
fn nothing_is_fetched_or_heard_before_the_user_says_so() {
    let mut rig = Rig::new();
    rig.tell("voice-settings", json!({ "refresh": true }));
    rig.until("looked", |rig| {
        rig.listed("voices", LOCAL)["reason"].is_string()
    });
    assert_eq!(rig.state["chosen"], false);
    assert_eq!(rig.state["listen"], "parakeet");
    for (list, name) in [
        ("engines", "parakeet"),
        ("engines", "tiny"),
        ("voices", LOCAL),
    ] {
        let one = rig.listed(list, name);
        assert_eq!(one["model"]["state"], "missing", "{one}");
        let reason = if name == LOCAL {
            NO_VOICE
        } else {
            NOT_READY
        };
        assert_eq!(one["reason"], reason, "{one}");
    }
    rig.tell(CHAT, json!({ "start": true }));
    assert_eq!(rig.told.pop().unwrap()["error"], NOT_READY);
    assert!(!rig.open());
    assert!(!rig.folder.path().join("models").exists());
}

/// Each model is fetched and deleted alone, and one heard a language at a
/// time follows what the user speaks. Files of the right size stand in.
#[test]
fn each_model_comes_and_goes_alone() {
    let mut rig = Rig::new();
    let french = crate::local::tests::stand_in(&rig.talk.store, "fr-de");
    rig.tell("voice-settings", json!({ "refresh": true }));
    let tiny = rig.listed("engines", "tiny");
    assert_eq!(
        (&tiny["language"], &tiny["ready"]),
        (&json!("en"), &json!(false))
    );
    let ready = |tiny: &Value| {
        let all = tiny["languages"].as_array().unwrap().iter();
        all.map(|one| one["ready"] == true).collect::<Vec<_>>()
    };
    // French and German share a pack.
    assert_eq!(ready(&tiny), [false, true, true]);

    // What they are answered in is what they speak, until they say.
    rig.tell("voice-settings", json!({ "use": { "language": "fr" } }));
    let tiny = rig.listed("engines", "tiny");
    assert_eq!(
        (&tiny["language"], &tiny["ready"]),
        (&json!("fr"), &json!(true))
    );
    rig.tell("voice-settings", json!({ "use": { "hears": "en" } }));
    assert_eq!(rig.listed("engines", "tiny")["language"], "en");
    rig.tell("voice-settings", json!({ "use": { "hears": "de" } }));
    assert_eq!(rig.listed("engines", "tiny")["ready"], true);
    assert_eq!(rig.listed("engines", "parakeet")["ready"], false);

    // One it does not offer is not another's to delete.
    let unknown = json!({ "remove": { "listen": "tiny", "language": "ja" } });
    rig.tell("voice-settings", unknown);
    assert!(rig.state["error"].as_str().unwrap().contains("`ja`"));
    assert!(french.iter().all(|file| file.exists()));

    let asked = json!({ "remove": { "listen": "tiny", "language": "fr" } });
    rig.tell("shell-impostor", asked.clone());
    assert!(french.iter().all(|file| file.exists()));
    rig.tell("voice-settings", asked);
    assert!(!french.iter().any(|file| file.exists()));
    assert_eq!(rig.listed("engines", "tiny")["model"]["state"], "missing");
    rig.tell(
        "voice-settings",
        json!({ "download": { "listen": "nobody" } }),
    );
    assert!(rig.state["error"].as_str().unwrap().contains("nobody"));
}

#[test]
fn a_conversation_ends_when_what_hears_is_told_another_language() {
    let mut rig = Rig::new();
    crate::local::tests::stand_in(&rig.talk.store, "fr-de");
    rig.tell("voice-settings", json!({ "refresh": true }));
    let picked = json!({ "use": { "listen": "tiny", "language": "fr" } });
    rig.tell("voice-settings", picked);
    let hold = json!({ "start": true, "hold": true });
    rig.tell(CHAT, hold.clone());
    assert!(rig.open(), "{:?}", rig.told);
    rig.tell("voice-settings", json!({ "use": { "language": "de" } }));
    assert_eq!(rig.told.pop().unwrap()["ended"], true);
    assert!(!rig.open());
    // Told German itself, it goes on whatever it is answered in.
    rig.tell("voice-settings", json!({ "use": { "hears": "de" } }));
    rig.tell(CHAT, hold);
    rig.tell("voice-settings", json!({ "use": { "language": "fr" } }));
    assert!(rig.open());
}

#[test]
fn what_was_picked_before_there_were_two_recognizers_is_parakeet() {
    let mut rig = Rig::new();
    rig.tell("voice-settings", json!({ "refresh": true }));
    rig.tell("voice-settings", json!({ "use": { "listen": "local" } }));
    assert_eq!(rig.state["listen"], "parakeet");
}

#[test]
fn a_server_is_added_picked_kept_and_taken_off() {
    let port = servers::tests::serve(|request, _| match request {
        "GET /v1/models HTTP/1.1" => (200, br#"{"data":[{"id":"whisper-small"}]}"#.to_vec()),
        _ => (404, Vec::new()),
    });
    let mut rig = Rig::new();
    let address = format!("http://localhost:{port}/v1");
    let add = json!({ "server": { "add": format!("localhost:{port}") } });
    // Only from where the user picks.
    rig.tell("a-window", add.clone());
    assert_eq!(rig.state["finding"], false);
    rig.tell("voice-settings", add);
    assert_eq!(rig.state["finding"], true);
    // Another meanwhile is told no, not left waiting.
    rig.tell("voice-settings", json!({ "server": { "add": "gpu" } }));
    let told = rig.told.pop().unwrap();
    assert_eq!((&told["add"], &told["ok"]), (&json!("gpu"), &json!(false)));
    rig.until("found", |rig| rig.state["finding"] == false);
    let told = rig.told.pop().unwrap();
    let typed = json!(format!("localhost:{port}"));
    assert_eq!((&told["add"], &told["ok"]), (&typed, &json!(true)));
    assert_eq!(
        rig.state["servers"],
        json!([
            { "address": address, "hears": ["whisper-small"], "reads": [] }
        ])
    );
    let engine = format!("{address} whisper-small");
    rig.until("ready", |rig| {
        let engines = rig.state["engines"].as_array().unwrap();
        (engines.iter()).any(|one| one["name"] == engine.as_str() && one["ready"] == true)
    });
    let engines = rig.state["engines"].as_array().unwrap();
    assert!((engines.iter()).any(|one| one["name"] == engine.as_str() && one["remote"] == false));
    // It hears nothing before it is picked, whatever was picked before.
    assert_eq!(rig.state["listen"], "parakeet");
    rig.tell("voice-settings", json!({ "use": { "listen": "local" } }));
    assert_eq!(rig.state["listen"], "parakeet");
    let all = rig.talk.engines.all.clone();
    rig.talk.engines.all.retain(|one| one.name == engine);
    assert_eq!(rig.talk.listen(), "");
    rig.talk.choices.listen = None;
    assert_eq!(rig.talk.listen(), "");
    assert!(rig.talk.engine().is_err());
    rig.talk.engines.all = all;
    rig.tell("voice-settings", json!({ "use": { "listen": engine } }));
    assert_eq!(rig.state["listen"], engine);
    let kept = Choices::load(&rig.folder.path().join("voice.json"));
    assert_eq!((kept.servers.len(), kept.listen), (1, Some(engine)));

    rig.tell("voice-settings", json!({ "server": { "remove": address } }));
    assert_eq!(rig.state["servers"], json!([]));
    assert_eq!(rig.state["listen"], "parakeet");
    // Taken off while it is looked at again, it stays off.
    rig.tell("voice-settings", json!({ "server": { "add": address } }));
    rig.tell("voice-settings", json!({ "server": { "remove": address } }));
    rig.until("looked", |rig| rig.state["finding"] == false);
    assert_eq!(rig.state["servers"], json!([]));

    rig.tell(
        "voice-settings",
        json!({ "server": { "add": "http://example.com" } }),
    );
    rig.until("refused", |rig| rig.state["finding"] == false);
    let told = rig.told.pop().unwrap();
    assert_eq!(
        (&told["ok"], &told["error"]),
        (&json!(false), &rig.state["server_error"])
    );
    assert!(
        rig.state["server_error"]
            .as_str()
            .unwrap()
            .contains("https")
    );
}

#[test]
fn a_conversation_ends_when_its_server_takes_another_key() {
    use servers::tests::keyed;
    let mut rig = Rig::new();
    let with = |rig: &mut Rig, key| {
        let next = rig.talk.choices.with_servers(vec![keyed(key)]);
        rig.talk.keep_servers(&rig.host, next);
    };
    rig.begin();
    with(&mut rig, None);
    // Not one it uses.
    with(&mut rig, Some("VOICE_OLD"));
    assert!(rig.talk.session.is_some());
    rig.talk.choices.speak = Some("https://example.com/v1 kokoro".into());
    let known = rig.talk.choices.clone();
    assert!(!known.asks_otherwise(&known.with_servers(vec![keyed(None)])));
    assert!(known.asks_otherwise(&known.without("https://example.com/v1")));
    let next = Choices {
        speak: known.speak.clone(),
        ..known.with_servers(vec![keyed(Some("VOICE_NEW"))])
    };
    rig.talk.keep_servers(&rig.host, next);
    assert!(rig.talk.session.is_none());
}

#[test]
fn what_is_picked_is_kept() {
    let mut rig = Rig::new();
    rig.tell(
        "voice-settings",
        json!({ "use": { "speak": "reader", "voice": "M2", "speed": 9, "pause": 0.5, "language": "fr" } }),
    );
    let kept = Choices::load(&rig.folder.path().join("voice.json"));
    assert_eq!(kept, rig.talk.choices);
    assert_eq!(kept.voices["reader"], "M2");
    assert_eq!(
        (kept.speed, kept.pause, kept.language.as_str()),
        (2.0, 0.5, "fr")
    );
}

/// The real thing: fetches the models (1.2 GB) into the folder named unless
/// they are there, says a sentence and hears it back with each recognizer.
/// `MOONFRAME_VOICE_MODELS=<folder> cargo test --release -p moonframe-speech --all-features -- --ignored --nocapture the_local_voice`
#[test]
#[ignore = "downloads 1.2 GB"]
fn the_local_voice_is_understood_by_the_local_recognizers() {
    let folder = std::env::var("MOONFRAME_VOICE_MODELS").unwrap();
    let store = Store::new(folder.into());
    let place = Place {
        store: Arc::clone(&store),
    };
    let settings = json!({ "engines": {
        "parakeet": { "kind": "parakeet" },
        "tiny": { "kind": "tinyasr" },
    } });
    let mut engines = Engines::read_with(&from_json(&settings).unwrap(), &[], &place);
    let mut needed = vec![store.voice_files()];
    for language in ["en", "fr"] {
        engines.speak(&[language]);
        needed.extend(
            engines
                .all
                .iter()
                .filter_map(Engine::local)
                .map(|one| one.files()),
        );
    }
    needed
        .iter()
        .for_each(|files| store.download("voice", files));
    while store.downloading() {
        thread::sleep(Duration::from_millis(200));
    }
    for files in &needed {
        assert_eq!(files.state(), State::Ready);
    }
    for (language, text, expected) in [
        (
            "en",
            "The quick brown fox jumps over the lazy dog.",
            "quick brown fox",
        ),
        (
            "fr",
            "Bonjour, je voudrais une table pour demain.",
            "voudrais une table pour demain",
        ),
    ] {
        let mut samples = Vec::new();
        let sentence = speech_engine::Sentence {
            text,
            voice: "F1",
            speed: 1.0,
            language,
            seed: Some(1),
        };
        let stop = std::sync::atomic::AtomicBool::new(false);
        store
            .say(&sentence, &stop, &mut |piece| {
                samples.extend_from_slice(piece)
            })
            .unwrap();
        let rate = speech_engine::SAMPLE_RATE;
        let audio = crate::Audio { samples, rate };
        engines.speak(&[language]);
        for engine in &engines.all {
            let start = Instant::now();
            engine.local().unwrap().load().unwrap();
            let (loaded, start) = (start.elapsed(), Instant::now());
            let heard = crate::run_engine(engine, &audio, &Cancel::default()).unwrap();
            let took = start.elapsed();
            eprintln!(
                "{}: loaded in {loaded:.0?}, heard in {took:.0?}: {heard}",
                engine.name
            );
            assert!(heard.to_lowercase().contains(expected), "{heard}");
        }
    }
}

/// What the provider does with each piece of a long answer it is handed, and
/// at each tick meanwhile, on its own thread. Run by hand:
/// `cargo test --release -p moonframe-speech --features talk talk_cost -- --ignored --nocapture`
#[test]
#[ignore = "a timing, run by hand"]
fn talk_cost() {
    const ROUNDS: usize = 1_000;
    let mut rig = Rig::new();
    rig.begin();
    let mut text = String::new();
    let (mut said, mut ticked) = (Vec::new(), Vec::new());
    for round in 0..ROUNDS {
        text.push_str(if round % 12 == 11 {
            "end. "
        } else {
            "word "
        });
        let message = from_json(&json!({ "say": "a1", "text": text })).unwrap();
        let start = Instant::now();
        rig.talk.receive(&rig.host, CHAT, message);
        said.push(start.elapsed());
        let start = Instant::now();
        rig.talk.tick(&rig.host);
        ticked.push(start.elapsed());
        rig.collect();
    }
    for (what, mut took) in [("a piece", said), ("a tick", ticked)] {
        took.sort();
        let (middle, high) = (took[ROUNDS / 2], took[ROUNDS * 95 / 100]);
        println!("{what}: p50 {middle:.1?}, p95 {high:.1?}");
    }
}
