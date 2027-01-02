//! What a new chat may start with: the agents installed here, each with
//! the modes, models and other settings it last offered, and the settings
//! a `start` picked from them.
//!
//! The chat program remembers what each agent offered the last time it ran
//! (`agents --json`), so nothing starts an agent to ask. An agent that never
//! ran has no settings to pick yet; an older program names the agents alone.

use {
    crate::{Chats, lock, program, recording, setup},
    herdr_chat_protocol::{
        Agent, ConfigOption, Modes, OptionCategory, OptionKind, OptionValue, Setting, Settings,
        Transcript,
    },
    serde_json::{Map, Value, json},
    std::{collections::BTreeMap, sync::Arc, thread},
};

/// The order settings are applied in: the model before the settings of the
/// model, which depend on it.
const ORDER: [OptionCategory; 5] = [
    OptionCategory::Model,
    OptionCategory::ModelConfig,
    OptionCategory::ThoughtLevel,
    OptionCategory::Mode,
    OptionCategory::Other,
];

/// An agent installed here and what its last session offered.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Offer {
    pub(crate) agent: String,
    modes: Option<Modes>,
    options: Vec<ConfigOption>,
    /// What the user last picked in any chat with it, in Sheprd too: what a
    /// chat given no settings starts with.
    picked: Option<Settings>,
}

/// Commands a new chat's `/` offers, an agent; they share a publish with
/// the chats, whose room is bounded.
const COMMANDS: usize = 80;

/// Each agent's slash commands, as `app.chat.commands` shares them.
pub(crate) type Commands = BTreeMap<String, Vec<Value>>;

impl crate::State {
    /// Keeps what the agent of chat `id` offers, for a new chat with it.
    /// `said` when the agent has just told its list: an empty one then
    /// takes the kept one away, where a snapshot's may not be in yet.
    pub(crate) fn learn_commands(&mut self, id: &str, said: bool) {
        let Some(chat) = self.chat_mut(id).filter(|chat| chat.host.is_none()) else {
            return;
        };
        let Some(transcript) = &chat.transcript else {
            return;
        };
        if transcript.commands.is_empty() {
            if said {
                let agent = chat.agent.clone();
                self.dirty |= self.commands.remove(&agent).is_some();
            }
            return;
        }
        let short = |text: &str| text.chars().take(120).collect::<String>();
        let commands = (transcript.commands.iter().take(COMMANDS))
            .map(|command| {
                json!({
                    "name": command.name.trim_start_matches('/'),
                    "description": short(&command.description),
                    "hint": command.hint.as_deref().map(short),
                })
            })
            .collect();
        let agent = chat.agent.clone();
        self.commands.insert(agent, commands);
        self.dirty = true;
    }
}

/// The agents in what the program's `agents --json` printed: one JSON
/// object, or from a program that does not know `--json` a name a line.
pub(crate) fn parse(output: &str) -> Vec<Offer> {
    let names_one = |name: &str| !name.is_empty() && name.len() <= 32;
    if let Ok(listed) = serde_json::from_str::<Value>(output) {
        let agents = listed.get("agents").and_then(Value::as_array);
        return agents
            .into_iter()
            .flatten()
            .filter_map(offer)
            .filter(|offer| names_one(&offer.agent))
            .collect();
    }
    output
        .lines()
        .map(str::trim)
        .filter(|name| names_one(name))
        .map(|name| Offer {
            agent: moonframe_chat_view::agent_id(name).to_owned(),
            ..Offer::default()
        })
        .collect()
}

/// One agent; a setting this version cannot read is left out alone.
fn offer(listed: &Value) -> Option<Offer> {
    Some(Offer {
        agent: moonframe_chat_view::agent_id(listed.get("agent")?.as_str()?).to_owned(),
        modes: listed
            .get("modes")
            .and_then(|modes| serde_json::from_value(modes.clone()).ok()),
        options: listed
            .get("options")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|option| serde_json::from_value(option.clone()).ok())
            .collect(),
        picked: listed
            .get("picked")
            .and_then(|picked| serde_json::from_value(picked.clone()).ok()),
    })
}

