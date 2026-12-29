use {
    moonkit_page::Done,
    std::{cell::RefCell, collections::BTreeMap, rc::Rc},
};

/// The calls a page has not answered yet. An answer, a time limit and the page
/// going away each take a call out, so only the first of them is heard.
pub(crate) struct Waiting<T>(Rc<RefCell<Calls<T>>>);

struct Calls<T> {
    next: u64,
    waiting: BTreeMap<u64, Done<T>>,
}

impl<T> Clone for Waiting<T> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<T> Default for Waiting<T> {
    fn default() -> Self {
        Self(Rc::new(RefCell::new(Calls {
            next: 0,
            waiting: BTreeMap::new(),
        })))
    }
}

impl<T> Waiting<T> {
    pub(crate) fn add(&self, done: Done<T>) -> u64 {
        let mut calls = self.0.borrow_mut();
        let id = calls.next;
        calls.next += 1;
        calls.waiting.insert(id, done);
        id
    }

    /// The call `id`, if nothing took it yet.
    pub(crate) fn take(&self, id: u64) -> Option<Done<T>> {
        self.0.borrow_mut().waiting.remove(&id)
    }

    /// Every call still waiting, the oldest first.
    pub(crate) fn take_all(&self) -> Vec<Done<T>> {
        std::mem::take(&mut self.0.borrow_mut().waiting)
            .into_values()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_is_taken_once() {
        let waiting = Waiting::<()>::default();
        let (first, second) = (waiting.add(Box::new(|_| {})), waiting.add(Box::new(|_| {})));
        assert!(waiting.take(first).is_some());
        assert!(waiting.take(first).is_none());
        assert_eq!(waiting.take_all().len(), 1);
        assert!(waiting.take(second).is_none());
        // An id is never given twice: a late time limit must not reach
        // another call.
        assert!(waiting.add(Box::new(|_| {})) > second);
    }
}
