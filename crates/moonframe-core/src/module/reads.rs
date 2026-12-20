//! Refine the lens's actual top-level reads with a conservative upper bound
//! on scalar paths. Ordinary eager Luau tables have no field-read hook, and
//! observing a proxy index alone cannot prove the proxy didn't also escape.
//! Never change either representation. For unsupported code use the key stamp.

mod plan;

use {
    super::{AppData, Data, Module},
    crate::data::proxy::RootReads,
    std::{
        cell::{Cell, RefCell},
        collections::BTreeMap,
        rc::Rc,
    },
};

#[derive(Default)]
struct Key {
    paths: Vec<Vec<String>>,
    trace: RefCell<Option<Rc<RootReads>>>,
    // A skipped render leaves the original draw stamp intact. Avoid walking
    // the same paths on every subsequent settle pass for this revision.
    verified: Cell<Option<u64>>,
}

#[derive(Default)]
pub(super) struct FieldsRead {
    keys: BTreeMap<String, Key>,
    eligible: Cell<bool>,
}

impl FieldsRead {
    pub(super) fn new(source: Option<&str>) -> Self {
        source.and_then(plan::analyze).unwrap_or_default()
    }

    pub(super) fn observe(&self, name: &str, value: &mlua::Value) {
        if let Some(key) = self.keys.get(name) {
            *key.trace.borrow_mut() = RootReads::attach(value);
        }
    }

    pub(super) fn finish(&self, no_rows: bool) {
        self.eligible.set(no_rows && !self.keys.is_empty());
    }

    pub(super) fn reset(&self) {
        self.eligible.set(false);
        for key in self.keys.values() {
            key.verified.set(None);
            key.trace.take();
        }
    }
}

impl Module {
    /// Called only for a key recorded by this draw's Lens::open/__index.
    /// Compare to the snapshot that actually drew, even across many skips.
    pub(crate) fn fields_unchanged(&self, name: &str, revision: u64, app: &AppData) -> bool {
        if !self.lens.fields.eligible.get() {
            return false;
        }
        let Some(key) = self.lens.fields.keys.get(name) else {
            return false;
        };
        if key.verified.get() == Some(revision) {
            return true;
        }
        let drawn = self.lens.app.borrow();
        let (Some(old), Some(new)) = (drawn.get(name), app.get(name)) else {
            return false;
        };
        // Plain tables need the entire static upper bound. On lazy maps
        // only compare paths under fields actually indexed by this draw.
        if let Some(trace) = &*key.trace.borrow() {
            if !trace.all_match(|name| {
                let mut found = false;
                for path in &key.paths {
                    if path[0] == name {
                        found = true;
                        if !same_leaf(old, new, path) {
                            return false;
                        }
                    }
                }
                found
            }) {
                return false;
            }
        } else if !key.paths.iter().all(|path| same_leaf(old, new, path)) {
            return false;
        }
        key.verified.set(Some(revision));
        true
    }
}

fn same_leaf<'a>(mut old: &'a Data, mut new: &'a Data, path: &[String]) -> bool {
    for field in path {
        let (Some(a), Some(b)) = (old.get(field), new.get(field)) else {
            return false;
        };
        old = a;
        new = b;
    }
    match (old, new) {
        (Data::Bool(a), Data::Bool(b)) => a == b,
        (Data::Integer(a), Data::Integer(b)) => a == b,
        (Data::Number(a), Data::Number(b)) => a.to_bits() == b.to_bits(),
        (Data::String(a), Data::String(b)) => a.len() <= 1024 && a == b,
        _ => false,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
