//! Drawing one copy of a mod away from the window, from the state it holds
//! there: to see an error again, and that a repair of its files ends it.

use {
    crate::{Data, Roots, Workspace},
    std::{
        collections::BTreeMap,
        fs, io,
        path::{Path, PathBuf},
    },
};

/// The shell of a rehearsal, which draws only the copy.
const SHELL_FILE: &str = r"return mod {
	view = function(_, app)
		local it = app.rehearsal
		return if it then ui.mount { it.mod, id = it.copy, props = it.props } else ui.row {}
	end,
}
";

/// The copy of a mod to draw: `window-5#shown`.
#[derive(Clone, Debug, Default)]
pub struct Rehearsal {
    pub of: String,
    pub copy: String,
    /// What it is drawn with.
    pub props: Data,
    /// What its parts keep, as `app:window-state` answers.
    pub state: BTreeMap<String, Data>,
    /// A message to send once it is drawn, and the part that hears it.
    pub msg: Option<(String, Data)>,
    /// Starts it as a launch does, with its state from an earlier run; else as
    /// where its files change while it is drawn. `init` is told which.
    pub relaunched: bool,
}

/// What came of one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rehearsed {
    /// What is wrong with it, after it drew or after the message.
    pub errors: Vec<String>,
    /// What its parts keep once drawn, before the message: `Nil` for one that
    /// is drawn and keeps nothing. One not drawn has what it was given.
    pub state: BTreeMap<String, Data>,
    /// What they keep after it, where there was one to send.
    pub after: Option<BTreeMap<String, Data>>,
}

/// Draws `it` from the files in `stage/mods/<of>` over the app's `layers`,
/// the lowest first. Nothing runs but its Luau: no provider gets what it
/// sends, and nothing is saved. It writes the stage's shell, reads files and
/// runs Luau, so call it on a thread.
pub fn rehearse(layers: &[PathBuf], stage: &Path, it: &Rehearsal) -> io::Result<Rehearsed> {
    draw(layers, stage, it, None)
}

/// Draw an entry in its actual confinement, using its registered initial state.
pub fn rehearse_entry(
    layers: &[PathBuf],
    stage: &Path,
    it: &Rehearsal,
    entries: &crate::entries::Entries,
) -> io::Result<Rehearsed> {
    draw(layers, stage, it, Some(entries))
}

fn draw(
    layers: &[PathBuf],
    stage: &Path,
    it: &Rehearsal,
    entries: Option<&crate::entries::Entries>,
) -> io::Result<Rehearsed> {
    fs::write(stage.join("main.luau"), SHELL_FILE)?;
    let roots = Roots::new(layers.iter().cloned()).over(stage.to_owned());
    let roots = match entries {
        Some(entries) => entries.apply(roots),
        None => roots,
    };
    let mut workspace = Workspace::open(roots, false);
    workspace.set_host(
        "rehearsal",
        Data::map([
            ("mod", it.of.as_str().into()),
            ("copy", it.copy.as_str().into()),
            ("props", it.props.clone()),
        ]),
    );
    let copy = format!("{}#{}", it.of, it.copy);
    if entries.is_none() {
        if it.relaunched {
            workspace.restore_window(&it.of, &it.copy, it.state.clone());
        } else {
            workspace.reload_window(&it.of, &it.copy, it.state.clone());
        }
    }
    let mut errors = workspace.broken_in(&copy);
    if workspace.slot(&copy).is_none() {
        errors.push("it was not drawn".to_owned());
    }
    let state = workspace.states_or_nil(&it.of);
    let mut after = None;
    if errors.is_empty()
        && let Some((to, msg)) = &it.msg
    {
        workspace.send(to, to, msg.clone());
        errors = workspace.broken_in(&copy);
        after = Some(workspace.states_or_nil(&it.of));
    }
    Ok(Rehearsed {
        errors,
        state,
        after,
    })
}
