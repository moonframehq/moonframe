//! TinyASR (Apache-2.0, <https://github.com/dkaraush/tinyasr>): 78 languages
//! in packs of about 35 MB, with about 120 MB of memory. It hears one language
//! at a time, the one it is told.

use {
    super::{
        ModelFile, State, Store,
        packs::{self, LANGUAGES, Language, PACKS},
    },
    crate::Cancel,
    flate2::read::GzDecoder,
    serde_json::{Value, json},
    std::{fs::File, io::Read, path::Path, sync::Arc, thread::available_parallelism},
};

/// More threads than this are no faster.
const THREADS: usize = 4;
/// How many ways of writing it down are weighed: the library's default.
const BEAM: usize = 4;
/// Samples handed over between looks at whether it was cancelled.
const PIECE: usize = 16_000 * 10;
/// No unpacked file is near this.
const MAX_FILE: u64 = 1 << 28;

/// The languages an app offers, and the one spoken.
#[derive(Clone, Debug)]
pub(crate) struct Tiny {
    offered: Vec<&'static Language>,
    /// The one spoken until another is picked.
    usual: &'static Language,
    spoken: &'static Language,
}

impl Tiny {
    /// `languages` are those to offer, all without; `language` the one
    /// spoken until another is picked, else the first.
    pub(super) fn read(value: &Value) -> Result<Self, String> {
        let find = |id: &str| {
            let found = LANGUAGES.iter().find(|language| language.id == id);
            found.ok_or_else(|| format!("TinyASR has no language `{id}`"))
        };
        let offered = match value.get("languages") {
            None => LANGUAGES.iter().collect(),
            Some(Value::Array(ids)) => ids
                .iter()
                .map(|id| find(id.as_str().unwrap_or_default()))
                .collect::<Result<Vec<_>, _>>()?,
            Some(_) => return Err("`languages` is a list of codes".into()),
        };
        let first = *offered.first().ok_or("`languages` is empty")?;
        let spoken = match value.get("language").and_then(Value::as_str) {
            Some(id) => find(id)?,
            None => find("en")
                .ok()
                .filter(|english| offered.contains(english))
                .unwrap_or(first),
        };
        if !offered.contains(&spoken) {
            return Err(format!("`language` {} is not in `languages`", spoken.id));
        }
        Ok(Self {
            offered,
            usual: spoken,
            spoken,
        })
    }

    /// Hears the first of `ids` it offers from now on, each a code or a
    /// locale such as "fr-FR", or its usual one. Whether it offers any.
    pub(super) fn speak(&mut self, ids: &[&str]) -> bool {
        let offered = |id: &str| {
            let mut all = self.offered.iter();
            all.find(|language| language.id.eq_ignore_ascii_case(id))
                .copied()
        };
        let found = ids.iter().find_map(|id| {
            let id = id.replace('_', "-");
            // "zh-Hant-TW", then "zh-Hant", then "zh".
            std::iter::successors(Some(&*id), |tag| Some(tag.rsplit_once('-')?.0))
                .find_map(|tag| offered(tag).or_else(|| offered(also(tag)?)))
        });
        self.spoken = found.unwrap_or(self.usual);
        found.is_some()
    }

    pub(super) fn pack(&self) -> &'static str {
        self.spoken.pack
    }

    #[cfg(feature = "talk")]
    pub(super) fn spoken(&self) -> &'static str {
        self.spoken.id
    }

    pub(super) fn publish(&self, store: &Store, value: &mut Value) {
        value["language"] = json!(self.spoken.id);
        value["languages"] = self
            .offered
            .iter()
            .map(|language| {
                let files = store.pack_files(language.pack);
                let mut one = json!({
                    "id": language.id,
                    "name": language.name,
                    "pack": language.pack,
                    "ready": files.ready(),
                    "size": files.amount().1,
                });
                // Its download goes on when another language is picked.
                if matches!(files.state(), State::Downloading | State::Failed(_)) {
                    one["model"] = super::publish(&files);
                }
                one
            })
            .collect();
    }

    pub(super) fn hear(
        &self,
        store: &Store,
        samples: &[f32],
        cancel: &Cancel,
    ) -> Result<String, String> {
        let models = store.tiny(self.spoken.pack)?;
        let mut heard = tinyasr::Transcription::new(&models, self.spoken.code, BEAM)?;
        let mut text = String::new();
        let mut write = |words: Vec<tinyasr::Word>| {
            for word in words {
                if !text.is_empty() && !word.join {
                    text.push(' ');
                }
                text.push_str(&word.text);
            }
        };
        for piece in samples.chunks(PIECE) {
            heard.push(piece);
            for words in heard.by_ref() {
                if cancel.is_set() {
                    return Err("Cancelled".into());
                }
                write(words);
            }
        }
        heard.finish();
        for words in heard {
            if cancel.is_set() {
                return Err("Cancelled".into());
            }
            write(words);
        }
        Ok(said(&text).to_owned())
    }
}

