//! Drawing: what views get as `app`, running the views that need to run,
//! and keeping the instances they draw.

use super::{
    limited::{Cut, cut_in},
    *,
};

/// Messages to deliver: from whom, to whom, and what.
type Queue = VecDeque<(String, String, Data)>;

/// The keys of `app` it sets itself, over any the host shares by that name.
pub(super) const BUILT: &[&str] = &[
    "appearance",
    "bundled_components",
    "capabilities",
    "dark",
    "desktop",
    "kinds",
    "looks",
    "modifiers",
    "mods",
    "received",
    "regions",
    "window",
    "zoom",
];

impl Workspace {
    /// Draws everything, hands each module loaded since the last time the
    /// current value of the topics it hears (so one that joins late starts
    /// in step), draws again if that changed anything, and saves state.
    /// Draws the views again, as [`Workspace::settle`] does without running
    /// what modules sent: only telling an instance now drawn in another
    /// window (`app/window`), and settling after that.
    pub(super) fn redraw(&mut self) {
        self.render();
        let mut moved: VecDeque<_> = self.rehomed().into();
        moved.extend(self.told_broken());
        if !moved.is_empty() || self.listeners().any(|(_, slot)| slot.fresh) {
            self.process(moved);
            self.settle();
        }
    }

    /// Replay retained topics and current providers exactly once, whether
    /// a mount or an incoming message first loaded this listener.
    pub(super) fn take_catch_up(&mut self, key: &str) -> Vec<(String, String, Data)> {
        let Some(slot) = self.slot_mut(key) else {
            return Vec::new();
        };
        if !std::mem::take(&mut slot.fresh) {
            return Vec::new();
        }
        let Some(module) = self.slot(key).and_then(|slot| slot.module.as_ref()) else {
            return Vec::new();
        };
        let topics = self
            .topics
            .iter()
            .map(|(name, value)| (name.clone(), value));
        let providers = self
            .host
            .iter()
            .map(|(name, value)| (format!("{PROVIDER_TOPIC}{name}"), value.as_ref()));
        let list = std::cell::OnceCell::new();
        let keepers = (key == SHELL).then(|| self.keepers()).flatten();
        topics
            .chain(providers)
            .filter_map(|(name, value)| self.delivery(&name, value, (key, module), &list))
            .chain(keepers)
            .collect()
    }

    pub(super) fn settle(&mut self) {
        if self.replayed.is_some() {
            return self.replay_settle();
        }
        let _span = crate::span!("settle").entered();
        // Each round can mount instances, which then hear their topics.
        for _ in 0..4 {
            self.render();
            // What each module loaded since the last round hears now.
            let fresh: Vec<String> = self
                .listeners()
                .filter(|(_, slot)| slot.fresh)
                .map(|(key, _)| key.to_owned())
                .collect();
            let mut catch_up: Queue = fresh
                .iter()
                .flat_map(|key| self.take_catch_up(key))
                .collect();
            // What modules sent from `init`, after the catch-up.
            catch_up.extend(self.rehomed());
            catch_up.extend(self.told_broken());
            catch_up.extend(self.take_pending());
            catch_up.extend(self.take_returning());
            if catch_up.is_empty() {
                self.departed.clear();
                break;
            }
            // A demo's opening is an action of its own: as many as there are
            // components open at once, and none reaches another.
            for one in self.demos_apart(catch_up) {
                self.process(one);
            }
            self.departed.clear();
        }
        self.save();
    }

    /// `queue`, with what is of each demo in one of its own after the rest,
    /// each in the order it was.
    fn demos_apart(&self, queue: Queue) -> Vec<Queue> {
        let mut app = Queue::new();
        let mut demos: BTreeMap<String, Queue> = BTreeMap::new();
        for message in queue {
            let ends = [&message.0, &message.1].map(|key| self.root_owner(key));
            match ends.into_iter().find(|root| root.starts_with(DEMO)) {
                Some(demo) => demos.entry(demo).or_default().push_back(message),
                None => app.push_back(message),
            }
        }
        let app = (!app.is_empty()).then_some(app);
        app.into_iter().chain(demos.into_values()).collect()
    }

