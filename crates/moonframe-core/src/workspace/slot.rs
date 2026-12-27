//! Loading a module into its [`Slot`] and drawing its view.

use {crate::workspace::*, std::hash::BuildHasher};

// keep-sorted start
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod replay;
mod revisions;
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
// keep-sorted end

pub(super) use revisions::Revisions;

impl Slot {
    /// Stable across draws. A new slot has a fresh key even for the same owner.
    pub(crate) fn action_lifetime(&self, owner: &str) -> u64 {
        self.action_key.hash_one((owner, "lifetime"))
    }

    pub(crate) fn action_revision(&self, owner: &str) -> String {
        self.revision_at(owner, self.loads, self.draws)
    }

    pub(super) fn revision_at(&self, owner: &str, loads: u64, draws: u64) -> String {
        let stamp = self.action_key.hash_one((owner, loads, draws));
        format!("{stamp:016x}")
    }

    pub(crate) fn requested_rows(&self, id: &str) -> ListWindow {
        self.lists.get(id).copied().unwrap_or(ListWindow::FIRST)
    }

    /// The `ui.list` with `id` in its view, outside other lists' rows.
    pub(crate) fn list_mut(&mut self, id: &str) -> Option<&mut crate::List> {
        crate::module::find_list_mut(self.view.as_mut()?, id)
    }

    pub fn view(&self) -> Option<&Node> {
        self.view.as_ref()
    }

    pub fn error(&self) -> Option<&Error> {
        self.load_error
            .as_ref()
            .or(self.update_error.as_ref())
            .or(self.view_error.as_ref())
    }

    /// What is wrong with the children marked broken in the view.
    pub fn broken(&self) -> &[Error] {
        &self.broken
    }

    /// What its last view drew that still works but is noted: deprecated
    /// keys, and in a strict check, unstyled classes and states.
    pub fn notes(&self) -> &[Error] {
        &self.notes
    }

    /// Each problem of its last view as a diagnostic, broken first.
    pub fn view_diagnostics(&self, module: &str) -> Vec<crate::ViewDiagnostic> {
        self.broken
            .iter()
            .chain(&self.notes)
            .map(|error| crate::ViewDiagnostic::new(module, error))
            .collect()
    }

    pub fn rules(&self) -> &Rules {
        &self.rules
    }

    pub fn meta(&self) -> Option<&Meta> {
        self.module.as_ref().map(Module::meta)
    }

    /// The keys its mod takes anywhere in the window (`keys` in `mod {}`).
    pub fn keys(&self) -> Option<&crate::Keys> {
        self.module.as_ref().map(Module::keys)
    }

    /// What its mod hears a paste of files or a picture as (`paste` in
    /// `mod {}`).
    pub fn paste(&self) -> Option<&Data> {
        self.module.as_ref().and_then(Module::paste)
    }

    /// The file the module comes from.
    pub fn source(&self) -> Option<&Path> {
        self.source.as_deref()
    }

    /// Component names loaded in this Luau state since its creation, including
    /// nested uses. Child instances have separate states. No views are run.
    pub fn loaded_components(&self) -> Result<Vec<String>, Error> {
        self.module
            .as_ref()
            .ok_or_else(|| Error::new("module has not loaded"))?
            .loaded_components()
    }

    /// A single plain state field for a host interaction such as dragging a
    /// selection. Avoids materializing unrelated state on the input path.
    pub fn state_field(&self, key: &str) -> Option<Data> {
        self.module.as_ref()?.state_field(key)
    }

    /// Its state as data, for the Developer tools; none before it loads,
    /// and an error when the state holds what data cannot (a function).
    pub fn state(&self) -> Option<Result<Data, Error>> {
        self.module.as_ref().map(Module::state)
    }

    /// Notes the file it is loaded from, and that what follows from that
    /// (`limited`) is to be found again.
    pub(super) fn set_source(&mut self, source: Option<PathBuf>) {
        self.source = source;
        self.limited.take();
    }

