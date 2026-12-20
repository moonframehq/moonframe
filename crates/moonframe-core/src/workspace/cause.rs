//! The first reason the view cache couldn't be reused, including failed
//! attempts. No messages, state values, clock reads or unbounded history.
use {
    crate::workspace::{Slot, Stamp, Versions, WindowState},
    std::fmt,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ViewCause {
    // keep-sorted start
    AllKeys { revision: u64 },
    App { key: String, revision: u64 },
    First,
    List,
    Load,
    Props,
    Retry,
    Rows,
    Style,
    Update,
    Window,
    // keep-sorted end
}

impl fmt::Display for ViewCause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AllKeys { revision } => {
                write!(f, "app changed (reads all keys, revision {revision})")
            },
            Self::App { key, revision } => write!(f, "app[{key:?}] changed (revision {revision})"),
            Self::First => f.write_str("initial evaluation"),
            Self::List => f.write_str("list window required full evaluation"),
            Self::Load => f.write_str("module reloaded"),
            Self::Props => f.write_str("instance props changed"),
            Self::Retry => f.write_str("retry after view error"),
            Self::Rows => f.write_str("list row refresh only"),
            Self::Style => f.write_str("stylesheet reloaded"),
            Self::Update => f.write_str("message delivered to update"),
            Self::Window => f.write_str("instance window changed"),
        }
    }
}

impl Slot {
    /// The latest evaluation or scoped list refresh. Cache hits leave it intact.
    pub fn view_cause(&self) -> Option<&ViewCause> {
        self.cause.as_ref()
    }

    pub(super) fn invalidation(
        &self,
        style: u64,
        versions: &Versions,
        window: Option<WindowState>,
    ) -> Option<ViewCause> {
        self.check_inputs(style, versions, window, true)
    }

    pub(super) fn check_inputs(
        &self,
        style: u64,
        versions: &Versions,
        window: Option<WindowState>,
        refine: bool,
    ) -> Option<ViewCause> {
        if let Some(reason) = &self.dirty {
            return Some(reason.clone());
        }
        let Some(drawn) = &self.drawn else {
            return Some(if self.cause.is_some() {
                ViewCause::Retry
            } else {
                ViewCause::First
            });
        };
        if drawn.style_generation != style {
            return Some(ViewCause::Style);
        }
        match &drawn.stamp {
            Stamp::All(previous) if *previous != versions.any => {
                return Some(ViewCause::AllKeys {
                    revision: versions.any,
                });
            },
            Stamp::Keys(keys) => {
                for (key, previous) in keys {
                    let revision = versions.keys.get(key).copied().unwrap_or(0);
                    if revision != *previous {
                        if refine
                            && !super::render::BUILT.contains(&key.as_str())
                            && self.module.as_ref().is_some_and(|module| {
                                module.fields_unchanged(key, revision, &versions.current)
                            })
                        {
                            continue;
                        }
                        return Some(ViewCause::App {
                            key: key.clone(),
                            revision,
                        });
                    }
                }
            },
            Stamp::All(_) => {},
        }
        (drawn.window != window && drawn.stamp.reads("window")).then_some(ViewCause::Window)
    }
}