    /// Several messages of the shell's before it draws again, for tests.
    #[cfg(test)]
    pub(crate) fn send_shell_together(&mut self, messages: impl IntoIterator<Item = Data>) {
        let to = |msg| (SHELL.to_owned(), SHELL.to_owned(), msg);
        self.process(messages.into_iter().map(to).collect());
        self.settle();
    }

    /// What views get as `app`, for tests.
    #[cfg(test)]
    pub(crate) fn app_data(&self) -> AppData {
        self.app()
    }

    /// Runs the view of the module `name` again on what it last saw, and
    /// returns the table it built, unread: the conformance tests.
    #[cfg(test)]
    pub(crate) fn raw_view(&self, name: &str) -> Option<Result<mlua::Value, Error>> {
        let module = self.slot(name)?.module.as_ref()?;
        Some(module.raw_view(&self.seen_by(name).0))
    }

    /// Draws the view of the module `name` again, as `render` would, and
    /// returns it without keeping it: the conformance tests compare it with
    /// the view kept, so a change that failed to draw it again shows.
    #[cfg(test)]
    pub(crate) fn fresh_view(&self, name: &str) -> Option<Result<Node, Error>> {
        let slot = self.slot(name)?;
        let module = slot.module.as_ref()?;
        let app = match self.mod_windows.get(name) {
            Some(window) => {
                let mut data = (*self.seen_by(name).0).clone();
                data.insert("window".to_owned(), SharedData::new(window.data()));
                Rc::new(data)
            },
            None => self.seen_by(name).0,
        };
        Some(
            module
                .view(&app, &self.stylesheet, &slot.lists, slot.strict)
                .map(|(node, ..)| node),
        )
    }

    /// What every `view` gets as `app`: what the host shares, the mods,
    /// which regions they asked for, and the theme.
    pub(super) fn app(&self) -> AppData {
        let mut regions: BTreeMap<String, Vec<Data>> = BTreeMap::new();
        let names: BTreeSet<&str> = self
            .mods
            .iter()
            .filter(|(name, _)| !scratch(name))
            .filter_map(|(_, slot)| slot.meta()?.region.as_deref())
            .collect();
        for region in names {
            regions.insert(
                region.to_owned(),
                self.region(region).into_iter().map(Data::from).collect(),
            );
        }
        let mut app = self.host.clone();
        // A standalone view can read app.desktop without creating a synthetic
        // provider event for provider/* listeners on mount or reload.
        app.entry("desktop".to_owned())
            .or_insert_with(commands::disabled);
        app.insert(
            "bundled_components".to_owned(),
            self.library.bundled_components.clone(),
        );
        app.insert("kinds".to_owned(), SharedData::new(self.kinds()));
        app.insert(
            "looks".to_owned(),
            SharedData::new(Data::Map(
                self.stylesheet
                    .looks
                    .iter()
                    .map(|(kind, look)| (kind.clone(), Data::from(look.as_str())))
                    .collect(),
            )),
        );
        app.extend([
            ("dark".to_owned(), SharedData::new(Data::Bool(self.dark))),
            ("appearance".to_owned(), {
                let (mode, fields) = &self.appearance;
                // Until the app says (and in checks), the stock look in both.
                let mut appearance = BTreeMap::from([
                    ("theme".to_owned(), Data::from("Default")),
                    ("light_theme".to_owned(), Data::from("Default")),
                    ("dark_theme".to_owned(), Data::from("Default")),
                    ("themes".to_owned(), Data::List(Vec::new())),
                ]);
                appearance.extend(fields.clone());
                appearance.insert("mode".to_owned(), Data::from(mode.name()));
                appearance.insert("dark".to_owned(), Data::Bool(self.dark));
                if let Some(system) = self.system_dark {
                    appearance.insert("system_dark".to_owned(), Data::Bool(system));
                }
                SharedData::new(Data::Map(appearance))
            }),
            ("window".to_owned(), SharedData::new(self.window.data())),
            (
                "modifiers".to_owned(),
                SharedData::new(self.modifiers.data()),
            ),
            (
                "zoom".to_owned(),
                // In hundredths, as a percent reads, not as an f32 holds it.
                SharedData::new(Data::Number((f64::from(self.zoom) * 100.).round() / 100.)),
            ),
            (
                "capabilities".to_owned(),
                SharedData::new(Data::Map(
                    self.capabilities
                        .iter()
                        .map(|(name, enabled)| (name.clone(), Data::Bool(*enabled)))
                        .collect(),
                )),
            ),
            (
                "mods".to_owned(),
                SharedData::new(Data::List(self.mod_names().map(Data::from).collect())),
            ),
            (
                "received".to_owned(),
                SharedData::new(Data::Map(
                    self.mods
                        .iter()
                        .filter(|(name, _)| crate::entries::is_received(name))
                        .filter_map(|(name, slot)| {
                            Some((name.clone(), slot.meta()?.received_props.clone()?))
                        })
                        .collect(),
                )),
            ),
            (
                "regions".to_owned(),
                SharedData::new(Data::Map(
                    regions
                        .into_iter()
                        .map(|(name, members)| (name, Data::List(members)))
                        .collect(),
                )),
            ),
        ]);
        app
    }

