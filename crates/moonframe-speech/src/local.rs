//! The models that run on this computer's processor, with no key and no
//! service: [`parakeet`] and [`tiny`] hear, and Supertonic reads. Each has
//! files of its own, fetched when the user asks. They load as they are
//! needed and leave the memory once nobody has talked for a while.
//!
//! The app's `speech` and `voice` providers share one [`Store`]: a model
//! either fetched serves both.

// keep-sorted start
mod models;
#[cfg(feature = "tinyasr")]
mod packs;
#[cfg(any(feature = "parakeet", feature = "talk"))]
mod parakeet;
#[cfg(all(test, feature = "parakeet", feature = "talk", feature = "tinyasr"))]
#[allow(clippy::unwrap_used)]
pub(crate) mod tests;
#[cfg(feature = "tinyasr")]
mod tiny;
// keep-sorted end

pub(crate) use models::{ModelFile, Models, State};
#[cfg(feature = "recognizers")]
use {crate::Cancel, moonframe_voice_core::Wav};
use {
    serde_json::{Value, json},
    std::{
        collections::BTreeMap,
        fmt,
        path::{Path, PathBuf},
        sync::{
            Arc, Mutex, OnceLock,
            atomic::{AtomicU64, Ordering},
        },
        time::{Duration, Instant},
    },
};

/// How long the models stay in memory unused.
const IDLE: Duration = Duration::from_secs(600);
/// How often to look whether they may leave it.
pub(crate) const RESTING: Duration = Duration::from_secs(60);
/// The longest Parakeet takes at once, in 16 kHz samples.
#[cfg(feature = "parakeet")]
const MAX_HEARD: usize = 30 * 16_000;
pub(crate) const NOT_READY: &str = "Download its model first";
#[cfg(feature = "talk")]
pub(crate) const NO_VOICE: &str = "Download the voice that reads the answers first";

#[cfg(any(feature = "parakeet", feature = "talk"))]
type Slot<T> = Mutex<Option<Arc<T>>>;
type Wake = Box<dyn Fn() + Send + Sync>;

/// The models in one folder, and those of them in memory.
pub(crate) struct Store {
    dir: PathBuf,
    /// The files of each model looked at so far, by its name.
    files: Mutex<BTreeMap<String, Arc<Models>>>,
    #[cfg(feature = "parakeet")]
    parakeet: Slot<dyn speech_engine::Stt>,
    #[cfg(feature = "talk")]
    supertonic: Slot<dyn speech_engine::Tts>,
    /// One pack at a time, with its name.
    #[cfg(feature = "tinyasr")]
    tiny: Mutex<Option<(&'static str, Arc<tinyasr::Models>)>>,
    used: Mutex<Instant>,
    /// Who hears that a download ended or a model was deleted, by provider.
    wakes: Mutex<BTreeMap<&'static str, Wake>>,
    /// Goes up with each.
    changes: AtomicU64,
}

impl fmt::Debug for Store {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Store")
            .field("dir", &self.dir)
            .finish_non_exhaustive()
    }
}

