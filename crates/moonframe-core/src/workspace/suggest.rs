//! `app:suggest`: an installed package's words for the user's message box,
//! handed to the shell under the package's own name.

use {
    super::*,
    crate::{request::Suggestion, with_fields},
};

/// What the shell hears them on: `{ text, by }`.
const SUGGESTED: &str = "app/suggested";
/// How far up an instance's owners is looked.
const MAX_OWNERS: usize = 64;

impl Workspace {
    /// The messages that carry out `asked`, of the module `from`: its text to
    /// the shell, and the answer back. An error when it may not suggest, its
    /// text can't be shown, or nobody is there to take it, unless it asked
    /// for the answer.
    pub(super) fn suggest(
        &self,
        from: &str,
        asked: Suggestion,
    ) -> Result<Vec<(String, String, Data)>, Error> {
        let hears = |shell: &Module| shell.subscribes(SUGGESTED);
        let taken = self
            .suggester(from)
            .and_then(|by| {
                if self.shell.module.as_ref().is_some_and(hears) {
                    Ok(by)
                } else {
                    Err("this app has no message box to put it in")
                }
            })
            .map_err(str::to_owned)
            .and_then(|by| Ok((by, asked.text?)));
        let mut sends = Vec::new();
        let problem = match taken {
            Ok((by, text)) => {
                let value = Data::map([("text", text.into()), ("by", by.into())]);
                sends.push((
                    format!("{TOPIC}{SUGGESTED}"),
                    SHELL.to_owned(),
                    messages::topic_message(SUGGESTED, &value),
                ));
                None
            },
            Err(problem) => Some(problem),
        };
        match (asked.reply, problem) {
            (Some(reply), problem) => {
                let mut fields = BTreeMap::from([("ok".to_owned(), Data::Bool(problem.is_none()))]);
                if let Some(problem) = problem {
                    fields.insert("error".to_owned(), problem.into());
                }
                let answer = with_fields(&reply, fields);
                sends.push(("app:suggest".to_owned(), from.to_owned(), answer));
            },
            (None, Some(problem)) => {
                return Err(Error::new(format!("`app:suggest`: {problem}")));
            },
            (None, None) => {},
        }
        Ok(sends)
    }

    /// The name of the installed package that suggests as `from`: the user
    /// must allow every package it is drawn by, so none borrows another's
    /// leave.
    fn suggester(&self, from: &str) -> Result<&str, &'static str> {
        let mut name = None;
        let mut at = from;
        for _ in 0..MAX_OWNERS {
            let source = self.slot(at).and_then(Slot::source);
            match source.and_then(|source| self.roots.plugin(source)) {
                Some(plugin) if !plugin.grants.suggest => {
                    return Err(
                        "the user did not allow it: list `chats.suggest` in the package's \
                         moonframe.toml, which asks them as it is installed",
                    );
                },
                Some(plugin) => {
                    name.get_or_insert(plugin.name);
                },
                None => {},
            }
            match self.instances.get(at) {
                Some(mounted) => at = &mounted.owner,
                None => return name.ok_or("only installed packages suggest a message"),
            }
        }
        Err("it is drawn too deep")
    }
}
