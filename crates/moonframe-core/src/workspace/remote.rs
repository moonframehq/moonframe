//! A mod drawn a second time, for another screen: a phone that shows the
//! window an agent built here (`plans/simple-mobile.md`).
//!
//! State is one: the other screen's `app.window` is its own, and what it
//! sends runs here. It gets the view as data ([`crate::module::remote`]) and
//! names what was tapped; the message is kept here, so it can send only what
//! the view offers it now.

use {
    super::*,
    crate::{
        APP, Action,
        module::remote::{Act, Drawn, Mounts, plain},
    },
    serde_json::Value as Json,
};

/// Deepest mounts are followed, and how often the draw starts again because
/// something it mounts had to load first.
const MAX_MOUNTS: usize = 16;
/// The most parts one screen draws.
const MAX_PARTS: usize = 256;
/// The longest value sent with a message, as JSON.
const MAX_VALUE: usize = 64 * 1024;

/// The screen a mod is drawn for.
#[derive(Clone, Debug, PartialEq)]
pub struct RemoteScreen {
    /// `ios` or `android`.
    pub platform: String,
    /// What draws there: `swiftui` or `compose`.
    pub renderer: String,
    /// In points.
    pub size: (u32, u32),
    pub dark: bool,
    /// Which rows each list shows, by the module that draws it and its id.
    pub rows: BTreeMap<String, BTreeMap<String, ListWindow>>,
}

/// A mod as another screen draws it.
#[derive(Clone, Debug, PartialEq)]
pub struct RemoteView {
    pub tree: Json,
    /// What its controls send, by name, with the module that drew each.
    acts: BTreeMap<String, (String, Act)>,
}

/// The parts other screens show, by the mod each shows.
#[derive(Default)]
pub(super) struct Screens(BTreeMap<String, BTreeMap<String, (String, Instance)>>);

impl Screens {
    pub(super) fn mounted(&self) -> impl Iterator<Item = (String, Instance)> {
        self.0.values().flat_map(BTreeMap::values).cloned()
    }
}

impl Workspace {
    /// Draws the mod `name` for `screen`. The window keeps its own view of
    /// it; what only the other screen mounts is kept from now on, until
    /// [`Self::close_remote`] or a draw without it.
    pub fn remote_view(&mut self, name: &str, screen: &RemoteScreen) -> Result<RemoteView, Error> {
        self.activate(name);
        // What it mounts first loads and hears its topics, and may mount
        // more, so the whole is drawn again until nothing is new.
        for _ in 0..MAX_MOUNTS {
            let mut parts = Parts::default();
            let missing = self.remote_parts(name, screen, &mut parts)?;
            self.remote.0.insert(name.to_owned(), parts.instances);
            if !missing {
                let tree = fill(parts.trees.get(name), &parts.trees, 0);
                return Ok(RemoteView {
                    tree,
                    acts: parts.acts,
                });
            }
            self.settle();
        }
        Err(Error::new("mounts too much for another screen"))
    }

    /// What the parts of `name` on another screen look like: the app's
    /// `style.luau` as `sheet`, and under it their own `styles` as `rules`.
    /// It changes only as files do, so a host sends it once and again after a
    /// reload.
    pub fn remote_styles(&self, name: &str) -> Result<Json, Error> {
        let data = |value: &mlua::Value| Data::read(value).map(|data| plain(&data));
        let sheet = Self::merged_style(&self.roots, data)?.unwrap_or(Json::Null);
        let mut rules = serde_json::Map::new();
        let parts = self.remote.0.get(name).into_iter().flat_map(BTreeMap::keys);
        for key in std::iter::once(name).chain(parts.map(String::as_str)) {
            if let Some(module) = self.slot(key).and_then(|slot| slot.module.as_ref()) {
                module.remote_styles(&self.library, &mut rules)?;
            }
        }
        Ok(serde_json::json!({ "sheet": sheet, "rules": rules }))
    }

    /// No other screen shows `name` any more.
    pub fn close_remote(&mut self, name: &str) {
        if self.remote.0.remove(name).is_some() {
            self.settle();
        }
    }

    /// Does what the control `act` of `name` sends, with what was typed or
    /// chosen. It is looked up in the view as it is now, so a tap on what
    /// has since gone does nothing but fail.
    pub fn remote_act(
        &mut self,
        name: &str,
        screen: &RemoteScreen,
        act: &str,
        value: Option<Data>,
    ) -> Result<(), Error> {
        let mut view = self.remote_view(name, screen)?;
        let (owner, act) = view
            .acts
            .remove(act)
            .ok_or_else(|| Error::new("the view has changed"))?;
        let msg = match value {
            None => act.msg,
            Some(_) if !act.valued => return Err(Error::new("this control takes no value")),
            Some(value) if plain(&value).to_string().len() > MAX_VALUE => {
                return Err(Error::new("too long"));
            },
            Some(value) => {
                crate::with_fields(&act.msg, BTreeMap::from([("value".to_owned(), value)]))
            },
        };
        // The app's own requests (quit, open a window) are for the person
        // at the computer.
        if act.to.as_deref().is_some_and(|to| to.starts_with(APP)) {
            return Err(Error::new("only on the computer"));
        }
        self.dispatch(&owner, &Action::Send { to: act.to, msg });
        Ok(())
    }

