//! Tool access in native connection settings. The inventory and edits stay
//! out of the serializable service protocol used by other providers.

use {
    serde::{Deserialize, Serialize},
    std::collections::BTreeMap,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    // keep-sorted start
    #[default]
    Allow,
    Ask,
    Deny,
    // keep-sorted end
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolRules {
    pub default: Permission,
    pub overrides: BTreeMap<String, Permission>,
}

impl ToolRules {
    pub fn permission(&self, name: &str) -> Permission {
        self.overrides.get(name).copied().unwrap_or(self.default)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolSettings {
    /// Opaque handle for the exact connection the user reviewed.
    pub binding: String,
    pub command: bool,
    /// None until the service has been asked for its inventory.
    pub names: Option<Vec<String>>,
    pub rules: Result<ToolRules, String>,
}

#[derive(Clone, Debug)]
pub enum ToolAction {
    // keep-sorted start
    Default(Permission),
    Discover,
    Override(String, Option<Permission>),
    // keep-sorted end
}
