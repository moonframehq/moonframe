//! Direct Responses client. No terminal setup, ACP transport, workspace access or tools.
use std::{
    env,
    io::{self, BufRead, IsTerminal, Read, Write},
    sync::{Arc, Mutex},
    time::Duration,
};

use moonkit_harness::{Host, RunnerEvent, Turn};
use moonkit_llm::ChatMessage;
use moonkit_providers::{Endpoint, Protocol};
use serde::Deserialize;
use serde_json::{Value, json};

pub(super) const HELP: &str = "Options: --model ID (OPENAI_MODEL), --base-url URL (OPENAI_BASE_URL)
Default endpoint uses OPENAI_API_KEY. Custom endpoints use LM_API_KEY.
-p appends piped input. --headless reads one JSON {\"prompt\":\"…\"} per line.";

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
const OPENAI: &str = "https://api.openai.com/v1";
const LIMIT: u64 = 4 << 20;

struct Options {
    session: bool,
    json: bool,
    prompt: Option<String>,
    base: String,
    model: String,
}

impl Options {
    fn parse() -> Result<Self> {
        let mut args = env::args_os()
            .skip(1)
            .map(|arg| arg.into_string().map_err(|_| "expected UTF-8 arguments"));
        let session = args.next().transpose()?.as_deref() == Some("--headless");
        let mut json = session;
        let mut prompt = None;
        let mut model = None;
        let mut base = None;
        while let Some(arg) = args.next() {
            let arg = arg?;
            match arg.as_str() {
                "--json" => json = true,
                "--model" => model = Some(args.next().ok_or("missing model")??),
                "--base-url" => base = Some(args.next().ok_or("missing base URL")??),
                "--" if !session && prompt.is_none() => {
                    prompt = Some(args.next().ok_or("missing prompt")??)
                },
                s if !session && prompt.is_none() && !s.starts_with('-') => prompt = Some(arg),
                _ => return Err(HELP.into()),
            }
        }
        let base = match base {
            Some(value) => value,
            None => match env::var("OPENAI_BASE_URL") {
                Err(env::VarError::NotPresent) => OPENAI.into(),
                value => value?,
            },
        };
        let model = model
            .or_else(|| env::var("OPENAI_MODEL").ok())
            .filter(|s| !s.trim().is_empty())
            .ok_or("set OPENAI_MODEL or pass --model ID")?;
        Ok(Self {
            session,
            json,
            prompt,
            base,
            model,
        })
    }

    fn endpoint(&self) -> Result<Endpoint> {
        let key = if self.base.trim_end_matches('/') == OPENAI {
            Some(
                env::var("OPENAI_API_KEY")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
                    .ok_or("set OPENAI_API_KEY for OpenAI")?,
            )
        } else {
            env::var("LM_API_KEY").ok()
        };
        Ok(Endpoint::new("lumen", &self.base, key.as_deref())?.with_protocol(Protocol::Responses))
    }
}

fn emit(event: Value) -> io::Result<()> {
    let mut out = io::stdout().lock();
    writeln!(out, "{event}")?;
    out.flush()
}

struct Direct {
    json: bool,
    output: Mutex<io::Result<()>>,
}

#[async_trait::async_trait]
impl Host for Direct {
    fn event(&self, _: RunnerEvent) {}

    async fn stream_delta(&self, event: RunnerEvent) {
        if self.json
            && let RunnerEvent::TextDelta(text) = event
        {
            let mut output = self.output.lock().unwrap();
            if output.is_ok() {
                *output = emit(json!({"type":"delta","text":text}));
            }
        }
    }

    async fn sleep(&self, delay: Duration) {
        tokio::time::sleep(delay).await;
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    prompt: String,
}

fn read_prompt(
    input: &mut impl BufRead,
    initial: Option<String>,
    session: bool,
) -> Result<Option<String>> {
    let mut data = String::new();
    let mut bounded = input.take(LIMIT + 1);
    if session {
        if bounded.read_line(&mut data)? == 0 {
            return Ok(None);
        }
    } else {
        bounded.read_to_string(&mut data)?;
    }
    if data.len() as u64 > LIMIT {
        return Err("input exceeds 4 MiB".into());
    }
    let prompt = if session {
        serde_json::from_str::<Request>(&data)?.prompt
    } else if let Some(mut prompt) = initial {
        if !data.is_empty() {
            prompt.push_str("\n\n");
            prompt.push_str(&data);
        }
        prompt
    } else {
        data
    };
    if prompt.trim().is_empty() {
        return Err("empty prompt".into());
    }
    Ok(Some(prompt))
}

pub(super) fn run() -> Result<()> {
    let mut options = Options::parse()?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let model = Arc::new(options.endpoint()?.model(&options.model));
    let mut host = Direct {
        json: options.json,
        output: Mutex::new(Ok(())),
    };
    let mut history = Vec::new();
    let mut input = io::stdin().lock();
    if options.session {
        emit(json!({"type":"ready"}))?;
    }
    loop {
        let initial = options.prompt.take();
        let request = if !options.session && input.is_terminal() {
            read_prompt(&mut io::empty(), initial, false)?
        } else {
            read_prompt(&mut input, initial, options.session)?
        };
        let Some(prompt) = request else {
            return Ok(());
        };
        history.push(ChatMessage::user(prompt));
        let turn = Turn::new(model.clone(), history);
        let result = runtime.block_on(moonkit_harness::run(turn, &host))?;
        std::mem::replace(host.output.get_mut().unwrap(), Ok(()))?;
        if options.json {
            emit(json!({"type":"done","text":result.text}))?;
        } else {
            writeln!(io::stdout().lock(), "{}", result.text)?;
        }
        if !options.session {
            return Ok(());
        }
        history = result.messages;
    }
}
