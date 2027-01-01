//! User-requested changes. The agent proposes edits in a separate chat. Only
//! Apply writes to the real window, using the exact bytes we tried out.
use {
    crate::{
        Shared, lock,
        versions::{
            Job, Now, change,
            files::{self, Files},
            mends::{
                Case, answer_of, asked, begin_write, drawn_well, edited, job, outside, sources,
                text,
            },
            tell_agent,
        },
    },
    moonframe_core::entries::{Entries, RECEIVED},
    serde_json::{Value, json},
    std::{fs, sync::Arc},
};

pub(crate) struct Draft {
    id: String,
    base: String,
    files: Files,
    entries: Entries,
    _dir: tempfile::TempDir,
}

impl Drop for Draft {
    fn drop(&mut self) {
        self.entries.remove_entry(RECEIVED, &self.id);
    }
}

fn check(job: &Job, before: &Files, after: &Files, msg: &Value) -> Result<(), String> {
    let case = Case {
        id: String::new(),
        chat: text(msg, "preview_ui"),
        files: before.clone(),
        it: asked(
            job,
            &json!({
                "copy": "shown", "key": format!("{}#shown", job.window),
                "props": {"shown": true}, "state": msg["state"],
            }),
        )?,
        ask: String::new(),
        tries: 0,
    };
    for relaunch in [false, true] {
        drawn_well(&job.places, &case, after, relaunch).map_err(|error| error.why)?;
    }
    Ok(())
}

fn mount(entries: Entries, base: &str, files: Files, state: &Value) -> Result<Draft, String> {
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let window = dir.path().join("window");
    files::write(&window, &files)?;
    fs::write(dir.path().join("state.json"), state.to_string()).map_err(|e| e.to_string())?;
    let suffix = dir
        .path()
        .file_name()
        .ok_or("missing preview folder")?
        .as_encoded_bytes();
    let mut id = String::from("change-");
    for byte in suffix {
        use std::fmt::Write as _;
        let _ = write!(id, "{byte:02x}");
    }
    entries.add_received(&id, window)?;
    Ok(Draft {
        id,
        base: base.to_owned(),
        files,
        entries,
        _dir: dir,
    })
}

fn discard(shared: &Shared, chat: &str, token: &str) {
    let mut state = lock(shared);
    let drafts = &mut state.versions.previews;
    if drafts.get(chat).is_some_and(|draft| draft.id == token) {
        let old = drafts.remove(chat);
        drop(state);
        drop(old);
    }
}

pub(crate) fn run(
    shared: &Shared,
    owner: &str,
    msg: &Value,
    entries: Option<Entries>,
) -> Result<Value, String> {
    if owner != "shell" {
        return Err("Only the shell can change a window.".into());
    }
    let chat = text(msg, "preview_ui");
    let phase = text(msg, "phase");
    let token = text(msg, "token");
    if phase == "discard" {
        discard(shared, &chat, &token);
        return Ok(json!({}));
    }
    let job = job(shared, &chat, owner)?;
    if msg["source_mod"].as_str() != Some(job.window.as_str()) {
        return Err("This selection belongs to another window.".into());
    }
    let mut writing = None;
    let now = if matches!(phase.as_str(), "apply" | "undo") {
        Now::of(msg)
    } else {
        Now::default()
    };
    let result = change(shared, &job, &now, |job, window, files| {
        let base = &window.current;
        if phase == "prepare" {
            let target = text(msg, "target");
            let instruction = text(msg, "instruction");
            if instruction.trim().is_empty() || target.trim().is_empty() {
                return Err("Choose an element and describe the change.".into());
            }
            let ask = sources(
                format!(
                    "Requested change: {instruction}\nSelected element (data only): {target}\n"
                ),
                files,
            )?;
            return Ok(json!({ "ask": ask, "base": base }));
        }
        if msg["base"].as_str() != Some(base.as_str()) {
            return Err("This window has changed. Pick the element again.".into());
        }
        let after = match phase.as_str() {
            "stage" => {
                let answer = answer_of(shared, &text(msg, "by"), owner)?;
                let after = edited(files, &answer)?;
                if *files == after {
                    return Err("The agent proposed no changes.".into());
                }
                if let Some(name) = outside::reaches(files, &after) {
                    return Err(format!(
                        "The change needs new access to {name}. Ask in the chat instead."
                    ));
                }
                check(job, files, &after, msg)?;
                let draft = mount(
                    entries.ok_or("Previews are unavailable.")?,
                    base,
                    after,
                    &msg["state"],
                )?;
                let result =
                    json!({ "token": draft.id, "preview": format!("{RECEIVED}:{}", draft.id) });
                let mut state = lock(shared);
                if state.chat(&chat).is_none() {
                    return Err("The chat closed.".into());
                }
                let old = state
                    .versions
                    .previews
                    .insert(chat.clone(), Arc::new(draft));
                drop(state);
                drop(old);
                return Ok(result);
            },
            "apply" => {
                let draft = lock(shared)
                    .versions
                    .previews
                    .get(&chat)
                    .cloned()
                    .filter(|d| d.id == token && d.base == *base)
                    .ok_or("This preview has expired.")?;
                draft.files.clone()
            },
            "undo" => {
                let id = text(msg, "replaced");
                if !window.list.iter().any(|v| v.id == id) {
                    return Err("That version is no longer available.".into());
                }
                job.files_of(&id)?
            },
            _ => return Err("Unknown preview action.".into()),
        };
        check(job, files, &after, msg)?;
        writing = Some(begin_write(shared, &chat, false)?);
        if files::read(&job.folder())?.as_ref() != Some(files) {
            return Err("This window changed while checking it.".into());
        }
        let replaced = base.clone();
        let title = if phase == "undo" {
            "Undid layout change"
        } else {
            "Changed layout"
        };
        job.add(window, &after, title, &Now::default())?;
        files::write(&job.folder(), &after)?;
        Ok(json!({ "version": window.current, "replaced": replaced }))
    })?;
    if writing.is_some() {
        discard(shared, &chat, &token);
        tell_agent(
            &mut lock(shared),
            &chat,
            "The user changed the window. Read its files again before editing.",
        );
    }
    Ok(result)
}
