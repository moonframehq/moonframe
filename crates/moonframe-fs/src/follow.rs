//! Keep a selection on its object. The browser asks once, when a listing no
//! longer shows the selected file at its row. Every later snapshot then holds
//! the answer for its own revision, so the two can never disagree.
use {
    crate::{Provider, identity::Anchor},
    moonframe_core::{Data, ListSource as _},
    serde_json::Value,
};

#[derive(Default)]
pub(crate) struct Follow {
    asked: Option<(i64, Anchor)>,
    // request, revision, row
    answer: Option<(i64, u64, Option<usize>)>,
}

impl Follow {
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

impl Provider {
    /// `{ request, id, born? }`, the fields of the selected row.
    pub(crate) fn follow_message(&mut self, msg: &Value) -> bool {
        self.follow.clear();
        if let Some(request) = msg["request"].as_i64()
            && let Some(anchor) = msg["id"]
                .as_str()
                .and_then(|id| Anchor::new(id, msg["born"].as_u64()))
        {
            self.follow.asked = Some((request, anchor));
        }
        true
    }

    pub(crate) fn follow_view(&mut self) -> Data {
        let Some((request, anchor)) = &self.follow.asked else {
            return Data::Nil;
        };
        let Some(rows) = self.cache.current(&self.active) else {
            return Data::Nil;
        };
        let tree = self.navigation.tree();
        let revision = tree.map_or_else(|| rows.revision(), |tree| tree.revision());
        let known = self
            .follow
            .answer
            .is_some_and(|(asked, at, _)| (asked, at) == (*request, revision));
        if !known {
            let index = match tree {
                Some(tree) => tree.locate(anchor),
                None => rows.locate(anchor),
            };
            // A child folder that is still loading may hold it.
            if index.is_none() && tree.is_some_and(|tree| tree.loading()) {
                return Data::Nil;
            }
            self.follow.answer = Some((*request, revision, index));
        }
        let Some((_, _, index)) = self.follow.answer else {
            return Data::Nil;
        };
        Data::map([
            ("request", (*request).into()),
            ("revision", (revision as i64).into()),
            ("index", index.map_or(Data::Nil, |i| (i as i64 + 1).into())),
        ])
    }
}

#[cfg(test)]
mod tests;
