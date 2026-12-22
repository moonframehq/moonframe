//! `ui.luau`'s keys: the source, the trust gate, and the messages it sends
//! its mod.

use {
    super::*,
    crate::luau_mount::MAX_SOURCE,
    std::{cell::RefCell, collections::VecDeque, sync::Arc},
};

/// Hashes a mod may list in `approved`.
const MAX_APPROVED: usize = 256;

impl Build for LuauMount {
    const KEYS: &'static [&'static [&'static str]] = &[TYPE, LOOK, &[
        "id", "source", "trusted", "approved", "run", "send",
    ]];

    fn build(_: Element, fields: &Fields, _: &mut Tree<'_>) -> Result<Self, Error> {
        let Some(Source(source, hash)) = fields.get::<Source>("source")? else {
            return Err(fields
                .cx()
                .key("source")
                .fail("a `ui.luau` runs its `source`, a mod's main chunk"));
        };
        let approved = fields.get::<Vec<String>>("approved")?.unwrap_or_default();
        if approved.len() > MAX_APPROVED {
            return Err(fields
                .cx()
                .key("approved")
                .fail(format!("more than {MAX_APPROVED} hashes")));
        }
        let trusted = fields.get("trusted")?.unwrap_or(false);
        Ok(Self {
            look: Look::from_fields(fields)?,
            id: fields
                .get::<BrowserId>("id")?
                .map_or_else(|| "luau".to_owned(), |id| id.0),
            runs: trusted || approved.contains(&hash),
            source,
            hash,
            run: fields.get("run")?,
            send: fields.get("send")?,
        })
    }
}

/// Sources read lately and their hashes, so a view drawn again with the
/// same source neither copies nor hashes it again.
const KEPT: usize = 8;

thread_local! {
    static HASHED: RefCell<VecDeque<(Arc<str>, String)>> = const { RefCell::new(VecDeque::new()) };
}

/// A component's source, up to [`MAX_SOURCE`] bytes, and its hash.
struct Source(Arc<str>, String);

impl Read for Source {
    fn read(value: &Value, cx: &Cx) -> Result<Self, Error> {
        let Value::String(text) = value else {
            return Err(cx.fail("expected the component's source, a string"));
        };
        let bytes = text.as_bytes();
        if bytes.len() > MAX_SOURCE {
            return Err(cx.fail(format!("longer than {MAX_SOURCE} bytes")));
        }
        // Only the very same bytes reuse a hash: an approval is kept by it.
        let kept = HASHED.with_borrow_mut(|hashed| {
            let at = hashed
                .iter()
                .position(|(source, _)| source.as_bytes() == &bytes[..])?;
            let entry = hashed.remove(at)?;
            hashed.push_front(entry.clone());
            Some(entry)
        });
        if let Some((source, hash)) = kept {
            return Ok(Self(source, hash));
        }
        let source: Arc<str> = text.to_string_lossy().into();
        let hash = source_hash(&source);
        HASHED.with_borrow_mut(|hashed| {
            hashed.push_front((source.clone(), hash.clone()));
            hashed.truncate(KEPT);
        });
        Ok(Self(source, hash))
    }
}
