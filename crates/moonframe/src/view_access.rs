//! `moonframe.view`, the capability that lets a provider read a mod's view
//! and act on it as a person would: `tree` answers the view in the front
//! main window as roles and names, each element with a `ref`; `act` clicks
//! one, fills a field, presses a key or chooses an option through the
//! element's own messages, then answers the view again with what the mod
//! reported wrong. The app's own providers reach any mod; a miniapp's
//! provider only its own namespace's, and an installed package's, in an
//! app with chats, nothing that may show one or send to it. `actions` and `invoke` expose just
//! one owner's public targets and revision-checked local clicks.

mod actions;

use {
    crate::app::Which,
    moonframe_core::{ActionPermission, ActionScope, ViewAct, ViewNode, ViewTree},
    moonframe_providers::{Bounds, Caller, HostCapability},
    serde::{Deserialize, Serialize},
    std::time::Duration,
};

/// The capability's name, in provider.toml's `capabilities`.
pub(crate) const NAME: &str = "moonframe.view";

/// How long the window has for each step of a call.
const WAIT: Duration = Duration::from_secs(5);

/// The bounds of a call: an act and a read, each with its wait.
pub(crate) fn bounds() -> Bounds {
    Bounds {
        max_bytes: 2 * 1024 * 1024,
        timeout: 2 * WAIT + Duration::from_secs(1),
    }
}

/// `tree`'s arguments.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Look {
    #[serde(rename = "mod")]
    name: String,
}

/// `act`'s arguments.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Act {
    #[serde(rename = "mod")]
    name: String,
    #[serde(rename = "ref")]
    reference: String,
    action: String,
    /// The text to fill, the key to press or the option to choose.
    #[serde(default)]
    value: Option<String>,
}

impl Act {
    fn act(&self) -> Result<ViewAct, String> {
        ViewAct::named(&self.action, self.value.clone())
    }
}

/// What `tree` and `act` answer.
#[derive(Debug, Serialize)]
struct Answer {
    #[serde(rename = "mod")]
    name: String,
    /// One line per element: `button "Save" [e0.3]`, indented by depth.
    tree: String,
    nodes: Vec<Element>,
    truncated: bool,
    /// What the mod reported wrong, as `name: problem`.
    problems: Vec<String>,
}

/// One element, as `nodes` lists it.
#[derive(Debug, Serialize)]
struct Element {
    #[serde(skip_serializing_if = "Option::is_none")]
    list: Option<serde_json::Value>,
    #[serde(rename = "ref")]
    reference: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    action: Option<String>,
    role: &'static str,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    value: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    selected: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    disabled: bool,
    depth: usize,
}

impl Answer {
    fn new(name: String, tree: &ViewTree, problems: Vec<String>) -> Self {
        Self {
            name,
            tree: tree.lines(),
            nodes: tree.nodes.iter().map(Element::from).collect(),
            truncated: tree.truncated,
            problems,
        }
    }
}

impl From<&ViewNode> for Element {
    fn from(node: &ViewNode) -> Self {
        Self {
            list: node
                .list
                .as_ref()
                .map(|list| moonframe_providers::to_json(&list.data())),
            reference: node.reference.clone(),
            id: node.semantic.as_ref().map(|target| target.id.clone()),
            action: node.semantic.as_ref().map(|target| target.action.clone()),
            role: node.role,
            name: node.name.clone(),
            value: node.value.clone(),
            selected: node.selected,
            disabled: node.disabled,
            depth: node.depth,
        }
    }
}

/// Whether a provider of `namespace` may reach the mod `name`: the app's
/// own providers (no namespace) any, a miniapp's only those of its own.
fn within(namespace: Option<&str>, name: &str) -> bool {
    ActionScope {
        namespace,
        permission: ActionPermission::Read,
    }
    .reaches(name)
}

/// [`within`] as an answer for `caller`.
fn reaches(caller: &Caller, name: &str) -> Result<(), String> {
    match caller.namespace.as_deref() {
        namespace if within(namespace, name) => Ok(()),
        namespace => {
            let namespace = namespace.unwrap_or_default();
            Err(format!(
                "a `{namespace}` provider reaches only `{namespace}:` mods, not `{name}`"
            ))
        },
    }
}

/// The capability providers call, reaching the app's main windows.
pub(crate) struct View(pub(crate) crate::app::Windows);

