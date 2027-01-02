//! Delivering messages: from controls to modules, between modules, to
//! providers, and through topics.

use {
    super::*,
    crate::{APP, Action, ChatAskKind, Command, WindowRequest, module::guard::Guard},
};

/// The one app request a preview may make: edits of its own fields.
const EDIT: &str = "app:edit";
/// Reaches the user's files through a provider that trusts it by name: any
/// mod may mount an instance of it, and none may drive it.
const SELF_DRIVEN: &str = crate::EXPLORER;

/// The module whose control a cascade of messages began in.
#[derive(Clone, Copy)]
struct Actor<'a> {
    name: &'a str,
    /// The user pressed it: a click, or Enter in a field. Not what typing,
    /// scrolling, resizing or an agent brings about.
    pressed: bool,
    /// Its package was turned on just now: nobody clicked in it.
    turned_on: bool,
}

impl Workspace {
    /// Who a send from `from` to `to` reaches: `parent` is the module that
    /// drew an instance, `luau:<id>` the `ui.luau` it drew, and `tabbed#main` names an instance the sender drew
    /// before an instance of the app's of that name.
    pub(crate) fn resolve(&self, from: &str, to: &str) -> String {
        if to == PARENT
            && let Some(mounted) = self.instances.get(from)
        {
            return mounted.owner.clone();
        }
        // A `ui.luau` component the sender drew, by its `id`.
        if let Some(id) = to.strip_prefix(crate::luau_mount::LOCAL) {
            return crate::luau_mount::key(from, id);
        }
        if to.contains('#') && !to.contains('/') {
            let own = format!("{from}/{to}");
            if self.instances.contains_key(&own) {
                return own;
            }
        }
        to.to_owned()
    }

    /// The module a send from `from` to `to` reaches, as delivering it
    /// would resolve it, or `None` when a preview or a received mod may not
    /// send there: what the app grants files to before sending them.
    pub fn recipient(&self, from: &str, to: &str) -> Option<String> {
        let to = self.resolve(from, to);
        (!self.kept_to_itself(from, &to)).then_some(to)
    }

    /// Whether a send from `from` to `to`, already resolved, stays unheard:
    /// a preview, and every instance it drew at any depth, keeps to itself,
    /// so no other mod, provider or topic hears it. `app:edit` touches only
    /// the sender's own fields, so a demo may edit them. A received mod
    /// ([`crate::received`]) keeps to itself too, and edits nothing: a paste
    /// it asked for would show it the clipboard.
    fn kept_to_itself(&self, from: &str, to: &str) -> bool {
        if let Some(home) = crate::received::home(from) {
            return !crate::received::reaches(home, to);
        }
        let root = self.root_owner(from);
        root.starts_with(DEMO)
            && to != from
            && to != root
            && to != EDIT
            && !self.owned_by(to, &root)
    }

    /// Runs what a control drawn by the module `from` asks for. Messages go
    /// to modules here; commands are the app's, so they are handed back.
    pub fn dispatch(&mut self, from: &str, action: &Action) -> Option<Command> {
        self.dispatch_as(from, action, false)
    }

    /// [`Workspace::dispatch`] for a control the user pressed, with a click
    /// or Enter in a field: what `app:start-chat` asks for.
    pub fn dispatch_press(&mut self, from: &str, action: &Action) -> Option<Command> {
        self.dispatch_as(from, action, true)
    }

    fn dispatch_as(&mut self, from: &str, action: &Action, pressed: bool) -> Option<Command> {
        if self.replayed.is_some() {
            return None;
        }
        if crate::luau_mount::is_key(from) {
            self.luau_control(from, action);
            return None;
        }
        match action {
            // Neither a preview nor a received mod quits or closes the app.
            Action::Command(_) if from.starts_with(DEMO) || crate::entries::is_received(from) => {
                None
            },
            Action::Command(command) => Some(*command),
            // The app runs these on the browser it keeps, and opens windows.
            Action::Browser { .. } | Action::Window(_) => None,
            Action::Send { to, msg } => {
                let actor = Actor {
                    name: from,
                    pressed,
                    turned_on: false,
                };
                let to = to.as_deref().unwrap_or(from);
                self.dispatch_message(from, to, msg.clone(), Some(actor));
                None
            },
        }
    }

