//! Speech servers the user added by their address: any with OpenAI's
//! requests (vLLM with Voxtral, Speaches, LocalAI, Kokoro, whisper.cpp) or a
//! Coqui one. Each is asked once what it has, and that is kept: what it
//! writes speech down with becomes an engine, what it reads with a voice.
//!
//! An address is https, or http on this computer, so nobody between hears
//! what is said.

use {
    super::voices::{Coqui, Service, Voice},
    crate::{
        Cancel, HostEngine, SpeechEngine,
        cloud::{self, CloudError, boundary, fetch},
        engine::{key, variable},
    },
    moonframe_voice_core::{
        ApiKey, Error, HttpRequest, LocalHttp, Wav, discover, loopback_host, service_base,
        stt::{self, TranscriptionAccount, TranscriptionOptions, TranscriptionProvider},
        tts::{SpeechAccount, SpeechProvider, coqui},
        url::Url,
    },
    serde::{Deserialize, Serialize},
    serde_json::{Value, json},
    std::{path::Path, sync::Arc, time::Duration},
};

/// A server on this computer answers at once; one that has to load a model
/// for the question takes longer.
const TIMEOUT: Duration = Duration::from_secs(15);
/// Where such servers listen on this computer unless told otherwise: vLLM
/// and Speaches, LocalAI and whisper.cpp, Kokoro, Coqui.
const PORTS: [u16; 4] = [8000, 8080, 8880, 5002];
/// The most models kept of one server.
const MOST: usize = 20;
/// The model asked for of a server that names none.
const UNNAMED: &str = "whisper-1";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    #[default]
    OpenAi,
    Coqui,
}

/// A model that reads, and its voices as `(id, name)`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Reads {
    model: String,
    voices: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Server {
    /// What its requests go under, such as `http://localhost:8000/v1`.
    address: String,
    kind: Kind,
    /// The variable with its key, if it takes one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key_env: Option<String>,
    /// The models that write speech down.
    #[serde(default)]
    hears: Vec<String>,
    #[serde(default)]
    reads: Vec<Reads>,
}

/// Whether the variable `name` may go to a server the user added. Any address
/// can be typed with it, so only one made for this: never the key of another
/// service, nor another secret of the user's.
fn for_a_server(name: &str) -> bool {
    variable(name) && name.starts_with("VOICE_")
}

impl Server {
    /// The variable with its key. The file it was kept in may have been edited.
    fn variable(&self) -> Option<&str> {
        self.key_env.as_deref().filter(|name| for_a_server(name))
    }

    /// Asks the server at `address`, as the user typed it, what it has.
    pub(super) fn find(address: &str, key_env: Option<&str>) -> Result<Self, String> {
        let key_env = key_env.map(str::trim).filter(|name| !name.is_empty());
        if key_env.is_some_and(|name| !for_a_server(name)) {
            return Err(
                "Name a variable that begins with VOICE_, such as VOICE_SERVER_KEY".to_owned(),
            );
        }
        let found = match key_env {
            Some(name) => key(name).ok_or_else(|| format!("Set {name} in Environment first"))?,
            None => String::new(),
        };
        let base = base(address)?;
        Self::ask(&base, &ApiKey::new(found)).map(|server| Self {
            key_env: key_env.map(str::to_owned),
            ..server
        })
    }

    /// Those that answer on this computer, where such servers usually are.
    pub(super) fn nearby() -> Vec<Self> {
        Self::on(&PORTS)
    }

    fn on(ports: &[u16]) -> Vec<Self> {
        let asked: Vec<_> = (ports.iter())
            .map(|port| {
                let address = format!("http://localhost:{port}");
                std::thread::spawn(move || Self::find(&address, None).ok())
            })
            .collect();
        (asked.into_iter())
            .filter_map(|thread| thread.join().ok().flatten())
            .collect()
    }

    fn ask(base: &Url, key: &ApiKey) -> Result<Self, String> {
        let mut versioned = base.clone();
        versioned.set_path("/v1");
        let bases = if matches!(base.path(), "" | "/") {
            vec![versioned, base.clone()]
        } else {
            vec![base.clone()]
        };
        let mut why = None;
        let mut listed = 0;
        for base in &bases {
            match models(base, key) {
                Ok(models) => {
                    listed = listed.max(models.len());
                    if let Some(server) = Self::with(base, key, &models) {
                        return Ok(server);
                    }
                },
                Err(error @ CloudError::Unreachable(_)) => {
                    return Err(format!("Nothing answers at {base}: {error}"));
                },
                Err(CloudError::Refused {
                    status: 401 | 403, ..
                }) => why = Some("It wants a key: name the variable that has it".to_owned()),
                Err(error) => {
                    why.get_or_insert_with(|| error.to_string());
                },
            }
        }
        if let Some(server) = Self::coqui(base) {
            return Ok(server);
        }
        // One that lists nothing may still write down what it is sent.
        if let Some(base) = bases.iter().find(|base| hears(base, key, UNNAMED)) {
            return Ok(Self::new(base, Kind::OpenAi, vec![UNNAMED.to_owned()]));
        }
        Err(match listed {
            0 => why.unwrap_or_else(|| "It is no speech server".to_owned()),
            1 => "Its model neither hears nor reads".to_owned(),
            _ => format!("None of its {listed} models hears or reads"),
        })
    }

