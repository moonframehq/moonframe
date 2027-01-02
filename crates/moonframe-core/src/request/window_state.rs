//! `app:window-state`: what a mod keeps in its state, with that of what it
//! draws, back to the shell as its `reply` with `state` added: a copy of the
//! window to send holds what was ticked in it. Any other mod is refused, as
//! another's state may hold what the user typed there.
//!
//! `{ mod = "window-5", id = "shown", reply = "taken" }`: `id` is the mounted
//! copy to read as it was last saved when it is not drawn now. With `sketch =
//! true` the answer also has `sketch`, the window as a small picture.
//!
//! `app:window-restore` puts such a state back, `{ mod = "window-5", id =
//! "shown", state = <state> }`, for a window that goes back to how it was.

use {
    super::APP,
    crate::{Data, Error, with_fields},
    std::collections::BTreeMap,
};

/// What `app:window-state` asks for.
#[derive(Clone, Debug, PartialEq)]
pub struct WindowStateRequest {
    /// The mod whose state it is.
    pub of: String,
    /// The mounted copy of it that is read.
    pub id: Option<String>,
    /// Optional mounted instance to check as the snapshot is returned.
    pub instance: Option<String>,
    /// Whether the answer has a picture of it too.
    pub sketch: bool,
    /// What comes back, with `state` added.
    pub reply: Data,
    /// What the parts drawn as it was asked kept then, by part. The workspace
    /// fills it.
    pub drawn: BTreeMap<String, Data>,
}

impl WindowStateRequest {
    /// The answer: `state` when the mod has any, and `sketch` when it draws
    /// something.
    pub fn answer(&self, state: Option<Data>, sketch: Option<Data>) -> Data {
        let state = state.map(|state| ("state".to_owned(), state));
        let sketch = sketch.map(|sketch| ("sketch".to_owned(), sketch));
        with_fields(
            &self.reply,
            BTreeMap::from_iter(state.into_iter().chain(sketch)),
        )
    }
}

/// What `app:window-restore` asks for.
#[derive(Clone, Debug, PartialEq)]
pub struct WindowRestoreRequest {
    /// The mod whose state it is.
    pub of: String,
    /// The mounted copy of it that starts again.
    pub id: String,
    /// What `app:window-state` answered; empty starts it as new.
    pub state: BTreeMap<String, Data>,
}

/// `{ mod = "<name>", id = "<id>", state = <state> }`.
pub(super) fn window_restore(msg: &Data) -> Result<WindowRestoreRequest, Error> {
    let fail = |problem: &str| Error::new(format!("`{APP}window-restore`: {problem}"));
    let Data::Map(fields) = msg else {
        return Err(fail(
            "takes { mod = \"<name>\", id = \"<id>\", state = <state> }",
        ));
    };
    if let Some(key) = fields
        .keys()
        .find(|key| !matches!(key.as_str(), "mod" | "id" | "state"))
    {
        return Err(fail(&format!(
            "unknown key `{key}`; it takes mod, id and state"
        )));
    }
    let name = |key: &str| match fields.get(key) {
        Some(Data::String(name)) if crate::style::valid_name(name) => Ok(name.clone()),
        _ => Err(fail(&format!("needs `{key}`, a name"))),
    };
    let state = match fields.get("state") {
        None | Some(Data::Nil) => BTreeMap::new(),
        // An empty table reads as a list.
        Some(Data::List(parts)) if parts.is_empty() => BTreeMap::new(),
        Some(Data::Map(parts))
            if parts
                .keys()
                .all(|part| part.is_empty() || part.starts_with(['#', '/'])) =>
        {
            parts.clone()
        },
        Some(_) => return Err(fail("`state` is what `app:window-state` answered")),
    };
    Ok(WindowRestoreRequest {
        of: name("mod")?,
        id: name("id")?,
        state,
    })
}

/// `{ mod = "<name>", id = "<id>", reply = <msg> }`.
pub(super) fn window_state(msg: &Data) -> Result<WindowStateRequest, Error> {
    let fail = |problem: &str| Error::new(format!("`{APP}window-state`: {problem}"));
    let Data::Map(fields) = msg else {
        return Err(fail(
            "takes { mod = \"<name>\", id = \"<id>\", reply = <msg> }",
        ));
    };
    if let Some(key) = fields
        .keys()
        .find(|key| !matches!(key.as_str(), "mod" | "id" | "instance" | "sketch" | "reply"))
    {
        return Err(fail(&format!(
            "unknown key `{key}`; it takes mod, id, instance, sketch and reply"
        )));
    }
    let name = |key: &str| match fields.get(key) {
        None => Ok(None),
        Some(Data::String(name)) if crate::style::valid_name(name) => Ok(Some(name.clone())),
        Some(_) => Err(fail(&format!("`{key}` is a name"))),
    };
    Ok(WindowStateRequest {
        of: name("mod")?.ok_or_else(|| fail("needs `mod`, whose state to read"))?,
        id: name("id")?,
        instance: match fields.get("instance") {
            Some(Data::String(key)) => Some(key.clone()),
            Some(_) => return Err(fail("instance must be a string")),
            None => None,
        },
        sketch: fields.get("sketch") == Some(&Data::Bool(true)),
        reply: fields
            .get("reply")
            .cloned()
            .ok_or_else(|| fail("needs a `reply`, the message the answer comes back in"))?,
        drawn: BTreeMap::new(),
    })
}