    /// Delivers `msg` to the module `to`, then whatever it sends on, and
    /// draws every module again.
    pub fn send(&mut self, from: &str, to: &str, msg: Data) {
        let Some((to, msg)) = self.told_by_provider(from, to, msg) else {
            return;
        };
        self.dispatch_message(from, to, msg, None);
    }

    fn dispatch_message(&mut self, from: &str, to: &str, msg: Data, actor: Option<Actor<'_>>) {
        if self.replayed.is_some() {
            return;
        }
        if crate::luau_mount::is_key(to) {
            self.luau_message(from, to, msg);
            return;
        }
        let _span = crate::span!("message", from, to).entered();
        crate::perf::mark("send", to);
        let (started, before) = (Instant::now(), self.views_run);
        self.process_from(
            VecDeque::from([(from.to_owned(), to.to_owned(), msg)]),
            actor,
            None,
        );
        let updated = started.elapsed();
        crate::perf::mark("updated", to);
        self.settle();
        let elapsed = started.elapsed();
        crate::perf::mark("settled", to);
        crate::perf!(
            elapsed,
            "message to {to}: updated in {updated:.1?}, {} views ran in {:.1?}",
            self.views_run - before,
            elapsed - updated,
        );
    }

    /// Runs component previews and live demos only while the Components window shows them.
    pub fn show_demos(&mut self, shown: bool) {
        if shown != self.demos_shown {
            self.demos_shown = shown;
            if shown {
                if self.gallery.stale {
                    self.load_catalogue_and_demos();
                }
                self.redraw();
            }
        }
    }

    /// Delivers each message in `queue`, and what the modules send on.
    pub(super) fn process(&mut self, queue: VecDeque<(String, String, Data)>) {
        self.process_from(queue, None, None);
    }

    /// Delivers `msg` to the mod `name`, whose package was just turned on.
    /// Whether it had the app show where it is.
    pub(super) fn tell_turned_on(&mut self, name: String, msg: Data) -> bool {
        let actor = Actor {
            name: &name,
            pressed: false,
            turned_on: true,
        };
        let queue = VecDeque::from([(TOPIC.to_owned(), name.clone(), msg)]);
        self.process_from(queue, Some(actor), None)
    }

