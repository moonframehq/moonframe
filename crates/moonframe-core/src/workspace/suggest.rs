//! What an installed package asks of the app's chats: `app:suggest`, its
//! words for the user's message box, `app:start-chat`, a new chat that
//! starts with them, `app:keep-chat`, one that is never too old, and
//! `app:poke-chat`, one whose agent is woken. Each is handed to the shell under the package's own name, which does it.

use {
    super::*,
    crate::{
        request::{ChatAsk, ChatAskKind, Suggestion},
        roots::Grants,
        with_fields,
    },
};

/// How far up an instance's owners is looked.
const MAX_OWNERS: usize = 64;
/// The packages that may keep a chat, `{ names }`, which the shell hears as
/// it loads and as they change: what one that is gone kept is let go.
const KEEPERS: &str = "app/keepers";

/// One of the things a package may ask, once the user allowed it.
pub(super) struct Leave {
    request: &'static str,
    /// What the shell hears it on: what was asked, and `by`.
    pub(super) topic: &'static str,
    permission: &'static str,
    granted: fn(Grants) -> bool,
    /// What an app whose shell doesn't hear it lacks.
    lacks: &'static str,
    /// A package the app itself turns on may too, as it may tell new chats
    /// something (`app:brief`).
    own: bool,
}

const SUGGEST: Leave = Leave {
    request: "app:suggest",
    topic: "app/suggested",
    permission: "chats.suggest",
    granted: |grants| grants.suggest,
    lacks: "this app has no message box to put it in",
    own: false,
};
const START: Leave = Leave {
    request: "app:start-chat",
    topic: "app/start-chat",
    permission: "chats.start",
    granted: |grants| grants.start_chats,
    lacks: "this app starts no chats",
    own: false,
};
const KEEP: Leave = Leave {
    request: "app:keep-chat",
    topic: "app/keep-chat",
    permission: "chats.keep",
    granted: |grants| grants.keep_chats,
    lacks: "this app keeps no chats",
    own: false,
};
const POKE: Leave = Leave {
    request: "app:poke-chat",
    topic: "app/poke-chat",
    permission: "chats.poke",
    granted: |grants| grants.poke_chats,
    lacks: "this app wakes no chats",
    own: true,
};

pub(super) const SHOW: Leave = Leave {
    request: "app:show",
    topic: "app/show",
    // Drawing is all it takes: no permission is asked for.
    permission: "",
    granted: |_| true,
    lacks: "this app does not go to its plugins",
    own: false,
};

pub(super) type Sent = (String, String, Data);

impl Workspace {
    /// The messages that carry out `asked`, of the module `from`: its text to
    /// the shell, and the answer back. An error when it may not suggest, its
    /// text can't be shown, or nobody is there to take it, unless it asked
    /// for the answer.
    pub(super) fn suggest(&self, from: &str, asked: Suggestion) -> Result<Vec<Sent>, Error> {
        let fields = asked
            .text
            .map(|text| BTreeMap::from([("text".to_owned(), text.into())]));
        self.hand_over(from, &SUGGEST, fields, asked.reply)
    }

    /// The same for the others. `clicked`: the user's click in a view of
    /// the mod `from`, or what it draws, brought this about, and no chat was
    /// started for it yet.
    pub(super) fn ask_chats(
        &self,
        from: &str,
        asked: ChatAsk,
        clicked: bool,
    ) -> Result<Vec<Sent>, Error> {
        let (leave, fields) = match asked.kind {
            ChatAskKind::Keep => (&KEEP, asked.fields),
            ChatAskKind::Poke => (&POKE, asked.fields),
            ChatAskKind::Start => {
                let clicked = self.clicked(from, clicked);
                (&START, clicked.and(asked.fields))
            },
        };
        self.hand_over(from, leave, fields, asked.reply)
    }

    /// An agent that may use a view clicks in it too, so a click there is
    /// not known to be the user's.
    fn clicked(&self, from: &str, clicked: bool) -> Result<(), String> {
        if self.has_agent_view(from) {
            return Err(
                "agents may use this mod's view (`agents`), so a click there may not be \
                        the user's"
                    .to_owned(),
            );
        }
        if !clicked {
            return Err("only the user's own click in this mod starts a chat, one each".to_owned());
        }
        Ok(())
    }

