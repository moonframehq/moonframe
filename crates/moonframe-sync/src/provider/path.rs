//! Where in a document a mod's message points: a path of keys (in tables)
//! and 1-based positions (in lists), from the document's root or from an
//! item's `_id`, and the edits made there.

use {
    loro::{
        Container, ContainerID, ContainerTrait, LoroDoc, LoroMap, LoroMovableList, LoroValue,
        ValueOrContainer,
    },
    moonframe_core::Data,
    std::collections::BTreeMap,
};

/// The root table every document keeps its fields in.
pub(super) const ROOT: &str = "root";
/// The key each table is published with, naming it in later paths.
pub(super) const ID_KEY: &str = "_id";
/// How a published `_id` starts.
const ID_PREFIX: &str = "cid:";

/// The most tables and lists inside one another, the root included. Reading a
/// document recurses once for each, so an edit by `_id` can't be let to add
/// levels without end.
const MAX_DEPTH: usize = 32;

/// A table or a list in the document.
pub(super) enum Target {
    Map(LoroMap),
    List(LoroMovableList),
}

/// The table, or list, `path` names.
pub(super) fn target(doc: &LoroDoc, path: &[Data]) -> Result<Target, String> {
    let (mut target, rest) = match path.first() {
        Some(Data::String(first)) if first.starts_with(ID_PREFIX) => {
            (by_id(doc, first)?, &path[1..])
        },
        _ => (Target::Map(doc.get_map(ROOT)), path),
    };
    for segment in rest {
        let child = match (&target, segment) {
            (Target::Map(map), Data::String(key)) => map.get(key),
            (Target::List(list), index) => list.get(position(index, list.len())?),
            (Target::Map(_), other) => {
                return Err(format!("a table's key is a string, not {other:?}"));
            },
        };
        target = match child {
            Some(ValueOrContainer::Container(Container::Map(map))) => Target::Map(map),
            Some(ValueOrContainer::Container(Container::MovableList(list))) => Target::List(list),
            Some(_) => return Err(format!("{segment:?} is not a table or a list")),
            None => return Err(format!("nothing at {segment:?}")),
        };
    }
    Ok(target)
}

fn by_id(doc: &LoroDoc, id: &str) -> Result<Target, String> {
    let id = ContainerID::try_from(id).map_err(|_| format!("not an item's _id: {id:?}"))?;
    match doc.get_container(id) {
        Some(Container::Map(map)) if !map.is_deleted() => Ok(Target::Map(map)),
        Some(Container::MovableList(list)) if !list.is_deleted() => Ok(Target::List(list)),
        Some(_) => Err("that item is gone: someone removed it".to_owned()),
        None => Err("no such item".to_owned()),
    }
}

/// A 1-based position in a list of `len`, as a 0-based index below `len`.
fn position(index: &Data, len: usize) -> Result<usize, String> {
    let at = whole(index)
        .ok_or_else(|| format!("a list's position is a whole number, not {index:?}"))?;
    at.checked_sub(1)
        .filter(|&at| at < len)
        .ok_or_else(|| format!("no position {at} in a list of {len}"))
}

/// A whole number, from Luau's numbers.
pub(super) fn whole(value: &Data) -> Option<usize> {
    match value {
        Data::Integer(n) => usize::try_from(*n).ok(),
        Data::Number(n) if n.fract() == 0.0 && *n >= 0.0 => Some(*n as usize),
        _ => None,
    }
}

/// `path`'s last segment within the rest: a key, or a position.
fn split(path: &[Data]) -> Result<(&[Data], &Data), String> {
    match path.split_last() {
        Some((last, parent)) => Ok((parent, last)),
        None => Err("the path is empty".to_owned()),
    }
}

/// Sets what `path` names to `value`: nil removes a key.
pub(super) fn set(doc: &LoroDoc, path: &[Data], value: &Data) -> Result<(), String> {
    let (parent, last) = split(path)?;
    let parent = target(doc, parent)?;
    room_below(doc, &parent, value)?;
    match (parent, last) {
        (Target::Map(map), Data::String(key)) => put(&map, key, value),
        (Target::List(list), index) => {
            let at = position(index, list.len())?;
            match value {
                Data::Map(fields) => fill_map(
                    &list.set_container(at, LoroMap::new()).map_err(text)?,
                    fields,
                ),
                Data::List(items) => fill_list(
                    &list
                        .set_container(at, LoroMovableList::new())
                        .map_err(text)?,
                    items,
                ),
                _ => list.set(at, scalar(value)?).map_err(text),
            }
        },
        (Target::Map(_), other) => Err(format!("a table's key is a string, not {other:?}")),
    }
}