    // A local control or a checked view action enters with a real actor.
    // Initialization, provider updates, topics and host replies do not.
    // Returns whether a package had the shell show it.
    fn process_from(
        &mut self,
        mut queue: VecDeque<(String, String, Data)>,
        actor: Option<Actor<'_>>,
        publication: Option<&str>,
    ) -> bool {
        if self.replayed.is_some() {
            return false;
        }
        let pressed = actor.is_some_and(|actor| actor.pressed);
        let turned_on = actor.filter(|actor| actor.turned_on);
        let turned_on = turned_on.map(|actor| actor.name);
        let actor = actor.filter(|actor| !actor.turned_on);
        let actor = actor.map(|actor| actor.name);
        let mut showed = false;
        let mut causes = (self.trace.strong_count() != 0)
            .then(|| causal::Cascade::new(actor, publication, &self.versions, queue.len()));
        let mut menu_target = None;
        let mut started_chat = false;
        let (mut delivered, mut sent) = (0, 0);
        while let Some((from, to, msg)) = queue.pop_front() {
            sent += 1;
            if sent > MAX_SENDS {
                if let Some(slot) = self.slot_mut(&from) {
                    slot.update_error = Some(Error::new(format!(
                        "more than {MAX_SENDS} messages from one action, counting those to providers and topics"
                    )));
                }
                break;
            }
            if let Some(c) = &mut causes {
                c.advance();
            }
            let to = self.resolve(&from, &to);
            // A mod's returned send to a component it drew.
            if crate::luau_mount::is_key(&to) {
                self.luau_message(&from, &to, msg);
                continue;
            }
            if self.kept_to_itself(&from, &to) {
                continue;
            }
            if let Some(provider) = to.strip_prefix(PROVIDER) {
                let clicked =
                    || pressed && actor.is_some_and(|actor| agent_mod(actor) == agent_mod(&from));
                if let Err(error) = self.may_send(&from, provider, &msg, clicked) {
                    self.refuse(&from, error);
                    continue;
                }
                let msg = match self.checked(provider, &from, msg) {
                    Ok(msg) => msg,
                    Err(refusal) => {
                        if let Some(c) = &mut causes {
                            c.forward(queue.len(), 1);
                        }
                        queue.push_back((to, from, refusal));
                        continue;
                    },
                };
                if let Some(cascade) = &causes {
                    let index = self.outbox.len();
                    if let Some(history) = self.slot_mut(&from).and_then(|s| s.history.as_mut()) {
                        history.chain.request(index, provider, cascade.current);
                    }
                }
                self.outbox.push((provider.to_owned(), from.clone(), msg));
                continue;
            }
            if let Some(what) = to.strip_prefix(APP) {
                // Modules ask; a provider's answer or a topic's news does not.
                if from.starts_with(PROVIDER) || from.starts_with(TOPIC) {
                    continue;
                }
                let request = Request::parse(what, &msg);
                if let Ok(Request::Suggest(suggestion)) = request {
                    match self.suggest(&from, suggestion) {
                        Ok(sends) => {
                            if let Some(c) = &mut causes {
                                c.forward(queue.len(), sends.len());
                            }
                            queue.extend(sends);
                        },
                        Err(error) => self.refuse(&from, error),
                    }
                    continue;
                }
                if let Ok(Request::Chats(ask)) = request {
                    let clicked = pressed
                        && !started_chat
                        && actor.is_some_and(|actor| agent_mod(actor) == agent_mod(&from));
                    started_chat |= ask.kind == ChatAskKind::Start;
                    match self.ask_chats(&from, ask, clicked) {
                        Ok(sends) => {
                            if let Some(c) = &mut causes {
                                c.forward(queue.len(), sends.len());
                            }
                            queue.extend(sends);
                        },
                        Err(error) => self.refuse(&from, error),
                    }
                    continue;
                }
                if let Ok(Request::Show(ask)) = request {
                    let is_from = |name: &str| agent_mod(name) == agent_mod(&from);
                    let clicked = pressed && actor.is_some_and(is_from);
                    let turned_on = turned_on.is_some_and(is_from);
                    match self.show(&from, ask, clicked || turned_on, turned_on) {
                        Ok(sends) => {
                            showed |= sends.iter().any(|(_, to, _)| to == SHELL);
                            if let Some(c) = &mut causes {
                                c.forward(queue.len(), sends.len());
                            }
                            queue.extend(sends);
                        },
                        Err(error) => self.refuse(&from, error),
                    }
                    continue;
                }
                if let Ok(Request::Trail(ask)) = request {
                    let acted = actor.is_some_and(|actor| agent_mod(actor) == agent_mod(&from));
                    match self.trail(&from, ask, acted) {
                        Ok(sends) => {
                            if let Some(c) = &mut causes {
                                c.forward(queue.len(), sends.len());
                            }
                            queue.extend(sends);
                        },
                        Err(error) => self.refuse(&from, error),
                    }
                    continue;
                }
                match request {
                    Ok(mut request) => {
                        if let Request::Desktop(desktop) = &mut request {
                            if desktop.requires_gesture()
                                && actor != Some(from.as_str())
                                && menu_target.as_deref() != Some(from.as_str())
                            {
                                continue;
                            }
                            let Some(generation) = self.desktop_generation(&from) else {
                                continue;
                            };
                            desktop.bind(generation);
                        }
                        // Read now: the shell may close the window with this
                        // same message.
                        if let Request::WindowState(ask) = &mut request {
                            ask.drawn = self.drawn_states(&ask.of);
                        }
                        // What a window opens with reaches its mod now, in
                        // this cascade, so its first frame shows it.
                        if let Request::Window(WindowRequest::Open {
                            name,
                            send: Some(send),
                            ..
                        }) = &request
                        {
                            if let Some(c) = &mut causes {
                                c.forward(queue.len(), 1);
                            }
                            queue.push_back((from.clone(), name.clone(), send.clone()));
                        }
                        // The copy stays mounted from here on, so moving it
                        // to its window drops nothing.
                        if let Request::Window(WindowRequest::Pane(pane)) = &request {
                            // A preview opens no window.
                            if from.starts_with(DEMO) {
                                continue;
                            }
                            if let Err(error) = self.keep_window_pane(&from, &pane.instance) {
                                // Who asked to hear it close hears that it
                                // never opened, to show the copy elsewhere.
                                if let Some(msg) = pane.refused(&error) {
                                    if let Some(c) = &mut causes {
                                        c.forward(queue.len(), 1);
                                    }
                                    queue.push_back((from.clone(), from.clone(), msg));
                                } else if let Some(slot) = self.slot_mut(&from) {
                                    slot.update_error = Some(error);
                                }
                                continue;
                            }
                        }
                        self.requests.push((from, request));
                    },
                    Err(error) => {
                        if let Some(slot) = self.slot_mut(&from) {
                            slot.update_error = Some(error);
                        }
                    },
                }
                continue;
            }
            if let Some(topic) = to.strip_prefix(TOPIC) {
                // A scratch mod's news is heard, not kept.
                let kept = !scratch(&from);
                match self.publish(&from, topic, msg, kept) {
                    Ok(deliveries) => {
                        if let Some(c) = &mut causes {
                            c.forward(queue.len(), deliveries.len());
                        }
                        queue.extend(deliveries);
                    },
                    Err(error) => {
                        if let Some(slot) = self.slot_mut(&from) {
                            slot.update_error = Some(error);
                        }
                    },
                }
                continue;
            }
            // A desktop action must come directly from its own control, or
            // from the shell forwarding a menu choice to a single owner.
            if let Some(Data::String(action)) = msg.get("action")
                && action.starts_with("desktop.")
            {
                if actor != Some(from.as_str()) || (from != to && from != SHELL) {
                    continue;
                }
                if from == SHELL && from != to {
                    if menu_target.is_some() {
                        continue;
                    }
                    menu_target = Some(to.clone());
                }
            }
            // Only reply_desktop addresses progress or transport snapshots to a module.
            // Keep Cabinet's existing desktop.id file chooser messages intact.
            if from != "app:desktop"
                && let Some(desktop) = msg.get("desktop")
                && ["request", "op", "seq", "state", "code", "transport"]
                    .iter()
                    .any(|key| desktop.get(key).is_some())
            {
                continue;
            }
            // Only the editor's own controls, host replies and subscribed
            // topics may drive it. Another mod cannot act through its writer.
            if to == DEVTOOLS && from != DEVTOOLS && !from.starts_with(TOPIC) {
                if let Some(slot) = self.slot_mut(&from) {
                    slot.update_error =
                        Some(Error::new("only Developer tools can drive its editor"));
                }
                continue;
            }
            // Only `devtools-activity` itself (its own UI controls / host
            // replies) or `devtools` sending `"refresh"` may message
            // `devtools-activity`: prevents arbitrary loaded mods from driving
            // privileged `app:devtools` activity actions.
            if to == DEVTOOLS_ACTIVITY
                && from != DEVTOOLS_ACTIVITY
                && !(from == DEVTOOLS && msg == Data::from("refresh"))
            {
                if let Some(slot) = self.slot_mut(&from) {
                    slot.update_error = Some(Error::new(format!(
                        "`{to}` only accepts messages from itself or `{DEVTOOLS}`"
                    )));
                }
                continue;
            }
            // Only the own controls of an explorer (or host provider
            // replies) may drive it: another mod cannot send
            // `{ toggle = ... }` or `{ filter = ... }` to force
            // `provider:files` to list or size arbitrary subfolders.
            if to.split('#').next() == Some(SELF_DRIVEN)
                && from != to
                && !from.starts_with(PROVIDER)
            {
                if let Some(slot) = self.slot_mut(&from) {
                    slot.update_error =
                        Some(Error::new(format!("only `{to}` can drive its file view")));
                }
                continue;
            }
            // What arrives as `provider/`, `app/` or `shell/` topic news comes
            // from the host or the shell only: a mod cannot pass one off to another.
            if !from.starts_with(TOPIC) && forged_topic(&from, &msg) {
                if let Some(slot) = self.slot_mut(&from) {
                    slot.update_error = Some(Error::new(format!(
                        "a message to `{to}` looks like `{PROVIDER_TOPIC}`, `{APP_TOPIC}` or `{SHELL_TOPIC}` topic news, which only the app sends"
                    )));
                }
                continue;
            }
            delivered += 1;
            if delivered > MAX_MESSAGES {
                if let Some(slot) = self.slot_mut(&from) {
                    slot.update_error = Some(Error::new(format!(
                        "more than {MAX_MESSAGES} messages from one action; are mods sending in a loop?"
                    )));
                }
                break;
            }
            if self.activate(&to) {
                let catch_up = self.take_catch_up(&to);
                if !catch_up.is_empty() {
                    // Keep replay in this cascade, under the same limits.
                    // Count the triggering message only when it runs.
                    sent -= 1;
                    delivered -= 1;
                    if let Some(c) = &mut causes {
                        c.requeue(catch_up.len());
                    }
                    queue.push_front((from, to, msg));
                    for delivery in catch_up.into_iter().rev() {
                        queue.push_front(delivery);
                    }
                    continue;
                }
            }
            if !self.hears_from(&to, &from) {
                if let Some(slot) = self.slot_mut(&from) {
                    slot.update_error = Some(Error::new(format!(
                        "`{to}` is guarded: only its own mod may message it"
                    )));
                }
                continue;
            }
            let Some(Slot {
                module: Some(module),
                update_error,
                dirty,
                history,
                ..
            }) = self.slot_mut(&to)
            else {
                if let Some(slot) = self.slot_mut(&from) {
                    slot.update_error = Some(Error::new(format!("no mod named `{to}`")));
                }
                continue;
            };
            // `update` may change the state in place, so the view runs again.
            dirty.get_or_insert(ViewCause::Update);
            let started = history.as_ref().map(|_| Instant::now());
            let span = crate::span!("update", module = to.as_str()).entered();
            let updated = module.update(&msg);
            let failed = updated.is_err();
            drop(span);
            match updated {
                Ok(sends) if sends.len() > MAX_SENDS_PER_UPDATE => {
                    *update_error = Some(Error::new(format!(
                        "update sent {} messages; it may send up to {MAX_SENDS_PER_UPDATE}",
                        sends.len()
                    )));
                },
                Ok(sends) => {
                    *update_error = None;
                    if let (Some(history), Some(c)) = (history.as_mut(), causes.as_mut()) {
                        let parent = history.chain.update(c.current, true);
                        c.children(queue.len(), sends.len(), parent);
                    }
                    queue.extend(
                        sends
                            .into_iter()
                            .map(|send| (to.clone(), send.to, send.msg)),
                    );
                },
                Err(error) => *update_error = Some(error),
            }
            if let (Some(history), Some(started)) = (history, started) {
                history.record(started, ViewWork::Update, update_error.is_none(), None);
                if update_error.is_some() {
                    history
                        .chain
                        .update(causes.as_ref().and_then(|c| c.current), false);
                }
            }
            if failed {
                self.breaks.failed(&to, msg);
            }
        }
        showed
    }

