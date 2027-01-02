//! Parse the direct CLI modes and drive one-shot or JSON Lines sessions.
use crate::backend::{Config, OPENAI, Result, Session};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    env,
    io::{self, BufRead, IsTerminal, Read, Write},
    sync::Mutex,
};

pub(super) const HELP: &str = "Options: --model ID (OPENAI_MODEL), --base-url URL (OPENAI_BASE_URL)
--workspace DIR allows reading files. --allow-create also allows new files.
Default endpoint uses OPENAI_API_KEY. Custom endpoints use LM_API_KEY.
-p appends piped input. --headless reads one JSON {\"prompt\":\"…\"} per line.";

const LIMIT: u64 = 4 << 20;

struct Options {
    session: bool,
    json: bool,
    prompt: Option<String>,
    config: Config,
}

impl Options {
    fn parse() -> Result<Self> {
        let mut args = env::args_os()
            .skip(1)
            .map(|arg| arg.into_string().map_err(|_| "expected UTF-8 arguments"));
        let mode = args.next().transpose()?.ok_or(HELP)?;
        let session = mode == "--headless";
        let single = mode == "-p";
        let mut workspace = None;
        let mut create = false;
        let mut json = session;
        let mut prompt = None;
        let mut model = None;
        let mut base = None;
        while let Some(arg) = args.next() {
            let arg = arg?;
            match arg.as_str() {
                "--json" if single => json = true,
                "--workspace" => workspace = Some(args.next().ok_or("missing workspace")??.into()),
                "--allow-create" => create = true,
                "--model" => model = Some(args.next().ok_or("missing model")??),
                "--base-url" => base = Some(args.next().ok_or("missing base URL")??),
                "--" if single && prompt.is_none() => {
                    prompt = Some(args.next().ok_or("missing prompt")??)
                },
                s if single && prompt.is_none() && !s.starts_with('-') => prompt = Some(arg),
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
        if create && workspace.is_none() {
            return Err("--allow-create requires --workspace DIR".into());
        }
        Ok(Self {
            session,
            json,
            prompt,
            config: Config {
                base,
                model,
                workspace,
                create,
            },
        })
    }
}

pub(super) fn chat_config() -> Result<Config> {
    Ok(Options::parse()?.config)
}

fn emit(event: impl Serialize) -> io::Result<()> {
    let mut out = io::stdout().lock();
    serde_json::to_writer(&mut out, &event)?;
    writeln!(out)?;
    out.flush()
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

fn plain_answer(mut text: String, terminal: bool) -> String {
    if terminal {
        // Provider output must not issue terminal commands. Pipes carry the original text.
        text.retain(|ch| matches!(ch, '\n' | '\t') || !ch.is_control());
    }
    text
}

pub(super) fn run() -> Result<()> {
    let mut options = Options::parse()?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let mut session = Session::open(options.config)?;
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
        let output = Mutex::new(Ok(()));
        let text = runtime.block_on(session.turn(prompt, |event| {
            if options.json {
                let mut guard = output.lock().unwrap();
                if guard.is_ok() {
                    *guard = emit(event);
                }
            }
        }))?;
        output.into_inner().unwrap()?;
        if options.json {
            emit(json!({"type":"done","text":text}))?;
        } else {
            let mut out = io::stdout().lock();
            writeln!(out, "{}", plain_answer(text, out.is_terminal()))?;
        }
        if !options.session {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::plain_answer;

    #[test]
    fn terminal_answers_keep_formatting_but_drop_control_codes() {
        let reply = "界\n\t\x1b[m\r\x07\u{9b}0m";
        assert_eq!(plain_answer(reply.into(), true), "界\n\t[m0m");
        assert_eq!(plain_answer(reply.into(), false), reply);
    }
}
