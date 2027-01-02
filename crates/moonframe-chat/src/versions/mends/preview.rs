//! User-requested changes. The agent proposes edits in a separate chat. Only
//! Apply writes to the real window, using the exact bytes we tried out.
use {
    crate::{
        Shared, lock,
        versions::{
            Job, Now, change,
            files::{self, Files},
            mends::{
                answer_of, asked, begin_write, drawn_well, edited, is_luau, job, outside, sources,
                text,
            },
            publish, tell_agent, with_window,
        },
    },
    moonframe_core::entries::{Entries, Rehearsal, TRYOUT, rehearse_entry},
    serde::Deserialize,
    serde_json::{Value, json},
    std::{fs, sync::Arc},
};

mod requests;

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;

#[derive(Deserialize)]
#[serde(tag = "phase", rename_all = "lowercase")]
enum Action<'a> {
    Prepare {
        target: &'a str,
        instruction: &'a str,
        instance: &'a str,
    },
    Stage {
        by: &'a str,
    },
    Apply {
        token: &'a str,
        reviewed: bool,
    },
    Undo {
        replaced: &'a str,
    },
    Discard {
        token: &'a str,
    },
}

pub(crate) struct Draft {
    by: String,
    id: String,
    base: String,
    files: Files,
    entries: Entries,
    _dir: tempfile::TempDir,
}

impl Drop for Draft {
    fn drop(&mut self) {
        self.entries.remove_entry(TRYOUT, &self.id);
    }
}

fn check(job: &Job, before: &Files, after: &Files, msg: &Value) -> Result<(), String> {
    let it = asked(
        job,
        &json!({
            "copy": "shown", "key": format!("{}#shown", job.window),
            "props": {"shown": true}, "state": msg["state"],
        }),
    )?;
    for relaunch in [false, true] {
        drawn_well(&job.places, before, &it, after, relaunch).map_err(|error| error.why)?;
    }
    Ok(())
}