    /// Whether `from` may message `to`: always, unless `to` is a `guarded`
    /// mod or a component one draws. What those send on carries that mod's
    /// name, and providers grant rights by name, so another mod that could
    /// drive them would borrow the rights. A component may be `guarded`
    /// itself, whatever draws it: only that, and what it draws, reach it
    /// or what it draws, which tells it things as its `parent`. One that is
    /// `"alone"` doesn't hear what draws it either. A `"package"` mod hears
    /// those that came with it too.
    fn hears_from(&self, to: &str, from: &str) -> bool {
        let top = |key: &str| key.split('/').next().unwrap_or(key).to_owned();
        let host = [PROVIDER, TOPIC, APP];
        if from == to || host.iter().any(|host| from.starts_with(host)) {
            return true;
        }
        let guarded = |key: &str| {
            let module = self.slot(key).and_then(|slot| slot.module.as_ref());
            module.map_or(Guard::Open, Module::guarded)
        };
        let within = |inner: &str, outer: &str| {
            let rest = inner.strip_prefix(outer);
            rest.is_some_and(|rest| rest.starts_with('/'))
        };
        // `to`, then each component it is drawn inside.
        let mut key = to;
        while let Some((owner, _)) = key.rsplit_once('/') {
            let refused = match guarded(key) {
                Guard::Open => false,
                Guard::Guarded | Guard::Package => from != owner,
                Guard::Alone => true,
            };
            if refused && from != key && !within(from, key) {
                return false;
            }
            key = owner;
        }
        let (from, to) = (top(from), top(to));
        if from == to {
            return true;
        }
        match guarded(key) {
            Guard::Open => true,
            Guard::Package => self.come_together(&from, &to),
            Guard::Guarded | Guard::Alone => false,
        }
    }

