//! Host-only property overrides. The host supplies the profile identity and
//! authorizes each change. Nothing here loads source, invokes Luau or saves state.
use {
    super::{Slot, Workspace, slot::Revisions},
    crate::{SemanticAction, Space, Stylesheet, Weight},
    std::{collections::HashSet, path::PathBuf},
};

// keep-sorted start
mod apply;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
// keep-sorted end

pub const MAX_CHANGES: usize = 64;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Property {
    // keep-sorted start
    Gap,
    LabelWeight,
    Padding,
    // keep-sorted end
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Value {
    // keep-sorted start
    Gap(Space),
    Padding(Space),
    /// A whole-pixel rule value, only as a baseline for an absent gap prop.
    StyleGap(u16),
    Weight(Weight),
    // keep-sorted end
}

impl Property {
    /// Decode only the same closed tokens that the node reader accepts.
    pub fn parse(self, token: &str) -> Option<Value> {
        match self {
            Self::LabelWeight => Weight::parse(token).map(Value::Weight),
            Self::Gap => Space::parse(token).map(Value::Gap),
            Self::Padding => Space::parse(token).map(Value::Padding),
        }
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct Key {
    pub owner: String,
    pub target: SemanticAction,
    pub property: Property,
}

impl Key {
    fn valid(&self) -> bool {
        let SemanticAction { action, id } = &self.target;
        self.owner.len() <= 128
            && crate::style::valid_name(&self.owner)
            && self.owner != crate::SHELL
            && (1..=128).contains(&action.len())
            && action
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            && (1..=256).contains(&id.len())
            && !id.chars().any(char::is_control)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Change {
    pub key: Key,
    pub expected: Value,
    pub desired: Value,
}

impl Change {
    pub fn valid(&self) -> bool {
        self.key.valid()
            && self.expected != self.desired
            && matches!(
                (self.key.property, self.expected, self.desired),
                (Property::LabelWeight, Value::Weight(_), Value::Weight(_))
                    | (Property::Padding, Value::Padding(_), Value::Padding(_))
                    | (
                        Property::Gap,
                        Value::Gap(_) | Value::StyleGap(_),
                        Value::Gap(_)
                    )
            )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum Conflict {
    // keep-sorted start
    #[error("multiple targets or labels")]
    Ambiguous,
    #[error("property changed")]
    Changed(Value),
    #[error("invalid override")]
    Invalid,
    #[error("owner or target missing")]
    Missing,
    #[error("profile mismatch or obsolete snapshot")]
    Stale,
    #[error("no current checked view")]
    Unavailable,
    #[error("unsupported view or property")]
    Unsupported,
    // keep-sorted end
}

pub type Status = Result<(), Conflict>;

/// Immutable host data. The directory is compared as an opaque profile
/// identifier only. The core does no filesystem access.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Layer {
    profile: PathBuf,
    app: String,
    revision: u64,
    changes: Vec<Change>,
}

impl Layer {
    pub fn new(
        profile: PathBuf,
        app: String,
        revision: u64,
        changes: Vec<Change>,
    ) -> Result<Self, Conflict> {
        let mut keys = HashSet::new();
        if !profile.is_absolute()
            || !(1..=96).contains(&app.len())
            || !app
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            || changes.len() > MAX_CHANGES
            || changes.iter().any(|c| !c.valid() || !keys.insert(&c.key))
        {
            return Err(Conflict::Invalid);
        }
        Ok(Self {
            profile,
            app,
            revision,
            changes,
        })
    }

    pub fn changes(&self) -> &[Change] {
        &self.changes
    }

    pub(super) fn owner(&self, name: &str) -> Option<Box<Overrides>> {
        let entries: Vec<_> = self
            .changes
            .iter()
            .filter(|c| c.key.owner == name)
            .map(|c| (c.clone(), Err(Conflict::Unavailable)))
            .collect();
        (!entries.is_empty()).then(|| Box::new(Overrides(entries)))
    }

    /// Check a reviewed change against the unmodified property, including
    /// when replacing a conflict. A caller must separately verify its grant.
    pub fn check(&self, ws: &Workspace, change: &Change) -> Status {
        if ws.personal.as_deref() != Some(self) {
            return Err(Conflict::Stale);
        }
        if !change.valid() {
            return Err(Conflict::Invalid);
        }
        let base = ws.personal_baseline(&change.key)?;
        if base != change.expected {
            return Err(Conflict::Changed(base));
        }
        Ok(())
    }

    /// Returns owners whose checked presentation changed. Schedule only
    /// visible ones. Installing the same snapshot twice is a no-op.
    pub fn install(&self, ws: &mut Workspace) -> Result<Vec<String>, Conflict> {
        if ws.inert {
            return Err(Conflict::Unsupported);
        }
        let mut owners = std::collections::BTreeSet::new();
        if let Some(old) = ws.personal.as_deref() {
            if old == self {
                return Ok(Vec::new());
            }
            if old.profile != self.profile || old.app != self.app || old.revision >= self.revision {
                return Err(Conflict::Stale);
            }
            owners.extend(old.changes.iter().map(|c| c.key.owner.clone()));
        }
        owners.extend(self.changes.iter().map(|c| c.key.owner.clone()));
        let mut changed = Vec::new();
        for name in owners {
            let Some(slot) = ws.mods.get_mut(&name) else {
                continue;
            };
            let next = self.owner(&name);
            if let (Some(before), Some(after)) = (&slot.personal, &next)
                && before
                    .0
                    .iter()
                    .map(|e| &e.0)
                    .eq(after.0.iter().map(|e| &e.0))
            {
                continue;
            }
            let old = slot.personal.take();
            if let (Some(layer), Some(view)) = (&old, &mut slot.view) {
                layer.restore(view);
            }
            slot.personal = next;
            slot.apply_personal(&ws.stylesheet);
            // Removing a conflict may leave every applied value intact.
            if !applied(old.as_deref()).eq(applied(slot.personal.as_deref())) {
                slot.draws = slot.draws.wrapping_add(1);
                if slot.content_revision().is_some()
                    && let Some(drawn) = &mut slot.drawn
                {
                    drawn.revisions = Revisions::fresh(slot.loads, &ws.versions);
                }
                ws.invalidate_entry_snapshot(&name);
                changed.push(name);
            }
        }
        ws.personal = Some(Box::new(self.clone()));
        Ok(changed)
    }
}

#[derive(Clone)]
pub(super) struct Overrides(Vec<(Change, Status)>);

fn applied(layer: Option<&Overrides>) -> impl Iterator<Item = (&Key, Value)> {
    layer
        .into_iter()
        .flat_map(|l| &l.0)
        .filter_map(|(change, status)| status.is_ok().then_some((&change.key, change.desired)))
}

impl Slot {
    pub(super) fn apply_personal(&mut self, sheet: &Stylesheet) {
        let (Some(layer), Some(view)) = (&mut self.personal, &mut self.view) else {
            return;
        };
        if !self.broken.is_empty() {
            for (_, status) in &mut layer.0 {
                *status = Err(Conflict::Unavailable);
            }
            return;
        }
        layer.apply(view, sheet, &self.rules);
    }
}

impl Workspace {
    fn personal_slot(&self, key: &Key) -> Result<&Slot, Conflict> {
        if !key.valid() {
            return Err(Conflict::Invalid);
        }
        let slot = self.mods.get(&key.owner).ok_or(Conflict::Missing)?;
        if self.style_error.is_some()
            || slot.content_revision().is_none()
            || slot
                .invalidation(
                    self.style_generation,
                    self.seen_by(&key.owner).1,
                    self.mod_windows.get(&key.owner).copied(),
                )
                .is_some()
        {
            return Err(Conflict::Unavailable);
        }
        Ok(slot)
    }

    pub fn personal_baseline(&self, key: &Key) -> Result<Value, Conflict> {
        let slot = self.personal_slot(key)?;
        if let Some(layer) = &slot.personal
            && let Some((change, status)) = layer.0.iter().find(|(c, _)| c.key == *key)
        {
            return match status {
                Ok(()) => Ok(change.expected),
                Err(Conflict::Changed(value)) => Ok(*value),
                Err(error) => Err(*error),
            };
        }
        apply::baseline(
            slot.view().ok_or(Conflict::Unavailable)?,
            key,
            &self.stylesheet,
            &slot.rules,
        )
    }

    /// None means there is no saved override. Missing owners retain their
    /// records and can recover on a later full source reload.
    pub fn personal_status(&self, key: &Key) -> Option<Status> {
        self.personal
            .as_ref()?
            .changes
            .iter()
            .find(|c| c.key == *key)?;
        Some(self.personal_slot(key).and_then(|slot| {
            slot.personal
                .as_ref()
                .and_then(|layer| {
                    layer
                        .0
                        .iter()
                        .find(|(c, _)| c.key == *key)
                        .map(|(_, status)| *status)
                })
                .unwrap_or(Err(Conflict::Unavailable))
        }))
    }
}
