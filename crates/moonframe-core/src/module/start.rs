//! Start a mod, component instance or replay in its own Luau state.

use {
    super::{Definition, Lens, Module, Program, Send, list_rows, record_peaks},
    crate::{
        Data, Error, SHELL,
        component::Library,
        headroom::Headroom,
        node,
        peaks::Peaks,
        read::{Cx, NO_NAMES, Read},
        received::Origin,
        vm::{self, Meter},
    },
    mlua::Value,
    std::borrow::Cow,
};

pub(super) enum Start<'a> {
    Init {
        live: bool,
        previous: Option<&'a Data>,
        restored: bool,
    },
    Replay(&'a Data),
}

impl Module {
    pub(super) fn start(
        name: &str,
        program: Program<'_>,
        start: Start<'_>,
        props: Option<&Data>,
        library: &Library,
    ) -> Result<Self, Error> {
        // Match the source chunk loaded by Library::load for both live and
        // replayed instances. Only logging and peaks use the instance key.
        let (memory, chunk, meter) = match program {
            Program::Mod(_) => (vm::MEMORY, Cow::Borrowed(name), Meter::default()),
            Program::Source(_) => (
                crate::luau_mount::MEMORY,
                Cow::Borrowed(name),
                Meter::limited(crate::luau_mount::INTERRUPTS),
            ),
            Program::Component(component) => (
                vm::SMALL_MEMORY,
                Cow::Owned(format!("components/{component}")),
                Meter::default(),
            ),
        };
        let origin = Origin::of(name);
        let live = matches!(start, Start::Init { live: true, .. });
        // A `ui.luau` block is one text, and a replay runs a mod's source with
        // nothing else in reach.
        let modules = matches!(program, Program::Mod(_)) && !matches!(start, Start::Replay(_));
        let lua = vm::open_with_log(&chunk, &meter, library, memory, live.then_some(name))?;
        let (definition, capture_source) = match program {
            Program::Mod(source) | Program::Source(source) => {
                let (mut chunk, source) = vm::text_with_source(&lua, source, name);
                if modules && crate::component::asks(&source) {
                    chunk = chunk.set_environment(library.mod_globals(&lua)?);
                }
                let value = chunk.eval::<Value>()?;
                let definition = Definition::read(&value, &Cx::root(&NO_NAMES), name == SHELL)?;
                if definition.desktop.is_some() && name != SHELL {
                    return Err(Error::new("desktop: only the shell (main.luau) sets it"));
                }
                if (definition.menus.is_some() || definition.about.is_some()) && name != SHELL {
                    return Err(Error::new(
                        "menus and about: only the shell (main.luau) sets them",
                    ));
                }
                (definition, Some(source))
            },
            Program::Component(component) => {
                (Definition::component(&lua, library, component)?, None)
            },
        };
        let definition = definition.confined(origin);
        let peaks = live.then(|| Peaks::new(name, memory, meter.limit()));
        let read_peaks = || record_peaks(peaks.as_ref(), &lua, &meter);
        // Loading ran its top level, on a count `init` starts over.
        read_peaks();
        let previous = match start {
            Start::Init { previous: None, .. } => Value::Nil,
            Start::Init {
                previous: Some(state),
                ..
            }
            | Start::Replay(state) => state.to_lua(&lua)?,
        };
        let props = match props {
            Some(props) => props.to_lua(&lua)?,
            None => Value::Nil,
        };
        // `init` returns the state, and optionally sends, as `update` does:
        // a tab bar announces its tabs as it starts.
        let (state, pending) = match (start, &definition.init) {
            (Start::Init { restored, .. }, Some(init)) => {
                meter.reset();
                let (state, sends) = init
                    .call::<(Value, Value)>((previous, props.clone(), restored))
                    .inspect(|_| read_peaks())
                    .map_err(|error| Error::from(error).context("init"))?;
                let sends = Option::<Vec<Send>>::read(&sends, &Cx::root(&NO_NAMES).key("sends"))
                    .map_err(|error| error.context("init"))?;
                (state, sends.unwrap_or_default())
            },
            _ => (previous, Vec::new()),
        };
        let mut module = Self {
            lens: Lens::new(&lua, capture_source.as_deref(), origin)?,
            capture_source,
            pending,
            lua,
            meter,
            peaks,
            room: Headroom::new(memory),
            definition,
            state,
            needs_save: true,
            props,
            menus_changed: false,
            lists: list_rows::ListRows::default(),
            checked: node::CheckedRows::default(),
            origin,
        };
        module.mark_menus();
        module.menus_changed = false;
        Ok(module)
    }
}