    /// Whether the mods `a` and `b` are of one package, or one app folder.
    pub(super) fn come_together(&self, a: &str, b: &str) -> bool {
        // An instance that is gone says its last words (a component's `leave`)
        // as the mod it was one of.
        let source = |name: &str| {
            let of = name.split_once('#').map_or(name, |(of, _)| of);
            (self.slot(name).or_else(|| self.slot(of))).and_then(Slot::source)
        };
        let (Some(a), Some(b)) = (source(a), source(b)) else {
            return false;
        };
        self.roots.together(a, b)
    }

    /// Delivers `value` to each module that hears the topic `name`, and
    /// keeps and saves it when `kept`.
    fn publish(
        &mut self,
        from: &str,
        name: &str,
        mut value: Data,
        kept: bool,
    ) -> Result<Vec<(String, String, Data)>, Error> {
        let plain = !name.is_empty()
            && name.len() <= MAX_TOPIC
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/' | ':'));
        if !plain || reserved(from, name) {
            return Err(Error::new(format!(
                "`topic:{name}`: a topic is 1 to {MAX_TOPIC} of a-z, A-Z, 0-9, - _ . /; provider/ topics are the providers', app/ ones the app's and shell/ ones the shell's"
            )));
        }
        // Simple's guarded shell and browser trust these two snapshots.
        // Check the publisher before either delivery or retention for replay.
        match name {
            "simple/chats" if from != SHELL => {
                return Err(Error::new("only the shell may publish simple/chats"));
            },
            "simple/stage" => {
                let region = self
                    .mods
                    .get(from)
                    .and_then(Slot::meta)
                    .and_then(|m| m.region.as_deref());
                if region != Some("stage") || scratch(from) {
                    return Err(Error::new("only a stage mod may publish simple/stage"));
                }
                let Data::Map(fields) = &mut value else {
                    return Err(Error::new("simple/stage needs a table of windows"));
                };
                fields.insert("by".to_owned(), from.into());
            },
            _ => {},
        }
        let deliveries = self.deliveries(name, &value);
        if kept {
            let module = self.slot(from).and_then(|slot| slot.module.as_ref());
            let saved = module.is_none_or(Module::is_saved);
            if let Some(persist) = &self.persist {
                if saved {
                    self.unsaved_topics.remove(name);
                    persist.save_topic(name, &value);
                } else if self.unsaved_topics.insert(name.to_owned()) {
                    // What a version of it that was saved may have left.
                    persist.save_topic(name, &Data::Nil);
                }
            }
            self.topics.insert(name.to_owned(), value);
        }
        Ok(deliveries)
    }

