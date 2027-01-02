//! A window's day, recorded and drawn again: a prototype (`replay` feature,
//! see plans/simple-replay.md).
//!
//! The shell starts and stops recording what the window is drawn from with
//! `app:record` ([`record`]); `MOONFRAME_RECORD=/abs/folder` records all of a
//! run. `moonframe replay film FOLDER --out X.mp4` draws it again offscreen,
//! with no providers and nothing that can act.

// keep-sorted start
mod drive;
mod film;
mod player;
mod pointer;
mod record;
mod texts;
// keep-sorted end

#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(crate) mod tests;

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

/// What a line that says how much of a film is made begins with.
const PROGRESS: &str = "progress ";

/// A word after `moonframe replay`.
#[derive(Clone, Copy)]
enum Command {
    // keep-sorted start
    /// Draws the pictures kept in a recording again, and compares.
    Check,
    /// Saves it as a film.
    Film,
    /// Says what a recording holds.
    Stats,
    // keep-sorted end
}

impl Command {
    fn parse(word: &str) -> Option<Self> {
        Some(match word {
            "check" => Self::Check,
            "film" => Self::Film,
            "stats" => Self::Stats,
            _ => return None,
        })
    }
}

/// Whether `word` after `moonframe replay` is one of its commands; a folder may
/// be called `replay` too.
pub(crate) fn is_command(word: &str) -> bool {
    Command::parse(word).is_some()
}

/// What `film` and `check` were asked.
struct Asked {
    folder: PathBuf,
    /// The settings of the app's `chat` provider, which say where chats are.
    chat: Value,
    out: Option<PathBuf>,
    /// How many times faster than it was.
    speed: f64,
    /// Pictures a second.
    rate: usize,
    /// The longest pause kept, in milliseconds of the day.
    quiet: u64,
    /// Says how much of the film is made, for another process.
    progress: bool,
    /// `out` is there, empty: whoever asks took the name.
    taken: bool,
    /// Deletes the recording then, whatever came of it: this app may have quit
    /// by now, and a clip's holds what was said.
    once: bool,
}

const USAGE: &str =
    "usage: moonframe replay film FOLDER --out FILE.mp4 [--speed 10] [--rate 30] [--quiet SECONDS] [--progress] [--taken] [--once]
       moonframe replay check FOLDER --out FOLDER
       moonframe replay stats FOLDER";

impl Asked {
    fn read(words: &[String]) -> Result<Self, String> {
        let mut words = words.iter();
        let folder = words.next().ok_or(USAGE)?;
        let mut asked = Self {
            folder: PathBuf::from(folder),
            chat: Value::Null,
            out: None,
            speed: 1.,
            rate: 30,
            quiet: u64::MAX,
            progress: false,
            taken: false,
            once: false,
        };
        while let Some(word) = words.next() {
            match word.as_str() {
                "--progress" => {
                    asked.progress = true;
                    continue;
                },
                "--taken" => {
                    asked.taken = true;
                    continue;
                },
                "--once" => {
                    asked.once = true;
                    continue;
                },
                _ => {},
            }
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

/// `moonframe replay ...`, of the app whose `chat` provider has these settings.
pub(crate) fn run(folders: &Folders, chat: Value, words: &[String]) -> ExitCode {
    let done = || {
        let (command, rest) = words.split_first().ok_or(USAGE)?;
        let command = Command::parse(command).ok_or(USAGE)?;
        let asked = Asked {
            chat,
            ..Asked::read(rest)?
        };
        match command {
            Command::Check => film::check(folders, &asked),
            Command::Film => film::film(folders, &asked),
            Command::Stats => film::stats(&asked),
        }
    };
    match done() {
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
