//! A launch agent of the user's, which macOS lists in System Settings >
//! General > Login Items.

use {
    crate::login::{remove_file, write_file},
    std::{
        fs, io,
        path::{Path, PathBuf},
    },
};

const LABEL: &str = "dev.moonframe.mooncast";

fn file() -> Option<PathBuf> {
    let agents = std::env::home_dir()?.join("Library/LaunchAgents");
    Some(agents.join(format!("{LABEL}.plist")))
}

pub(crate) fn read() -> Option<String> {
    fs::read_to_string(file()?).ok()
}

pub(crate) fn write(text: &str) -> io::Result<()> {
    write_file(&file().ok_or(io::ErrorKind::NotFound)?, text)
}

pub(crate) fn remove() -> io::Result<()> {
    remove_file(&file().ok_or(io::ErrorKind::NotFound)?)
}

/// The launch agent. `Interactive`, or macOS slows it as background work.
pub(crate) fn entry(program: &Path, keys: Option<&str>) -> Option<String> {
    let keys = keys.map_or_else(String::new, |keys| {
        format!(
            "\t<key>EnvironmentVariables</key>\n\t<dict>\n\t\t<key>MOONCAST_KEYS</key>\n\t\t<string>{}</string>\n\t</dict>\n",
            escaped(keys)
        )
    });
    Some(format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>{LABEL}</string>
	<key>ProgramArguments</key>
	<array>
		<string>{}</string>
	</array>
{keys}	<key>RunAtLoad</key>
	<true/>
	<key>LimitLoadToSessionType</key>
	<string>Aqua</string>
	<key>ProcessType</key>
	<string>Interactive</string>
</dict>
</plist>
"#,
        escaped(program.to_str()?)
    ))
}

/// The executable the launch agent `text` starts.
pub(crate) fn named(text: &str) -> Option<PathBuf> {
    let (_, rest) = text.split_once("<key>ProgramArguments</key>")?;
    let (_, rest) = rest.split_once("<string>")?;
    let (program, _) = rest.split_once("</string>")?;
    let program = program.replace("&lt;", "<").replace("&gt;", ">");
    Some(PathBuf::from(program.replace("&amp;", "&")))
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_path_and_keys_are_escaped() {
        let path = Path::new("/A & B/<mooncast>");
        let text = entry(path, Some("ctrl-alt-space")).unwrap();
        assert!(text.contains("<string>/A &amp; B/&lt;mooncast&gt;</string>"));
        assert!(text.contains("<string>ctrl-alt-space</string>"));
        assert_eq!(named(&text).unwrap(), path);
        assert!(!entry(path, None).unwrap().contains("MOONCAST_KEYS"));
    }
}