/// What `packs` calls the language that systems call `tag`, where another name
/// or the country alone says which it is.
fn also(tag: &str) -> Option<&'static str> {
    const ALSO: &[(&str, &str)] = &[
        // keep-sorted start
        ("nb", "no"),
        ("zh-HK", "zh-Hant"),
        ("zh-MO", "zh-Hant"),
        ("zh-TW", "zh-Hant"),
        // keep-sorted end
    ];
    let mut all = ALSO.iter();
    all.find(|(known, _)| known.eq_ignore_ascii_case(tag))
        .map(|(_, id)| *id)
}

/// `text` without the "..." it ends a take with whenever it guesses that
/// more was to come, as it does for many whole sentences.
fn said(text: &str) -> &str {
    text.trim()
        .trim_end_matches("...")
        .trim_end_matches('…')
        .trim_end()
}

pub(super) fn files(pack: &str) -> Vec<ModelFile> {
    let Some(pack) = PACKS.iter().find(|known| known.name == pack) else {
        return Vec::new();
    };
    let file = |name: &str, size: u64, sha256: &str| ModelFile {
        path: format!("tinyasr/{}/{name}", pack.name),
        url: format!("{}/{name}", packs::FROM),
        size,
        sha256: sha256.to_owned(),
    };
    let (size, sha256) = packs::VAD;
    vec![
        file("silero_vad.onnx.gz", size, sha256),
        file(&format!("{}.tzf.gz", pack.name), pack.size, pack.sha256),
    ]
}

pub(super) fn load(dir: &Path, pack: &str) -> Result<Arc<tinyasr::Models>, String> {
    let folder = dir.join("tinyasr").join(pack);
    let read = |name: &str| {
        let mut bytes = Vec::new();
        File::open(folder.join(name))
            .and_then(|file| GzDecoder::new(file).take(MAX_FILE).read_to_end(&mut bytes))
            .map(|_| bytes)
            .map_err(|error| format!("The recognizer could not load: {name}: {error}"))
    };
    let (asr, vad) = (
        read(&format!("{pack}.tzf.gz"))?,
        read("silero_vad.onnx.gz")?,
    );
    let mut models = tinyasr::Models::load(tinyasr::Files {
        asr: &asr,
        vad: &vad,
    })
    .map_err(|error| format!("The recognizer could not load: {error}"))?;
    // Half of what there is: the other half are mostly hyperthreads, or slow.
    let cores = available_parallelism().map_or(1, |cores| cores.get() / 2);
    models.set_threads(cores.clamp(1, THREADS));
    Ok(Arc::new(models))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn every_language_has_a_pack_and_its_own_name() {
        for language in LANGUAGES {
            assert_eq!(files(language.pack).len(), 2, "{}", language.id);
            let same = |other: &&Language| other.id == language.id || other.name == language.name;
            assert_eq!(LANGUAGES.iter().filter(same).count(), 1, "{}", language.id);
        }
        for pack in PACKS {
            assert!(LANGUAGES.iter().any(|language| language.pack == pack.name));
        }
    }

    #[test]
    fn an_app_offers_the_languages_it_names() {
        let mut tiny = Tiny::read(&json!({ "languages": ["fr", "de", "ja"] })).unwrap();
        assert_eq!(tiny.spoken.id, "fr");
        assert!(tiny.speak(&["ja-JP", "de"]));
        assert_eq!(tiny.spoken.id, "ja");
        assert!(tiny.speak(&["en", "de"]), "English is not offered");
        assert_eq!(tiny.spoken.id, "de");
        assert!(!tiny.speak(&["en"]));
        assert_eq!(tiny.spoken.id, "fr");
        assert_eq!(Tiny::read(&json!({})).unwrap().spoken.id, "en");
        for wrong in [
            json!({ "languages": ["xx"] }),
            json!({ "languages": [] }),
            json!({ "languages": "fr" }),
            json!({ "languages": ["fr"], "language": "de" }),
        ] {
            assert!(Tiny::read(&wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_systems_locale_is_the_language_it_means() {
        let mut tiny = Tiny::read(&json!({})).unwrap();
        for (locale, id) in [
            ("fr_FR", "fr"),
            ("nb-NO", "no"),
            ("nn-NO", "nn"),
            ("sr_Latn_RS", "sr-Latn"),
            ("sr-RS", "sr"),
            ("zh-CN", "zh"),
            ("zh-Hans-SG", "zh"),
            ("zh-Hant-TW", "zh-Hant"),
            ("zh_TW", "zh-Hant"),
        ] {
            assert!(tiny.speak(&[locale]), "{locale}");
            assert_eq!(tiny.spoken.id, id, "{locale}");
        }
        // The other way to write it, where that is all there is.
        let mut tiny = Tiny::read(&json!({ "languages": ["en", "zh"] })).unwrap();
        assert!(tiny.speak(&["zh-TW"]));
        assert_eq!(tiny.spoken.id, "zh");
    }

    #[test]
    fn a_guess_that_more_was_to_come_is_not_written_down() {
        assert_eq!(said(" It works... "), "It works");
        assert_eq!(said("It works."), "It works.");
        assert_eq!(said("Well... it works…"), "Well... it works");
    }
}
