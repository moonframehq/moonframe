//! What a received mod's definition may ask of the app: nothing.

use {super::*, crate::received::Origin};

impl Definition {
    /// This definition as a module of `origin` may have it. A received one
    /// ([`crate::received`]) hears no topic, takes no key or paste from the
    /// rest of the window, places itself nowhere, and offers agents neither
    /// its view nor commands. Every way to start a module goes through here.
    pub(super) fn confined(self, origin: Origin) -> Self {
        if origin != Origin::Received {
            return self;
        }
        Self {
            // What it draws with, and what it is called.
            init: self.init,
            update: self.update,
            // Its sends are held to itself, as every other (`Workspace::recipient`).
            leave: self.leave,
            view: self.view,
            component: self.component,
            styles: self.styles,
            guarded: self.guarded,
            saved: self.saved,
            meta: Meta {
                title: self.meta.title,
                received_props: self.meta.tab.and_then(|tab| match tab.props {
                    map @ Data::Map(_) => Some(map),
                    _ => None,
                }),
                window: self.meta.window,
                ..Meta::default()
            },
            // What reaches past it.
            subscribe: Vec::new(),
            #[cfg(feature = "moondata")]
            subscribe_where: BTreeMap::new(),
            window: None,
            menus: None,
            desktop: None,
            about: None,
            keys: Keys::default(),
            paste: None,
            agents: None,
        }
    }
}
