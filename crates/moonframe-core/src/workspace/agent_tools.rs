//! The tools mods give the agents of the user's chats, and which mods may:
//! the app's own, and a plugin's the user allowed. Never one from the
//! user's folder, where agents write windows of their own.

use {
    super::{SHELL, Slot, Workspace},
    crate::{
        AgentTool, Brief, Data, Grants, InstanceOf, MAX_BRIEF,
        module::{
            Module,
            agent_tools::{MAX_TOOLS, MAX_WORDS},
        },
    },
    std::path::Path,
};

/// How far up what draws a copy is looked.
const MAX_OWNERS: usize = 64;

/// The tools of one mod, or of the shell.
#[derive(Clone, Debug, PartialEq)]
pub struct AgentTools {
    /// The mod.
    pub name: String,
    pub tools: Vec<AgentTool>,
    /// Agents use them without asking: the user lets them, or they are the
    /// shell's of the app itself, as its `commands` are.
    pub unasked: bool,
}

/// Permission to work a page, tied to the running modules that drew it.
/// A redraw keeps this identity, a reload or a new copy does not.
#[derive(Debug, PartialEq, Eq)]
pub struct PageAccess {
    pub owner: String,
    lineage: Vec<(u64, u64)>,
}

impl Workspace {
    /// The tools each mod gives agents, by the mods' names.
    pub fn agent_tools(&self) -> Vec<AgentTools> {
        let shell = std::iter::once((SHELL, &self.shell));
        let mods = self.mods.iter().map(|(name, slot)| (name.as_str(), slot));
        shell
            .chain(mods)
            .filter_map(|(name, slot)| {
                let tools = &slot.module.as_ref()?.agents()?.tools;
                let source = slot.source();
                let given = !tools.is_empty() && self.gives_tools(name).is_ok();
                given.then(|| AgentTools {
                    name: name.to_owned(),
                    tools: tools.clone(),
                    unasked: source
                        .is_some_and(|source| name == SHELL || self.roots.is_unasked(source)),
                })
            })
            .collect()
    }

    /// Whether a mod of the package in `folder` gives agents tools.
    pub fn gives_agents_tools(&self, folder: &Path) -> bool {
        self.mods.iter().any(|(name, slot)| {
            let agents = slot.module.as_ref().and_then(Module::agents);
            agents.is_some_and(|agents| !agents.tools.is_empty())
                && self.package_of(name) == Some(folder)
                && self.gives_tools(name).is_ok()
        })
    }

    /// The tool `tool` of the mod `name`.
    pub fn agent_tool(&self, name: &str, tool: &str) -> Result<&AgentTool, String> {
        self.gives_tools(name)?;
        self.gives(name)
            .and_then(|slot| slot.module.as_ref())
            .and_then(Module::agents)
            .and_then(|agents| agents.tools.iter().find(|one| one.name == tool))
            .ok_or_else(|| format!("`{name}` has no tool `{tool}` now"))
    }

    /// The message for the mod `name` when an agent calls `tool` with `args`:
    /// it answers `call`. `tool` is as it was looked up, which the user may
    /// have been asked about since: one that changed is refused. `asked` says
    /// they said yes, which a tool that asks is refused without.
    pub fn agent_call(
        &self,
        (name, tool): (&str, &AgentTool),
        args: Data,
        call: &str,
        asked: bool,
    ) -> Result<Data, String> {
        if self.agent_tool(name, &tool.name)? != tool {
            return Err(format!("`{}` changed on the way: look again", tool.name));
        }
        if tool.asks && !asked {
            return Err(format!("the user has to say yes to `{}` first", tool.name));
        }
        Ok(Data::map([
            ("tool", tool.name.as_str().into()),
            ("args", tool.args(args)?),
            ("call", call.into()),
        ]))
    }

