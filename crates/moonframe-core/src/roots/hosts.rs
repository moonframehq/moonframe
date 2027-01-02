//! The permissions the app adds ([`HostPermissions`]), as they hold for each
//! layer.

use {
    super::{Grants, Roots},
    crate::host_permissions::HostPermissions,
    std::{path::Path, sync::Arc},
};

/// What the app declared once at launch: compared by being the same one.
#[derive(Clone, Debug, Default)]
pub(super) struct Declared(Option<Arc<HostPermissions>>);

impl PartialEq for Declared {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(one), Some(other)) => Arc::ptr_eq(one, other),
            (one, other) => one.is_none() && other.is_none(),
        }
    }
}

impl Eq for Declared {}

impl Roots {
    /// These roots in an app with `permissions` of its own: what they guard
    /// is kept from every package not granted it ([`Grants::host`]).
    #[must_use]
    pub fn guarding(mut self, permissions: Arc<HostPermissions>) -> Self {
        self.host = Declared(Some(permissions));
        self
    }

    pub(crate) fn host_permissions(&self) -> Option<&Arc<HostPermissions>> {
        self.host.0.as_ref()
    }

    /// What limits what is at `source`: nothing for the app's own and the
    /// user's, a package's grants, and no grant at all for what no layer
    /// holds.
    pub(crate) fn limits(&self, source: &Path) -> Option<Grants> {
        self.layer_of(source)
            .map_or_else(|| Some(Grants::default()), |layer| layer.plugin)
    }
}
