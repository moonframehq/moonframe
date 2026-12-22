//! Only the fresh root proxy is instrumented. Cached child proxies can be
//! shared across draws. Never attach per-draw state to them.

use {
    super::DataProxy,
    mlua::Value,
    std::{cell::RefCell, rc::Rc},
};

/// None means the key was consumed as a whole, or the trace overflowed.
#[derive(Debug)]
pub(crate) struct RootReads(RefCell<Option<Vec<String>>>);

impl RootReads {
    pub(crate) fn attach(value: &Value) -> Option<Rc<Self>> {
        let Value::UserData(ud) = value else {
            return None;
        };
        let mut proxy = ud.borrow_mut::<DataProxy>().ok()?;
        debug_assert!(proxy.path.is_empty());
        let reads = Rc::new(Self(RefCell::new(Some(Vec::new()))));
        proxy.reads = Rc::downgrade(&reads);
        Some(reads)
    }

    pub(super) fn index(&self, name: &str) {
        let mut trace = self.0.borrow_mut();
        if let Some(fields) = trace.as_mut() {
            if fields.iter().any(|seen| seen == name) {
                return;
            }
            if fields.len() >= 16 || name.len() > 64 {
                *trace = None;
            } else {
                fields.push(name.to_owned());
            }
        }
    }

    pub(super) fn whole(&self) {
        *self.0.borrow_mut() = None;
    }

    pub(crate) fn all_match(&self, matches: impl Fn(&str) -> bool) -> bool {
        self.0
            .borrow()
            .as_ref()
            .is_some_and(|fields| !fields.is_empty() && fields.iter().all(|name| matches(name)))
    }
}
