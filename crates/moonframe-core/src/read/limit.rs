//! Tighter limits on reading one view, for a reader of untrusted ones (a
//! `ui.luau` component): fewer elements, and a cap on what the reader may
//! copy out of Luau. A view can name one long string many times, so before
//! anything is read, [`measure`] walks the returned value as the reader
//! does (raw, without metamethods) and counts every string each time it
//! appears, keys included. Nothing the reader copies, a label, a class, a
//! refused key quoted in an error, lies outside that walk.
//! Without [`within`], reading is limited only as usual.

use {
    super::DataProxy,
    crate::{Data, Error},
    mlua::Value,
    std::cell::Cell,
};

#[derive(Clone, Copy)]
struct Limit {
    nodes: usize,
    bytes: usize,
    entries: usize,
}

thread_local! {
    static LIMIT: Cell<Option<Limit>> = const { Cell::new(None) };
}

/// Runs `read` on this thread with views limited to `nodes` elements, and
/// to `entries` table entries holding `bytes` of text in all.
pub(crate) fn within<T>(
    nodes: usize,
    bytes: usize,
    entries: usize,
    read: impl FnOnce() -> Result<T, Error>,
) -> Result<T, Error> {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            LIMIT.set(None);
        }
    }
    let _reset = Reset;
    LIMIT.set(Some(Limit {
        nodes,
        bytes,
        entries,
    }));
    read()
}

/// The most elements this view may have, `usual` unless [`within`] says
/// fewer.
pub(crate) fn nodes(usual: usize) -> usize {
    LIMIT.get().map_or(usual, |limit| limit.nodes.min(usual))
}

/// Under [`within`], refuses a view that holds more text or entries than
/// it allows, or a function or host object the reader would call into or
/// copy from. Walks with its own stack, so no nesting overflows it.
pub(crate) fn measure(value: &Value) -> Result<(), Error> {
    let Some(limit) = LIMIT.get() else {
        return Ok(());
    };
    let over = || {
        Error::new(format!(
            "draws more than {} bytes of text or {} values",
            limit.bytes, limit.entries
        ))
    };
    let (mut bytes, mut entries) = (0usize, 0usize);
    let mut stack = vec![value.clone()];
    while let Some(value) = stack.pop() {
        entries += 1;
        if entries > limit.entries {
            return Err(over());
        }
        match value {
            Value::String(text) => bytes += text.as_bytes().len(),
            Value::Table(table) => {
                let mut full = false;
                let walked = table.for_each::<Value, Value>(|key, value| {
                    if stack.len() + entries > limit.entries {
                        full = true;
                        return Err(mlua::Error::runtime("full"));
                    }
                    stack.push(key);
                    stack.push(value);
                    Ok(())
                });
                if full {
                    return Err(over());
                }
                walked?;
            },
            Value::UserData(ud) => match ud.borrow::<DataProxy>() {
                Ok(proxy) => {
                    bytes = bytes.saturating_add(proxy.data().map_or(0, |data| {
                        size(data, limit.bytes.saturating_sub(bytes).saturating_add(1))
                    }));
                },
                Err(_) => return Err(Error::new("a view may hold no host objects")),
            },
            Value::Function(_) | Value::Thread(_) => {
                return Err(Error::new("a view may hold no functions"));
            },
            _ => {},
        }
        if bytes > limit.bytes {
            return Err(over());
        }
    }
    Ok(())
}

/// The bytes of text in `data`, counting stops past `most`.
fn size(data: &Data, most: usize) -> usize {
    let mut total = 0usize;
    let mut stack = vec![data];
    while let Some(data) = stack.pop() {
        if total > most {
            break;
        }
        match data {
            Data::String(text) => total += text.len(),
            Data::List(items) => stack.extend(items),
            Data::Map(map) => {
                for (key, value) in map {
                    total += key.len();
                    stack.push(value);
                }
            },
            _ => total += 8,
        }
    }
    total
}