    /// Loads the first of `paths` (highest layer first) that works. A module
    /// that never loaded falls back to the same file in a lower layer, the
    /// app's own, so a broken copy in the user's folder shows the built-in
    /// version under its error rather than nothing. One that loaded before
    /// keeps its last good version, as always.
    pub(super) fn load_layered(&mut self, name: &str, paths: &[PathBuf], library: &Library) {
        self.load_first(paths, PathBuf::as_path, |slot, path| {
            slot.load(name, path, library);
        });
    }

    /// [`Self::load_layered`] with each layer's source read already.
    pub(super) fn load_layers_read(
        &mut self,
        name: &str,
        layers: &[(PathBuf, String)],
        library: &Library,
    ) {
        self.load_first(
            layers,
            |(path, _)| path,
            |slot, (path, source)| slot.load_source(name, source, Some(path), library),
        );
    }

    fn load_first<T>(
        &mut self,
        layers: &[T],
        path_of: impl Fn(&T) -> &Path,
        load: impl Fn(&mut Self, &T),
    ) {
        let Some((top, lower)) = layers.split_first() else {
            return;
        };
        load(self, top);
        if self.module.is_some() || self.load_error.is_none() {
            return;
        }
        let Some(error) = self.load_error.take() else {
            return;
        };
        for layer in lower {
            load(self, layer);
            if self.module.is_some() {
                self.load_error = Some(Error::new(format!(
                    "{}: {error} (showing {} until it loads)",
                    path_of(top).display(),
                    path_of(layer).display()
                )));
                return;
            }
        }
        self.load_error = Some(error);
    }

    fn load(&mut self, name: &str, path: &Path, library: &Library) {
        match crate::disk::read_to_string(path) {
            Ok(source) => self.load_source(name, &source, Some(path), library),
            Err(error) => {
                if self.module.is_none() {
                    self.set_source(Some(path.to_owned()));
                }
                self.load_error = Some(Error::new(format!(
                    "cannot read {}: {error}",
                    path.display()
                )));
            },
        }
    }

    /// Loads `source`, which came from `path` if it is a file's.
    pub(super) fn load_source(
        &mut self,
        name: &str,
        source: &str,
        path: Option<&Path>,
        library: &Library,
    ) {
        let (previous, restored, lost) = self.previous();
        let props = (self.props != Data::Nil).then_some(&self.props);
        let loaded = match path {
            Some(path) => {
                let library = library.at(path);
                Module::load(name, source, previous.as_ref(), restored, props, &library)
            },
            None => Module::load(name, source, previous.as_ref(), restored, props, library),
        };
        self.loaded(loaded, path.map(Path::to_owned), lost);
    }

    /// Loads an instance of the component `component`, keeping its state
    /// across reloads like a mod's.
    pub(super) fn load_component(&mut self, key: &str, component: &str, library: &Library) {
        let (previous, restored, lost) = self.previous();
        let props = (self.props != Data::Nil).then_some(&self.props);
        let loaded =
            Module::load_component(key, component, previous.as_ref(), restored, props, library);
        self.loaded(loaded, library.path(component), lost);
    }

    /// The state a load starts from: a reload keeps the running state, a
    /// first load borrows the saved one (kept until a load succeeds so a
    /// broken top layer or first edit does not drop persisted state).
    fn previous(&self) -> (Option<Data>, bool, Option<Error>) {
        match self.module.as_ref().map(Module::state) {
            Some(Ok(state)) => (Some(state), false, None),
            Some(Err(error)) => (None, false, Some(lost_state(error))),
            None => {
                let saved = self.restored.clone();
                let restored = saved.is_some();
                (saved, restored, None)
            },
        }
    }

