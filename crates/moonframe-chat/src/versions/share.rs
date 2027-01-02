//! Send the bookmarked snapshot, even if its original chat is gone.

use {
    super::one,
    crate::{
        Shared,
        copy::{Extras, Source},
        export, lock, now_ms,
    },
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
    parts
        .iter()
        .any(|(key, part)| part["board"].is_string() && !portable(key, part))
}

// Only diagram-board owns this field. Leave other components' state alone.
fn portable(key: &str, part: &Value) -> bool {
    if !key
        .rsplit('/')
        .next()
        .is_some_and(|name| name.starts_with("diagram-board#"))
    {
        return true;
    }
    part["board"].is_string()
        && part["sent"]["board"] == part["board"]
        && part["sent"]["items"].is_string()
}

fn remove_stale_boards(state: Option<&mut Value>) {
    let Some(parts) = state.and_then(Value::as_object_mut) else {
        return;
    };
    for (key, part) in parts {
        if !portable(key, part)
            && let Some(fields) = part.as_object_mut()
        {
            fields.remove("sent");
        }
    }
}

/// The exact JSON the sender reviewed, never a fresh lookup by ID.
pub(super) fn attachment(from: &str, message: &Value) -> Result<Extras, String> {
    let mut extra = Extras::default();
    if let Some(text) = message.get("purpose") {
        let purpose = text.as_str().unwrap_or_default().trim();
        if purpose.chars().count() > 512 || purpose.chars().any(char::is_control) {
            return Err("Keep the purpose to one line of up to 512 characters.".into());
        }
        if !purpose.is_empty() {
            extra.purpose = Some(purpose.to_owned());
        }
    }
    let Some(text) = message.get("attachment") else {
        return Ok(extra);
    };
    #[cfg(unix)]
    if crate::workflow::portable::sharing(from) {
        let text = text.as_str().ok_or("Choose a workflow again.")?;
        crate::workflow::portable::validate(text)?;
        extra.workflow = Some(text.to_owned());
        return Ok(extra);
    }
    #[cfg(not(unix))]
    let _ = (from, text);
    Err("Attach a workflow from the Share dialog.".into())
}

pub(super) fn write(
    shared: &Shared,
    id: &str,
    updated: Option<u64>,
    picked: Option<(PathBuf, bool)>,
    extra: Extras,
) -> Result<Value, String> {
    // Serialize with updates and deletion, without holding the chat lock.
    let work = lock(shared).versions.work.clone();
    let _work = work.lock().unwrap_or_else(PoisonError::into_inner);
    let (mut saved, places) = one(shared, id)?;
    // Deleted bookmarks can have their number reused while the picker is open.
    if Some(saved.updated) != updated {
        return Err("This UI changed. Reopen Saved UIs and try again.".to_owned());
    }
    let folder = saved.folder(&places.mods);
    if !folder.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
        return Err("The saved UI’s folder is missing or linked.".to_owned());
    }
    if saved.incomplete(&places.mods) {
        return Err(
            "The last update was interrupted. Update this UI again before sharing.".to_owned(),
        );
    }
    remove_stale_boards(saved.state.as_mut());
    let home = std::env::home_dir();
    let (to, replace) = picked.unwrap_or_else(|| {
        let title = export::plain_title(&export::clean::text(&saved.name, home.as_deref()));
        // Simultaneous macOS shares with different attachments must never
        // hand off the other dialog's file.
        let folder = if extra.workflow.is_some() || extra.purpose.is_some() {
            format!(
                "{id}-{}-{}",
                saved.updated,
                herdr_chat_protocol::CommandId::random().0
            )
        } else {
            format!("{id}-{}", saved.updated)
        };
        let path = moonframe_packages::paths::shared()
            .join("uis")
            .join(folder)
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
    let mut left_out = source.write_ui(&to, replace, extra)?;
    if saved.missing_board {
        left_out.insert(0, "shared diagram contents".to_owned());
    }
    left_out.truncate(20);
    Ok(json!({ "path": to, "left_out": left_out }))
}
