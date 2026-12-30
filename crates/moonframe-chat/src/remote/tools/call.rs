//! A call of one of the tools: what it asks for, and what it is answered.

use {
    super::files::{self, Folder, Target},
    moonframe_providers::mcp::{self, elsewhere},
    serde_json::{Value, json},
    std::time::Instant,
};

/// The most of a window one call answers, in bytes.
const MAX_LOOK: usize = 32 * 1024;
/// The most of what a plugin is handed that the user can be asked to approve,
/// in bytes: never ask for a yes to arguments the user could not read whole.
const MAX_WORDS: usize = 2000;

/// The tools there are. None of the app's own writes or runs anything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Tool {
    // keep-sorted start block=yes
    List,
    Look,
    /// A plugin's that says it may go elsewhere, by the name it has there.
    Plugin(String),
    Read,
    // keep-sorted end
}

impl Tool {
    /// The app's own.
    const OWN: &[Self] = &[Self::Look, Self::List, Self::Read];

    pub(super) fn name(&self) -> &str {
        match self {
            Self::List => "list_folder",
            Self::Look => "look",
            Self::Plugin(name) => name,
            Self::Read => "read_file",
        }
    }

    /// The tool of that name; whether a plugin still has it is only known as
    /// it is called.
    pub(super) fn named(name: &str) -> Option<Self> {
        let own = Self::OWN.iter().find(|tool| tool.name() == name).cloned();
        own.or_else(|| elsewhere::parts(name).map(|_| Self::Plugin(name.to_owned())))
    }

    fn about(&self) -> &'static str {
        match self {
            // As its plugin lists it.
            Self::Plugin(_) => "",
            Self::List => {
                "What is in a folder of the person's own computer that they share with this chat. \
                 Without `path`: which folders those are. They may be asked first, so an answer \
                 can take minutes."
            },
            Self::Look => {
                "What the window you wrote shows on the person's computer now, one element a line, \
                 with what they typed or ticked in it, and what is wrong with it. They may be \
                 asked first, so an answer can take minutes."
            },
            Self::Read => {
                "The text of a file in a folder of the person's own computer that they share with \
                 this chat, in pages. They may be asked first, so an answer can take minutes."
            },
        }
    }

    fn takes(&self) -> Value {
        let path = json!({ "type": "string", "description": "As `list_folder` names them, starting with the shared folder: `Taxes/2025/notes.txt`" });
        match self {
            Self::List => json!({ "type": "object", "properties": { "path": path } }),
            Self::Look | Self::Plugin(_) => json!({ "type": "object", "properties": {} }),
            Self::Read => json!({
                "type": "object",
                "properties": {
                    "path": path,
                    "offset": { "type": "integer", "description": "The byte to go on from, as the page before said" },
                },
                "required": ["path"],
            }),
        }
    }
}

/// As MCP's `tools/list` lists them, with `plugins`' after the app's own.
pub(super) fn tools(plugins: Vec<elsewhere::Tool>) -> Value {
    let own = Tool::OWN.iter().map(|tool| {
        json!({
            "name": tool.name(), "description": tool.about(), "inputSchema": tool.takes(),
            "annotations": { "readOnlyHint": true, "openWorldHint": false },
        })
    });
    let plugins = plugins.into_iter().map(|tool| tool.listed);
    Value::Array(own.chain(plugins).collect())
}

/// What a call asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Want {
    // keep-sorted start block=yes
    Folders,
    List(Target),
    Look,
    /// A plugin's tool, and what it is given.
    Plugin(String, Value),
    Read(Target, u64),
    // keep-sorted end
}

impl Want {
    /// What `params`, a request's, ask for, where `folders` are shared.
    pub(super) fn of(params: &Value, folders: &[Folder]) -> Result<Self, String> {
        let name = params["name"].as_str().unwrap_or_default();
        let tool = Tool::named(name).ok_or("There is no such tool.")?;
        let args = &params["arguments"];
        let path = args["path"].as_str().filter(|path| !path.is_empty());
        Ok(match (tool, path) {
            (Tool::Look, _) => Self::Look,
            (Tool::Plugin(name), _) => Self::Plugin(name, args.clone()),
            (Tool::List, None) => Self::Folders,
            (Tool::List, Some(path)) => Self::List(files::find(folders, path)?),
            (Tool::Read, Some(path)) => {
                let offset = args["offset"].as_u64().unwrap_or(0);
                Self::Read(files::find(folders, path)?, offset)
            },
            (Tool::Read, None) => return Err("Which file? Give its `path`.".to_owned()),
        })
    }

    pub(super) fn tool(&self) -> Tool {
        match self {
            Self::Folders | Self::List(_) => Tool::List,
            Self::Look => Tool::Look,
            Self::Plugin(name, _) => Tool::Plugin(name.clone()),
            Self::Read(..) => Tool::Read,
        }
    }

