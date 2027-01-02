//! Parse the direct CLI modes and drive one-shot or JSON Lines sessions.
use {
    crate::backend::{Config, OPENAI, Result, Session},
    serde::{Deserialize, Serialize},
    serde_json::json,
    std::{
        env,
        io::{self, BufRead, IsTerminal, Read, Write},
    },
};

pub(super) const HELP: &str = "Options: --model ID (OPENAI_MODEL), --base-url URL (OPENAI_BASE_URL)
--workspace DIR allows reading files. --allow-create also allows new files.
Default endpoint uses OPENAI_API_KEY. Custom endpoints use LM_API_KEY.
-p appends piped input. --headless reads one JSON {\"prompt\":\"…\"} per line.";

const LIMIT: u64 = 4 << 20;

enum Mode {
    // keep-sorted start
    Chat,
    Print { json: bool, prompt: Option<String> },
    Session,
    // keep-sorted end
}

struct Options {
    mode: Mode,
    config: Config,
}

impl Options {
    fn parse() -> Result<Self> {
        let mut args = env::args_os()
            .skip(1)
            .map(|arg| arg.into_string().map_err(|_| "expected UTF-8 arguments"));
        let mut mode = match args.next().transpose()?.as_deref() {
            Some("--chat") => Mode::Chat,
            Some("--headless") => Mode::Session,
            Some("-p") => Mode::Print {
                json: false,
                prompt: None,
            },
            _ => return Err(HELP.into()),
        };
        let mut workspace = None;
        let mut create = false;
        let mut model = None;
        let mut base = None;
        while let Some(arg) = args.next() {
            let arg = arg?;
            match (arg.as_str(), &mut mode) {
                ("--json", Mode::Print { json, .. }) => *json = true,
                ("--workspace", _) => {
                    workspace = Some(args.next().ok_or("missing workspace")??.into())
                },
                ("--allow-create", _) => create = true,
                ("--model", _) => model = Some(args.next().ok_or("missing model")??),
                ("--base-url", _) => base = Some(args.next().ok_or("missing base URL")??),
                ("--", Mode::Print { prompt, .. }) if prompt.is_none() => {
                    *prompt = Some(args.next().ok_or("missing prompt")??)
                },
                (s, Mode::Print { prompt, .. }) if prompt.is_none() && !s.starts_with('-') => {
                    *prompt = Some(arg)
                },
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
            mode,
            config: Config {
                base,
                model,
                workspace,
                create,
            },
        })
    }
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

fn one_shot(initial: Option<String>) -> Result<String> {
    let mut input = io::stdin().lock();
    if input.is_terminal() {
        return Ok(initial.unwrap_or_default());
    }
    let mut data = String::new();
    input.by_ref().take(LIMIT + 1).read_to_string(&mut data)?;
    if data.len() as u64 > LIMIT {
        return Err("input exceeds 4 MiB".into());
    }
    let Some(mut prompt) = initial else {
        return Ok(data);
    };
    if !data.is_empty() {
        prompt.push_str("\n\n");
        prompt.push_str(&data);
    }
    Ok(prompt)
}

fn plain_answer(mut text: String, terminal: bool) -> String {
    if terminal {
        // Provider output must not issue terminal commands. Pipes carry the original text.
        text.retain(|ch| matches!(ch, '\n' | '\t') || !ch.is_control());
    }
    text
}

pub(super) fn run() -> Result<Option<Config>> {
    let Options { mode, config } = Options::parse()?;
    if matches!(mode, Mode::Chat) {
        return Ok(Some(config));
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let mut session = Session::open(config)?;
    let mut turn = |prompt: String, json: bool| -> Result<()> {
        if prompt.trim().is_empty() {
            return Err("empty prompt".into());
        }
        let text = runtime.block_on(session.turn(
            prompt,
            tokio_util::sync::CancellationToken::new(),
            |event| {
                std::future::ready(if json {
                    emit(event)
                } else {
                    Ok(())
                })
            },
        ))?;
        if json {
            emit(json!({"type":"done","text":text}))?;
        } else {
            let mut out = io::stdout().lock();
            writeln!(out, "{}", plain_answer(text, out.is_terminal()))?;
        }
        Ok(())
    };
    if let Mode::Print { prompt, json } = mode {
        turn(one_shot(prompt)?, json)?;
        return Ok(None);
    }
    emit(json!({"type":"ready"}))?;
    let mut input = io::stdin().lock();
    let mut line = String::new();
    while input.by_ref().take(LIMIT + 1).read_line(&mut line)? != 0 {
        if line.len() as u64 > LIMIT {
            return Err("input exceeds 4 MiB".into());
        }
        turn(serde_json::from_str::<Request>(&line)?.prompt, true)?;
        line.clear();
    }
    Ok(None)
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
