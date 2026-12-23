//! The app a plugin's icon is drawn in: the one picked, as anyone would
//! have it.

use {
    super::{Folders, profile},
    crate::packages,
    moonframe_core::Roots,
    std::path::Path,
};

impl Folders {
    /// The app and what it requires, with the packages installed in `own`
    /// over them, and nothing else of the user's.
    pub fn roots_with(&self, own: &Path) -> Roots {
        let (Some(user), Some(name)) = (&self.user, &self.profile) else {
            return Self {
                user: Some(own.to_owned()),
                profile: None,
                ..self.clone()
            }
            .roots();
        };
        let theirs = profile(user, name);
        let mut layers = packages::plugins::needed_folders(&theirs);
        let mut app = packages::enabled_layers(&theirs, true).1;
        if let Some(bundled) = &self.bundled {
            layers.splice(0..0, bundled.packages.iter().cloned());
            app = Some(bundled.app.clone());
        }
        let needed = layers.clone();
        let picked = packages::enabled_layers(own, false).0;
        layers.extend(picked.iter().cloned());
        let roots = Roots::profile(
            self.builtin.clone(),
            layers,
            app.or_else(|| self.host.clone()),
            None,
            own.to_owned(),
        );
        // What the app brings is part of it; the plugin gets no permission.
        let roots = needed
            .iter()
            .fold(roots, |roots, folder| roots.trusting(folder));
        let roots = packages::allow_replacing(roots, &theirs, &needed);
        self.with_shipped(packages::allow_replacing(roots, own, &picked))
    }
}