    /// Subscribers hear every event, but an equal snapshot can keep its
    /// shared backing and cached size estimate even when someone listens.
    pub(super) fn apply_publication(&mut self, key: &str, value: Data) {
        self.note_limits(key, &value);
        let deliveries = self.deliveries(&format!("{PROVIDER_TOPIC}{key}"), &value);
        let changed = self.host_value(key) != Some(&value);
        if changed {
            self.host.insert(key.to_owned(), SharedData::new(value));
            self.host_problems.remove(key);
            self.witness_host(key);
        }
        if changed || !deliveries.is_empty() {
            self.process_from(deliveries.into(), None, Some(key));
            self.settle();
        }
    }

    /// [`Workspace::set_host_input`] for all that was published before a
    /// window could show any of it: the views draw once, with all of it.
    pub fn set_hosts(
        &mut self,
        published: impl IntoIterator<Item = (String, Data, Option<crate::perf::ProviderInput>)>,
    ) {
        let (started, before) = (Instant::now(), self.views_run);
        let mut news = Vec::new();
        for (key, value, input) in published {
            crate::perf::mark("apply", &key);
            match input {
                Some(source) => self.versions.sources.insert(key.clone(), source),
                None => self.versions.sources.remove(&key),
            };
            self.note_limits(&key, &value);
            let deliveries = self.deliveries(&format!("{PROVIDER_TOPIC}{key}"), &value);
            self.host_problems.remove(&key);
            self.host.insert(key.clone(), SharedData::new(value));
            self.witness_host(&key);
            news.push((key, deliveries));
        }
        // Each by itself, as [`MAX_MESSAGES`] is what one may set off.
        for (key, deliveries) in news {
            self.process_from(deliveries.into(), None, Some(&key));
        }
        self.settle();
        let drawn = self.views_run - before;
        let elapsed = started.elapsed();
        crate::perf!(
            elapsed,
            "providers at once: {drawn} views ran in {elapsed:.1?}"
        );
    }