/// The modes in which an agent asks before it goes further than the files of
/// its folder, the one to start in first: that asks before each change too,
/// and the user may pick one that edits unasked (Codex's `auto` also runs
/// commands, in its sandbox). Only what is known to ask is here: Pi has no
/// approvals at all, and Codex's `configured` is whatever its own settings say.
const ASKING: &[(&str, &[&str])] = &[
    // keep-sorted start
    ("claude", &["default", "plan", "acceptEdits"]),
    ("codex", &["read-only", "auto"]),
    ("gemini", &["default", "plan", "autoEdit"]),
    // keep-sorted end
];

fn asking(agent: &str) -> &'static [&'static str] {
    let known = ASKING.iter().find(|(name, _)| *name == agent);
    known.map_or(&[], |(_, modes)| modes)
}

/// Whether `agent` is known to ask in the mode `transcript` says it is in.
/// One that names no mode, or another, is not.
pub(crate) fn asks_first(agent: &str, transcript: &Transcript) -> bool {
    let mode = match &transcript.modes {
        Some(modes) => Some(&modes.current),
        None => transcript
            .option(OptionCategory::Mode)
            .and_then(|option| match &option.kind {
                OptionKind::Select { current, .. } => Some(current),
                OptionKind::Toggle { .. } => None,
            }),
    };
    !transcript.auto_accept && mode.is_some_and(|mode| asking(agent).contains(&mode.as_str()))
}

/// Has `start` open a chat with `agent` in a mode in which it asks, as nobody
/// is there to pick one; false when it has none. Agents have their modes as
/// such, or as a setting.
pub(crate) fn ask_first(start: &mut Value, agent: &str, offers: &[Offer]) -> bool {
    // Never one that edits unasked: only the user picks that.
    let strict = asking(agent).first().copied();
    let first = |ids: &[&str]| strict.filter(|id| ids.contains(id));
    let offer = offers.iter().find(|offer| offer.agent == agent);
    if let Some(modes) = offer.and_then(|offer| offer.modes.as_ref()) {
        let ids: Vec<&str> = modes.available.iter().map(|mode| &*mode.id).collect();
        let Some(mode) = first(&ids) else {
            return false;
        };
        start["mode"] = json!(mode);
        return true;
    }
    let setting = offer.and_then(|offer| {
        let mut options = offer.options.iter();
        options.find(|option| option.category == OptionCategory::Mode)
    });
    if let Some(option) = setting {
        let OptionKind::Select { choices, .. } = &option.kind else {
            return false;
        };
        let ids: Vec<&str> = choices.iter().map(|choice| &*choice.id).collect();
        let Some(mode) = first(&ids) else {
            return false;
        };
        start["settings"] = json!({ option.id.clone(): mode });
        return true;
    }
    // Its modes are not known before it ever ran.
    let Some(mode) = strict else {
        return false;
    };
    start["mode"] = json!(mode);
    true
}

impl Offer {
    pub(crate) fn has_models(&self) -> bool {
        self.options.iter().any(|option| {
            option.category == OptionCategory::Model
                && matches!(&option.kind, OptionKind::Select { choices,.. } if !choices.is_empty())
        })
    }

    fn picked(&self, option: &ConfigOption) -> Option<&OptionValue> {
        self.picked
            .as_ref()?
            .options
            .iter()
            .find(|setting| setting.id == option.id && option.accepts(&setting.value))
            .map(|setting| &setting.value)
    }