    /// Only built-in tools get the chat behind the host's signed caller.
    /// Never use an identity supplied inside the tool arguments.
    pub fn link_agent_call(&self, name: &str, msg: &mut Data) {
        if name == SHELL
            || !self
                .gives(name)
                .and_then(Slot::source)
                .is_some_and(|source| self.roots.is_the_apps(source))
        {
            return;
        }
        let Data::Map(fields) = msg else {
            return;
        };
        let Some(by) = fields.get("by").and_then(Data::as_str) else {
            return;
        };
        let Some(service) = self.host_value("chat") else {
            return;
        };
        let host = fields.get("host").and_then(Data::as_str);
        let Some((chat, number)) = Self::calling_chat(service, by, host) else {
            return;
        };
        let Some(id) = chat.get("id").and_then(Data::as_str) else {
            return;
        };
        let origin = Data::map([("chat", id.into()), ("window", i64::from(number).into())]);
        fields.insert("origin".to_owned(), origin);
        if let Some(agent) = Self::agent_name(service, chat) {
            fields.insert("agent".to_owned(), agent.into());
        }
    }

    fn calling_chat<'a>(
        service: &'a Data,
        by: &str,
        host: Option<&str>,
    ) -> Option<(&'a Data, u32)> {
        let Data::List(chats) = service.get("chats")? else {
            return None;
        };
        let mut owned = chats.iter().filter(|chat| {
            chat.get("owner").and_then(Data::as_str) == Some(SHELL)
                && chat
                    .get("host")
                    .and_then(|h| h.get("name"))
                    .and_then(Data::as_str)
                    == host
        });
        if let Some(id) = by.strip_prefix("chat:").filter(|id| !id.is_empty()) {
            let chat = owned.find(|chat| chat.get("id").and_then(Data::as_str) == Some(id))?;
            return Some((chat, 0));
        }
        let number = by.strip_prefix("window-")?.parse().ok()?;
        let local = service
            .get("cwd")
            .and_then(Data::as_str)
            .map(|base| Path::new(base).join(by));
        let mut matching = owned.filter(|chat| {
            let Some(cwd) = chat.get("cwd").and_then(Data::as_str) else {
                return false;
            };
            let path = Path::new(cwd);
            if host.is_some() {
                return path.file_name().and_then(|name| name.to_str()) == Some(by);
            }
            local.as_deref() == Some(path)
        });
        let chat = matching.next()?;
        // Two remote computers can share a display name.
        matching.next().is_none().then_some((chat, number))
    }

    fn agent_name<'a>(service: &'a Data, chat: &'a Data) -> Option<&'a str> {
        // A handoff changes the current agent, not the original launch id.
        if let Some(Data::List(agents)) = chat.get("view").and_then(|view| view.get("agents"))
            && let Some(current) = agents
                .iter()
                .find(|a| a.get("current").and_then(Data::as_bool) == Some(true))
        {
            return current.get("name")?.as_str();
        }
        let id = chat.get("agent")?.as_str()?;
        service
            .get("controls")
            .and_then(|controls| controls.get(id))
            .and_then(|agent| agent.get("name"))
            .and_then(Data::as_str)
            .or(Some(id))
    }

    /// Keeps what the mod `name` tells new chats from now on, if it may
    /// (`app:brief`); none forgets it. A plugin's mods share one's length.
    pub fn brief(&mut self, name: &str, brief: Option<Brief>) -> Result<(), String> {
        self.may_brief(name)?;
        let long = |brief: &Brief| brief.text.chars().count();
        let others: usize = (self.of_its_plugin(name).filter(|other| *other != name))
            .filter_map(|other| self.mods.get(other)?.brief.as_ref().map(long))
            .sum();
        if brief
            .as_ref()
            .is_some_and(|brief| others + long(brief) > MAX_BRIEF)
        {
            return Err(format!(
                "the mods of a plugin tell new chats up to {MAX_BRIEF} characters together"
            ));
        }
        if let Some(slot) = self.mods.get_mut(name) {
            slot.brief = brief;
        }
        Ok(())
    }

    /// What each mod that may tells every new local chat (`window = false`), by name.
    pub fn briefs(&self) -> Vec<(String, String)> {
        self.briefs_of(false)
    }

    /// What each mod that may tells window-building chats alone (`window = true`), by name.
    pub fn window_briefs(&self) -> Vec<(String, String)> {
        self.briefs_of(true)
    }

    fn briefs_of(&self, window: bool) -> Vec<(String, String)> {
        self.mods
            .iter()
            .filter_map(|(name, slot)| {
                let brief = slot.brief.as_ref()?;
                (brief.window == window).then(|| (name.clone(), brief.text.clone()))
            })
            .filter(|(name, _)| self.may_brief(name).is_ok())
            .collect()
    }

    /// Whether the module `key` may work the pages it shows (`app:page`), and
    /// the mod it is, or is of. All that draw it must be allowed too, so none
    /// borrows another's leave through a copy it mounts.
    pub fn may_work_pages(&self, key: &str) -> Result<String, String> {
        self.page_access(key).map(|access| access.owner)
    }

    /// Compare again before delivering an asynchronous page reply.
    pub fn page_access(&self, key: &str) -> Result<PageAccess, String> {
        let mut of = None;
        let mut lineage = Vec::new();
        let mut at = key;
        for _ in 0..MAX_OWNERS {
            let slot = self
                .slot(at)
                .ok_or_else(|| format!("no mod named `{at}`"))?;
            self.leave(at, Some(slot), |grants| grants.pages, "pages.control")?;
            lineage.push((slot.action_lifetime(at), slot.loads));
            let Some(mounted) = self.instances.get(at) else {
                return Ok(PageAccess {
                    owner: of.unwrap_or(at).to_owned(),
                    lineage,
                });
            };
            if let InstanceOf::Mod(name) = &mounted.of {
                of.get_or_insert(name.as_str());
            }
            at = &mounted.owner;
        }
        Err("it is drawn too deep".to_owned())
    }

    fn may_brief(&self, name: &str) -> Result<(), String> {
        self.speaks(name, |grants| grants.brief, "chats.brief")
    }

    fn gives_tools(&self, name: &str) -> Result<(), String> {
        self.speaks(name, |grants| grants.tools, "chats.tools")?;
        // However many mods a plugin brings, every chat pays for all of them:
        // the first ones that fit give theirs.
        let before = self.of_its_plugin(name).filter(|other| *other <= name);
        let given = before.filter_map(|other| self.mods.get(other)?.module.as_ref()?.agents());
        let (count, words) = given
            .flat_map(|agents| &agents.tools)
            .fold((0, 0), |(count, words), tool| {
                (count + 1, words + tool.words())
            });
        if count > MAX_TOOLS || words > MAX_WORDS {
            return Err(format!(
                "the mods of its plugin give more than {MAX_TOOLS} tools, or more than \
                 {MAX_WORDS} characters about them, together"
            ));
        }
        Ok(())
    }

    /// The mods of the plugin the mod `name` is in, itself among them; none
    /// for a mod of the app's.
    fn of_its_plugin(&self, name: &str) -> impl Iterator<Item = &str> {
        let source = self.mods.get(name).and_then(|slot| slot.source());
        let source = source.filter(|source| self.roots.plugin(source).is_some());
        self.mods.iter().filter_map(move |(other, slot)| {
            let together = self.roots.together(slot.source()?, source?);
            together.then_some(other.as_str())
        })
    }

    /// The mod `name`, or the shell: never a copy of one.
    fn gives(&self, name: &str) -> Option<&Slot> {
        if name == SHELL {
            return Some(&self.shell);
        }
        self.mods.get(name)
    }

    fn speaks(
        &self,
        name: &str,
        granted: fn(&Grants) -> bool,
        permission: &str,
    ) -> Result<(), String> {
        // A copy of a mod runs with what mounted it says.
        self.leave(name, self.gives(name), granted, permission)
    }

    /// Whether the user allowed the package `slot` is from what `granted`
    /// says, or the app ships it.
    fn leave(
        &self,
        name: &str,
        slot: Option<&Slot>,
        granted: fn(&Grants) -> bool,
        permission: &str,
    ) -> Result<(), String> {
        let source = slot
            .and_then(Slot::source)
            .ok_or_else(|| format!("no mod named `{name}`"))?;
        match self.roots.plugin(source) {
            Some(plugin) if granted(&plugin.grants) => Ok(()),
            Some(_) => Err(format!(
                "the user did not allow it: list `{permission}` in the package's \
                 moonframe.toml, which asks them as it is installed"
            )),
            None if self.roots.is_the_apps(source) => Ok(()),
            None => Err("only plugins and the app's own mods may".to_owned()),
        }
    }
}