impl Store {
    pub(crate) fn new(dir: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            dir,
            files: Mutex::default(),
            #[cfg(feature = "parakeet")]
            parakeet: Mutex::default(),
            #[cfg(feature = "talk")]
            supertonic: Mutex::default(),
            #[cfg(feature = "tinyasr")]
            tiny: Mutex::default(),
            used: Mutex::new(Instant::now()),
            wakes: Mutex::default(),
            changes: AtomicU64::new(0),
        })
    }

    /// The app's own, in its cache folder.
    pub(crate) fn shared() -> Arc<Self> {
        static STORE: OnceLock<Arc<Store>> = OnceLock::new();
        let store =
            STORE.get_or_init(|| Self::new(moonframe_packages::paths::cache().join("voice")));
        Arc::clone(store)
    }

    fn files(&self, name: &str, files: impl FnOnce() -> Vec<ModelFile>) -> Arc<Models> {
        let mut all = crate::lock(&self.files);
        if let Some(known) = all.get(name) {
            return Arc::clone(known);
        }
        let models = Models::new(self.dir.clone(), name, files());
        all.insert(name.to_owned(), Arc::clone(&models));
        models
    }

    #[cfg(feature = "parakeet")]
    pub(crate) fn parakeet_files(&self) -> Arc<Models> {
        self.files("parakeet", || parakeet::files("parakeet"))
    }

    #[cfg(feature = "talk")]
    pub(crate) fn voice_files(&self) -> Arc<Models> {
        self.files("supertonic", || parakeet::files("supertonic3"))
    }

    #[cfg(feature = "tinyasr")]
    fn pack_files(&self, pack: &str) -> Arc<Models> {
        self.files(&format!("tinyasr/{pack}"), || tiny::files(pack))
    }

    /// What `slot` holds, loaded from the models' folder if it is empty.
    #[cfg(any(feature = "parakeet", feature = "talk"))]
    fn slot<T: ?Sized>(
        &self,
        slot: &Slot<T>,
        files: &Models,
        load: impl FnOnce(&Path) -> Result<Arc<T>, String>,
    ) -> Result<Arc<T>, String> {
        if !files.ready() {
            return Err(NOT_READY.into());
        }
        self.touch();
        let mut held = crate::lock(slot);
        if let Some(engine) = held.as_ref() {
            return Ok(Arc::clone(engine));
        }
        let engine = load(&self.dir)?;
        *held = Some(Arc::clone(&engine));
        Ok(engine)
    }

    #[cfg(feature = "tinyasr")]
    fn tiny(&self, pack: &'static str) -> Result<Arc<tinyasr::Models>, String> {
        if !self.pack_files(pack).ready() {
            return Err(NOT_READY.into());
        }
        self.touch();
        let mut held = crate::lock(&self.tiny);
        if let Some((name, models)) = held.as_ref()
            && *name == pack
        {
            return Ok(Arc::clone(models));
        }
        // Another language's leaves before this one comes.
        held.take();
        let models = tiny::load(&self.dir, pack)?;
        *held = Some((pack, Arc::clone(&models)));
        Ok(models)
    }

    /// Fetches `models` for the provider `who`, waking whoever watches once
    /// it ends.
    pub(crate) fn download(self: &Arc<Self>, who: &'static str, models: &Arc<Models>) {
        let store = Arc::clone(self);
        models.download(who, move || store.changed());
    }

    /// Deletes the files of `models`, from the memory too: the others stay.
    pub(crate) fn remove(&self, models: &Models) -> Result<(), String> {
        self.forget(models);
        let removed = models.remove();
        self.changed();
        removed
    }

    /// Has `wake` called when a model comes or goes: one for each `who`.
    pub(crate) fn watch(&self, who: &'static str, wake: impl Fn() + Send + Sync + 'static) {
        crate::lock(&self.wakes).insert(who, Box::new(wake));
    }

    #[cfg(feature = "talk")]
    pub(crate) fn changes(&self) -> u64 {
        self.changes.load(Ordering::Acquire)
    }

    fn changed(&self) {
        self.changes.fetch_add(1, Ordering::AcqRel);
        for wake in crate::lock(&self.wakes).values() {
            wake();
        }
    }

    /// Looks at the files of every model again.
    pub(crate) fn look(&self) {
        for models in crate::lock(&self.files).values() {
            models.look();
        }
    }

    pub(crate) fn downloading(&self) -> bool {
        let files = crate::lock(&self.files);
        files
            .values()
            .any(|models| models.state() == State::Downloading)
    }

    /// The provider `who` ends: so does what it alone was fetching.
    pub(crate) fn stop_downloads(&self, who: &'static str) {
        for models in crate::lock(&self.files).values() {
            models.stop(who);
        }
    }

    /// Whether any takes up memory.
    pub(crate) fn loaded(&self) -> bool {
        // One held is loading now.
        #[allow(unused_mut)]
        let mut loaded = false;
        #[cfg(feature = "parakeet")]
        (loaded |= self.parakeet.try_lock().map_or(true, |slot| slot.is_some()));
        #[cfg(feature = "talk")]
        (loaded |= self
            .supertonic
            .try_lock()
            .map_or(true, |slot| slot.is_some()));
        #[cfg(feature = "tinyasr")]
        (loaded |= self.tiny.try_lock().map_or(true, |slot| slot.is_some()));
        loaded
    }

    /// Lets them all go: what is running keeps its own until it is done.
    pub(crate) fn unload(&self) {
        #[cfg(feature = "parakeet")]
        crate::lock(&self.parakeet).take();
        #[cfg(feature = "talk")]
        crate::lock(&self.supertonic).take();
        #[cfg(feature = "tinyasr")]
        crate::lock(&self.tiny).take();
    }

    /// Lets the one with the files `models` go.
    fn forget(&self, models: &Models) {
        let name = crate::lock(&self.files)
            .iter()
            .find(|(_, known)| std::ptr::eq(&***known, models))
            .map(|(name, _)| name.clone());
        match name.as_deref() {
            #[cfg(feature = "parakeet")]
            Some("parakeet") => drop(crate::lock(&self.parakeet).take()),
            #[cfg(feature = "talk")]
            Some("supertonic") => drop(crate::lock(&self.supertonic).take()),
            #[cfg(feature = "tinyasr")]
            Some(name) => {
                let pack = name.strip_prefix("tinyasr/");
                crate::lock(&self.tiny).take_if(|(held, _)| Some(*held) == pack);
            },
            _ => {},
        }
    }

    /// They are in use, or about to be.
    pub(crate) fn touch(&self) {
        *crate::lock(&self.used) = Instant::now();
    }

    /// Lets them go once unused for [`IDLE`].
    pub(crate) fn rest(&self) {
        if crate::lock(&self.used).elapsed() >= IDLE && self.loaded() {
            self.unload();
        }
    }
}

