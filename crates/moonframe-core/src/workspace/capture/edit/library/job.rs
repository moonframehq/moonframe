//! Freeze only approved draws. Both isolated VMs start and die on the worker.
use {
    crate::{
        CaptureError, CaptureGrant, ComponentCapture, Data, InertView, ListWindow, Node, Rules,
        Stylesheet, Workspace,
        component::{Library, LibrarySnapshot},
        module::{AppData, Interface, Module, Program, Reads},
        workspace::capture::{
            collect::{MAX_BYTES, check_view_budget},
            edit::same_data,
            replay::Inputs,
        },
    },
    std::{collections::BTreeMap, rc::Rc, sync::Arc},
};

/// Single-use private job. The host retains the original captures and must
/// recheck them with Workspace::checked_component_path at approval.
pub struct ComponentReplay {
    replacement: Replacement,
    after: String,
    draws: Vec<Draw>,
    inert_key: Option<String>,
}

enum Replacement {
    Component {
        name: String,
        library: LibrarySnapshot,
    },
    Threshold {
        from: u32,
        to: u32,
    },
}

struct Draw {
    owner: String,
    source: Code,
    library: LibrarySnapshot,
    sheet: Stylesheet,
    state: Data,
    props: Data,
    app: AppData,
    lists: BTreeMap<String, ListWindow>,
    strict: bool,
    reads: Reads,
    expected: Arc<Node>,
    interface: Interface,
}

enum Code {
    // keep-sorted start
    Component(String),
    Mod(String),
    // keep-sorted end
}

impl Code {
    fn program(&self) -> Program<'_> {
        match self {
            Self::Component(name) => Program::Component(name),
            Self::Mod(source) => Program::Mod(source),
        }
    }
}