    /// What a tab bar's `+` menu offers, `app.kinds`: each component and mod
    /// with a `tab` entry, as `{ kind = "component:terminal" | "mod:explorer",
    /// title, icon, props, report }`, by title.
    fn kinds(&self) -> Data {
        let components = self.components.iter().filter_map(|component| {
            Some((
                format!("component:{}", component.name),
                &component.title,
                component.tab.as_ref()?,
            ))
        });
        let mods = self
            .mods
            .iter()
            .filter(|(name, _)| !scratch(name))
            .filter_map(|(name, slot)| {
                let (title, tab) = match slot.meta() {
                    Some(meta) => (&meta.title, meta.tab.as_ref()?),
                    None => self.waiting.tab(name)?,
                };
                Some((format!("mod:{name}"), title.as_ref().unwrap_or(name), tab))
            });
        let mut kinds: Vec<(String, Data)> = components
            .chain(mods)
            .map(|(kind, title, tab)| {
                let title = tab.title.clone().unwrap_or_else(|| title.clone());
                let mut fields = BTreeMap::from([
                    ("kind".to_owned(), Data::from(kind.as_str())),
                    ("title".to_owned(), Data::from(title.as_str())),
                    ("props".to_owned(), tab.props.clone()),
                ]);
                if let Some(icon) = &tab.icon {
                    fields.insert("icon".to_owned(), Data::from(icon.name()));
                }
                if let Some(report) = &tab.report {
                    fields.insert("report".to_owned(), Data::from(report.as_str()));
                }
                (title, Data::Map(fields))
            })
            .collect();
        kinds.sort_by(|a, b| a.0.cmp(&b.0));
        Data::List(kinds.into_iter().map(|(_, kind)| kind).collect())
    }

    pub fn visible_mods_only(&self) -> bool {
        self.visible_mods_only
    }

    pub fn set_visible_mods_only(&mut self, enabled: bool) {
        if self.visible_mods_only != enabled {
            self.visible_mods_only = enabled;
            self.redraw();
        }
    }

    /// Runs every view whose state, props, lists or `app` keys it read
    /// changed since it was last drawn; the others keep their view.
    pub(super) fn render(&mut self) {
        // A newly mounted entry can itself mount another. Each extra pass
        // consumes at least one deferred source, even if compilation fails,
        // or follows the tab of one whose instance was drawn first.
        loop {
            let mut needed = BTreeSet::new();
            let learned = self.waiting.learned;
            self.render_pass(&mut needed);
            needed.retain(|name| self.waiting.sources.contains_key(name));
            if needed.is_empty() && self.waiting.learned == learned {
                break;
            }
            for name in needed {
                self.activate(&name);
            }
        }
        self.describe_drawn();
        self.report_views();
        self.publish_views();
    }

