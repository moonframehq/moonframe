//! `app:page`: an agent's side of a `ui.browser` with a `profile`, for the
//! mod that shows it: `{ browser = "agent", act = "click", element = "s1e2",
//! reply = { call = msg.call } }`. The mod hears `reply` back with what came
//! of it, or `error`.

use {
    super::APP,
    crate::{Data, Error, is_remote_url, with_fields},
    std::collections::BTreeMap,
};

/// Longest text a field is filled with.
const MAX_TEXT: usize = 32 * 1024;
/// Longest name of a browser or an element.
const MAX_NAME: usize = 200;
/// Furthest one scroll goes, in the page's pixels.
const MAX_SCROLL: f64 = 100_000.0;

/// What `app:page` does to the page of a `ui.browser`.
#[derive(Clone, Debug, PartialEq)]
pub struct PageRequest {
    /// The element's `id`.
    pub browser: String,
    pub act: PageAct,
    pub reply: Option<Data>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PageAct {
    /// Goes to a web address, even the one it shows.
    Go(String),
    /// To the page before.
    Back,
    /// Its text, and what can be used in it, each with a name such as `s1e2`.
    Read,
    Click(String),
    /// Replaces what a field holds, or picks a list's option.
    Fill {
        element: String,
        text: String,
    },
    Press {
        element: String,
        key: PageKey,
    },
    Scroll {
        x: i32,
        y: i32,
    },
    /// What shows of it, as a PNG in the image cache.
    Picture,
    /// Refuses all the others until it is `false`, and drops the answers
    /// still on their way.
    Pause(bool),
}

tokens! {
    /// A key `app:page` presses.
    PageKey {
        ArrowDown = "down",
        ArrowLeft = "left",
        ArrowRight = "right",
        ArrowUp = "up",
        Enter = "enter",
        Escape = "escape",
    }
}

impl PageRequest {
    /// What the mod hears, if it asked to: `told`, or why it was not done.
    pub fn answer(&self, told: Result<BTreeMap<String, Data>, String>) -> Option<Data> {
        let reply = self.reply.as_ref()?;
        let fields =
            told.unwrap_or_else(|error| BTreeMap::from([("error".to_owned(), error.into())]));
        Some(with_fields(reply, fields))
    }
}

/// The keys `act` takes besides `browser`, `act` and `reply`.
fn takes(act: &str) -> Option<&'static [&'static str]> {
    Some(match act {
        "read" | "picture" | "back" => &[],
        "go" => &["url"],
        "click" => &["element"],
        "fill" => &["element", "text"],
        "press" => &["element", "key"],
        "scroll" => &["x", "y"],
        "pause" => &["paused"],
        _ => return None,
    })
}

