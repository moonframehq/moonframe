//! The tools a mod gives the agents of the user's chats (`agents.tools`):
//! each named, with what it takes, under the plugin's own name. A call
//! reaches `update` as `{ tool, args, call }`, and the mod answers it with
//! `app:answer`.

use {
    crate::{
        Data, Error,
        read::{Cx, Fields, Read, is_table_like},
    },
    mlua::Value,
    std::collections::BTreeMap,
};

/// Longest name of a tool or of what one takes: some models' services refuse
/// longer ones, once the plugin's name is before it.
const MAX_NAME: usize = 32;
/// Most tools one mod gives, and a plugin's mods together, and most each takes.
pub(crate) const MAX_TOOLS: usize = 20;
const MAX_TAKES: usize = 16;
/// Most characters in the names and descriptions of one mod's tools, and of a
/// plugin's mods together: every chat pays for them, as for
/// [`crate::MAX_BRIEF`].
pub(crate) const MAX_WORDS: usize = 8000;

/// What kind of value a tool takes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AgentToolKind {
    #[default]
    Text,
    Number,
    Flag,
}

impl AgentToolKind {
    /// Its name in Luau, which is JSON Schema's too.
    pub fn name(self) -> &'static str {
        match self {
            Self::Text => "string",
            Self::Number => "number",
            Self::Flag => "boolean",
        }
    }

    fn holds(self, value: &Data) -> bool {
        match self {
            Self::Text => matches!(value, Data::String(_)),
            Self::Number => matches!(value, Data::Integer(_) | Data::Number(_)),
            Self::Flag => matches!(value, Data::Bool(_)),
        }
    }
}

/// One thing a tool takes.
#[derive(Clone, Debug, PartialEq)]
pub struct AgentToolField {
    /// What to pass, for the agent.
    pub about: String,
    pub kind: AgentToolKind,
    pub optional: bool,
}

/// A tool of a mod's for agents.
#[derive(Clone, Debug, PartialEq)]
pub struct AgentTool {
    pub name: String,
    /// What it does and when to use it, for the agent.
    pub about: String,
    pub takes: BTreeMap<String, AgentToolField>,
    /// It changes nothing.
    pub reads: bool,
    /// The app asks the user first, each time.
    pub asks: bool,
    /// The agent of a chat on another computer may be given it too, where the
    /// user turned this computer's tools on for that chat.
    pub elsewhere: bool,
}

impl AgentTool {
    /// How many characters its names and descriptions are.
    pub(crate) fn words(&self) -> usize {
        let takes = self.takes.iter();
        [&self.name, &self.about]
            .into_iter()
            .chain(takes.flat_map(|(name, field)| [name, &field.about]))
            .map(|text| text.chars().count())
            .sum()
    }

    /// `args` as the tool takes them, or what is wrong with them.
    pub(crate) fn args(&self, args: Data) -> Result<Data, String> {
        let given = match args {
            Data::Nil => BTreeMap::new(),
            Data::Map(given) => given,
            // An empty table has no keys to tell it from a list.
            Data::List(list) if list.is_empty() => BTreeMap::new(),
            _ => return Err(format!("`{}` takes named values", self.name)),
        };
        if let Some(name) = given.keys().find(|name| !self.takes.contains_key(*name)) {
            return Err(format!("`{}` takes no `{name}`", self.name));
        }
        for (name, field) in &self.takes {
            match given.get(name) {
                None | Some(Data::Nil) if field.optional => {},
                None | Some(Data::Nil) => {
                    return Err(format!("`{}` needs `{name}`: {}", self.name, field.about));
                },
                Some(value) if !field.kind.holds(value) => {
                    let kind = field.kind.name();
                    return Err(format!("`{}`: `{name}` is a {kind}", self.name));
                },
                Some(_) => {},
            }
        }
        Ok(Data::Map(given))
    }
}

/// `tools`, all of one mod's, if every chat can be given them.
pub(super) fn given(tools: Vec<AgentTool>, cx: &Cx) -> Result<Vec<AgentTool>, Error> {
    if tools.len() > MAX_TOOLS {
        return Err(cx.fail(format!("tools: up to {MAX_TOOLS}, not {}", tools.len())));
    }
    let mut words = 0;
    for (index, tool) in tools.iter().enumerate() {
        if tools[..index].iter().any(|one| one.name == tool.name) {
            return Err(cx.fail(format!("tools: two are named `{}`", tool.name)));
        }
        words += tool.words();
    }
    if words > MAX_WORDS {
        return Err(cx.fail(format!(
            "tools: their names and descriptions are {words} characters, which every chat pays \
             for; up to {MAX_WORDS}"
        )));
    }
    Ok(tools)
}

fn named(name: &str, cx: &Cx) -> Result<(), Error> {
    let plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_';
    if name.is_empty() || name.len() > MAX_NAME || !name.bytes().all(plain) {
        return Err(cx.fail(format!(
            "`{name}`: named in a-z, 0-9 and _, up to {MAX_NAME}"
        )));
    }
    Ok(())
}

impl Read for AgentToolKind {
    fn read(value: &Value, cx: &Cx) -> Result<Self, Error> {
        match String::read(value, cx)?.as_str() {
            "string" => Ok(Self::Text),
            "number" => Ok(Self::Number),
            "boolean" => Ok(Self::Flag),
            other => Err(cx.fail(format!(
                "`{other}` is not a type; it is string, number or boolean"
            ))),
        }
    }
}

/// What to pass, in words, or a table that also says its type.
impl Read for AgentToolField {
    fn read(value: &Value, cx: &Cx) -> Result<Self, Error> {
        if !is_table_like(value) {
            return Ok(Self {
                about: String::read(value, cx)?,
                kind: AgentToolKind::default(),
                optional: false,
            });
        }
        let fields = Fields::read(value, cx, &[&["about", "type", "optional"]])?;
        Ok(Self {
            about: fields.need("about")?,
            kind: fields.get("type")?.unwrap_or_default(),
            optional: fields.get("optional")?.unwrap_or(false),
        })
    }
}

impl Read for AgentTool {
    fn read(value: &Value, cx: &Cx) -> Result<Self, Error> {
        let fields = Fields::read(value, cx, &[&[
            "name",
            "about",
            "takes",
            "reads",
            "asks",
            "elsewhere",
        ]])?;
        let name: String = fields.need("name")?;
        named(&name, &cx.key("name"))?;
        let takes: BTreeMap<String, AgentToolField> = fields.get("takes")?.unwrap_or_default();
        if takes.len() > MAX_TAKES {
            return Err(cx.fail(format!("takes: up to {MAX_TAKES}, not {}", takes.len())));
        }
        for field in takes.keys() {
            named(field, &cx.key("takes"))?;
        }
        Ok(Self {
            name,
            about: fields.need("about")?,
            takes,
            reads: fields.get("reads")?.unwrap_or(false),
            asks: fields.get("asks")?.unwrap_or(false),
            elsewhere: fields.get("elsewhere")?.unwrap_or(false),
        })
    }
}