    fn render_pass(&mut self, needed: &mut BTreeSet<String>) {
        let app = Rc::new(self.app());
        self.versions.compare(&self.app, &app);
        self.app = app.clone();
        let limited = self.limited_mods();
        for cut in limited.values() {
            self.limited.follow(*cut, &app, &self.versions);
        }
        let style = self.style_generation;
        self.shell.strict = self.strict;
        let mut ran = usize::from(self.shell.render(
            SHELL,
            &app,
            &self.versions,
            &self.stylesheet,
            style,
            None,
        ));
        let active_mods = if self.visible_mods_only {
            let mut active = BTreeSet::new();
            let mut queue: Vec<String> = self.mod_windows.keys().cloned().collect();
            for builtin in ["devtools", "devtools-activity"] {
                if self.mods.contains_key(builtin) {
                    queue.push(builtin.to_owned());
                }
            }
            for (name, slot) in &self.mods {
                if !scratch(name)
                    && slot
                        .meta()
                        .and_then(|meta| meta.region.as_deref())
                        .is_some()
                {
                    queue.push(name.clone());
                }
            }
            if let Some(view) = self.shell.view() {
                view.mounts(&mut |node| {
                    if let Node::Mount(name) = node {
                        queue.push(name.clone());
                    }
                });
            }
            while let Some(name) = queue.pop() {
                if !active.insert(name.clone()) {
                    continue;
                }
                if let Some(slot) = self.mods.get_mut(&name) {
                    slot.strict = self.strict;
                    let whole = (&app, &self.versions);
                    let (app, versions) = self.limited.seen(cut_in(&limited, &name), whole);
                    ran += usize::from(slot.render(
                        &name,
                        app,
                        versions,
                        &self.stylesheet,
                        style,
                        self.mod_windows.get(&name).copied(),
                    ));
                    if let Some(view) = slot.view() {
                        view.mounts(&mut |node| {
                            if let Node::Mount(child) = node {
                                queue.push(child.clone());
                            }
                        });
                    }
                }
            }
            if self.demos_shown {
                for (name, slot) in &mut self.demos {
                    slot.strict = self.strict;
                    let whole = (&app, &self.versions);
                    let (app, versions) = self.limited.seen(cut_in(&limited, name), whole);
                    ran += usize::from(slot.render(
                        name,
                        app,
                        versions,
                        &self.stylesheet,
                        style,
                        self.mod_windows.get(name).copied(),
                    ));
                }
            }
            Some(active)
        } else {
            let demos = self.demos.iter_mut().filter(|_| self.demos_shown);
            for (name, slot) in self.mods.iter_mut().chain(demos) {
                slot.strict = self.strict;
                let whole = (&app, &self.versions);
                let (app, versions) = self.limited.seen(cut_in(&limited, name), whole);
                ran += usize::from(slot.render(
                    name,
                    app,
                    versions,
                    &self.stylesheet,
                    style,
                    self.mod_windows.get(name).copied(),
                ));
            }
            None
        };
        self.views_run += ran;
        self.render_instances(&app, needed, active_mods, limited);
    }

    /// Gives the `ui.list` with `id` in `owner`'s current view the heights
    /// a host measured its rows at, for a list that asks for that.
    pub fn set_row_heights(&mut self, owner: &str, id: &str, heights: crate::RowHeights) {
        let list = self
            .slot_mut(owner)
            .and_then(|slot| slot.list_mut(id))
            .filter(|list| list.row_height.measured() && heights.measured());
        if let Some(list) = list {
            list.row_height = heights;
        }
    }

