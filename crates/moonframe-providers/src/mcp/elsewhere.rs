//! The tools of the app's plugins that the agent of a chat on another computer
//! may be given. It gets no server of the app's: what carries its calls here
//! asks the app through this, and says which chat and computer they are from.

use {
    serde_json::Value,
    std::sync::{Arc, Mutex},
};

/// The longest name: with `mcp__their-computer__` before it, models' services
/// take no more than 64 characters.
const MAX_NAME: usize = 42;

/// A plugin's tool, for agents elsewhere.
#[derive(Clone, Debug, PartialEq)]
pub struct Tool {
    /// `<mod>__<tool>`, which no tool of the app's own is called.
    pub name: String,
    /// As MCP's `tools/list` lists it, by that name.
    pub listed: Value,
    /// The user lets agents use the plugin's tools without asking.
    pub unasked: bool,
}

/// Whose agent calls, as the app knows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct From {
    /// The window of its chat.
    pub window: String,
    /// The computer it runs on, as the user calls it.
    pub host: String,
}

type List = dyn Fn() -> Vec<Tool> + Send + Sync;
type Call = dyn Fn(&From, (&str, &str), &Value) -> Result<String, String> + Send + Sync;

#[derive(Clone)]
struct Offered {
    list: Arc<List>,
    call: Arc<Call>,
}

static OFFERED: Mutex<Option<Offered>> = Mutex::new(None);

/// What a mod's tool is called elsewhere, unless its name can't be told apart
/// from another's or is too long.
pub fn name(plugin: &str, tool: &str) -> Option<String> {
    let name = format!("{plugin}__{tool}");
    (name.len() <= MAX_NAME && parts(&name) == Some((plugin, tool))).then_some(name)
}

/// The mod and the tool that `name` is made of; none for what [`name`] never
/// makes.
pub fn parts(name: &str) -> Option<(&str, &str)> {
    let (plugin, tool) = name.split_once("__")?;
    // `___` holds two of them.
    let plain = |part: &str| !part.is_empty() && !part.contains("__");
    (plain(plugin) && plain(tool) && !tool.starts_with('_')).then_some((plugin, tool))
}

/// Sets what lists the tools and what calls one, by its mod and its name.
pub fn offer(
    list: impl Fn() -> Vec<Tool> + Send + Sync + 'static,
    call: impl Fn(&From, (&str, &str), &Value) -> Result<String, String> + Send + Sync + 'static,
) {
    if let Ok(mut offered) = OFFERED.lock() {
        *offered = Some(Offered {
            list: Arc::new(list),
            call: Arc::new(call),
        });
    }
}

fn offered() -> Option<Offered> {
    OFFERED.lock().ok()?.clone()
}

/// The tools there are now. It waits on the app's window, so it is for a
/// thread that may, and holds no lock the window takes.
pub fn tools() -> Vec<Tool> {
    offered()
        .map(|offered| (offered.list)())
        .unwrap_or_default()
}

/// Calls the tool `name` with `args`, for `from`, and waits for its answer, as
/// [`tools`] waits.
pub fn call(from: &From, name: &str, args: &Value) -> Result<String, String> {
    let offered = offered().ok_or("the app has no plugins")?;
    let of = parts(name).ok_or("There is no such tool.")?;
    (offered.call)(from, of, args)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_one_tool_s_alone() {
        assert_eq!(name("forum", "post").unwrap(), "forum__post");
        assert_eq!(parts("forum__post"), Some(("forum", "post")));
        for (plugin, tool) in [("a", "b__c"), ("a__b", "c"), ("a_", "b"), ("a", "_b")] {
            assert_eq!(name(plugin, tool), None, "{plugin} {tool}");
        }
        assert_eq!(name("a", &"b".repeat(MAX_NAME)), None);
        // Those of the app's own.
        for own in ["look", "read_file", "list_folder", "__", "a__", "__a"] {
            assert_eq!(parts(own), None, "{own}");
        }
    }
}
