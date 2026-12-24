//! The window of a chat, made to show its list when the user asks for one
//! and its agent has not written any.

use {
    moonframe_providers::Editable,
    std::{fs, io::ErrorKind, path::Path},
};

/// As its agent would write it, which may change it later.
const SOURCE: &str = r#"local listing = use "listing"

return mod {
	tab = { title = "Mail", icon = "mail", props = { chat = "right", width = 380 } },
	agents = true,
	view = function()
		return listing { id = "mail", source = "provider:msgvault" }
	end,
}
"#;

/// Whether `name` is the window of a chat: `window-` and its number.
pub(crate) fn is(name: &str) -> bool {
    name.strip_prefix("window-").is_some_and(|number| {
        (1..=9).contains(&number.len()) && number.bytes().all(|byte| byte.is_ascii_digit())
    })
}

/// Whether the mod `name` is the one its chat wrote, in the user's folder: a
/// package they installed may bring a mod with that name.
pub(crate) fn is_own(app: Option<&Editable>, name: &str) -> bool {
    is(name)
        && user(app).is_some_and(|user| user.join("mods").join(name).join("main.luau").is_file())
}

fn user(app: Option<&Editable>) -> Option<&Path> {
    app?.layers
        .iter()
        .rev()
        .find(|(role, _)| role == "user")
        .map(|(_, folder)| folder.as_path())
}

/// Writes the window `name`, unless there is one that shows the list.
pub(crate) fn make(app: Option<&Editable>, name: &str) -> Result<(), String> {
    let user = user(app).ok_or("this app runs without a user's folder")?;
    // Its chat made the folder: without one, there is no such chat.
    let folder = user.join("mods").join(name);
    if !is(name) || !folder.is_dir() {
        return Err("this chat has no place for a window".to_owned());
    }
    let mut file = fs::OpenOptions::new();
    match file
        .write(true)
        .create_new(true)
        .open(folder.join("main.luau"))
    {
        Ok(mut file) => std::io::Write::write_all(&mut file, SOURCE.as_bytes())
            .map_err(|error| format!("{}: {error}", folder.display())),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            let shows = fs::read_to_string(folder.join("main.luau"))
                .is_ok_and(|source| source.contains("provider:msgvault"));
            if shows {
                return Ok(());
            }
            Err("The window shows something else. Ask the agent to add the mail to it.".to_owned())
        },
        Err(error) => Err(format!("{}: {error}", folder.display())),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_window_is_made_once_and_only_for_a_chat() {
        let dir = tempfile::tempdir().unwrap();
        let app = Editable {
            layers: vec![("user".to_owned(), dir.path().to_owned())],
            ..Editable::default()
        };
        assert!(make(Some(&app), "window-1").is_err());
        fs::create_dir_all(dir.path().join("mods/window-1")).unwrap();
        // One of that name is not its chat's until the user's folder has it.
        assert!(!is_own(Some(&app), "window-1") && !is_own(None, "window-1"));
        make(Some(&app), "window-1").unwrap();
        assert!(is_own(Some(&app), "window-1"));
        let file = dir.path().join("mods/window-1/main.luau");
        assert_eq!(fs::read_to_string(&file).unwrap(), SOURCE);
        make(Some(&app), "window-1").unwrap();
        fs::write(&file, "theirs").unwrap();
        assert!(make(Some(&app), "window-1").is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "theirs");
        assert!(make(None, "window-1").is_err());
    }

    #[test]
    fn a_window_has_a_number() {
        assert!(is("window-12"));
        for name in [
            "window-",
            "window-1a",
            "window-../a",
            "window-1234567890",
            "shell",
        ] {
            assert!(!is(name), "{name}");
        }
    }
}
