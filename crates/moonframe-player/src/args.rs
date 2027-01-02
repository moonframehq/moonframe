//! The few words the player takes. What the system adds is none of them.

use std::{ffi::OsString, path::PathBuf};

pub const USAGE: &str = "\
Usage: the app, without words, opens its window.
  --store DIR          keep its records in DIR instead, as a preview does
  --background         open behind the other windows
  --check --store DIR  say whether it would open, as one line of JSON, without a window";

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Args {
    pub store: Option<PathBuf>,
    pub background: bool,
    /// Where to check, rather than open.
    pub check: Option<PathBuf>,
}

pub fn parse(words: impl IntoIterator<Item = OsString>) -> Result<Args, String> {
    let mut args = Args::default();
    let mut check = false;
    let mut words = words.into_iter();
    while let Some(word) = words.next() {
        match word.to_str() {
            Some("--store") => {
                let folder = words.next().filter(|folder| !folder.is_empty());
                let folder = folder.ok_or("`--store` takes a folder")?;
                args.store = Some(folder.into());
            },
            Some("--background") => args.background = true,
            Some("--check") => check = true,
            // The Finder's, on older systems.
            Some(word) if word.starts_with("-psn_") => {},
            _ => return Err(format!("`{}` is not one of its words", word.display())),
        }
    }
    if check {
        // Never the person's own records.
        args.check = Some(args.store.take().ok_or("`--check` takes `--store DIR`")?);
    }
    Ok(args)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(words: &[&str]) -> Result<Args, String> {
        parse(words.iter().map(OsString::from))
    }

    #[test]
    fn a_plain_launch_and_a_preview_open_the_window() {
        assert_eq!(read(&[]), Ok(Args::default()));
        assert_eq!(read(&["-psn_0_12345"]), Ok(Args::default()));
        assert_eq!(
            read(&["--store", "/tmp/a", "--background"]),
            Ok(Args {
                store: Some("/tmp/a".into()),
                background: true,
                check: None,
            })
        );
    }

    #[test]
    fn a_check_never_runs_on_the_persons_records() {
        assert!(read(&["--check"]).is_err());
        assert_eq!(
            read(&["--check", "--store", "/tmp/a"]).map(|args| (args.check, args.store)),
            Ok((Some("/tmp/a".into()), None))
        );
    }

    #[test]
    fn other_words_are_refused() {
        for words in [&["--no-user"][..], &["--store"], &["--store", ""], &["app"]] {
            assert!(read(words).is_err(), "{words:?}");
        }
    }
}