    /// Has the list `id` drawn by `owner` build the rows in `window`, as the
    /// window scrolls it. When `owner` is current and retains the list's `row`
    /// closure, only newly entering rows are evaluated and spliced into the
    /// cached tree without re-running `owner`'s `view(state, app)`; otherwise
    /// falls back to a full view render. Returns whether anything changed.
    pub fn set_list_window(&mut self, owner: &str, id: &str, window: ListWindow) -> bool {
        let mod_window = self.slot_window(owner);
        let cut = self.cut_of(owner);
        self.limited.follow(cut, &self.app, &self.versions);
        let whole = (&self.app, &self.versions);
        let (app, versions) = self.limited.seen(cut, whole);
        let style = self.style_generation;
        let strict = self.strict;
        let slot = if owner == SHELL {
            Some(&mut self.shell)
        } else if let Some(mounted) = self.instances.get_mut(owner) {
            Some(&mut mounted.slot)
        } else if owner.starts_with(DEMO) {
            self.demos.get_mut(owner)
        } else {
            self.mods.get_mut(owner)
        };
        let Some(slot) = slot else {
            return false;
        };
        if slot.lists.get(id) == Some(&window) {
            return false;
        }
        slot.lists.insert(id.to_owned(), window);
        match slot.update_list_window(
            id,
            window,
            app,
            versions,
            &self.stylesheet,
            style,
            mod_window,
            strict,
        ) {
            Some(Ok(crate::module::ListRefresh::Unchanged)) => false,
            Some(Ok(crate::module::ListRefresh::Updated {
                instances_changed,
                problems_changed,
                ..
            })) => {
                self.invalidate_entry_snapshot(owner);
                if instances_changed || !self.waiting.sources.is_empty() {
                    self.settle();
                } else {
                    if problems_changed {
                        self.report_views();
                    }
                    self.publish_views();
                }
                true
            },
            Some(Err(_)) => {
                self.report_views();
                self.invalidate_entry_snapshot(owner);
                self.publish_views();
                true
            },
            None => {
                slot.dirty.get_or_insert(ViewCause::List);
                self.settle();
                true
            },
        }
    }

    /// The mod-window state visible to `name`, if it draws in a mod window.
    fn slot_window(&self, name: &str) -> Option<WindowState> {
        if name == SHELL {
            None
        } else if let Some(mounted) = self.instances.get(name) {
            mounted
                .home
                .as_deref()
                .and_then(|home| self.mod_windows.get(home).copied())
        } else {
            self.mod_windows.get(name).copied()
        }
    }

    /// What every module sent from `init`, and as it left, not yet delivered.
    pub(super) fn take_pending(&mut self) -> Vec<(String, String, Data)> {
        let slots = std::iter::once((SHELL, &mut self.shell))
            .chain(
                self.mods
                    .iter_mut()
                    .map(|(name, slot)| (name.as_str(), slot)),
            )
            .chain(
                self.demos
                    .iter_mut()
                    .map(|(name, slot)| (name.as_str(), slot)),
            )
            .chain(
                self.instances
                    .iter_mut()
                    .map(|(key, mounted)| (key.as_str(), &mut mounted.slot)),
            );
        let mut sends = std::mem::take(&mut self.left);
        for (key, slot) in slots {
            if let Some(module) = &mut slot.module {
                let mut relaunching = false;
                sends.extend(
                    module
                        .take_pending()
                        .into_iter()
                        .filter(|send| {
                            // Every start runs `init` again: one that relaunches
                            // would never stop.
                            let relaunch = send.to == format!("{}command", crate::APP)
                                && matches!(&send.msg, Data::String(name) if name == crate::Command::Relaunch.name());
                            relaunching |= relaunch;
                            !relaunch
                        })
                        .map(|send| (key.to_owned(), send.to, send.msg)),
                );
                if relaunching {
                    slot.update_error = Some(Error::new(
                        "`app:command` relaunch from `init` is ignored: every start runs it again",
                    ));
                }
            }
        }
        sends
    }

