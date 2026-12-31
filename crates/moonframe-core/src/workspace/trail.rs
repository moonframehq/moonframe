//! The way back and forward through an app's screens, which its shell keeps.
//! A mod's stop reaches the shell under the mod's own name, only the mod in
//! the region the buttons have asks to go to another, and what a mod said of
//! its screen goes back to nobody else.

use {
    super::*,
    crate::request::{Trail, TrailGo},
};

/// What the shell hears a stop on.
const STOPPED: &str = "app/stop";
/// What the shell hears an ask to go to another on.
const GOES: &str = "app/go";
/// What a mod hears as the user comes back to one of its screens.
const RETURN: &str = "app/return";
/// Where the buttons are: a mod of this region may ask to go.
const REGION: &str = "header-start";

impl Workspace {
    /// The messages that carry out `asked`, of the module `from`. `acted`:
    /// something the user did in that mod brought it about.
    pub(super) fn trail(
        &mut self,
        from: &str,
        asked: Trail,
        acted: bool,
    ) -> Result<Vec<suggest::Sent>, Error> {
        let name = agent_mod(from).split('#').next().unwrap_or(from);
        match asked {
            Trail::Stop { title, icon, data } => {
                let mut fields = BTreeMap::from([
                    ("mod".to_owned(), name.into()),
                    ("from".to_owned(), from.into()),
                    ("title".to_owned(), title.as_str().into()),
                    ("acted".to_owned(), acted.into()),
                ]);
                if let Some(icon) = icon {
                    fields.insert("icon".to_owned(), icon.name().into());
                }
                if let Some(data) = data {
                    fields.insert("data".to_owned(), data);
                }
                Ok(self.to_shell(STOPPED, fields))
            },
            Trail::Go(go) => {
                if !self.region(REGION).contains(&name) {
                    return Err(Error::new(format!(
                        "`app:go`: only a mod with `region = \"{REGION}\"` may ask, and one in \
                         a package needs the permission `trail.show`"
                    )));
                }
                let (key, value) = match go {
                    TrailGo::Back => ("by", -1),
                    TrailGo::Forward => ("by", 1),
                    TrailGo::To(n) => ("n", n),
                };
                let fields = BTreeMap::from([(key.to_owned(), Data::Integer(value))]);
                Ok(self.to_shell(GOES, fields))
            },
            Trail::Return { to, data } => {
                if from != SHELL {
                    return Err(Error::new("`app:return`: only the shell may ask"));
                }
                // Its screen may be drawn only once the shell has moved on.
                self.returning = Some((to, data));
                Ok(Vec::new())
            },
        }
    }

    /// Whether the mod in `slot` gets a place in `region`: in that of the
    /// buttons it reads where the user has been, so a package's needs leave.
    pub(super) fn may_show(&self, region: &str, slot: &Slot) -> bool {
        let allowed = |source| self.roots.shows_trail(source);
        region != REGION || slot.source().is_some_and(allowed)
    }

    /// `fields` on `topic` to the shell, if it listens. An app that keeps no
    /// trail has nothing to say to a mod that tells it of one.
    fn to_shell(&self, topic: &str, fields: BTreeMap<String, Data>) -> Vec<suggest::Sent> {
        let hears = |shell: &Module| shell.subscribes(topic);
        if !self.shell.module.as_ref().is_some_and(hears) {
            return Vec::new();
        }
        vec![(
            format!("{TOPIC}{topic}"),
            SHELL.to_owned(),
            messages::topic_message(topic, &Data::Map(fields)),
        )]
    }

    /// What a mod said of the screen the user just came back to, now that it
    /// is drawn. Nothing when it is no longer there, or doesn't listen.
    pub(super) fn take_returning(&mut self) -> Option<suggest::Sent> {
        let (to, data) = self.returning.take()?;
        let module = self.slot(&to)?.module.as_ref()?;
        if !module.subscribes(RETURN) {
            return None;
        }
        let fields = data.map(|data| ("data".to_owned(), data));
        let value = Data::Map(fields.into_iter().collect());
        Some((
            format!("{TOPIC}{RETURN}"),
            to,
            messages::topic_message(RETURN, &value),
        ))
    }
}