/// Inserts `value` into the list `path` names, at `at` (1-based), or last.
pub(super) fn insert(
    doc: &LoroDoc,
    path: &[Data],
    at: Option<&Data>,
    value: &Data,
) -> Result<(), String> {
    let parent = target(doc, path)?;
    room_below(doc, &parent, value)?;
    let Target::List(list) = parent else {
        return Err("insert is into a list".to_owned());
    };
    let at = match at {
        None => list.len(),
        Some(at) => position(at, list.len() + 1)?,
    };
    add(&list, at, value)
}

/// Moves the item at `from` to `to` (both 1-based) in the list `path` names.
pub(super) fn mov(doc: &LoroDoc, path: &[Data], from: &Data, to: &Data) -> Result<(), String> {
    let Target::List(list) = target(doc, path)? else {
        return Err("move is within a list".to_owned());
    };
    let len = list.len();
    list.mov(position(from, len)?, position(to, len)?)
        .map_err(text)
}

/// Removes what `path` names: a key, or a list's item.
pub(super) fn remove(doc: &LoroDoc, path: &[Data]) -> Result<(), String> {
    let (parent, last) = split(path)?;
    match (target(doc, parent)?, last) {
        (Target::Map(map), Data::String(key)) => map.delete(key).map_err(text),
        (Target::List(list), index) => list.delete(position(index, list.len())?, 1).map_err(text),
        (Target::Map(_), other) => Err(format!("a table's key is a string, not {other:?}")),
    }
}

/// Checks a whole value before any of it is written, so an edit is refused
/// whole or made whole, and says how many operations writing it takes.
/// `in_list`: whether it goes into a list, which can't hold nil.
pub(super) fn check(value: &Data, in_list: bool) -> Result<usize, String> {
    match value {
        Data::Nil if in_list => Err("a list can't hold nil".to_owned()),
        Data::Nil | Data::Bool(_) | Data::Integer(_) | Data::Number(_) | Data::String(_) => Ok(1),
        Data::Map(fields) => fields.iter().try_fold(1usize, |ops, (key, value)| {
            kept(key)?;
            Ok(ops.saturating_add(check(value, false)?))
        }),
        Data::List(items) => items.iter().try_fold(1usize, |ops, item| {
            Ok(ops.saturating_add(check(item, true)?))
        }),
        Data::VirtualList(_) => Err("only plain values and tables are shared".to_owned()),
    }
}

/// Refuses a value that would nest the document past [`MAX_DEPTH`] in `parent`.
fn room_below(doc: &LoroDoc, parent: &Target, value: &Data) -> Result<(), String> {
    let id = match parent {
        Target::Map(map) => map.id(),
        Target::List(list) => list.id(),
    };
    let above = doc
        .get_path_to_container(&id)
        .ok_or("that item is gone: someone removed it")?
        .len();
    if above + levels(value) > MAX_DEPTH {
        return Err(format!("nested deeper than {MAX_DEPTH}"));
    }
    Ok(())
}

/// How many tables and lists `value` puts inside one another.
fn levels(value: &Data) -> usize {
    match value {
        Data::Map(fields) => 1 + fields.values().map(levels).max().unwrap_or(0),
        Data::List(items) => 1 + items.iter().map(levels).max().unwrap_or(0),
        _ => 0,
    }
}

/// About the most `value` can add to a saved document. A change names each key
/// once, but the document keeps it again in every table that has it.
pub(super) fn weight(value: &Data) -> usize {
    match value {
        Data::String(string) => 16 + string.len(),
        Data::Map(fields) => fields.iter().fold(128, |size, (key, value)| {
            size.saturating_add(16 + key.len() + weight(value))
        }),
        Data::List(items) => items
            .iter()
            .fold(128, |size, item| size.saturating_add(16 + weight(item))),
        _ => 16,
    }
}

