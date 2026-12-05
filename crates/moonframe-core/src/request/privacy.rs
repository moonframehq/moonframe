//! `app:privacy`: whether the user lets the app do what macOS guards in
//! System Settings' Privacy & Security, read without asking (or asking,
//! with `prompt`), and opening those settings at their pane, so a mod's
//! permissions page can say what is missing and take the user there:
//!
//! - `{ check = "screen-recording", prompt = true?, reply = <msg> }`: the
//!   mod hears `reply` with `allowed` (and `check`) added.
//! - `{ open = "screen-recording" }`: System Settings opens at that pane.
//!
//! Panes: `accessibility` (reading other apps, as `app:selection` does)
//! and `screen-recording` (reading the screen, as `app:capture` does).

use {
    super::APP,
    crate::{Data, Error, with_fields},
    std::collections::BTreeMap,
};

tokens! {
    /// A pane of System Settings' Privacy & Security.
    PrivacyPane {
        Accessibility = "accessibility",
        ScreenRecording = "screen-recording",
    }
}

/// What `app:privacy` asks.
#[derive(Clone, Debug, PartialEq)]
pub enum PrivacyRequest {
    /// Whether the app is allowed what `pane` guards; with `prompt`, macOS
    /// asks the user (once allowed, the app may need opening again).
    Check {
        pane: PrivacyPane,
        prompt: bool,
        reply: Data,
    },
    /// Opens System Settings at `pane`.
    Open(PrivacyPane),
}

impl PrivacyRequest {
    /// The message a check's `reply` becomes: `allowed`, and `check`, the
    /// pane it was about.
    pub fn answer(pane: PrivacyPane, reply: &Data, allowed: bool) -> Data {
        with_fields(
            reply,
            BTreeMap::from([
                ("allowed".to_owned(), Data::Bool(allowed)),
                ("check".to_owned(), Data::from(pane.name())),
            ]),
        )
    }
}

/// `{ check, prompt?, reply }` or `{ open }`.
pub(super) fn privacy(msg: &Data) -> Result<PrivacyRequest, Error> {
    let fail = |problem: &str| Error::new(format!("`{APP}privacy`: {problem}"));
    let usage = "takes { check = <pane>, prompt = true?, reply = <msg> } or { open = <pane> }";
    let Data::Map(fields) = msg else {
        return Err(fail(usage));
    };
    let pane = |value: &Data| match value {
        Data::String(name) => PrivacyPane::parse(name).ok_or_else(|| {
            fail(&format!(
                "no pane `{name}`; it knows {}",
                PrivacyPane::NAMES.join(", ")
            ))
        }),
        _ => Err(fail(&format!(
            "a pane is one of {}",
            PrivacyPane::NAMES.join(", ")
        ))),
    };
    match (fields.get("check"), fields.get("open")) {
        (Some(check), None) => {
            if let Some(key) = fields
                .keys()
                .find(|key| !matches!(key.as_str(), "check" | "prompt" | "reply"))
            {
                return Err(fail(&format!(
                    "unknown key `{key}`; a check takes check, prompt and reply"
                )));
            }
            let prompt = match fields.get("prompt") {
                None => false,
                Some(Data::Bool(prompt)) => *prompt,
                Some(_) => return Err(fail("`prompt` is true or false")),
            };
            let reply = fields
                .get("reply")
                .cloned()
                .ok_or_else(|| fail("a check needs `reply`: what the mod hears with `allowed`"))?;
            Ok(PrivacyRequest::Check {
                pane: pane(check)?,
                prompt,
                reply,
            })
        },
        (None, Some(open)) => {
            if fields.len() > 1 {
                return Err(fail("`open` comes alone"));
            }
            Ok(PrivacyRequest::Open(pane(open)?))
        },
        (Some(_), Some(_)) => Err(fail("takes `check` or `open`, not both")),
        (None, None) => Err(fail(usage)),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn map(pairs: &[(&str, Data)]) -> Data {
        Data::Map(
            pairs
                .iter()
                .map(|(key, value)| ((*key).to_owned(), value.clone()))
                .collect(),
        )
    }

    #[test]
    fn a_mod_checks_a_pane_or_opens_it() {
        assert_eq!(
            privacy(&map(&[
                ("check", Data::from("screen-recording")),
                ("reply", Data::from("checked")),
            ])),
            Ok(PrivacyRequest::Check {
                pane: PrivacyPane::ScreenRecording,
                prompt: false,
                reply: Data::from("checked"),
            })
        );
        assert_eq!(
            privacy(&map(&[("open", Data::from("accessibility"))])),
            Ok(PrivacyRequest::Open(PrivacyPane::Accessibility))
        );
        for (msg, said) in [
            (
                map(&[("check", Data::from("camera")), ("reply", Data::Nil)]),
                "no pane `camera`",
            ),
            (
                map(&[("check", Data::from("accessibility"))]),
                "needs `reply`",
            ),
            (
                map(&[("open", Data::from("accessibility")), ("reply", Data::Nil)]),
                "comes alone",
            ),
            (
                map(&[
                    ("check", Data::from("accessibility")),
                    ("open", Data::from("accessibility")),
                ]),
                "not both",
            ),
            (Data::from("screen-recording"), "takes {"),
        ] {
            let error = privacy(&msg).unwrap_err().to_string();
            assert!(error.contains(said), "{error}");
        }
    }

    #[test]
    fn a_checks_answer_says_whether_it_is_allowed() {
        let answer =
            PrivacyRequest::answer(PrivacyPane::ScreenRecording, &Data::from("checked"), true);
        let Data::Map(fields) = answer else {
            panic!("a table");
        };
        assert_eq!(fields.get("msg"), Some(&Data::from("checked")));
        assert_eq!(fields.get("allowed"), Some(&Data::Bool(true)));
        assert_eq!(fields.get("check"), Some(&Data::from("screen-recording")));
    }
}