    fn new(base: &Url, kind: Kind, hears: Vec<String>) -> Self {
        Self {
            address: base.as_str().trim_end_matches('/').to_owned(),
            kind,
            key_env: None,
            hears,
            reads: Vec::new(),
        }
    }

    /// The server at `base` with those of `models` that hear or read.
    fn with(base: &Url, key: &ApiKey, models: &[discover::FoundModel]) -> Option<Self> {
        let named = |which: fn(&discover::FoundModel) -> bool| {
            let ids = models.iter().filter(move |model| which(model));
            ids.map(|model| model.id.clone()).take(MOST)
        };
        let mut found = Self::new(
            base,
            Kind::OpenAi,
            named(|model| model.transcribe).collect(),
        );
        found.reads = named(|model| model.speech)
            .map(|model| Reads {
                voices: voices(base, key, &model),
                model,
            })
            .collect();
        // A lone model may hear without its name telling.
        if let ([only], true) = (models, found.hears.is_empty() && found.reads.is_empty())
            && hears(base, key, &only.id)
        {
            found.hears.push(only.id.clone());
        }
        (!found.hears.is_empty() || !found.reads.is_empty()).then_some(found)
    }

    fn coqui(base: &Url) -> Option<Self> {
        let asked = fetch(
            &coqui::voices_request(base),
            &Cancel::default(),
            discover::LIST_LIMIT,
            TIMEOUT,
        );
        let voices = coqui::parse_voices(&asked.ok()?)?;
        let mut found = Self::new(base, Kind::Coqui, Vec::new());
        found.reads.push(Reads {
            model: "Coqui".to_owned(),
            voices: voices
                .into_iter()
                .map(|voice| (voice.voice_id, voice.name))
                .collect(),
        });
        Some(found)
    }

    pub(super) fn is(&self, address: &str) -> bool {
        self.address == address
    }

    /// The same server, asked again.
    pub(super) fn same(&self, other: &Self) -> bool {
        self.address == other.address
    }

    /// Whether its requests are made as `other`'s: only their models differ.
    pub(super) fn asked_as(&self, other: &Self) -> bool {
        self.kind == other.kind && self.key_env == other.key_env
    }

    /// As it answered now, with the key `known` had when it was asked without
    /// one: many say what they have to anyone, and want a key to do it.
    pub(super) fn in_place_of(self, known: &Self) -> Self {
        Self {
            key_env: self.key_env.or_else(|| known.key_env.clone()),
            ..self
        }
    }

    /// Whether the engine or voice `name` is one of this server's.
    pub(super) fn has(&self, name: &str) -> bool {
        name.strip_prefix(&self.address)
            .is_some_and(|rest| rest.starts_with(' '))
    }

    /// Whether it still has the engine `name`.
    pub(super) fn hears_with(&self, name: &str) -> bool {
        self.hears.iter().any(|model| self.name(model) == name)
    }

    /// Whether it still has the voice `name`.
    pub(super) fn reads_with(&self, name: &str) -> bool {
        self.reads
            .iter()
            .any(|reads| self.name(&reads.model) == name)
    }

    fn name(&self, model: &str) -> String {
        format!("{} {model}", self.address)
    }

    fn title(&self, model: &str) -> String {
        // `Systran/faster-whisper-small` is its last part to a person.
        let short = model.rsplit('/').next().unwrap_or(model);
        let host = Url::parse(&self.address).ok().and_then(|url| {
            let host = url.host_str()?.to_owned();
            Some(match url.port() {
                Some(port) => format!("{host}:{port}"),
                None => host,
            })
        });
        format!("{short} ({})", host.as_deref().unwrap_or(&self.address))
    }

    pub(super) fn engines(&self) -> Vec<HostEngine> {
        (self.hears.iter())
            .map(|model| {
                let engine = Hears {
                    server: self.clone(),
                    model: model.clone(),
                };
                HostEngine::new(&self.name(model), &self.title(model), engine)
            })
            .collect()
    }

    pub(super) fn voices(&self) -> Vec<Voice> {
        let Some(base) = service_base(&self.address, LocalHttp::Loopback) else {
            return Vec::new();
        };
        (self.reads.iter())
            .map(|reads| Voice {
                name: self.name(&reads.model),
                title: self.title(&reads.model),
                kind: "server",
                remote: !self.on_this_computer(),
                choices: reads.voices.clone(),
                speaker: match self.kind {
                    Kind::Coqui => Arc::new(Coqui(base.clone())),
                    Kind::OpenAi => Arc::new(Service {
                        account: self.speech(reads),
                        key_env: self.variable().map(str::to_owned),
                    }),
                },
            })
            .collect()
    }