impl HostCapability for View {
    fn call(&self, caller: &Caller, method: &str, args: &str) -> Result<String, String> {
        let (namespace, folder) = (caller.namespace.clone(), caller.folder.clone());
        let answer = match method {
            "actions" | "invoke" => return self.semantic(caller, method, args),
            "tree" => {
                let look: Look = serde_json::from_str(args)
                    .map_err(|error| format!("tree's arguments: {error}"))?;
                reaches(caller, &look.name)?;
                self.read(Which::Front, look.name, (namespace, folder))?
            },
            "act" => {
                let asked: Act = serde_json::from_str(args)
                    .map_err(|error| format!("act's arguments: {error}"))?;
                reaches(caller, &asked.name)?;
                let act = asked.act()?;
                let (name, reference) = (asked.name.clone(), asked.reference);
                let (space, from) = (namespace.clone(), folder.clone());
                let ((), window) = self.0.on(Which::Front, WAIT, move |app, window, cx| {
                    let kept = app.workspace.kept_from_provider(&from);
                    let reach = |name: &str| within(space.as_deref(), name) && !kept.contains(name);
                    app.act_on_view(&name, &reach, &reference, &act, window, cx)
                })?;
                // The window the act went to, whichever is in front now.
                self.read(Which::At(window), asked.name, (namespace, folder))?
            },
            other => {
                return Err(format!(
                    "`{NAME}` has no method `{other}`; use `tree` and `act` or `actions` and `invoke`"
                ));
            },
        };
        serde_json::to_string(&answer).map_err(|error| error.to_string())
    }
}

impl View {
    /// The mod `name`'s view in the main window `which` says, as a provider of
    /// `namespace` in `folder` may read it, and its problems.
    fn read(
        &self,
        which: Which,
        name: String,
        (namespace, folder): (Option<String>, std::path::PathBuf),
    ) -> Result<Answer, String> {
        let (answer, _) = self.0.on(which, WAIT, move |app, _, cx| {
            let kept = app.workspace.kept_from_provider(&folder);
            let reach = |name: &str| within(namespace.as_deref(), name) && !kept.contains(name);
            let tree = app.read_view(&name, &reach, cx)?;
            let problems = app.view_problems(&tree.owners);
            Ok(Answer::new(name, &tree, problems))
        })?;
        Ok(answer)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use crate::view_access::*;

    fn caller(namespace: Option<&str>) -> Caller {
        Caller {
            provider: "test".to_owned(),
            folder: "/p".into(),
            root: "/".into(),
            namespace: namespace.map(str::to_owned),
            capabilities: vec![NAME.to_owned()],
        }
    }

    #[test]
    fn a_miniapps_provider_reaches_only_its_own_mods() {
        assert!(reaches(&caller(None), "settings").is_ok());
        let miniapp = caller(Some("acme"));
        assert!(reaches(&miniapp, "acme:garden").is_ok());
        assert!(reaches(&miniapp, "acme:garden#2").is_ok());
        for other in ["settings", "acmex:garden", "acme"] {
            assert!(
                reaches(&miniapp, other)
                    .unwrap_err()
                    .contains("reaches only `acme:`"),
                "{other}"
            );
        }
        let refused = View(Default::default())
            .call(&miniapp, "tree", r#"{ "mod": "settings" }"#)
            .unwrap_err();
        assert!(refused.contains("reaches only"), "{refused}");
    }

    #[test]
    fn acts_are_read_from_their_arguments() {
        let act = |args: &str| {
            serde_json::from_str::<Act>(args)
                .map_err(|error| error.to_string())
                .and_then(|asked| asked.act())
        };
        assert_eq!(
            act(r#"{ "mod": "m", "ref": "e0", "action": "click" }"#),
            Ok(ViewAct::Click)
        );
        assert_eq!(
            act(r#"{ "mod": "m", "ref": "e0", "action": "fill", "value": "hi" }"#),
            Ok(ViewAct::Fill("hi".to_owned()))
        );
        assert!(
            act(r#"{ "mod": "m", "ref": "e0", "action": "press" }"#)
                .unwrap_err()
                .contains("needs a `value`")
        );
        assert!(
            act(r#"{ "mod": "m", "ref": "e0", "action": "hover" }"#)
                .unwrap_err()
                .contains("no action")
        );
        assert!(
            View(Default::default())
                .call(&caller(None), "look", "{}")
                .unwrap_err()
                .contains("`tree` and `act`")
        );
    }
}