/// `{ browser, act, reply }`, with what the act takes.
pub(super) fn page(msg: &Data) -> Result<PageRequest, Error> {
    let fail = |problem: &str| Error::new(format!("`{APP}page`: {problem}"));
    let Data::Map(fields) = msg else {
        return Err(fail(
            "takes { browser = \"<id>\", act = \"read\", reply = <msg> }",
        ));
    };
    let text = |key: &str, max: usize| match fields.get(key) {
        Some(Data::String(text)) if text.len() <= max => Ok(text.clone()),
        Some(Data::String(_)) => Err(fail(&format!("`{key}` is longer than {max} bytes"))),
        _ => Err(fail(&format!("`{key}` is a string"))),
    };
    let act = text("act", MAX_NAME)?;
    let takes = takes(&act).ok_or_else(|| {
        fail("`act` is \"go\", \"back\", \"read\", \"click\", \"fill\", \"press\", \"scroll\", \"picture\" or \"pause\"")
    })?;
    if let Some(key) = (fields.keys()).find(|key| {
        !matches!(key.as_str(), "browser" | "act" | "reply") && !takes.contains(&key.as_str())
    }) {
        return Err(fail(&format!("\"{act}\" takes no `{key}`")));
    }
    let by = |key: &str| {
        let by = match fields.get(key) {
            None | Some(Data::Nil) => return Ok(0),
            Some(Data::Integer(by)) => *by as f64,
            Some(Data::Number(by)) => *by,
            Some(_) => f64::NAN,
        };
        if by.abs() <= MAX_SCROLL {
            Ok(by.round() as i32)
        } else {
            Err(fail(&format!(
                "`{key}` is a number, up to {MAX_SCROLL} either way"
            )))
        }
    };
    let element = || text("element", MAX_NAME);
    let act = match act.as_str() {
        "go" => PageAct::Go(
            (text("url", MAX_TEXT).ok())
                .filter(|url| is_remote_url(url))
                .ok_or_else(|| fail("`url` is an http or https address"))?,
        ),
        "back" => PageAct::Back,
        "read" => PageAct::Read,
        "click" => PageAct::Click(element()?),
        "fill" => PageAct::Fill {
            element: element()?,
            text: text("text", MAX_TEXT)?,
        },
        "press" => PageAct::Press {
            element: element()?,
            key: PageKey::parse(&text("key", MAX_NAME)?)
                .ok_or_else(|| fail(&format!("`key` is one of {}", PageKey::NAMES.join(", "))))?,
        },
        "scroll" => PageAct::Scroll {
            x: by("x")?,
            y: by("y")?,
        },
        "picture" => PageAct::Picture,
        _ => match fields.get("paused") {
            Some(Data::Bool(paused)) => PageAct::Pause(*paused),
            _ => return Err(fail("`paused` is a boolean")),
        },
    };
    let browser = text("browser", MAX_NAME)?;
    if !crate::node::is_plain_id(&browser) {
        return Err(fail("`browser` must be a plain ui.browser id"));
    }
    Ok(PageRequest {
        browser,
        act,
        reply: (fields.get("reply"))
            .filter(|reply| **reply != Data::Nil)
            .cloned(),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn read(fields: &[(&str, Data)]) -> Result<PageAct, String> {
        let mut msg = BTreeMap::from([("browser".to_owned(), "agent".into())]);
        msg.extend(
            fields
                .iter()
                .map(|(key, value)| ((*key).to_owned(), value.clone())),
        );
        page(&Data::Map(msg))
            .map(|request| request.act)
            .map_err(|error| error.to_string())
    }

    #[test]
    fn each_act_takes_its_own() {
        let act = |name: &str| ("act", Data::from(name));
        let element = ("element", Data::from("s1e2"));
        for id in ["", "child#one/a", "a/b", &"x".repeat(65)] {
            assert!(read(&[act("read"), ("browser", id.into())]).is_err());
        }
        assert_eq!(read(&[act("read")]), Ok(PageAct::Read));
        assert_eq!(
            read(&[act("press"), element.clone(), ("key", "enter".into())]),
            Ok(PageAct::Press {
                element: "s1e2".to_owned(),
                key: PageKey::Enter
            })
        );
        assert_eq!(
            read(&[act("scroll"), ("y", 300.into())]),
            Ok(PageAct::Scroll { x: 0, y: 300 })
        );
        assert_eq!(
            read(&[act("pause"), ("paused", true.into())]),
            Ok(PageAct::Pause(true))
        );
        let go = |url: &str| read(&[act("go"), ("url", url.into())]);
        assert_eq!(
            go("http://localhost:3000"),
            Ok(PageAct::Go("http://localhost:3000".to_owned()))
        );
        for url in ["file:///etc/passwd", "javascript:alert(1)", "a.test"] {
            assert!(go(url).unwrap_err().contains("http or https"), "{url}");
        }
        for (wrong, why) in [
            (vec![act("run")], "`act` is"),
            (vec![act("read"), element.clone()], "takes no `element`"),
            (vec![act("click")], "`element` is a string"),
            (
                vec![act("press"), element, ("key", "f1".into())],
                "`key` is one of",
            ),
            (vec![act("scroll"), ("y", 1e9.into())], "`y` is a number"),
            (vec![act("pause")], "`paused` is a boolean"),
        ] {
            assert!(read(&wrong).unwrap_err().contains(why), "{why}");
        }
    }

    #[test]
    fn the_mod_hears_its_own_message_back() {
        let mut request = PageRequest {
            browser: "agent".to_owned(),
            act: PageAct::Read,
            reply: Some(Data::map([("call", "c1".into())])),
        };
        let heard = request.answer(Err("gone".to_owned())).unwrap();
        assert_eq!(heard.get("call"), Some(&"c1".into()));
        assert_eq!(heard.get("error"), Some(&"gone".into()));
        request.reply = None;
        assert!(request.answer(Ok(BTreeMap::new())).is_none());
    }
}
