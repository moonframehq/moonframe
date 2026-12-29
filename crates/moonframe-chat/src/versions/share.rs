//! Send the bookmarked snapshot, even if its original chat is gone.

use {
    super::one,
    crate::{Shared, copy::Source, export, lock, now_ms},
    herdr_chat_protocol::Transcript,
    serde_json::{Value, json},
    std::{path::PathBuf, sync::PoisonError},
};

/// A diagram-board can name a live board without containing it. Reading the
/// board now could include edits made after the bookmark. Only a matching
/// inline snapshot is portable (see board-data.luau and moonframe-boards).
pub(super) fn missing_board(state: Option<&Value>) -> bool {
    let Some(parts) = state.and_then(Value::as_object) else {
        return false;
    };
    parts.iter().any(|(key, part)| {
        if !key
            .rsplit('/')
            .next()
            .is_some_and(|name| name.starts_with("diagram-board#"))
        {
            return false;
        }
        let Some(board) = part["board"].as_str() else {
            return false;
        };
        part["sent"]["board"] != board || !part["sent"]["items"].is_string()
    })
}

pub(super) fn write(
    shared: &Shared,
    id: &str,
    updated: Option<u64>,
    picked: Option<(PathBuf, bool)>,
) -> Result<Value, String> {
    // Serialize with updates and deletion, without holding the chat lock.
    let work = lock(shared).versions.work.clone();
    let _work = work.lock().unwrap_or_else(PoisonError::into_inner);
    let (saved, places) = one(shared, id)?;
    // Deleted bookmarks can have their number reused while the picker is open.
    if Some(saved.updated) != updated {
        return Err("This UI changed. Reopen Saved UIs and try again.".to_owned());
    }
    let folder = saved.folder(&places.mods);
    if !folder.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
        return Err("The saved UI’s folder is missing or linked.".to_owned());
    }
    let home = std::env::home_dir();
    let (to, replace) = picked.unwrap_or_else(|| {
        let title = export::plain_title(&export::clean::text(&saved.name, home.as_deref()));
        let path = moonframe_packages::paths::shared()
            .join("uis")
            .join(format!("{id}-{}", saved.updated))
            .join(format!("{title}.simple"));
        (path, true)
    });
    let source = Source {
        title: &saved.name,
        from: None,
        created: now_ms(),
        transcript: &Transcript::new(""),
        window: Some(&folder),
        state: saved.state.as_ref(),
        home: home.as_deref(),
    };
    let mut left_out = source.write_ui(&to, replace)?;
    if saved.missing_board {
        left_out.insert(0, "shared diagram contents".to_owned());
    }
    left_out.truncate(20);
    Ok(json!({ "path": to, "left_out": left_out }))
}