    fn loaded(
        &mut self,
        loaded: Result<Module, Error>,
        source: Option<PathBuf>,
        lost: Option<Error>,
    ) {
        match loaded {
            Ok(module) => {
                let previous_source = self.source.take();
                self.set_source(source);
                self.rollback = self
                    .module
                    .replace(module)
                    .map(|previous| (previous, previous_source));
                self.restored = None;
                self.loads += 1;
                self.fresh = true;
                self.dirty = Some(if self.cause.is_none() {
                    ViewCause::First
                } else {
                    ViewCause::Load
                });
                self.load_error = None;
                self.update_error = lost;
                if let Some(history) = &mut self.history {
                    history.reloaded(self.module.as_ref().and_then(|m| m.state().ok()));
                }
            },
            Err(error) => {
                if self.module.is_none() {
                    self.set_source(source);
                }
                self.load_error = Some(error);
            },
        }
    }

    /// Draws it with `props` from now on.
    pub(super) fn set_props(&mut self, props: &Data) {
        if self.props == *props {
            return;
        }
        self.props = props.clone();
        self.dirty.get_or_insert(ViewCause::Props);
        if let Some(module) = &mut self.module
            && let Err(error) = module.set_props(props)
        {
            self.view_error = Some(error);
        }
    }

    /// Splits non-fatal view problems into `broken` and filtered `notes`.
    pub(super) fn apply_problems(&mut self, problems: Vec<Error>) {
        let (broken, notes): (Vec<Error>, Vec<Error>) =
            problems.into_iter().partition(Error::is_broken);
        self.broken = broken;
        // A class or state the mod's own rules style is styled.
        let own = &self.rules;
        self.notes = notes
            .into_iter()
            .filter(|note| {
                let Some(detail) = note.detail() else {
                    return true;
                };
                let value = detail.value.as_deref().unwrap_or_default();
                match detail.key.as_deref() {
                    Some("class") if detail.level == crate::ViewLevel::Strict => {
                        !own.styles_class(value)
                    },
                    Some("state") if detail.level == crate::ViewLevel::Strict => {
                        !own.styles_state(value)
                    },
                    _ => true,
                }
            })
            .collect();
    }

