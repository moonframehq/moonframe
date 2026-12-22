//! Evidence for retaining work derived from one slot's checked tree.
use {
    super::{Node, Rules, Slot, Versions, ViewCause},
    crate::{Action, Button, Extras, Look},
    std::sync::atomic::{AtomicU64, Ordering},
};

// Independent of owner names, allocator addresses and per-slot draw counters:
// replacing a slot (even in a new workspace) must not resurrect a cache key.
fn next() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

#[derive(Debug)]
pub(in crate::workspace) struct Revisions {
    content: u64,
    interaction: u64,
    appearance: u64,
    appearance_input: u64,
    loads: u64,
}

impl Revisions {
    pub(in crate::workspace) fn fresh(loads: u64, versions: &Versions) -> Self {
        let revision = next();
        Self {
            content: revision,
            interaction: revision,
            appearance: revision,
            appearance_input: versions.appearance,
            loads,
        }
    }

    // Even views that never read app.appearance can need a repaint.
    pub(super) fn refresh_appearance(&mut self, versions: &Versions) {
        if self.appearance_input != versions.appearance {
            self.appearance_input = versions.appearance;
            self.appearance = next();
        }
    }
}

impl Slot {
    fn revisions(&self) -> Option<&Revisions> {
        let drawn = self.drawn.as_ref()?;
        // A live edit can swap the VM and view without going through render.
        // It advances loads, leaving the old read stamp intact.
        (drawn.revisions.loads == self.loads
            && self.dirty.is_none()
            && self.error().is_none()
            && self.broken.is_empty())
        .then_some(&drawn.revisions)
    }

    /// Process-local equality token for content and layout inputs in this
    /// slot's last checked view. Compare one channel on an active mount
    /// after settling. Sleeping slots retain their last draw. None
    /// always means bypass, even after another None. Key mounted slots and
    /// renderer inputs (constraints, scale, inherited styles) separately.
    /// For a complete tree with bindings, require all three revisions.
    pub fn content_revision(&self) -> Option<u64> {
        self.revisions().map(|r| r.content)
    }

    /// As [`Self::content_revision`], for bindings. Recheck before dispatch,
    /// even if geometry was retained. This is not an action authorization.
    pub fn interaction_revision(&self) -> Option<u64> {
        self.revisions().map(|r| r.interaction)
    }

    /// As [`Self::content_revision`], for checked presentation, rules and
    /// app.appearance. Host-only theme and transient states remain external.
    pub fn appearance_revision(&self) -> Option<u64> {
        self.revisions().map(|r| r.appearance)
    }

    pub(super) fn rendered_revisions(
        &self,
        view: &Node,
        rules: &Rules,
        cause: &ViewCause,
        style: u64,
        versions: &Versions,
    ) -> Revisions {
        let mut fresh = Revisions::fresh(self.loads, versions);
        if matches!(
            cause,
            ViewCause::Update | ViewCause::App { .. } | ViewCause::Props
        ) && let Some(old) = self.revisions()
            && self
                .drawn
                .as_ref()
                .is_some_and(|d| d.style_generation == style)
            && let Some(Node::Button(before)) = &self.view
            && let Node::Button(after) = view
            && self.rules == Rules::default()
            && self.scoped == Rules::default()
            && *rules == Rules::default()
            && let Some(label) = plain_button(before)
            && plain_button(after) == Some(label)
        {
            fresh.content = old.content;
            if old.appearance_input == versions.appearance {
                fresh.appearance = old.appearance;
            }
        }
        fresh
    }
}

// Exhaustive by design. Comparing to defaults only tests empty collections
// and absent options. Never compare payloads, descendants or long strings.
fn plain_button(button: &Button) -> Option<(&str, Option<u32>)> {
    let Button {
        look,
        declaration: None,
        label,
        icon: None,
        variant: crate::Variant::Normal,
        small: false,
        disabled: false,
        action: Some(Action::Send { .. }),
        extras,
    } = button
    else {
        return None;
    };
    (label.len() <= 128
        && *extras == Extras::default()
        && *look
            == Look {
                line: look.line,
                ..Look::default()
            })
    .then_some((label, look.line))
}
