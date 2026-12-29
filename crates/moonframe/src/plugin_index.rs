//! `moonframe mod index`: writes a plugin repository's list,
//! `moonframe-plugins.json`, from the plugins in its folders.

use {
    crate::{packages::repositories, paths::Folders},
    serde_json::Value,
    std::{fs, path::Path, process::ExitCode},
};

const USAGE: &str = "\
Usage: moonframe mod index [DIR] [--check]

Writes moonframe-plugins.json in DIR, the current folder if none, from what
the plugins in its folders say in their moonframe.toml. The name, the apps and
what else you wrote there stay. --check changes nothing, and fails if the file
is not what it would write.";

/// Runs `words`, those after `mod index`.
pub(crate) fn run(folders: &Folders, words: &[String]) -> ExitCode {
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let done = match words.as_slice() {
        ["--check"] => index(folders, ".", true),
        ["--check", dir] | [dir, "--check"] => index(folders, dir, true),
        [] => index(folders, ".", false),
        [dir] if !dir.starts_with('-') => index(folders, dir, false),
        _ => Err(USAGE.to_owned()),
    };
    match done {
        Ok(said) => {
            println!("{said}");
            ExitCode::SUCCESS
        },
        Err(problem) => {
            eprintln!("{problem}");
            ExitCode::FAILURE
        },
    }
}

fn index(folders: &Folders, dir: &str, check: bool) -> Result<String, String> {
    let made = repositories::make_index(Path::new(dir), &|plugin| {
        let icon = crate::plugin_icon::icon(folders, plugin.to_str()?, None)
            .inspect_err(|problem| eprintln!("{}: no icon: {problem}", plugin.display()))
            .ok()?;
        let icon: Value = serde_json::from_str(&icon).ok()?;
        icon.get("miniature").cloned()
    })?;
    let path = Path::new(dir).join(repositories::INDEX);
    let same = fs::read_to_string(&path).is_ok_and(|now| now == made);
    match (same, check) {
        (true, _) => Ok(format!("{} is current", path.display())),
        (false, true) => Err(format!(
            "{} is out of date: `moonframe mod index` writes it",
            path.display()
        )),
        (false, false) => fs::write(&path, made)
            .map(|()| format!("Wrote {}", path.display()))
            .map_err(|error| format!("{}: {error}", path.display())),
    }
}
