//! Elements the host keeps by an id: terminals, browsers and registered
//! views, and the ids and URLs they take.

use super::*;

impl Build for Terminal {
    const KEYS: &'static [&'static [&'static str]] = &[TYPE, LOOK, &[
        "id", "cwd", "engine", "backend", "draft", "exit", "shell",
    ]];

    fn build(_: Element, fields: &Fields, _: &mut Tree<'_>) -> Result<Self, Error> {
        Ok(Self {
            look: Look::from_fields(fields)?,
            id: fields
                .get::<TerminalId>("id")?
                .map_or_else(|| "terminal".to_owned(), |id| id.0),
            cwd: fields.get("cwd")?,
            engine: fields.get("engine")?.unwrap_or(TerminalEngine::Alacritty),
            backend: fields.get("backend")?.unwrap_or(TerminalBackend::Auto),
            draft: fields.get::<Draft>("draft")?.map(|draft| draft.0),
            exit: fields.get("exit")?,
            shell: fields.get("shell")?,
        })
    }
}

/// A terminal's `id`: one shell per mod and id, so it is short and plain.
struct TerminalId(String);

impl Read for TerminalId {
    fn read(value: &Value, cx: &Cx) -> Result<Self, Error> {
        plain_id(value, cx).map(Self)
    }
}

/// A command typed at a terminal's prompt, not run.
struct Draft(String);

impl Read for Draft {
    fn read(value: &Value, cx: &Cx) -> Result<Self, Error> {
        let text = String::read(value, cx)?;
        if is_plain_draft(&text) {
            Ok(Self(text))
        } else {
            Err(cx.fail(format!(
                "a draft is one line of 1 to {MAX_DRAFT} visible characters"
            )))
        }
    }
}

/// An id the host keeps something by: 1 to 64 of `a-z A-Z 0-9 - _`.
pub(super) fn plain_id(value: &Value, cx: &Cx) -> Result<String, Error> {
    let id = String::read(value, cx)?;
    if is_plain_id(&id) {
        Ok(id)
    } else {
        Err(cx.fail(format!(
            "an id is 1 to {MAX_TERMINAL_ID} of a-z, A-Z, 0-9, - and _"
        )))
    }
}

impl Build for Browser {
    const KEYS: &'static [&'static [&'static str]] = &[TYPE, LOOK, &[
        "id",
        "url",
        "folder",
        "storage",
        "profile",
        "zoom",
        "navigate",
        "loading",
        "popups",
        "block",
        "hide",
        "blocking",
        "resume_url",
    ]];

    fn build(_: Element, fields: &Fields, _: &mut Tree<'_>) -> Result<Self, Error> {
        let url = fields.get::<WebUrl>("url")?.map(|url| url.0);
        let resume_url = fields.get::<WebUrl>("resume_url")?.map(|url| url.0);
        if let Some(resume) = &resume_url
            && (!is_remote_url(resume) || !url.as_deref().is_some_and(is_remote_url))
        {
            return Err(fields
                .cx()
                .key("resume_url")
                .fail("resume_url and url must both be web addresses"));
        }
        let folder = fields.get::<AppFolder>("folder")?.map(|folder| folder.0);
        if url.is_some() && folder.is_some() {
            return Err(fields
                .cx()
                .key("folder")
                .fail("a browser shows a `url` or a `folder`, not both"));
        }
        let storage = fields.get::<StorageKey>("storage")?.map(|key| key.0);
        if storage.is_some() && folder.is_none() {
            return Err(fields
                .cx()
                .key("storage")
                .fail("`storage` keeps a folder app's localStorage: it goes with `folder`"));
        }
        let profile = fields.get::<StorageKey>("profile")?.map(|key| key.0);
        if profile.is_some() && folder.is_some() {
            return Err(fields
                .cx()
                .key("profile")
                .fail("`profile` is for web pages: a folder app keeps its own `storage`"));
        }
        let popups = fields
            .get::<hosts::PopupHosts>("popups")?
            .map_or_else(Vec::new, |hosts| hosts.0);
        if folder.is_some() && !popups.is_empty() {
            return Err(fields
                .cx()
                .key("popups")
                .fail("`popups` is for web pages, not a folder app"));
        }
        let block = Blocking {
            hosts: fields
                .get::<blocking::BlockedHosts>("block")?
                .map_or_else(Vec::new, |hosts| hosts.0),
            hide: fields
                .get::<blocking::Hidden>("hide")?
                .map_or_else(Vec::new, |hidden| hidden.0),
        };
        if folder.is_some() && !block.is_empty() {
            return Err(fields
                .cx()
                .key("block")
                .fail("`block` and `hide` are for web pages, not a folder app"));
        }
        Ok(Self {
            look: Look::from_fields(fields)?,
            id: fields
                .get::<BrowserId>("id")?
                .map_or_else(|| "browser".to_owned(), |id| id.0),
            popups,
            block: (!block.is_empty()).then(|| std::sync::Arc::new(block)),
            blocking: fields.get("blocking")?.unwrap_or(true),
            url,
            resume_url,
            zoom: fields.number("zoom", 0.25..=5.0)?.unwrap_or(1.0),
            navigate: fields.get("navigate")?,
            loading: fields.get("loading")?,
            folder,
            storage,
            profile,
        })
    }
}

