//! An autostart entry of the user's, which every desktop starts at login and
//! lists in its own settings.

use {
    super::entry::Entry,
    crate::login::{remove_file, write_file},
    std::{
        fs, io,
        path::{Path, PathBuf},
    },
};

fn file() -> Option<PathBuf> {
    let settings = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|folder| !folder.is_empty())
        .map(PathBuf::from)
        .or_else(|| Some(std::env::home_dir()?.join(".config")))?;
    Some(settings.join("autostart/dev.moonframe.mooncast.desktop"))
}

pub(crate) fn read() -> Option<String> {
    fs::read_to_string(file()?).ok().filter(|text| starts(text))
}

/// Whether desktops start the entry `text`: their settings turn one off by
/// writing so in it.
fn starts(text: &str) -> bool {
    !text.lines().any(|line| {
        line.split_once('=').is_some_and(|(key, value)| {
            matches!(
                (key.trim(), value.trim()),
                ("Hidden", "true") | ("X-GNOME-Autostart-enabled", "false")
            )
        })
    })
}

pub(crate) fn write(text: &str) -> io::Result<()> {
    write_file(&file().ok_or(io::ErrorKind::NotFound)?, text)
}

pub(crate) fn remove() -> io::Result<()> {
    remove_file(&file().ok_or(io::ErrorKind::NotFound)?)
}

pub(crate) fn entry(program: &Path, keys: Option<&str>) -> Option<String> {
    let program = quoted(program.to_str()?);
    let command = keys.map_or_else(
        || program.clone(),
        |keys| format!("env {} {program}", quoted(&format!("MOONCAST_KEYS={keys}"))),
    );
    Some(format!(
        "[Desktop Entry]\nType=Application\nName=Mooncast\nExec={command}\n\
         X-GNOME-Autostart-enabled=true\n"
    ))
}

/// The executable the entry `text` starts.
pub(crate) fn named(text: &str) -> Option<PathBuf> {
    let words = Entry::parse(text).command(Path::new(""))?;
    words.last().map(PathBuf::from)
}

/// `text` as one word of `Exec`: quoted, then escaped as any value is.
fn quoted(text: &str) -> String {
    let mut word = String::from("\"");
    for letter in text.chars() {
        if matches!(letter, '"' | '`' | '$' | '\\') {
            word.push('\\');
        }
        if letter == '%' {
            word.push('%');
        }
        word.push(letter);
    }
    word.push('"');
    word.replace('\\', "\\\\")
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn one_turned_off_in_the_settings_is_off() {
        let text = entry(Path::new("/usr/bin/mooncast"), None).unwrap();
        assert!(starts(&text));
        assert!(!starts(&format!("{text}Hidden=true\n")));
        assert!(!starts(&text.replace("enabled=true", "enabled=false")));
    }

    #[test]
    fn a_path_is_read_back_as_it_was() {
        for path in ["/usr/bin/mooncast", r#"/a b/$HOME/"q"\x/mooncast"#] {
            for keys in [None, Some("ctrl-alt-space")] {
                let text = entry(Path::new(path), keys).unwrap();
                assert_eq!(named(&text).unwrap(), Path::new(path), "{text}");
                assert_eq!(text.contains("MOONCAST_KEYS"), keys.is_some());
            }
        }
    }
}