    /// Draws every instance the views hold: creating the new ones (with the
    /// state they saved), handing each its props, and following instances
    /// drawn inside instances. Those no longer drawn are dropped; their
    /// state stays saved, so they resume where they were if drawn again.
    fn render_instances(
        &mut self,
        app: &Rc<AppData>,
        needed: &mut BTreeSet<String>,
        mut active_mods: Option<BTreeSet<String>>,
        // The modules that may not read everything, and what is cut.
        mut limited: BTreeMap<String, Cut>,
    ) {
        let mut windows = self.mod_windows.clone();
        // Which mod's own window each draws in, as `windows` holds its state.
        let mut homes: BTreeMap<String, String> = self
            .mod_windows
            .keys()
            .map(|name| (name.clone(), name.clone()))
            .collect();
        let mut queue: Vec<(String, Instance)> = Vec::new();
        let mut mounted_mods: Vec<String> = Vec::new();
        let deferred = !self.waiting.sources.is_empty();
        let mut collect = |owner: &str,
                           view: Option<&Node>,
                           queue: &mut Vec<(String, Instance)>,
                           mounted_mods: &mut Vec<String>| {
            if let Some(view) = view {
                view.mounts(&mut |node| match node {
                    Node::Instance(instance) => queue.push((owner.to_owned(), instance.clone())),
                    Node::Mount(name) => {
                        if deferred {
                            needed.insert(name.clone());
                        }
                        mounted_mods.push(name.clone());
                    },
                    _ => {},
                });
            }
        };
        collect(SHELL, self.shell.view(), &mut queue, &mut mounted_mods);
        for (name, slot) in &self.mods {
            if active_mods
                .as_ref()
                .is_none_or(|active| active.contains(name))
            {
                collect(name, slot.view(), &mut queue, &mut mounted_mods);
            }
        }
        if self.demos_shown {
            for (name, slot) in &self.demos {
                collect(name, slot.view(), &mut queue, &mut mounted_mods);
            }
        }
        mounted_mods.clear();
        // What windows of their own show, whoever draws it or no longer does.
        queue.extend(self.window_panes.values().cloned());
        let mut drawn = BTreeSet::new();
        while let Some((owner, instance)) = queue.pop() {
            let key = instance.key(&owner);
            if drawn.contains(&key) {
                continue;
            }
            if drawn.len() == MAX_INSTANCES {
                if let Some(slot) = self.slot_mut(&owner) {
                    slot.view_error = Some(Error::new(format!(
                        "more than {MAX_INSTANCES} instances; is an id made from data?"
                    )));
                }
                break;
            }
            drawn.insert(key.clone());
            let window = windows.get(&key).or_else(|| windows.get(&owner)).copied();
            if let Some(window) = window {
                windows.insert(key.clone(), window);
            }
            let home = homes.get(&key).or_else(|| homes.get(&owner)).cloned();
            if let Some(home) = &home {
                homes.insert(key.clone(), home.clone());
            }
            if !self.instances.contains_key(&key) {
                let restored = if owner.starts_with(DEMO) || scratch(&owner) || scratch(&key) {
                    None
                } else {
                    match self.returned.start(&key) {
                        Some(state) => (state != Data::Nil).then_some(state),
                        None => self.restore(&key),
                    }
                };
                let slot = Slot {
                    restored,
                    reloaded: self.returned.reloads,
                    props: instance.props.clone(),
                    ..Slot::default()
                };
                self.instances.insert(key.clone(), Mounted {
                    slot,
                    of: instance.of.clone(),
                    owner: owner.clone(),
                    home: home.clone(),
                    rehomed: false,
                });
                self.load_instance(&key);
            }
            let cut = self.limit_instance(&key, &owner, &mut limited);
            self.limited.follow(cut, app, &self.versions);
            let Some(mounted) = self.instances.get_mut(&key) else {
                continue;
            };
            if mounted.home != home {
                mounted.home = home;
                mounted.rehomed = true;
            }
            mounted.slot.set_props(&instance.props);
            mounted.slot.strict = self.strict;
            let (seen, versions) = self.limited.seen(cut, (app, &self.versions));
            if mounted.slot.render(
                &key,
                seen,
                versions,
                &self.stylesheet,
                self.style_generation,
                window,
            ) {
                self.views_run += 1;
            }
            collect(&key, mounted.slot.view(), &mut queue, &mut mounted_mods);
            if let Some(active) = active_mods.as_mut() {
                while let Some(mod_name) = mounted_mods.pop() {
                    if !active.insert(mod_name.clone()) {
                        continue;
                    }
                    if let Some(slot) = self.mods.get_mut(&mod_name) {
                        slot.strict = self.strict;
                        let whole = (app, &self.versions);
                        let (seen, versions) =
                            self.limited.seen(cut_in(&limited, &mod_name), whole);
                        if slot.render(
                            &mod_name,
                            seen,
                            versions,
                            &self.stylesheet,
                            self.style_generation,
                            self.mod_windows.get(&mod_name).copied(),
                        ) {
                            self.views_run += 1;
                        }
                        collect(&mod_name, slot.view(), &mut queue, &mut mounted_mods);
                    }
                }
            } else {
                mounted_mods.clear();
            }
        }
        // Instances in hidden `lazy` panes sleep: kept as they are if they
        // were started, with what they mount, but neither drawn nor started.
        let mut asleep: Vec<(String, Instance)> = Vec::new();
        let doze = |owner: &str, view: Option<&Node>, queue: &mut Vec<(String, Instance)>| {
            if let Some(view) = view {
                view.asleep(&mut |instance| queue.push((owner.to_owned(), instance.clone())));
            }
        };
        doze(SHELL, self.shell.view(), &mut asleep);
        for (name, slot) in &self.mods {
            if active_mods
                .as_ref()
                .is_some_and(|active| !active.contains(name))
                && let Some(view) = slot.view()
            {
                view.instances(&mut |instance| asleep.push((name.clone(), instance.clone())));
            }
            doze(name, slot.view(), &mut asleep);
        }
        if self.demos_shown {
            for (name, slot) in &self.demos {
                doze(name, slot.view(), &mut asleep);
            }
        }
        for (key, mounted) in &self.instances {
            if drawn.contains(key) {
                doze(key, mounted.slot.view(), &mut asleep);
            }
        }
        let mut kept = BTreeSet::new();
        while let Some((owner, instance)) = asleep.pop() {
            let key = instance.key(&owner);
            if drawn.contains(&key) || !kept.insert(key.clone()) {
                continue;
            }
            if let Some(mounted) = self.instances.get(&key) {
                // What it mounts, awake or asleep in its own view, sleeps too.
                if let Some(view) = mounted.slot.view() {
                    view.instances(&mut |instance| asleep.push((key.clone(), instance.clone())));
                    doze(&key, Some(view), &mut asleep);
                }
            }
        }
        let stays = |key: &str| drawn.contains(key) || kept.contains(key);
        // A message can change an instance and close it, as sending a field's
        // words clears it: opened again, it starts from that last state.
        if self.instances.keys().any(|key| !stays(key)) {
            self.save();
        }
        self.take_leave(stays);
        self.instances.retain(|key, mount| {
            let keep = drawn.contains(key) || kept.contains(key);
            if !keep {
                mount.slot.stop_desktop_preview();
            }
            keep
        });
        self.release_snapshots(&limited);
    }

    /// Collects what the instances about to be dropped send as they leave,
    /// addressed while the modules that drew them are still known.
    fn take_leave(&mut self, stays: impl Fn(&str) -> bool) {
        let mut left = Vec::new();
        let mut departed = Vec::new();
        for (key, mounted) in &self.instances {
            let Some(module) = mounted.slot.module.as_ref().filter(|_| !stays(key)) else {
                continue;
            };
            match module.leave() {
                Ok(sends) => {
                    if !sends.is_empty() {
                        departed.push((key.clone(), self.standing(key)));
                    }
                    left.extend(sends.into_iter().filter_map(|send| {
                        let to = self.recipient(key, &send.to)?;
                        Some((key.clone(), to, send.msg))
                    }));
                },
                // Its slot goes with it, so the log is all that can tell.
                Err(error) => tracing::warn!(instance = %key, %error, "leave"),
            }
        }
        self.left.append(&mut left);
        self.departed.extend(departed);
    }
}