    /// Draws `name` and what it mounts into `parts`; whether something it
    /// mounts is not loaded yet.
    fn remote_parts(
        &mut self,
        name: &str,
        screen: &RemoteScreen,
        parts: &mut Parts,
    ) -> Result<bool, Error> {
        let mut missing = false;
        let mut queue = vec![(name.to_owned(), None::<Data>)];
        while let Some((key, props)) = queue.pop() {
            if parts.trees.contains_key(&key) {
                continue;
            }
            if parts.trees.len() == MAX_PARTS {
                return Err(Error::new("mounts too much for another screen"));
            }
            let drawn = match self.remote_part(&key, props.as_ref(), screen) {
                Ok(drawn) => drawn,
                // The rest of the window still shows.
                Err(error) if key != name => {
                    parts.trees.insert(key, broken(&error));
                    continue;
                },
                Err(error) => return Err(error),
            };
            parts.trees.insert(key.clone(), drawn.tree);
            let acts = drawn.acts.into_iter();
            parts
                .acts
                .extend(acts.map(|(id, act)| (id, (key.clone(), act))));
            for mounted in drawn.mounts {
                match mounted {
                    Mounts::Mod(name) => {
                        self.activate(&name);
                        queue.push((name, None));
                    },
                    Mounts::Instance(instance) => {
                        let at = instance.key(&key);
                        if self.instances.contains_key(&at) {
                            queue.push((at.clone(), Some(instance.props.clone())));
                        } else {
                            missing = true;
                        }
                        parts.instances.insert(at, (key.clone(), instance));
                    },
                }
            }
        }
        Ok(missing)
    }

    /// One module's view, on the `app` it may see, as `screen` has it.
    fn remote_part(
        &mut self,
        key: &str,
        props: Option<&Data>,
        screen: &RemoteScreen,
    ) -> Result<Drawn, Error> {
        let mut app = (*self.seen_by(key).0).clone();
        let (width, height) = screen.size;
        app.insert(
            "window".to_owned(),
            SharedData::new(Data::map([
                ("platform", Data::from(screen.platform.as_str())),
                ("width", Data::Integer(width.into())),
                ("height", Data::Integer(height.into())),
                ("titlebar", Data::from("hidden")),
                ("active", Data::Bool(true)),
                ("hidden", Data::Bool(false)),
                ("maximized", Data::Bool(false)),
                ("fullscreen", Data::Bool(true)),
            ])),
        );
        app.insert(
            "renderer".to_owned(),
            SharedData::new(Data::from(screen.renderer.as_str())),
        );
        app.insert("dark".to_owned(), SharedData::new(Data::Bool(screen.dark)));
        app.insert(
            "appearance".to_owned(),
            SharedData::new(Data::map([
                ("mode", Data::from("system")),
                ("dark", Data::Bool(screen.dark)),
            ])),
        );
        let sheet = self.stylesheet.clone();
        let none = BTreeMap::new();
        let rows = screen.rows.get(key).unwrap_or(&none);
        let slot = self
            .slot_mut(key)
            .ok_or_else(|| Error::new(format!("no mod named `{key}`")))?;
        match &mut slot.module {
            Some(module) => module.remote_view(key, &Rc::new(app), props, rows, &sheet),
            None => Err(slot
                .load_error
                .clone()
                .unwrap_or_else(|| Error::new(format!("`{key}` is not loaded")))),
        }
    }
}

#[derive(Default)]
struct Parts {
    trees: BTreeMap<String, Json>,
    acts: BTreeMap<String, (String, Act)>,
    instances: BTreeMap<String, (String, Instance)>,
}

/// `tree` with each mounted part in its place.
fn fill(tree: Option<&Json>, parts: &BTreeMap<String, Json>, depth: usize) -> Json {
    match tree {
        Some(Json::Array(items)) => items
            .iter()
            .map(|item| fill(Some(item), parts, depth))
            .collect(),
        Some(Json::Object(fields)) => {
            if fields.get("type").and_then(Json::as_str) == Some("instance") {
                let part = fields.get("key").and_then(Json::as_str);
                return match part.and_then(|key| parts.get(key)) {
                    Some(part) if depth < MAX_MOUNTS => fill(Some(part), parts, depth + 1),
                    _ => Json::Null,
                };
            }
            Json::Object(
                fields
                    .iter()
                    .map(|(key, value)| (key.clone(), fill(Some(value), parts, depth)))
                    .collect(),
            )
        },
        Some(other) => other.clone(),
        None => Json::Null,
    }
}

/// What shows in place of a part that failed. Why is for the computer: an
/// error may name its files.
fn broken(error: &Error) -> Json {
    tracing::warn!(%error, "drawing for another screen");
    serde_json::json!({ "type": "unavailable", "title": "This part can't be shown", "icon": "triangle-alert" })
}