/// Refuses the keys kept for items' ids.
fn kept(key: &str) -> Result<(), String> {
    if key == ID_KEY || key.starts_with(ID_PREFIX) {
        return Err(format!("{key:?} is kept for items' ids"));
    }
    Ok(())
}

fn put(map: &LoroMap, key: &str, value: &Data) -> Result<(), String> {
    kept(key)?;
    match value {
        Data::Nil => map.delete(key).map_err(text),
        Data::Map(fields) => fill_map(
            &map.insert_container(key, LoroMap::new()).map_err(text)?,
            fields,
        ),
        Data::List(items) => fill_list(
            &map.insert_container(key, LoroMovableList::new())
                .map_err(text)?,
            items,
        ),
        _ => map.insert(key, scalar(value)?).map_err(text),
    }
}

fn add(list: &LoroMovableList, at: usize, value: &Data) -> Result<(), String> {
    match value {
        Data::Map(fields) => fill_map(
            &list.insert_container(at, LoroMap::new()).map_err(text)?,
            fields,
        ),
        Data::List(items) => fill_list(
            &list
                .insert_container(at, LoroMovableList::new())
                .map_err(text)?,
            items,
        ),
        _ => list.insert(at, scalar(value)?).map_err(text),
    }
}

fn fill_map(map: &LoroMap, fields: &BTreeMap<String, Data>) -> Result<(), String> {
    fields
        .iter()
        .try_for_each(|(key, value)| put(map, key, value))
}

fn fill_list(list: &LoroMovableList, items: &[Data]) -> Result<(), String> {
    items
        .iter()
        .enumerate()
        .try_for_each(|(at, item)| add(list, at, item))
}

fn scalar(value: &Data) -> Result<LoroValue, String> {
    Ok(match value {
        Data::Bool(b) => LoroValue::Bool(*b),
        Data::Integer(n) => LoroValue::I64(*n),
        Data::Number(n) => LoroValue::Double(*n),
        Data::String(s) => LoroValue::from(s.as_str()),
        Data::Nil => return Err("a list can't hold nil".to_owned()),
        Data::Map(_) | Data::List(_) | Data::VirtualList(_) => {
            return Err("only plain values and tables are shared".to_owned());
        },
    })
}

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// What a document holds, as a mod reads it: each table with its `_id`.
pub(super) fn value(doc: &LoroDoc) -> Data {
    let mut root = BTreeMap::new();
    doc.get_map(ROOT).for_each(|key, value| {
        root.insert(key.to_owned(), of(value));
    });
    Data::Map(root)
}

fn of(value: ValueOrContainer) -> Data {
    match value {
        ValueOrContainer::Value(value) => plain(value),
        ValueOrContainer::Container(Container::Map(map)) => {
            let mut fields = BTreeMap::new();
            map.for_each(|key, value| {
                fields.insert(key.to_owned(), of(value));
            });
            fields.insert(ID_KEY.to_owned(), Data::String(map.id().to_string()));
            Data::Map(fields)
        },
        ValueOrContainer::Container(Container::MovableList(list)) => {
            let mut items = Vec::with_capacity(list.len());
            list.for_each(|value| items.push(of(value)));
            Data::List(items)
        },
        ValueOrContainer::Container(Container::List(list)) => {
            let mut items = Vec::with_capacity(list.len());
            list.for_each(|value| items.push(of(value)));
            Data::List(items)
        },
        ValueOrContainer::Container(Container::Text(text)) => Data::String(text.to_string()),
        ValueOrContainer::Container(_) => Data::Nil,
    }
}

fn plain(value: LoroValue) -> Data {
    match value {
        LoroValue::Bool(b) => Data::Bool(b),
        LoroValue::I64(n) => Data::Integer(n),
        LoroValue::Double(n) => Data::Number(n),
        LoroValue::String(s) => Data::String(s.to_string()),
        LoroValue::List(items) => Data::List(items.iter().cloned().map(plain).collect()),
        LoroValue::Map(fields) => Data::Map(
            fields
                .iter()
                .map(|(key, value)| (key.clone(), plain(value.clone())))
                .collect(),
        ),
        LoroValue::Null | LoroValue::Binary(_) | LoroValue::Container(_) => Data::Nil,
    }
}