    /// The pickers of a chat with it that has not started, in the shape of a
    /// running chat's, showing what it would start with.
    fn controls(&self) -> Value {
        let mut modes = self.modes.clone();
        if let Some(modes) = &mut modes
            && let Some(picked) = self.picked.as_ref().and_then(|picked| picked.mode.as_ref())
            && modes.available.iter().any(|mode| &mode.id == picked)
        {
            modes.current.clone_from(picked);
        }
        let options = self
            .options
            .iter()
            // The built-in agent also advertises its tool policy at startup.
            .filter(|option| option.category != OptionCategory::Other
                || (self.agent == "moltis" && option.id == "tools"))
            .cloned()
            .map(|mut option| {
                let picked = self.picked(&option).cloned();
                match (&mut option.kind, picked) {
                    (OptionKind::Select { current, .. }, Some(OptionValue::Choice { id })) => {
                        *current = id;
                    },
                    (OptionKind::Toggle { current }, Some(OptionValue::Toggle { value })) => {
                        *current = value;
                    },
                    _ => {},
                }
                // The inventory can be longer than a Simple picker. Keep the
                // current destination selectable even at the end of the list.
                if self.agent == "moltis" && option.category == OptionCategory::Model
                    && let OptionKind::Select { current, choices } = &mut option.kind
                    && choices.len() > moonframe_chat_view::Limits::FULL.choices
                    && let Some(i) = choices.iter().position(|c| c.id == *current)
                    && i >= moonframe_chat_view::Limits::FULL.choices
                {
                    choices.swap(0, i);
                }
                option
            })
            .collect();
        let mut controls = moonframe_chat_view::controls(modes, options);
        if self.agent == "moltis" {
            crate::models::refresh::label(controls.model.as_mut());
        }
        let mut controls = serde_json::to_value(controls).unwrap_or_else(|_| json!({}));
        let known = self.agent.parse::<Agent>().map(Agent::display_name);
        controls["name"] = json!(moonframe_chat_view::agent_label(
            known.unwrap_or(&self.agent)
        ));
        controls
    }
}

/// `app.chat.controls`: each agent's pickers, by its name.
pub(crate) fn controls(offers: &[Offer]) -> Value {
    let controls: Map<String, Value> = offers
        .iter()
        .map(|offer| (offer.agent.clone(), offer.controls()))
        .collect();
    Value::Object(controls)
}

/// The worker receives the encoded options. Keep the explicit destination
/// separately until the live worker confirms where the first prompt will go.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Launch {
    pub(crate) encoded: String,
    pub(crate) pin: Option<String>,
}

/// The settings `start` asks `agent` to open with, encoded for the program:
/// `mode`, `settings = { [id] = value }` and `auto_accept`. None when it
/// names none, as the program then applies the user's last picks itself;
/// given some, it applies those alone, so the last picks are put in too.
pub(crate) fn settings(
    start: &Value,
    agent: &str,
    offers: &[Offer],
) -> Result<Option<Launch>, String> {
    let mode = start.get("mode").and_then(Value::as_str);
    let auto_accept = start.get("auto_accept").and_then(Value::as_bool) == Some(true);
    let mut asked: Vec<Setting> = Vec::new();
    for (id, value) in start
        .get("settings")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        let value = match value {
            Value::String(id) => OptionValue::Choice { id: id.clone() },
            Value::Bool(value) => OptionValue::Toggle { value: *value },
            _ => return Err(format!("setting `{id}` takes a choice's id or a boolean")),
        };
        asked.push(Setting {
            id: id.clone(),
            value,
        });
    }
    let offer = offers.iter().find(|offer| offer.agent == agent);
    if agent == "moltis" && offer.is_none() {
        return Err(crate::models::availability::UNAVAILABLE.into());
    }
    if agent == "moltis" && !offer.is_some_and(Offer::has_models) && !start["load"].is_string() {
        return Err("Connect a model in Settings before starting Lumen.".into());
    }
    // Pin the actual inventory choice shown in the composer. A concurrent
    // default change must not redirect this prompt to a different endpoint.
    if agent == "moltis"
        && !start["load"].is_string()
        && !asked.iter().any(|setting| setting.id == "model")
    {
        let offer = offer.ok_or("Choose a model before starting Lumen.")?;
        let option = offer
            .options
            .iter()
            .find(|o| o.id == "model" && o.category == OptionCategory::Model)
            .ok_or("Choose a model before starting Lumen.")?;
        let OptionKind::Select { current, .. } = &option.kind else {
            return Err("Choose a model before starting Lumen.".into());
        };
        let value = offer
            .picked(option)
            .cloned()
            .unwrap_or_else(|| OptionValue::Choice {
                id: current.clone(),
            });
        asked.push(Setting {
            id: option.id.clone(),
            value,
        });
    }
    if mode.is_none() && !auto_accept && asked.is_empty() {
        return Ok(None);
    }
    let known = offer.map_or(&[][..], |offer| &offer.options);
    // Sheprd skips unknown choices. A removed provider must never
    // silently send this draft to another provider's default.
    let mut pin = None;
    if agent == "moltis"
        && let Some(model) = asked.iter().find(|setting| setting.id == "model")
    {
        let OptionValue::Choice { id } = &model.value else {
            return Err("Choose a model before starting Lumen.".into());
        };
        if id.is_empty()
            || !known
                .iter()
                .any(|option| option.id == model.id && option.accepts(&model.value))
        {
            return Err("That model is no longer available. Choose another model.".into());
        }
        if !start["load"].is_string() {
            pin = Some(id.clone());
        }
    }
    for option in known {
        if !asked.iter().any(|setting| setting.id == option.id)
            && let Some(value) = offer.and_then(|offer| offer.picked(option))
        {
            asked.push(Setting {
                id: option.id.clone(),
                value: value.clone(),
            });
        }
    }
    // One the agent does not list goes last; the program skips what the
    // session turns out not to take.
    asked.sort_by_key(|setting| {
        let option = known.iter().find(|option| option.id == setting.id);
        option
            .and_then(|option| ORDER.iter().position(|of| *of == option.category))
            .unwrap_or(ORDER.len())
    });
    let picked = offer.and_then(|offer| offer.picked.as_ref());
    Settings {
        agent: agent.to_owned(),
        auto_accept,
        mode: mode
            .map(str::to_owned)
            .or_else(|| picked.and_then(|picked| picked.mode.clone())),
        // The model picked is among `options`.
        model: None,
        options: asked,
    }
    .encode()
    .map(|encoded| Some(Launch { encoded, pin }))
    .map_err(|error| error.to_string())
}

