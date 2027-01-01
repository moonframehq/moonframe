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

/// What agents may do with a mod's view: its `agents`' `view`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AgentView {
    // keep-sorted start block=yes
    /// `"ask"`: they see its controls and point at them, but the user is asked
    /// before each act, except on a control with `asks = false`.
    Ask,
    /// Nothing.
    #[default]
    Closed,
    /// `true`: it is read and used as a person would.
    Open,
    /// `"point"`: they see its controls and point at them, and that is all:
    /// whatever is done there, the user does.
    Point,
    // keep-sorted end
}

impl AgentView {
    /// They see what there is to use and no texts, as what is done there is
    /// the user's to say, or to do.
    pub fn is_guarded(self) -> bool {
        match self {
            Self::Ask | Self::Point => true,
            Self::Closed | Self::Open => false,
        }
    }
}

impl Read for AgentView {
    fn read(value: &Value, cx: &Cx) -> Result<Self, Error> {
        let word = match value {
            Value::Boolean(true) => return Ok(Self::Open),
            Value::Boolean(false) => return Ok(Self::Closed),
            Value::String(word) => word.to_str().ok(),
            _ => None,
        };
        match word.as_deref() {
            Some("ask") => Ok(Self::Ask),
            Some("point") => Ok(Self::Point),
            _ => Err(cx.fail("expected true, false, \"ask\" or \"point\"")),
        }
    }
}

/// A mod's `agents`: `true`, or a table of what it offers.
#[derive(Clone, Default)]
pub(crate) struct Agents {
    pub(crate) view: AgentView,
    pub(crate) commands: Vec<AgentCommand>,
    /// They may turn the app's plugins on and off, and change them: the
    /// shell's to say.
    pub(crate) plugins: bool,
    /// What the agents of every chat are given, by name.
    pub(crate) tools: Vec<AgentTool>,
    /// `tells(state, app)`: what an agent should know, as data.
    tells: Option<Function>,
    /// `question(state, app, command, value)`: what to ask the user before
    /// a command that asks, in words that name what it is about, and what the
    /// button that agrees says.
    question: Option<Function>,
}

/// [`Agents`] with no VM handle, to compare one load's with another's.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Contract {
    view: AgentView,
    commands: Vec<AgentCommand>,
    plugins: bool,
    tools: Vec<AgentTool>,
    tells: bool,
    question: bool,
}

/// Why a guarded mod is refused whose view is [`AgentView::Open`].
pub(super) const GUARDED: &str = "agents: a guarded mod offers commands, not its view, unless as `view = \"ask\"` or `\"point\"`";

impl Agents {
    /// Whether agents may use its view without the user's yes.
    pub(super) fn opens(&self) -> bool {
        self.view == AgentView::Open
    }

    pub(super) fn contract(&self) -> Contract {
        Contract {
            view: self.view,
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
        if matches!(value, Value::Boolean(_)) {
            return Ok(Self {
                view: AgentView::read(value, cx)?,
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
        Ok(Self {
            view: fields.get("view")?.unwrap_or_default(),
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

    /// The mod's own words for what `command` with `value` asks the user, and
    /// for the button that agrees.
    pub(crate) fn question(
        &self,
        app: &Rc<AppData>,
        command: &str,
        value: Option<&str>,
    ) -> Result<(Option<String>, Option<String>), Error> {
        let Some(question) = self.agents().and_then(|agents| agents.question.as_ref()) else {
            return Ok((None, None));
        };
        self.meter.reset();
        let app = Lens::new(&self.lua, None, self.origin)?.open(&self.lua, app)?;
        question
            .call((self.state.clone(), app, command, value))
            .inspect(|_| self.read_peaks())
            .map_err(|error| Error::from(error).context("agents.question"))
    }
}