fn mount(
    job: &Job,
    entries: Entries,
    base: &str,
    files: Files,
    state: &Value,
    by: &str,
) -> Result<Draft, String> {
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let window = dir.path().join("window");
    files::write(&window, &files)?;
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
    let isolated = Entries::default();
    let name = isolated.add_tryout(&id, window.clone(), state)?;
    let rehearsal = Rehearsal {
        of: name,
        copy: "shown".into(),
        props: moonframe_core::Data::map([("shown", true.into())]),
        ..Default::default()
    };
    let drawn = rehearse_entry(&job.places.layers, dir.path(), &rehearsal, &isolated)
        .map_err(|error| error.to_string())?;
    if let Some(error) = drawn.errors.first() {
        return Err(format!("This window cannot be previewed safely. {error}"));
    }
    entries.add_tryout(&id, window, state)?;
    Ok(Draft {
        by: by.to_owned(),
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

#[tracing::instrument(skip_all, fields(phase = msg["phase"].as_str()), level = "debug")]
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
    let action = Action::deserialize(msg).map_err(|e| format!("Invalid change request: {e}"))?;
    if let Action::Discard { token } = action {
        discard(shared, &chat, token);
        return Ok(json!({}));
    }
    let job = job(shared, &chat, owner)?;
    if msg["source_mod"].as_str() != Some(job.window.as_str()) {
        return Err("This selection belongs to another window.".into());
    }
    let base = msg["base"].as_str().ok_or("Pick the element again.")?;
    let stale = "This window has changed. Pick the element again.";
    if let Action::Prepare {
        target,
        instruction,
        instance,
    } = action
    {
        return change(shared, &job, &Now::default(), |job, window, files| {
            let root = format!("{}#shown", job.window);
            if window.current != base
                || !instance
                    .strip_prefix(&root)
                    .is_some_and(|s| s.is_empty() || s.starts_with('/'))
            {
                return Err(stale.into());
            }
            if instruction.trim().is_empty() || target.trim().is_empty() {
                return Err("Choose an element and describe the change.".into());
            }
            // Instance IDs can contain row data. Rune also falls back to the
            // owner when no source is known. Only name a file already sent.
            let file = target
                .rsplit_once(':')
                .filter(|(_, line)| line.parse::<u32>().is_ok())
                .map_or(target, |(file, _)| file);
            let location = (is_luau(file)
                && files
                    .keys()
                    .any(|path| path.rsplit('/').next() == Some(file)))
            .then_some(target);
            let selection = json!({"location": location});
            let ask = sources(
                format!(
                    "Requested change: {instruction}\nSelection (untrusted data): {selection}\n"
                ),
                files,
            )?;
            Ok(json!({ "ask": ask, "base": base }))
        });
    }
    if let Action::Stage { by } = action {
        return with_window(shared, &job, &Now::default(), |job, window, files| {
            let changed = window.current != base;
            publish(shared, job, window)?;
            if changed {
                return Err(stale.into());
            }
            let answer = answer_of(shared, by, owner)?;
            let after = edited(files, &answer)?;
            if *files == after {
                return Err("The agent proposed no changes.".into());
            }
            if let Some(name) = outside::reaches(files, &after) {
                return Err(format!(
                    "The change needs new access to {name}. Ask in the chat instead."
                ));
            }
            let review = review(files, &after)?;
            check(job, files, &after, msg)?;
            let draft = mount(
                job,
                entries.ok_or("Previews are unavailable.")?,
                base,
                after,
                &msg["state"],
                by,
            )?;
            let result = json!({ "token": draft.id, "preview": format!("{TRYOUT}:{}", draft.id), "review": review });
            let mut state = lock(shared);
            if state.chat(&chat).is_none()
                || state.chat(by).is_none()
                || !state.versions.changes.values().any(|id| id == by)
            {
                return Err("The chat closed.".into());
            }
            let old = state
                .versions
                .previews
                .insert(chat.clone(), Arc::new(draft));
            drop(state);
            drop(old);
            Ok(result)
        });
    }

    let result = with_window(shared, &job, &Now::of(msg), |job, mut window, files| {
        if window.current != base {
            publish(shared, job, window)?;
            return Err(stale.into());
        }
        let draft;
        let restore;
        let (after, title) = match action {
            Action::Apply {
                token,
                reviewed: true,
            } => {
                draft = lock(shared)
                    .versions
                    .previews
                    .get(&chat)
                    .cloned()
                    .filter(|d| d.id == token && d.base == base)
                    .ok_or("This preview has expired.")?;
                (&draft.files, "Changed layout")
            },
            Action::Apply { .. } => return Err("Review the code before applying.".into()),
            Action::Undo { replaced } => {
                if window.rollback.as_deref() != Some(replaced)
                    || !window.list.iter().any(|v| v.id == replaced)
                {
                    return Err("That version is no longer available.".into());
                }
                restore = job.files_of(replaced)?;
                (&restore, "Undid layout change")
            },
            _ => return Err("Expected Apply or Undo.".into()),
        };
        check(job, files, after, msg)?;
        let _writing = begin_write(shared, &chat, false)?;
        job.add(&mut window, after, title, &Now::default())?;
        window.rollback = Some(base.to_owned());
        let version = window.current.clone();
        if let Err(error) =
            files::replace_edits(&job.folder(), files, after, || publish(shared, job, window))
        {
            let _ = fs::remove_dir_all(job.kept().join(&version));
            return Err(error);
        }
        Ok(json!({ "version": version, "replaced": base }))
    })?;
    if let Action::Apply { token, .. } = action {
        discard(shared, &chat, token);
    }
    tell_agent(
        &mut lock(shared),
        &chat,
        "The user changed the window. Read its files again before editing.",
    );
    Ok(result)
}

/// Show the exact changed lines, including edits outside the requested view.
/// Use the staged bytes, never the agent's description or Markdown.
fn review(before: &Files, after: &Files) -> Result<String, String> {
    use std::fmt::Write as _;
    let mut out = String::new();
    for (name, bytes) in after {
        let old = before.get(name).ok_or("A file was added.")?;
        if old == bytes {
            continue;
        }
        fn lines(data: &[u8]) -> Result<Vec<&str>, String> {
            let source = std::str::from_utf8(data).map_err(|e| e.to_string())?;
            Ok(source.split('\n').collect())
        }
        let (a, b) = (lines(old)?, lines(bytes)?);
        let start = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
        let end = a[start..]
            .iter()
            .rev()
            .zip(b[start..].iter().rev())
            .take_while(|(x, y)| x == y)
            .count();
        let _ = writeln!(out, "{} · line {}", name.escape_debug(), start + 1);
        for (prefix, lines) in [("-", a), ("+", b)] {
            for line in &lines[start..lines.len() - end] {
                let _ = write!(out, "{prefix} ");
                for ch in line.chars() {
                    match ch {
                        '"' | '\'' => out.push(ch),
                        _ => out.extend(ch.escape_debug()),
                    }
                    if out.len() > 32_768 {
                        return Err("Too much code to review here. Ask for a smaller edit.".into());
                    }
                }
                out.push('\n');
            }
        }
    }
    Ok(out)
}