impl Chats {
    /// Asks the program, on a thread, which agents are installed and what
    /// they offer.
    pub(crate) fn look_for_agents(&self, host: &moonframe_providers::Handle) {
        let offers_mockup = self.fixture.is_some();
        let Some(program) = self.program.clone() else {
            return;
        };
        let shared = Arc::clone(&self.state);
        let path = self.path.clone();
        let host = host.clone();
        let (look, tools, wants_used) = {
            let mut state = lock(&shared);
            // Shown only while no agent is known: this runs at every draft.
            state.dirty |= state.agents.is_empty();
            let wants_used = !offers_mockup && state.wants_used();
            (state.setup.look(), state.setup.tools, wants_used)
        };
        let spawned = thread::Builder::new()
            .name("chat-agents".to_owned())
            .spawn(move || {
                let installable = setup::installable(tools, &path);
                // Both before the agents are shared, so the default does not
                // change as the user looks at it.
                let (offers, used) = thread::scope(|scope| {
                    let used = wants_used.then(|| scope.spawn(tools.used));
                    let offers = program::agents(&program, &path);
                    // Without them, as if none was used.
                    let used = used.map(|used| used.join().unwrap_or_default());
                    (offers, used)
                });
                let Some(offers) = offers else {
                    // Those known stay: it could not tell they went.
                    let mut state = lock(&shared);
                    state.settle_default(used, &[]);
                    state.dirty |= state.setup.looked(look, None, installable);
                    drop(state);
                    host.wake();
                    return;
                };
                let mut agents: Vec<String> =
                    offers.iter().map(|offer| offer.agent.clone()).collect();
                if offers_mockup {
                    agents.push(recording::AGENT.into());
                }
                let mut state = lock(&shared);
                // A newer inventory may already reflect a provider edit.
                if state.setup.superseded(look) {
                    return;
                }
                let mut told = state.setup.looked(look, Some(&agents), installable);
                if state.settle_default(used, &agents) {
                    state.unsaved = true;
                    told = true;
                }
                state.dirty |= told;
                if state.agents == agents && state.offers == offers {
                    drop(state);
                    if told {
                        host.wake();
                    }
                    return;
                }
                state.controls =
                    moonframe_providers::from_json(&controls(&offers)).unwrap_or_default();
                let available = state.moltis_available();
                state.agents = agents;
                state.offers = offers;
                if state.moltis_available() != available {
                    state.update_moltis_access(&host);
                }
                state.dirty = true;
                drop(state);
                host.wake();
            });
        if let Err(error) = spawned {
            tracing::warn!("chat: agents are not looked for: {error}");
            let mut state = lock(&self.state);
            state.dirty |= state.setup.looked(look, None, Vec::new());
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod bench;
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