    /// A message for each module subscribed to the topic `name`, carrying
    /// `value`. Previews hear nothing: they keep to themselves.
    pub(super) fn deliveries(&self, name: &str, value: &Data) -> Vec<(String, String, Data)> {
        let list = std::cell::OnceCell::new();
        self.listeners()
            .filter_map(|(key, slot)| {
                let module = slot.module.as_ref()?;
                self.delivery(name, value, (key, module), &list)
            })
            .collect()
    }

    /// The last value published on the topic `name`.
    pub fn topic(&self, name: &str) -> Option<&Data> {
        self.topics.get(name)
    }

    /// Whether any module hears the topic `name`, such as a tab bar
    /// `tabs/main/open`.
    pub fn hears(&self, name: &str) -> bool {
        self.listeners().any(|(_, slot)| {
            slot.module
                .as_ref()
                .is_some_and(|module| module.subscribes(name))
        })
    }

    /// Every module that may subscribe: the shell, the mods, and the
    /// instances not drawn by a preview.
    pub(super) fn listeners(&self) -> impl Iterator<Item = (&str, &Slot)> {
        std::iter::once((SHELL, &self.shell))
            .chain(self.mods.iter().map(|(name, slot)| (name.as_str(), slot)))
            .chain(
                self.instances
                    .iter()
                    .filter(|(_, mounted)| !mounted.owner.starts_with(DEMO))
                    .map(|(key, mounted)| (key.as_str(), &mounted.slot)),
            )
    }

    /// The module at the top of `key`'s chain of owners: itself, for a mod.
    pub(super) fn root_owner(&self, key: &str) -> String {
        let mut at = key;
        while let Some(mounted) = self.instances.get(at) {
            at = &mounted.owner;
        }
        at.to_owned()
    }

    /// Whether `key` is an instance drawn, at any depth, by `owner`.
    pub(super) fn owned_by(&self, key: &str, owner: &str) -> bool {
        let mut at = key;
        while let Some(mounted) = self.instances.get(at) {
            if mounted.owner == owner {
                return true;
            }
            at = &mounted.owner;
        }
        false
    }
}

/// Whether `from` may not speak on the topic `name`: `provider/` and `app/`
/// ones are the host's alone, and `shell/` ones the shell's.
fn reserved(from: &str, name: &str) -> bool {
    name.starts_with(PROVIDER_TOPIC)
        || name.starts_with(APP_TOPIC)
        || (from != SHELL && name.starts_with(SHELL_TOPIC))
}

/// A message passing for news of a topic `from` may not speak on.
fn forged_topic(from: &str, msg: &Data) -> bool {
    let Data::Map(fields) = msg else {
        return false;
    };
    matches!(fields.get("topic"), Some(Data::String(topic)) if reserved(from, topic))
}

/// What a module hears on a topic: `{ topic = "<name>", value = ... }`.
pub(super) fn topic_message(name: &str, value: &Data) -> Data {
    Data::Map(
        [
            ("topic".to_owned(), Data::from(name)),
            ("value".to_owned(), value.clone()),
        ]
        .into(),
    )
}
