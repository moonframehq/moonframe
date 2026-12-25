//! A call of one of the tools: what it asks for, and what it is answered.

use {
    super::files::{self, Folder, Target},
    moonframe_providers::mcp,
    serde_json::{Value, json},
    std::time::Instant,
};

/// The most of a window one call answers, in bytes.
const MAX_LOOK: usize = 32 * 1024;

/// The tools there are. None writes or runs anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tool {
    // keep-sorted start
    List,
    Look,
    Read,
    // keep-sorted end
}

impl Tool {
    const ALL: &[Self] = &[Self::Look, Self::List, Self::Read];

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::List => "list_folder",
            Self::Look => "look",
            Self::Read => "read_file",
        }
    }

    pub(super) fn named(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|tool| tool.name() == name)
    }

    fn about(self) -> &'static str {
        match self {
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

    fn takes(self) -> Value {
        let path = json!({ "type": "string", "description": "As `list_folder` names them, starting with the shared folder: `Taxes/2025/notes.txt`" });
        match self {
            Self::List => json!({ "type": "object", "properties": { "path": path } }),
            Self::Look => json!({ "type": "object", "properties": {} }),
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

/// As MCP's `tools/list` lists them.
pub(super) fn tools() -> Value {
    let tools = Tool::ALL.iter().map(|tool| {
        json!({
            "name": tool.name(), "description": tool.about(), "inputSchema": tool.takes(),
            "annotations": { "readOnlyHint": true, "openWorldHint": false },
        })
    });
    Value::Array(tools.collect())
}

/// What a call asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Want {
    // keep-sorted start
    Folders,
    List(Target),
    Look,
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
            Self::Read(..) => Tool::Read,
        }
    }

    /// Where on this computer it would read, for the user.
    pub(super) fn path(&self) -> Option<String> {
        match self {
            Self::List(target) | Self::Read(target, _) => Some(target.path.display().to_string()),
            Self::Folders | Self::Look => None,
        }
    }

    /// Does it. `shown` is the mod of the chat's window. It reads files and
    /// waits on the app's window: never for the provider's own thread.
    pub(super) fn answer(&self, folders: &[Folder], shown: Option<&str>) -> Result<String, String> {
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
    pub(super) fn read(id: u64, name: &str, line: &str, folders: &[Folder]) -> Option<Self> {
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
        json!({ "id": self.id, "tool": self.want.tool().name(), "path": self.want.path() })
    }
}
