use {
    super::{
        headless, library,
        spec::{self, Spec},
    },
    anyhow::{Context, Result, bail, ensure},
    serde_json::{Value, json},
    std::{
        collections::BTreeMap,
        fs::File,
        io::Read,
        process::ExitCode,
        time::{Duration, Instant},
    },
};

const HELP: &str = "\
workflow list
workflow show ID
workflow validate FILE
workflow run ID|--file FILE [--param NAME=VALUE]... [--agent ID] [--model ID]
             [--timeout SECONDS] [--retries 0..3] [--dry-run]

Runs one reviewed Simple workflow in a new local Sheprd session in the current
directory. The agent can use its own tools. Permission requests stop the run.
Only failed response checks are retried. Dry run prints the expanded prompt.
Use - for JSON on stdin. Output is one JSON value, including on failure.";

pub fn run(args: impl Iterator<Item = String>) -> ExitCode {
    let mut attempts = 0;
    let result = execute(args, &mut attempts);
    match result {
        Ok(value) => {
            println!("{value}");
            ExitCode::SUCCESS
        },
        Err(error) => {
            println!(
                "{}",
                json!({"ok":false,"attempts":attempts,"error":format!("{error:#}")})
            );
            ExitCode::FAILURE
        },
    }
}

fn file(path: &str) -> Result<Spec> {
    let mut raw = String::new();
    let reader: Box<dyn Read> = if path == "-" {
        Box::new(std::io::stdin())
    } else {
        let file = File::open(path)?;
        ensure!(file.metadata()?.is_file(), "Expected a workflow JSON file");
        Box::new(file)
    };
    reader
        .take(spec::LIMIT as u64 + 1)
        .read_to_string(&mut raw)?;
    Spec::parse(&raw)
}

fn execute(mut args: impl Iterator<Item = String>, attempts: &mut u8) -> Result<Value> {
    let command = args.next().unwrap_or_default();
    let library = || -> Result<_> {
        let dir = crate::whereabouts::store_of(&Value::Null, Some("simple"))
            .context("No Simple state folder")?;
        library::read(&dir.with_extension("workflows"))
    };
    match command.as_str() {
        "" | "help" | "-h" | "--help" => return Ok(json!({"help":HELP})),
        "list" if args.next().is_none() => return Ok(library::list(&library()?)),
        "show" => {
            let id = args.next().context("Expected workflow ID")?;
            ensure!(args.next().is_none(), "Unexpected arguments");
            return Ok(json!(library::get(&library()?, &id)?.spec));
        },
        "validate" => {
            let spec = file(&args.next().context("Expected JSON file")?)?;
            ensure!(args.next().is_none(), "Unexpected arguments");
            return Ok(json!({"ok":true,"parameters":spec.parameters()?}));
        },
        "run" => {},
        _ => bail!("{HELP}"),
    }
    let source = args.next().context("Expected workflow ID or --file FILE")?;
    let mut spec = if source == "--file" {
        file(&args.next().context("Expected JSON file")?)?
    } else {
        let items = library()?;
        let item = library::get(&items, &source)?;
        ensure!(
            item.seed.is_none(),
            "Run workflows linked to saved UIs in Simple"
        );
        item.spec.clone()
    };
    let mut values = BTreeMap::new();
    let mut dry = false;
    let mut seconds: u64 = 180;
    while let Some(flag) = args.next() {
        if flag == "--dry-run" {
            dry = true;
            continue;
        }
        let value = args.next().context("Expected option value")?;
        match flag.as_str() {
            "--agent" => spec.agent = value,
            "--model" => spec.model = value,
            "--timeout" => seconds = value.parse()?,
            "--retries" => spec.retries = value.parse()?,
            "--param" => {
                let (key, text) = value.split_once('=').context("Expected NAME=VALUE")?;
                ensure!(
                    values.insert(key.to_owned(), text.to_owned()).is_none(),
                    "Duplicate parameter {key}"
                );
            },
            _ => bail!("Unknown option {flag}"),
        }
    }
    ensure!(
        (1..=900).contains(&seconds),
        "Timeout must be 1 to 900 seconds"
    );
    let prompt = spec.prompt(&values)?;
    if dry {
        return Ok(
            json!({"ok":true,"prompt":prompt,"agent":spec.agent,"model":spec.model,
            "connections":spec.connections,"retries":spec.retries}),
        );
    }
    ensure!(
        spec.connections.is_empty(),
        "Required connections need Simple. No account or MCP access granted."
    );
    ensure!(
        spec.agent == crate::program::goose::ID
            || spec.agent.parse::<herdr_chat_protocol::Agent>().is_ok(),
        "Choose a local agent with --agent"
    );
    moonframe_providers::set_profile("simple");
    let deadline = Instant::now() + Duration::from_secs(seconds);
    let cwd = std::env::current_dir()?;
    let mut session = headless::Session::open(&spec, &cwd, deadline)?;
    checked(&spec, &prompt, attempts, |text| session.ask(text))
}

pub(super) fn checked(
    spec: &Spec,
    prompt: &str,
    attempts: &mut u8,
    mut ask: impl FnMut(&str) -> Result<String>,
) -> Result<Value> {
    let mut text = prompt.to_owned();
    loop {
        *attempts += 1;
        // An interrupted turn can have had effects. Never replay it.
        let answer = ask(&text)?;
        match spec.check(&answer) {
            Ok(output) => {
                return Ok(
                    json!({"ok":true,"attempts":*attempts,"agent":spec.agent,"output":output}),
                );
            },
            Err(err) if *attempts <= spec.retries => {
                text = format!(
                    "The response failed validation ({err}). Reformat your last answer only. Do not use tools or repeat the task."
                );
            },
            Err(err) => return Err(err),
        }
    }
}