/// A folder app's folder: an absolute path.
struct AppFolder(PathBuf);

impl Read for AppFolder {
    fn read(value: &Value, cx: &Cx) -> Result<Self, Error> {
        const MAX: usize = 4096;
        let path = String::read(value, cx)?;
        let folder = PathBuf::from(&path);
        if folder.is_absolute() && path.len() <= MAX && !path.contains('\0') {
            Ok(Self(folder))
        } else {
            Err(cx.fail("a folder is an absolute path, at most 4096 bytes"))
        }
    }
}

/// The key a folder app's `localStorage` is kept under: `notes`, `acme.v2`.
struct StorageKey(String);

impl Read for StorageKey {
    fn read(value: &Value, cx: &Cx) -> Result<Self, Error> {
        let key = String::read(value, cx)?;
        let plain = !key.is_empty()
            && key.len() <= 64
            && !key.starts_with('.')
            && key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
        if plain {
            Ok(Self(key))
        } else {
            Err(cx
                .fail("a storage key is 1 to 64 of a-z, A-Z, 0-9, -, _ and ., not starting with ."))
        }
    }
}

impl Build for View {
    const KEYS: &'static [&'static [&'static str]] = &[TYPE, LOOK, &["name", "id", "props"]];

    fn build(_: Element, fields: &Fields, _: &mut Tree<'_>) -> Result<Self, Error> {
        let name = fields.get::<ViewName>("name")?.ok_or_else(|| {
            fields
                .cx()
                .key("name")
                .fail("a view needs the `name` the app registered")
        })?;
        Ok(Self {
            look: Look::from_fields(fields)?,
            name: name.0,
            id: fields
                .get::<BrowserId>("id")?
                .map_or_else(|| "view".to_owned(), |id| id.0),
            props: fields.get("props")?.unwrap_or(Data::Nil),
        })
    }
}

/// The name an app registered a view by: `herdr.workspace`, `chart`.
struct ViewName(String);

impl Read for ViewName {
    fn read(value: &Value, cx: &Cx) -> Result<Self, Error> {
        let name = String::read(value, cx)?;
        let plain = !name.is_empty()
            && name.len() <= 64
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
        if plain {
            Ok(Self(name))
        } else {
            Err(cx.fail("a view's name is 1 to 64 of a-z, A-Z, 0-9, -, _ and ."))
        }
    }
}

/// A browser's `id`, kept by the mod like a terminal's.
pub(super) struct BrowserId(pub(super) String);

impl Read for BrowserId {
    fn read(value: &Value, cx: &Cx) -> Result<Self, Error> {
        plain_id(value, cx).map(Self)
    }
}

/// A browser's `url`: only web and file addresses, never a script or an
/// app's own scheme.
struct WebUrl(String);

impl Read for WebUrl {
    fn read(value: &Value, cx: &Cx) -> Result<Self, Error> {
        let url = String::read(value, cx)?;
        if is_web_url(&url) {
            Ok(Self(url))
        } else {
            Err(cx.fail(format!(
                "`{}` is not an http, https or file address",
                url.chars().take(80).collect::<String>()
            )))
        }
    }
}
