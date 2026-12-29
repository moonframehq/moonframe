//! Lightweight catalogue for windows that aren't showing component previews.

use {
    super::{COMPONENT_FIELDS, Component, Library},
    crate::{
        Error, Node, Rules, Stylesheet, TabKind,
        read::{Cx, Fields, NO_NAMES, Read as _},
        vm::{self, Meter},
    },
    mlua::{Lua, Table, Value},
    std::collections::BTreeMap,
};

impl Library {
    /// Read `title`, `styles`, and `tab` without running `init`,
    /// `build(example)`, or demo generation.
    pub(crate) fn catalogue_without_previews(&self, sheet: &Stylesheet) -> Vec<Component> {
        let mut shared: Option<(Lua, Meter)> = None;
        self.sources
            .iter()
            .map(|(name, source)| {
                let read = describe_meta(self, name, sheet, &mut shared);
                let (title, tab, rules, preview) = match read {
                    Ok((title, tab, Ok(rules))) => (title, tab, rules, Ok(Node::Spacer)),
                    Ok((title, tab, Err(error))) => (title, tab, Rules::default(), Err(error)),
                    Err(error) => (None, None, Rules::default(), Err(error)),
                };
                Component {
                    name: name.clone(),
                    path: source.path.clone(),
                    title: title.unwrap_or_else(|| name.clone()),
                    description: String::new(),
                    category: "Other".to_owned(),
                    when: String::new(),
                    props: BTreeMap::new(),
                    icon: None,
                    tab,
                    demo: None,
                    usage: String::new(),
                    rules,
                    preview,
                }
            })
            .collect()
    }

    /// The default `styles` of the components `names`, in the order given.
    /// One whose styles do not read brings none, as in the catalogue.
    pub(crate) fn rules_of<'a>(
        &self,
        names: impl IntoIterator<Item = &'a String>,
        sheet: &Stylesheet,
    ) -> Rules {
        let mut shared: Option<(Lua, Meter)> = None;
        let mut all = Rules::default();
        for name in names {
            match describe_meta(self, name, sheet, &mut shared).and_then(|(.., rules)| rules) {
                Ok(rules) => all.layer(&rules),
                Err(error) => tracing::warn!("no styles of the component {name}: {error}"),
            }
        }
        all
    }
}

fn describe_meta(
    library: &Library,
    name: &str,
    sheet: &Stylesheet,
    shared: &mut Option<(Lua, Meter)>,
) -> Result<(Option<String>, Option<TabKind>, Result<Rules, Error>), Error> {
    let table = load_in_shared(library, name, shared)?;
    let fields = Fields::read(&Value::Table(table), &Cx::root(&NO_NAMES), &[
        COMPONENT_FIELDS,
    ])?;
    let styles = fields.raw("styles").cloned().unwrap_or(Value::Nil);
    let title = fields.get("title")?;
    let tab = fields.get("tab")?;
    let rules = Option::<Rules>::read(&styles, &Cx::root(sheet.names()).key("styles"))
        .map(Option::unwrap_or_default);
    Ok((title, tab, rules))
}

/// Reuse one sandbox, retrying in a fresh one on OOM so an earlier component
/// cannot starve a later one.
fn load_in_shared(
    library: &Library,
    name: &str,
    shared: &mut Option<(Lua, Meter)>,
) -> Result<Table, Error> {
    let fresh = shared.is_none();
    if fresh {
        let meter = Meter::default();
        let lua = vm::open("components", &meter, library, vm::MEMORY)?;
        *shared = Some((lua, meter));
    }
    let result = {
        let Some((lua, meter)) = shared.as_ref() else {
            return Err(Error::new("component metadata state missing"));
        };
        meter.reset();
        library.load(lua, name)
    };
    match result {
        Ok(table) => Ok(table),
        Err(mlua::Error::MemoryError(_)) if !fresh => {
            *shared = None;
            let meter = Meter::default();
            let lua = vm::open("components", &meter, library, vm::MEMORY)?;
            let retry = library.load(&lua, name);
            match retry {
                Ok(table) => {
                    *shared = Some((lua, meter));
                    Ok(table)
                },
                Err(error) => Err(error.into()),
            }
        },
        Err(error @ mlua::Error::MemoryError(_)) => {
            *shared = None;
            Err(error.into())
        },
        Err(error) => Err(error.into()),
    }
}