/// How far `models` is, for a mod to show.
pub(crate) fn publish(models: &Models) -> Value {
    let (done, total) = models.amount();
    let (state, problem) = match models.state() {
        State::Missing => ("missing", None),
        State::Downloading => ("downloading", None),
        State::Ready => ("ready", None),
        State::Failed(problem) => ("failed", Some(problem)),
    };
    let mut value = json!({
        "state": state,
        "percent": (done * 100).checked_div(total).unwrap_or(0),
        "size": total,
    });
    if let Some(problem) = problem {
        value["error"] = json!(problem);
    }
    value
}

#[cfg(feature = "recognizers")]
#[derive(Clone, Debug)]
enum Hears {
    #[cfg(feature = "parakeet")]
    Parakeet,
    #[cfg(feature = "tinyasr")]
    Tiny(tiny::Tiny),
}

/// A recognizer as an engine beside the settings' others.
#[cfg(feature = "recognizers")]
#[derive(Clone, Debug)]
pub(crate) struct Recognizer {
    pub(crate) store: Arc<Store>,
    hears: Hears,
}

#[cfg(feature = "recognizers")]
impl Recognizer {
    /// The settings' entry `value` of `kind`; none for a kind that is not a
    /// recognizer of this build's.
    pub(crate) fn read(
        kind: &str,
        value: &Value,
        store: &Arc<Store>,
    ) -> Option<Result<Self, String>> {
        #[cfg(not(feature = "tinyasr"))]
        let _ = value;
        let hears = match kind {
            #[cfg(feature = "parakeet")]
            "parakeet" => Ok(Hears::Parakeet),
            #[cfg(feature = "tinyasr")]
            "tinyasr" => tiny::Tiny::read(value).map(Hears::Tiny),
            _ => return None,
        };
        Some(hears.map(|hears| Self {
            store: Arc::clone(store),
            hears,
        }))
    }

    pub(crate) fn kind(&self) -> &'static str {
        match self.hears {
            #[cfg(feature = "parakeet")]
            Hears::Parakeet => "parakeet",
            #[cfg(feature = "tinyasr")]
            Hears::Tiny(_) => "tinyasr",
        }
    }

    /// Hears the first of `languages` it has from now on, or its usual one,
    /// if it has to be told. False when it has none of them.
    pub(crate) fn speak(&mut self, languages: &[&str]) -> bool {
        #[cfg(not(feature = "tinyasr"))]
        let _ = languages;
        match &mut self.hears {
            #[cfg(feature = "parakeet")]
            Hears::Parakeet => true,
            #[cfg(feature = "tinyasr")]
            Hears::Tiny(tiny) => tiny.speak(languages),
        }
    }

    /// The language it was told, if it has to be.
    #[cfg(feature = "talk")]
    pub(crate) fn spoken(&self) -> Option<&'static str> {
        match &self.hears {
            #[cfg(feature = "parakeet")]
            Hears::Parakeet => None,
            #[cfg(feature = "tinyasr")]
            Hears::Tiny(tiny) => Some(tiny.spoken()),
        }
    }

    /// The files it needs, for the language spoken.
    pub(crate) fn files(&self) -> Arc<Models> {
        match &self.hears {
            #[cfg(feature = "parakeet")]
            Hears::Parakeet => self.store.parakeet_files(),
            #[cfg(feature = "tinyasr")]
            Hears::Tiny(tiny) => self.store.pack_files(tiny.pack()),
        }
    }

    pub(crate) fn check(&self) -> Option<String> {
        (!self.files().ready()).then(|| NOT_READY.to_owned())
    }

    /// Has it in memory before anybody has spoken.
    #[cfg(feature = "talk")]
    pub(crate) fn load(&self) -> Result<(), String> {
        match &self.hears {
            #[cfg(feature = "parakeet")]
            Hears::Parakeet => self.store.stt().map(drop),
            #[cfg(feature = "tinyasr")]
            Hears::Tiny(tiny) => self.store.tiny(tiny.pack()).map(drop),
        }
    }

    /// The words in the 16 kHz mono WAV file at `wav`.
    pub(crate) fn transcribe(&self, wav: &Path, cancel: &Cancel) -> Result<String, String> {
        let bytes = std::fs::read(wav).map_err(|error| error.to_string())?;
        let wav = Wav::parse(&bytes).map_err(|error| error.to_string())?;
        let samples: Vec<f32> = wav
            .samples
            .iter()
            .map(|sample| f32::from(*sample) / 32768.0)
            .collect();
        match &self.hears {
            #[cfg(feature = "parakeet")]
            Hears::Parakeet => self.store.hear(&samples, cancel),
            #[cfg(feature = "tinyasr")]
            Hears::Tiny(tiny) => tiny.hear(&self.store, &samples, cancel),
        }
    }

    /// Adds its model, and the languages to pick from, to what is published.
    pub(crate) fn publish(&self, value: &mut Value) {
        value["model"] = publish(&self.files());
        match &self.hears {
            #[cfg(feature = "parakeet")]
            Hears::Parakeet => {},
            #[cfg(feature = "tinyasr")]
            Hears::Tiny(tiny) => tiny.publish(&self.store, value),
        }
    }
}
