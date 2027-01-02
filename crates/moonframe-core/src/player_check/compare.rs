//! Telling an edit that was lost from a part that shows something anew.

use {crate::Data, std::collections::BTreeMap};

/// The same once saved and read back: a whole number may come back as the
/// other kind of number, and an empty table as the other kind of table.
pub(super) fn same(a: &Data, b: &Data) -> bool {
    match (a, b) {
        (Data::Map(a), Data::Map(b)) => {
            let keys = a.keys().chain(b.keys());
            keys.into_iter().all(|key| same(at(a, key), at(b, key)))
        },
        (Data::List(a), Data::List(b)) => {
            a.len() == b.len() && a.iter().zip(b.iter()).all(|(a, b)| same(a, b))
        },
        (Data::Map(map), Data::List(list)) | (Data::List(list), Data::Map(map)) => {
            map.is_empty() && list.is_empty()
        },
        #[allow(
            clippy::cast_precision_loss,
            clippy::float_cmp,
            reason = "the same number written the other way"
        )]
        (Data::Integer(a), Data::Number(b)) | (Data::Number(b), Data::Integer(a)) => {
            *a as f64 == *b
        },
        _ => a == b,
    }
}

fn at<'a>(map: &'a BTreeMap<String, Data>, key: &str) -> &'a Data {
    map.get(key).unwrap_or(&Data::Nil)
}

/// Where what was `first`, then `edited`, is as it was at first `now`: empty
/// for the whole state. A field may start over, such as which menu is open,
/// as long as another edit was kept: but not records, which are a list, or
/// what was added to a table that was empty.
pub(super) fn lost(first: &Data, edited: &Data, now: &Data) -> Option<String> {
    let mut changes = Changes::default();
    changes.find(first, edited, now, &mut Vec::new());
    if let Some(path) = changes.records {
        return Some(path);
    }
    (changes.lost > 0 && changes.lost == changes.all).then(|| changes.path.unwrap_or_default())
}

#[derive(Default)]
struct Changes {
    all: usize,
    lost: usize,
    /// The first lost.
    path: Option<String>,
    /// The first lost that is a list, or was added to an empty table.
    records: Option<String>,
}

impl Changes {
    fn find<'a>(
        &mut self,
        first: &'a Data,
        edited: &'a Data,
        now: &'a Data,
        path: &mut Vec<&'a str>,
    ) {
        if same(first, edited) {
            return;
        }
        let empty = matches!(first, Data::List(list) if list.is_empty())
            || matches!(first, Data::Map(map) if map.is_empty());
        if !empty && let (Data::Map(a), Data::Map(b)) = (first, edited) {
            let mut keys: Vec<&String> = a.keys().chain(b.keys()).collect();
            keys.sort();
            keys.dedup();
            for key in keys {
                let now = match now {
                    Data::Map(now) => at(now, key),
                    _ => &Data::Nil,
                };
                path.push(key);
                self.find(at(a, key), at(b, key), now, path);
                path.pop();
            }
            return;
        }
        if !same(first, now) {
            self.all += 1;
            return;
        }
        // Something not there at first: a draft, or what a menu asks of.
        if *first == Data::Nil {
            return;
        }
        self.all += 1;
        self.lost += 1;
        let place = path.join(".");
        if matches!(first, Data::List(_) | Data::Map(_)) {
            self.records.get_or_insert_with(|| place.clone());
        }
        self.path.get_or_insert(place);
    }
}