    /// Where on this computer it would read, for the user.
    pub(super) fn path(&self) -> Option<String> {
        match self {
            Self::List(target) | Self::Read(target, _) => Some(target.path.display().to_string()),
            Self::Folders | Self::Look | Self::Plugin(..) => None,
        }
    }

    /// What it hands a plugin, whole, for the user. Never truncated: calls
    /// past [`MAX_WORDS`] are refused when approval is needed.
    fn words(&self) -> Option<String> {
        let Self::Plugin(_, args) = self else {
            return None;
        };
        let words = match args {
            Value::Null => String::new(),
            Value::Object(map) => map
                .iter()
                .map(|(key, value)| {
                    let value = value
                        .as_str()
                        .map_or_else(|| value.to_string(), str::to_owned);
                    format!("{key}: {value}")
                })
                .collect::<Vec<_>>()
                .join("\n"),
            other => other.to_string(),
        };
        (!words.is_empty()).then_some(words)
    }

    /// Whether what this passes a plugin is too long to show the user whole.
    pub(super) fn too_long(&self) -> bool {
        self.words().is_some_and(|words| words.len() > MAX_WORDS)
    }

    /// Does it, for the chat `from`. `shown` is the mod of its window. It reads
    /// files and waits on the app's window: never for the provider's own thread.
    pub(super) fn answer(
        &self,
        folders: &[Folder],
        shown: Option<&str>,
        from: &elsewhere::From,
    ) -> Result<String, String> {
        match self {
            Self::Folders => Ok(files::names(folders)),
            Self::List(target) => files::list(folders, target),
            Self::Look => {
                let shown = shown.ok_or("There is no window yet: write main.luau first.")?;
                let mut text = mcp::look(shown)?;
                if text.len() > MAX_LOOK {
                    text.truncate(text.floor_char_boundary(MAX_LOOK));
                    text.push_str("\n[cut here]");
                }
                Ok(text)
            },
            Self::Plugin(name, args) => elsewhere::call(from, name, args),
            Self::Read(target, offset) => files::read(target, *offset),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Stands {
    // keep-sorted start
    /// Answered; sent once there is a connection.
    Done(String),
    Running,
    /// For the user, unless they allowed its tool in the chat.
    Waiting,
    // keep-sorted end
}

/// A call that came in, until its answer is sent.
#[derive(Debug)]
pub(super) struct Call {
    /// Which it is, for the user's answer.
    pub(super) id: u64,
    /// What the server there calls it.
    pub(super) name: String,
    /// The id its request has.
    request: Value,
    /// The arguments it came with, looked at again as it is answered.
    pub(super) params: Value,
    pub(super) want: Want,
    pub(super) stands: Stands,
    /// The user allowed this one.
    pub(super) once: bool,
    pub(super) since: Instant,
}

impl Call {
    /// The call `name`, whose request is `line`. One that can't be answered is
    /// done already, and says why; `None` for what is no call at all.
    ///
    /// `plugins` tells which tools plugins have now; asked only for a call of
    /// one, as it waits on the app's window.
    pub(super) fn read(
        (id, name): (u64, &str),
        line: &str,
        folders: &[Folder],
        plugins: impl FnOnce() -> Vec<elsewhere::Tool>,
    ) -> Option<Self> {
        let request: Value = serde_json::from_str(line).ok()?;
        let params = request["params"].clone();
        let (want, refused) = match Want::of(&params, folders) {
            Ok(want) => (want, None),
            Err(why) => (Want::Folders, Some(why)),
        };
        let mut call = Self {
            id,
            name: name.to_owned(),
            request: request["id"].clone(),
            params,
            want,
            stands: Stands::Waiting,
            once: false,
            since: Instant::now(),
        };
        if let Some(why) = refused {
            call.done(Err(why));
        }
        // The user lets agents use this plugin's tools without asking.
        if let Want::Plugin(name, _) = &call.want {
            match plugins().iter().find(|tool| tool.name == *name) {
                Some(tool) => call.once = tool.unasked,
                None => call.done(Err("There is no such tool.".to_owned())),
            }
        }
        Some(call)
    }

    pub(super) fn done(&mut self, result: Result<String, String>) {
        let (text, failed) = match result {
            Ok(text) => (text, false),
            Err(text) => (text, true),
        };
        let result = json!({ "content": [{ "type": "text", "text": text }], "isError": failed });
        let answer = json!({ "jsonrpc": "2.0", "id": self.request, "result": result });
        self.stands = Stands::Done(answer.to_string());
    }

    /// As `app.chat` shares it, while the user is asked.
    pub(super) fn shared(&self) -> Value {
        json!({
            "id": self.id, "tool": self.want.tool().name(), "path": self.want.path(),
            "words": self.want.words(),
        })
    }
}