impl Workspace {
    /// Snapshot a host-trusted component change without running any code.
    /// Each owner contributes its captured app lens, never the workspace's
    /// entire app data. The loaded libraries also preserve dynamic imports.
    pub fn prepare_component_change(
        &self,
        name: &str,
        before: &str,
        after: &str,
        draws: &[(&ComponentCapture, CaptureGrant<'_>)],
    ) -> Result<ComponentReplay, CaptureError> {
        self.checked_component_path(name, before, draws)?;
        self.freeze_change(
            Replacement::Component {
                name: name.into(),
                library: self.library.snapshot(),
            },
            before,
            after,
            draws,
        )
    }

    /// The only authorized owners are the module itself and, when
    /// distinct, one picked instance. Recheck this at approval and load.
    pub fn check_module_owners(&self, name: &str, picked: &str) -> Result<(), CaptureError> {
        if !self.scopes.is_empty() || !self.mods.contains_key(name) {
            return Err(CaptureError::Denied);
        }
        let mut found = picked == name;
        for (key, instance) in &self.instances {
            if matches!(&instance.of, crate::InstanceOf::Mod(module) if module == name) {
                if key != picked {
                    return Err(CaptureError::Denied);
                }
                found = true;
            }
        }
        found.then_some(()).ok_or(CaptureError::Denied)
    }

    /// Replay an independently trusted module edit. Require the base and
    /// the picked instance (in that order), each with its own grant.
    pub fn prepare_threshold_change(
        &self,
        name: &str,
        before: &str,
        after: &str,
        (from, to): (u32, u32),
        draws: &[(&ComponentCapture, CaptureGrant<'_>)],
    ) -> Result<ComponentReplay, CaptureError> {
        let picked = match draws {
            [(base, _)] if base.owner() == name => name,
            [(base, _), (mount, _)] if base.owner() == name && mount.owner() != name => {
                mount.owner()
            },
            _ => return Err(CaptureError::Denied),
        };
        self.check_module_owners(name, picked)?;
        for (draw, grant) in draws {
            draw.checked_module_path(self, *grant, name, before)?;
        }
        self.freeze_change(Replacement::Threshold { from, to }, before, after, draws)
    }

    fn freeze_change(
        &self,
        replacement: Replacement,
        before: &str,
        after: &str,
        draws: &[(&ComponentCapture, CaptureGrant<'_>)],
    ) -> Result<ComponentReplay, CaptureError> {
        if after.len() > MAX_BYTES {
            return Err(CaptureError::Limit);
        }
        if after.is_empty() || before == after {
            return Err(CaptureError::Unsupported);
        }
        let mut frozen = Vec::with_capacity(draws.len());
        for (draw, _) in draws {
            let source = match (draw.source.as_deref(), draw.component.as_deref()) {
                (Some(source), None) => Code::Mod(source.into()),
                (None, Some(name)) => Code::Component(name.into()),
                _ => return Err(CaptureError::Unsupported),
            };
            let live = self
                .slot(draw.owner())
                .and_then(|s| s.module.as_ref())
                .ok_or(CaptureError::Missing)?;
            frozen.push(Draw {
                owner: draw.owner.clone(),
                source,
                library: draw.library.snapshot(),
                sheet: (*draw.sheet).clone(),
                state: draw.state.clone(),
                props: draw.props.clone(),
                app: (*draw.app).clone(),
                lists: draw.lists.clone(),
                strict: draw.strict,
                reads: draw.reads.clone(),
                expected: Arc::clone(&draw.expected),
                interface: live.interface(),
            });
        }
        Ok(ComponentReplay {
            replacement,
            after: after.into(),
            draws: frozen,
            inert_key: None,
        })
    }
}

impl ComponentReplay {
    /// Private counterfactual for a trusted threshold job. Render both programs
    /// with one existing numeric prop varied, leaving the real draw and its
    /// approval evidence untouched. This cannot substitute for running the job.
    pub fn sample_threshold(&self, prop: &str, width: u32) -> Result<(Node, Node), CaptureError> {
        if !matches!(self.replacement, Replacement::Threshold { .. })
            || !(1..=100_000).contains(&width)
        {
            return Err(CaptureError::Unsupported);
        }
        let draw = self.draws.last().ok_or(CaptureError::Missing)?;
        let mut props = draw.props.clone();
        let Data::Map(map) = &mut props else {
            return Err(CaptureError::Unsupported);
        };
        let value = map
            .get_mut(prop)
            .filter(|v| v.as_f64().is_some())
            .ok_or(CaptureError::Unsupported)?;
        *value = Data::Integer(width.into());
        let library = Library::from_snapshot(draw.library.clone());
        let app = Rc::new(draw.app.clone());
        let render = |program| {
            let (view, reads) = Inputs {
                owner: &draw.owner,
                state: &draw.state,
                props: &props,
                app: &app,
                lists: &draw.lists,
                strict: draw.strict,
            }
            .render(program, &library, &draw.sheet)?;
            if reads != draw.reads {
                return Err(CaptureError::Unsupported);
            }
            check_view_budget(&view)?;
            Ok(view)
        };
        Ok((
            render(draw.source.program())?,
            render(Program::Mod(&self.after))?,
        ))
    }

    /// Verified original and candidate trees in capture order. The trees
    /// are private evidence, never permission to publish.
    pub fn run(self) -> Result<Vec<(Node, Node)>, CaptureError> {
        self.run_with(|(old, new, _)| Ok((old, new)))
    }

    /// Limit passive output to a uniquely keyed stack in each draw. The
    /// whole draw is still replayed and checked, including all siblings.
    pub fn inert_subtree(mut self, key: &str) -> Self {
        self.inert_key = Some(key.into());
        self
    }

    /// Check the original and candidate before removing interactions on the
    /// replay worker. No partial preview escapes if a later consumer fails.
    pub fn run_inert(
        mut self,
        mut check: impl FnMut(usize, Node, &Node) -> Result<(), CaptureError>,
    ) -> Result<Vec<InertView>, CaptureError> {
        if self.draws.len() > 16 {
            return Err(CaptureError::Limit);
        }
        let mut index = 0;
        let mut remaining = 2048;
        let key = self.inert_key.take();
        self.run_with(|(old, mut new, rules)| {
            let path = if let Some(key) = &key {
                let path = stack_path(&old, key)?;
                if stack_path(&new, key)? != path {
                    return Err(CaptureError::Unsupported);
                }
                path
            } else {
                Vec::new()
            };
            check(index, old, &new)?;
            for child in path {
                let Node::Stack(stack) = new else {
                    return Err(CaptureError::Unsupported);
                };
                new = stack
                    .children
                    .into_iter()
                    .nth(child)
                    .ok_or(CaptureError::Missing)?;
            }
            index += 1;
            InertView::project(new, rules, &mut remaining)
        })
    }

    fn run_with<T>(
        self,
        mut finish: impl FnMut((Node, Node, Rules)) -> Result<T, CaptureError>,
    ) -> Result<Vec<T>, CaptureError> {
        match self.replacement {
            Replacement::Component { name, library } => {
                let library = Library::from_snapshot(library)
                    .replacing(&name, &self.after)
                    .ok_or(CaptureError::Missing)?;
                self.draws
                    .into_iter()
                    .map(|draw| finish(draw.run(Some(&library), None)?))
                    .collect()
            },
            Replacement::Threshold { from, to } => self
                .draws
                .into_iter()
                .map(|draw| finish(draw.run(None, Some((&self.after, from, to)))?))
                .collect(),
        }
    }
}

// Keys normally need only be unique among siblings. A private preview
// anchor must identify exactly one stack in the static stack hierarchy.
fn stack_path(root: &Node, key: &str) -> Result<Vec<usize>, CaptureError> {
    fn visit(
        node: &Node,
        key: &str,
        path: &mut Vec<usize>,
        found: &mut Option<Vec<usize>>,
    ) -> Result<(), CaptureError> {
        if let Node::Stack(stack) = node {
            if stack.key.as_deref() == Some(key) && found.replace(path.clone()).is_some() {
                return Err(CaptureError::Unsupported);
            }
            for (index, child) in stack.children.iter().enumerate() {
                path.push(index);
                visit(child, key, path, found)?;
                path.pop();
            }
        }
        Ok(())
    }
    let mut found = None;
    visit(root, key, &mut Vec::new(), &mut found)?;
    found.ok_or(CaptureError::Missing)
}

impl Draw {
    fn run(
        self,
        library: Option<&Library>,
        threshold: Option<(&str, u32, u32)>,
    ) -> Result<(Node, Node, Rules), CaptureError> {
        let original_library = Library::from_snapshot(self.library);
        let app = Rc::new(self.app);
        let (original, reads) = Inputs {
            owner: &self.owner,
            state: &self.state,
            props: &self.props,
            app: &app,
            lists: &self.lists,
            strict: self.strict,
        }
        .render(self.source.program(), &original_library, &self.sheet)?;
        if reads != self.reads || original != *self.expected {
            return Err(CaptureError::Replay);
        }
        let mut candidate = Module::replay(
            &self.owner,
            threshold.map_or_else(|| self.source.program(), |(after, ..)| Program::Mod(after)),
            &self.state,
            &self.props,
            library.unwrap_or(&original_library),
        )
        .map_err(|_| CaptureError::Replay)?;
        let compatible = match threshold {
            Some((_, from, to)) => {
                self.interface
                    .matches_threshold(candidate.interface(), from, to)
            },
            None => candidate.interface() == self.interface,
        };
        if !compatible {
            return Err(CaptureError::Unsupported);
        }
        let rules = candidate
            .rules(&self.sheet)
            .map_err(|_| CaptureError::Replay)?;
        let (view, problems, reads) = candidate
            .render_view(&app, &self.sheet, &self.lists, self.strict, None)
            .map_err(|_| CaptureError::Replay)?;
        if !problems.is_empty() {
            return Err(CaptureError::Replay);
        }
        if reads != self.reads || !same_data(&candidate, &self.state, &self.props)? {
            return Err(CaptureError::Unsupported);
        }
        check_view_budget(&view)?;
        Ok((original, view, rules))
    }
}
