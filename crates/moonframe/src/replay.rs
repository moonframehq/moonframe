//! A window's day, recorded and drawn again: a prototype (`replay` feature,
//! see plans/simple-replay.md).
//!
//! `MOONFRAME_RECORD=/abs/folder` records what the window is drawn from
//! ([`record`]) while the app runs. `moonframe replay film FOLDER --out X.mp4`
//! draws it again offscreen, with no providers and nothing that can act.

// keep-sorted start
mod drive;
mod film;
mod player;
mod pointer;
mod record;
mod texts;
// keep-sorted end

pub(crate) use record::{field, listener, reloaded, start};

use {
    moonframe_core::Data,
    moonframe_packages::paths::Folders,
    serde_json::Value,
    std::{path::PathBuf, process::ExitCode},
};

/// What of the user's folder their window is drawn from, kept as it changes.
const SOURCES: &[&str] = &["components", "main.luau", "mods", "style.luau"];

/// The log's file in its folder.
const LOG: &str = "log.jsonl.zst";

/// The words after `moonframe replay`; a folder may be called that too.
pub(crate) const COMMANDS: &[&str] = &["check", "film", "stats"];

/// What `film` and `check` were asked.
struct Asked {
    folder: PathBuf,
    out: Option<PathBuf>,
    /// How many times faster than it was.
    speed: f64,
    /// Pictures a second.
    rate: usize,
    /// The longest pause kept, in milliseconds of the day.
    quiet: u64,
}

const USAGE: &str =
    "usage: moonframe replay film FOLDER --out FILE.mp4 [--speed 10] [--rate 30] [--quiet SECONDS]
       moonframe replay check FOLDER --out FOLDER
       moonframe replay stats FOLDER";

impl Asked {
    fn read(words: &[String]) -> Result<Self, String> {
        let mut words = words.iter();
        let folder = words.next().ok_or(USAGE)?;
        let mut asked = Self {
            folder: PathBuf::from(folder),
            out: None,
            speed: 1.,
            rate: 30,
            quiet: u64::MAX,
        };
        while let Some(word) = words.next() {
            let value = words.next().ok_or(USAGE)?;
            let number = || {
                let number = value.parse::<f64>().ok();
                number
                    .filter(|number| number.is_finite() && *number > 0.)
                    .ok_or(format!("{word}: not a number above 0: {value}"))
            };
            match word.as_str() {
                "--out" => asked.out = Some(PathBuf::from(value)),
                "--speed" => asked.speed = number()?,
                "--rate" => asked.rate = number()?.clamp(1., 60.) as usize,
                "--quiet" => asked.quiet = (number()? * 1000.) as u64,
                _ => return Err(USAGE.to_owned()),
            }
        }
        Ok(asked)
    }
}

/// `moonframe replay ...`.
pub(crate) fn run(folders: &Folders, words: &[String]) -> ExitCode {
    let asked = words.split_first().ok_or(USAGE.to_owned());
    let done = asked.and_then(|(command, rest)| {
        let asked = Asked::read(rest)?;
        match command.as_str() {
            "film" => film::film(folders, &asked),
            "check" => film::check(folders, &asked),
            _ => film::stats(&asked),
        }
    });
    match done {
        Ok(said) => {
            println!("{said}");
            ExitCode::SUCCESS
        },
        Err(problem) => {
            eprintln!("moonframe replay: {problem}");
            ExitCode::FAILURE
        },
    }
}

/// `value` as the window had it. Recorded values were within bounds already.
fn data(value: &Value) -> Data {
    match value {
        Value::Null => Data::Nil,
        Value::Bool(value) => Data::Bool(*value),
        Value::Number(number) => match number.as_i64() {
            Some(whole) => Data::Integer(whole),
            None => Data::Number(number.as_f64().unwrap_or_default()),
        },
        Value::String(text) => Data::String(text.clone()),
        Value::Array(items) => Data::List(items.iter().map(data).collect()),
        Value::Object(fields) => Data::map(fields.iter().map(|(key, value)| (key, data(value)))),
    }
}