    /// Whether agents may click in the mod `from`, or what it draws.
    pub(super) fn has_agent_view(&self, from: &str) -> bool {
        (self.agent_views().iter()).any(|view| agent_mod(view) == agent_mod(from))
    }

    pub(super) fn hand_over(
        &self,
        from: &str,
        leave: &Leave,
        fields: Result<BTreeMap<String, Data>, String>,
        reply: Option<Data>,
    ) -> Result<Vec<Sent>, Error> {
        let hears = |shell: &Module| shell.subscribes(leave.topic);
        let taken = self
            .allowed(from, leave)
            .and_then(|by| {
                if self.shell.module.as_ref().is_some_and(hears) {
                    Ok(by)
                } else {
                    Err(leave.lacks.to_owned())
                }
            })
            .and_then(|by| Ok((by, fields?)));
        let mut sends = Vec::new();
        let problem = match taken {
            Ok((by, mut fields)) => {
                fields.insert("by".to_owned(), by.into());
                sends.push((
                    format!("{TOPIC}{}", leave.topic),
                    SHELL.to_owned(),
                    messages::topic_message(leave.topic, &Data::Map(fields)),
                ));
                None
            },
            Err(problem) => Some(problem),
        };
        match (reply, problem) {
            (Some(reply), problem) => {
                let mut fields = BTreeMap::from([("ok".to_owned(), Data::Bool(problem.is_none()))]);
                if let Some(problem) = problem {
                    fields.insert("error".to_owned(), problem.into());
                }
                let answer = with_fields(&reply, fields);
                sends.push((leave.request.to_owned(), from.to_owned(), answer));
            },
            (None, Some(problem)) => {
                return Err(Error::new(format!("`{}`: {problem}", leave.request)));
            },
            (None, None) => {},
        }
        Ok(sends)
    }

    /// The name of the installed package that asks as `from`: the user must
    /// allow every package it is drawn by, so none borrows another's leave.
    fn allowed(&self, from: &str, leave: &Leave) -> Result<&str, String> {
        let mut name = None;
        let mut at = from;
        for _ in 0..MAX_OWNERS {
            let source = self.slot(at).and_then(Slot::source);
            match source.and_then(|source| self.roots.plugin(source)) {
                Some(plugin) if !(leave.granted)(plugin.grants) => {
                    return Err(format!(
                        "the user did not allow it: list `{}` in the package's \
                         moonframe.toml, which asks them as it is installed",
                        leave.permission
                    ));
                },
                Some(plugin) => {
                    name.get_or_insert(plugin.name);
                },
                None => {
                    let Some(source) = source.filter(|source| self.roots.is_the_apps(source))
                    else {
                        return Err("only installed packages may ask".to_owned());
                    };
                    if leave.own
                        && let Some(own) = self
                            .roots
                            .package_of(source)
                            .and_then(|pkg| pkg.file_name()?.to_str())
                    {
                        name.get_or_insert(own);
                    }
                },
            }
            match self.instances.get(at) {
                Some(mounted) => at = &mounted.owner,
                None => {
                    return name.ok_or_else(|| "only installed packages may ask".to_owned());
                },
            }
        }
        Err("it is drawn too deep".to_owned())
    }

    /// Who may keep a chat now, for the shell, if it wants to know.
    pub(super) fn keepers(&self) -> Option<Sent> {
        let shell = self.shell.module.as_ref()?;
        if !shell.subscribes(KEEPERS) {
            return None;
        }
        let names = (self.roots.plugins())
            .filter(|plugin| (KEEP.granted)(plugin.grants))
            .map(|plugin| plugin.name.into());
        let names = Data::List(names.collect());
        Some((
            format!("{TOPIC}{KEEPERS}"),
            SHELL.to_owned(),
            messages::topic_message(KEEPERS, &names),
        ))
    }
}
