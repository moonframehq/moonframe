//! What a mod lets agents do with it, as its `agents` says: read and use
//! its view, run its commands, and read what it tells. A mod that says
//! nothing offers nothing, so the buttons that answer an agent's own
//! questions stay the user's.

use {
    super::{
        AppData, Lens, Module,
        agent_tools::{self, AgentTool},
    },
    crate::{
        Data, Error,
        read::{Cx, Fields, Read},
    },
    mlua::{Function, Value},
    std::rc::Rc,
};

/// One thing an agent may ask of a mod.
#[derive(Clone, Debug, PartialEq)]
pub struct AgentCommand {
    pub name: String,
    /// What it does and when to use it, for the agent.
    pub about: String,
    /// Sent to the mod's `update`.
    pub msg: Data,
    /// What the agent passes with it, in words, when it takes something:
    /// `msg` arrives with it as a field's `change` does, in `value`.
    pub value: Option<String>,
    /// The app asks the user first, each time: it deletes, sends or spends.
    pub asks: bool,
}

/// A mod's `agents`: `true`, or a table of what it offers.
#[derive(Clone, Default)]
pub(crate) struct Agents {
    /// Its view is read and used as a person would.
    pub(crate) view: bool,
    /// `view = "ask"`: they see its controls and point at them, but the user
    /// is asked before each act, except on a control with `asks = false`.
    pub(crate) asks: bool,
    /// `view = "point"`: they see its controls and point at them, and that is
    /// all: whatever is done there, the user does.
    pub(crate) points: bool,
    pub(crate) commands: Vec<AgentCommand>,
    /// They may turn the app's plugins on and off, and change them: the
    /// shell's to say.
    pub(crate) plugins: bool,
    /// What the agents of every chat are given, by name.
    pub(crate) tools: Vec<AgentTool>,
    /// `tells(state, app)`: what an agent should know, as data.
    tells: Option<Function>,
    /// `question(state, app, command, value)`: what to ask the user before
    /// a command that asks, in words that name what it is about.
    question: Option<Function>,
}

/// [`Agents`] with no VM handle, to compare one load's with another's.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Contract {
    view: bool,
    asks: bool,
    points: bool,
    commands: Vec<AgentCommand>,
    plugins: bool,
    tools: Vec<AgentTool>,
    tells: bool,
    question: bool,
}

/// Why a guarded mod is refused that [`Agents::opens`] its view.
pub(super) const GUARDED: &str = "agents: a guarded mod offers commands, not its view, unless as `view = \"ask\"` or `\"point\"`";

impl Agents {
    /// Its view is used with nobody asked.
    pub(crate) fn opens(&self) -> bool {
        self.view && !self.asks && !self.points
    }

    pub(super) fn contract(&self) -> Contract {
        Contract {
            view: self.view,
            asks: self.asks,
            points: self.points,
            commands: self.commands.clone(),
            plugins: self.plugins,
            tools: self.tools.clone(),
            tells: self.tells.is_some(),
            question: self.question.is_some(),
        }
    }
}

impl Read for AgentCommand {
    fn read(value: &Value, cx: &Cx) -> Result<Self, Error> {
        let fields = Fields::read(value, cx, &[&["name", "about", "msg", "value", "asks"]])?;
        let name: String = fields.need("name")?;
        if name.is_empty()
            || !name
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
        {
            return Err(cx.fail("name: a command is named in a-z, 0-9 and _"));
        }
        Ok(Self {
            name,
            about: fields.need("about")?,
            msg: fields.need("msg")?,
            value: fields.get("value")?,
            asks: fields.get("asks")?.unwrap_or(false),
        })
    }
}

impl Read for Agents {
    fn read(value: &Value, cx: &Cx) -> Result<Self, Error> {
        if let Value::Boolean(view) = value {
            return Ok(Self {
                view: *view,
                ..Self::default()
            });
        }
        let fields = Fields::read(value, cx, &[&[
            "view", "commands", "plugins", "tools", "tells", "question",
        ]])?;
        let commands: Vec<AgentCommand> = fields.get("commands")?.unwrap_or_default();
        for (index, command) in commands.iter().enumerate() {
            if commands[..index].iter().any(|one| one.name == command.name) {
                return Err(cx.fail(format!("commands: two are named `{}`", command.name)));
            }
        }
        let tools = agent_tools::given(fields.get("tools")?.unwrap_or_default(), cx)?;
        let says = |how: &Value, word: &str| {
            how.as_string()
                .and_then(|how| how.to_str().ok())
                .is_some_and(|how| how == word)
        };
        let (view, asks, points) = match fields.raw("view") {
            None | Some(Value::Nil) => (false, false, false),
            Some(Value::Boolean(view)) => (*view, false, false),
            Some(how) if says(how, "ask") => (true, true, false),
            Some(how) if says(how, "point") => (true, false, true),
            Some(_) => {
                return Err(cx.fail("view: expected true, false, \"ask\" or \"point\""));
            },
        };
        Ok(Self {
            view,
            asks,
            points,
            commands,
            plugins: fields.get("plugins")?.unwrap_or(false),
            tools,
            tells: fields.get("tells")?,
            question: fields.get("question")?,
        })
    }
}

impl Module {
    /// What it offers agents, if anything.
    pub(crate) fn agents(&self) -> Option<&Agents> {
        self.definition.agents.as_ref()
    }

    /// What it tells agents now; nil when it tells nothing. It sees `app`
    /// through a lens of its own, so asking never changes what its view is
    /// drawn again for.
    pub(crate) fn tells(&self, app: &Rc<AppData>) -> Result<Data, Error> {
        let Some(tells) = self.agents().and_then(|agents| agents.tells.as_ref()) else {
            return Ok(Data::Nil);
        };
        self.meter.reset();
        let app = Lens::new(&self.lua, None, self.origin)?.open(&self.lua, app)?;
        let told = tells
            .call::<Value>((self.state.clone(), app))
            .inspect(|_| self.read_peaks())
            .map_err(|error| Error::from(error).context("agents.tells"))?;
        Data::read(&told).map_err(|error| error.context("agents.tells"))
    }

    /// The mod's own words for what `command` with `value` asks the user.
    pub(crate) fn question(
        &self,
        app: &Rc<AppData>,
        command: &str,
        value: Option<&str>,
    ) -> Result<Option<String>, Error> {
        let Some(question) = self.agents().and_then(|agents| agents.question.as_ref()) else {
            return Ok(None);
        };
        self.meter.reset();
        let app = Lens::new(&self.lua, None, self.origin)?.open(&self.lua, app)?;
        question
            .call((self.state.clone(), app, command, value))
            .inspect(|_| self.read_peaks())
            .map_err(|error| Error::from(error).context("agents.question"))
    }
}
