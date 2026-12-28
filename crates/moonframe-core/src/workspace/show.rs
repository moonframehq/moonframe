//! A package that was just turned on hears so, and may have the app show
//! where it is (`app:show`), as it may on the user's click in it.

use {super::*, crate::request::Show};

/// What a package's mods hear as the user turns it on, or installs it.
const TURNED_ON: &str = "app/turned-on";
/// A place no shell goes to: the app draws it in a window of its own.
const SETTINGS: &str = "settings";

impl Workspace {
    /// Tells the mods of the package in `folder` that the user just turned it
    /// on. Whether one of them had the app show where it is.
    pub fn plugin_turned_on(&mut self, folder: &Path) -> bool {
        let shows = |shell: &Module| shell.subscribes(suggest::SHOW.topic);
        if !self.shell.module.as_ref().is_some_and(shows) {
            return false;
        }
        // As the layers name theirs: Windows drops a `..` on the way.
        let folder = std::path::absolute(folder).unwrap_or_else(|_| folder.to_owned());
        let hears = |module: &Module| module.subscribes(TURNED_ON);
        let mods: Vec<String> = (self.mods.iter())
            .filter(|(_, slot)| slot.module.as_ref().is_some_and(hears))
            .map(|(name, _)| name.clone())
            .filter(|name| self.package_of(name) == Some(folder.as_path()))
            .collect();
        let mut shown = false;
        for name in mods {
            shown |= self.tell_turned_on(name, messages::topic_message(TURNED_ON, &true.into()));
        }
        self.settle();
        shown
    }

    /// The messages that carry out `asked`, of the module `from`. `may`: the
    /// user clicked in that mod, or just turned its package on (`turned_on`).
    pub(super) fn show(
        &self,
        from: &str,
        asked: Show,
        may: bool,
        turned_on: bool,
    ) -> Result<Vec<suggest::Sent>, Error> {
        // An app of the activity bar is a copy of its mod: `desk#shown`.
        let asks = agent_mod(from);
        let asks = asks.split('#').next().unwrap_or(asks);
        let name = asked.name.as_deref().unwrap_or(asks);
        let fields = if may {
            self.place(asks, name)
        } else {
            Err("only as the user turns the plugin on, or clicks in this mod".to_owned())
        };
        let fields = fields.and_then(|mut fields| {
            if let Some(text) = asked.text? {
                fields.insert("text".to_owned(), text.into());
            }
            fields.insert("turned_on".to_owned(), turned_on.into());
            Ok(fields)
        });
        self.hand_over(from, &suggest::SHOW, fields, asked.reply)
    }

    /// Where the mod `name` shows, and what it is called.
    fn place(&self, asks: &str, name: &str) -> Result<BTreeMap<String, Data>, String> {
        if name != asks && !self.come_together(asks, name) {
            return Err(format!("`{name}` is no mod of this plugin"));
        }
        let meta = self.slot(name).and_then(Slot::meta);
        let region = meta.and_then(|meta| meta.region.as_deref());
        let Some(region) = region.filter(|region| *region != SETTINGS) else {
            return Err(format!("`{name}` has no `region` the app could show"));
        };
        let tab = meta.and_then(|meta| meta.tab.as_ref());
        let title = (tab.and_then(|tab| tab.title.as_deref()))
            .or_else(|| meta.and_then(|meta| meta.title.as_deref()))
            .unwrap_or(name);
        Ok(BTreeMap::from([
            ("mod".to_owned(), name.into()),
            ("region".to_owned(), region.into()),
            ("title".to_owned(), title.into()),
        ]))
    }
}