    fn speech(&self, reads: &Reads) -> SpeechAccount {
        let mut account = SpeechAccount::new(SpeechProvider::Custom, ApiKey::default());
        account.address = Some(self.address.clone());
        account.model = Some(reads.model.clone());
        if let Some((voice, _)) = reads.voices.first() {
            account.voice.clone_from(voice);
        }
        account
    }

    fn on_this_computer(&self) -> bool {
        Url::parse(&self.address).is_ok_and(|url| url.host_str().is_some_and(loopback_host))
    }

    pub(super) fn publish(&self) -> Value {
        let short = |model: &str| model.rsplit('/').next().unwrap_or(model).to_owned();
        let reads = self.reads.iter().map(|reads| short(&reads.model));
        json!({
            "address": self.address,
            "hears": self.hears.iter().map(|model| short(model)).collect::<Vec<_>>(),
            "reads": reads.collect::<Vec<_>>(),
        })
    }
}

/// `address` as the user typed it, with its scheme if they left it out.
fn base(address: &str) -> Result<Url, String> {
    let address = address.trim().trim_end_matches('/');
    if address.is_empty() {
        return Err("Type the server's address".to_owned());
    }
    let whole = if address.contains("://") {
        address.to_owned()
    } else {
        let host = format!("http://{address}");
        let here = Url::parse(&host).is_ok_and(|url| url.host_str().is_some_and(loopback_host));
        if here {
            host
        } else {
            format!("https://{address}")
        }
    };
    service_base(&whole, LocalHttp::Loopback)
        .ok_or_else(|| "It must be an https address, or one on this computer".to_owned())
}

fn models(base: &Url, key: &ApiKey) -> Result<Vec<discover::FoundModel>, CloudError> {
    let request = discover::models_request(base, key);
    let body = fetch(&request, &Cancel::default(), discover::LIST_LIMIT, TIMEOUT)?;
    Ok(discover::parse_models(&body)?)
}

/// The voices `model` lists; OpenAI's first, which most servers know, when it
/// lists none.
fn voices(base: &Url, key: &ApiKey, model: &str) -> Vec<(String, String)> {
    let request = discover::voices_request(base, key, Some(model));
    let body = fetch(&request, &Cancel::default(), discover::LIST_LIMIT, TIMEOUT);
    let listed = discover::parse_voices(&body.unwrap_or_default());
    if listed.is_empty() {
        let usual = SpeechAccount::new(SpeechProvider::Custom, ApiKey::default()).voice;
        return vec![(usual.clone(), usual)];
    }
    (listed.into_iter())
        .map(|voice| (voice.voice_id, voice.name))
        .collect()
}

/// Whether it writes down speech with `model`: it is sent half a second of
/// silence.
fn hears(base: &Url, key: &ApiKey, model: &str) -> bool {
    let account = account(base.as_str(), model, key.clone());
    let silence = Wav::new(16_000, vec![0; 8_000]).to_bytes();
    let options = TranscriptionOptions {
        language: None,
        prompt: None,
    };
    let Ok(request) = stt::request(&account, &silence, &options, &boundary()) else {
        return false;
    };
    answers(&request, account.provider)
}

fn answers(request: &HttpRequest, provider: TranscriptionProvider) -> bool {
    let body = fetch(request, &Cancel::default(), discover::LIST_LIMIT, TIMEOUT);
    body.is_ok_and(|body| {
        // Silence has no words, but the answer has a place for them.
        let written = serde_json::from_slice::<Value>(&body)
            .is_ok_and(|answer| answer.get("text").is_some_and(Value::is_string));
        written && matches!(stt::text(provider, &body), Ok(_) | Err(Error::NoText))
    })
}

fn account(address: &str, model: &str, key: ApiKey) -> TranscriptionAccount {
    TranscriptionAccount {
        provider: TranscriptionProvider::Compatible,
        model: model.to_owned(),
        key,
        address: Some(address.to_owned()),
        language: None,
    }
}

/// One of its models as an engine.
struct Hears {
    server: Server,
    model: String,
}

impl Hears {
    fn key(&self) -> Result<ApiKey, String> {
        let Some(name) = self.server.variable() else {
            return Ok(ApiKey::default());
        };
        key(name)
            .map(ApiKey::new)
            .ok_or_else(|| format!("Set {name} to use this engine"))
    }
}

impl SpeechEngine for Hears {
    fn status(&self) -> Result<(), String> {
        self.key().map(drop)
    }

    fn transcribe(&self, wav: &Path, cancel: &Cancel) -> Result<String, String> {
        let account = account(&self.server.address, &self.model, self.key()?);
        let audio =
            std::fs::read(wav).map_err(|error| format!("Could not read the take: {error}"))?;
        let options = TranscriptionOptions {
            language: None,
            prompt: None,
        };
        match cloud::transcribe(&account, &audio, &options, cancel) {
            // A cough.
            Err(CloudError::Voice(Error::NoText)) => Ok(String::new()),
            other => other.map_err(|error| error.to_string()),
        }
    }

    fn remote(&self) -> bool {
        !self.server.on_this_computer()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(super) mod tests;