    /// Attempts a scoped in-place refresh of list `id` for `window` without
    /// re-running `view(state, app)`. Returns `None` when a full view render
    /// is needed instead.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn update_list_window(
        &mut self,
        id: &str,
        window: ListWindow,
        app: &Rc<AppData>,
        versions: &Versions,
        sheet: &Stylesheet,
        style: u64,
        mod_window: Option<WindowState>,
        strict: bool,
    ) -> Option<Result<crate::module::ListRefresh, Error>> {
        if self.view_error.is_some()
            || self.strict != strict
            || self.invalidation(style, versions, mod_window).is_some()
        {
            return None;
        }
        let module = self.module.as_mut()?;
        let view = self.view.as_mut()?;
        let list = crate::module::find_list_mut(view, id)?;
        let scoped;
        let app = if let Some(mod_window) = mod_window {
            let mut data = (**app).clone();
            data.insert("window".to_owned(), SharedData::new(mod_window.data()));
            scoped = Rc::new(data);
            &scoped
        } else {
            app
        };
        let started = self.history.as_ref().map(|_| Instant::now());
        let result =
            module.update_list_window(id, window, &self.lists, list, app, sheet, strict)?;
        if let (Some(history), Some(started)) = (&mut self.history, started)
            && !matches!(&result, Ok((crate::module::ListRefresh::Unchanged, _)))
        {
            history.chain.draw(
                self.loads,
                self.draws + 1,
                &ViewCause::Rows,
                result.is_ok(),
                versions,
            );
            history.record(
                started,
                ViewWork::Draw(ViewCause::Rows),
                result.is_ok(),
                None,
            );
        }
        match result {
            Ok((refresh, reads)) => {
                if let crate::module::ListRefresh::Updated {
                    problems_changed,
                    evaluated_lua,
                    ..
                } = &refresh
                {
                    if let Some(drawn) = &mut self.drawn {
                        drawn.revisions = Revisions::fresh(self.loads, versions);
                    }
                    self.cause = Some(ViewCause::Rows);
                    self.draws += 1;
                    if *evaluated_lua && reads != self.reads {
                        self.reads = reads.clone();
                        if let Some(drawn) = &mut self.drawn {
                            drawn.stamp = versions.stamp(&reads);
                        }
                    }
                    if *problems_changed {
                        let problems = module.list_problems();
                        self.apply_problems(problems);
                    }
                }
                Some(Ok(refresh))
            },
            Err(error) => {
                self.cause = Some(ViewCause::Rows);
                self.draws += 1;
                self.view_error = Some(error.clone());
                self.drawn = None;
                Some(Err(error))
            },
        }
    }

    /// Runs its view, unless nothing it was drawn from has changed;
    /// whether it ran.
    pub(super) fn render(
        &mut self,
        name: &str,
        app: &Rc<AppData>,
        versions: &Versions,
        sheet: &Stylesheet,
        style: u64,
        window: Option<WindowState>,
    ) -> bool {
        if self.module.is_none() {
            return false;
        }
        let Some(cause) = self.invalidation(style, versions, window) else {
            if let Some(drawn) = &mut self.drawn {
                drawn.revisions.refresh_appearance(versions);
            }
            return false;
        };
        if let Some(history) = &mut self.history
            && history.has_pending_updates()
        {
            if let Some(Ok(state)) = self.module.as_ref().map(Module::state) {
                history.observe_state(&state);
            } else {
                history.lost_state();
            }
        }
        let _span = crate::span!("view", module = name, cause = %cause).entered();
        let started = self.history.as_ref().map(|_| Instant::now());
        self.dirty = None;
        let scoped;
        let app = if let Some(window) = window {
            let mut data = (**app).clone();
            data.insert("window".to_owned(), SharedData::new(window.data()));
            scoped = Rc::new(data);
            &scoped
        } else {
            app
        };
        let Some(module) = &mut self.module else {
            return false;
        };
        // A dirty message can mask a simultaneous style reload in the
        // reported cause. Check the generation directly before reusing rows.
        let previous = self
            .drawn
            .as_ref()
            .filter(|drawn| drawn.style_generation == style)
            .and(self.view.as_mut());
        match module.rules(sheet).and_then(|rules| {
            Ok((
                rules,
                module.render_view(app, sheet, &self.lists, self.strict, previous)?,
            ))
        }) {
            Ok((rules, (view, problems, reads))) => {
                if self.rollback.take().is_some() || self.desktop_preview.load == 0 {
                    self.stop_desktop_preview();
                    self.desktop_preview.load = self.loads;
                }
                let revisions = self.rendered_revisions(&view, &rules, &cause, style, versions);
                self.draws += 1;
                self.reads = reads.clone();
                self.rules = self.scoped.clone();
                self.rules.layer(&rules);
                self.view = Some(view);
                self.apply_problems(problems);
                if self.personal.is_some() {
                    self.apply_personal(sheet);
                }
                self.view_error = None;
                self.drawn = Some(Drawn {
                    revisions,
                    style_generation: style,
                    stamp: versions.stamp(&reads),
                    window,
                });
                if let Some(history) = &mut self.history {
                    history.built(&reads, versions);
                }
            },
            Err(error) => {
                if let Some((mut previous, previous_source)) = self.rollback.take() {
                    if self.props != Data::Nil {
                        let _ = previous.set_props(&self.props);
                    }
                    self.module = Some(previous);
                    self.set_source(previous_source);
                    self.load_error = Some(error.clone());
                    self.fresh = false;
                }
                self.view_error = Some(error);
                // Tried again on the next render, whatever changes.
                self.drawn = None;
            },
        }
        if let (Some(history), Some(started)) = (&mut self.history, started) {
            history.chain.draw(
                self.loads,
                self.draws,
                &cause,
                self.view_error.is_none(),
                versions,
            );
            history.record(
                started,
                ViewWork::Draw(cause.clone()),
                self.view_error.is_none(),
                match &cause {
                    ViewCause::App { key, .. } => {
                        versions.sources.get(key).map(|input| input.revision)
                    },
                    _ => None,
                },
            );
        }
        self.cause = Some(cause);
        true
    }
}
