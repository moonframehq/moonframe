//! Telegram's Bot API: a few methods, over HTTPS. The token is part of each
//! address, so no address, and no error that may name one, is ever told or
//! logged.

use {
    super::record::Bot,
    secrecy::{ExposeSecret as _, SecretString},
    serde_json::{Value, json},
    std::{sync::Arc, time::Duration},
};

/// How long Telegram holds a question for news while there is none.
pub(super) const HOLDS: u64 = 25;
/// The largest answer read: a hundred messages.
const LIMIT: u64 = 4 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Fault {
    // keep-sorted start
    /// What was asked was wrong, and how.
    Bad(String),
    /// Another program reads the bot's messages.
    Busy,
    /// Too much at once: not before then.
    Later(Duration),
    /// It does not take the token.
    Refused,
    Unreachable,
    // keep-sorted end
}

/// Calls a method and waits for it: the network, or a test's stand-in.
pub(super) type Call =
    Arc<dyn Fn(&SecretString, &str, &Value) -> Result<Value, Fault> + Send + Sync>;

pub(super) fn network() -> Call {
    let agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_global(Some(Duration::from_secs(HOLDS + 15)))
        .https_only(true)
        .max_redirects(0)
        .http_status_as_error(false)
        .user_agent("Moonframe")
        .build()
        .new_agent();
    Arc::new(move |token, method, args| {
        let url = format!(
            "https://api.telegram.org/bot{}/{method}",
            token.expose_secret()
        );
        let mut response = agent
            .post(&url)
            .header("Content-Type", "application/json")
            .send(args.to_string())
            .map_err(|_| Fault::Unreachable)?;
        let status = response.status().as_u16();
        let text = response
            .body_mut()
            .with_config()
            .limit(LIMIT)
            .read_to_string()
            .map_err(|_| Fault::Unreachable)?;
        answer(status, &serde_json::from_str(&text).unwrap_or_default())
    })
}

fn answer(status: u16, body: &Value) -> Result<Value, Fault> {
    if status == 200 && body["ok"] == true {
        return Ok(body["result"].clone());
    }
    Err(match status {
        401 | 404 => Fault::Refused,
        409 => Fault::Busy,
        429 => {
            let after = body["parameters"]["retry_after"].as_u64().unwrap_or(5);
            Fault::Later(Duration::from_secs(after.clamp(1, 300)))
        },
        400..500 => {
            let why = body["description"].as_str().unwrap_or("refused");
            Fault::Bad(why.chars().take(200).collect())
        },
        _ => Fault::Unreachable,
    })
}

/// Whether `text` has the shape of a token, so it is safe in an address.
pub(super) fn is_token(text: &str) -> bool {
    text.split_once(':').is_some_and(|(id, key)| {
        (5..=20).contains(&id.len())
            && id.bytes().all(|byte| byte.is_ascii_digit())
            && (30..=100).contains(&key.len())
            && key
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    })
}

/// The bot `token` is for, if this app can have it to itself.
pub(super) fn check(call: &Call, token: &SecretString) -> Result<Bot, String> {
    let ask = |method: &str| {
        call(token, method, &json!({})).map_err(|fault| match fault {
            Fault::Refused => "Telegram does not know this token. Copy it again.".to_owned(),
            Fault::Unreachable | Fault::Busy => "Telegram can't be reached. Try again.".to_owned(),
            Fault::Later(_) => "Telegram asks to wait. Try again in a minute.".to_owned(),
            Fault::Bad(why) => format!("Telegram said: {why}"),
        })
    };
    let me = ask("getMe")?;
    let bot = Bot::read(&me).ok_or("Telegram did not say which bot this is.")?;
    // Its messages go to a server: taking them away would break that.
    if ask("getWebhookInfo")?["url"]
        .as_str()
        .is_some_and(|url| !url.is_empty())
    {
        return Err("Another service uses this bot. Make a new one for this app.".to_owned());
    }
    Ok(bot)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_safe_in_an_address_is_a_token() {
        assert!(is_token("123456789:AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw"));
        for wrong in [
            "",
            "123456789",
            "123456789:short",
            "bot123456789:AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw",
            "123456789:AAHdqTcvCH1vGWJxfSeofSAs0K5P/../x",
            "123456789:AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw?x=1",
        ] {
            assert!(!is_token(wrong), "{wrong}");
        }
    }

    #[test]
    fn an_answer_says_what_to_do_next() {
        let ok = json!({ "ok": true, "result": [1] });
        assert_eq!(answer(200, &ok), Ok(json!([1])));
        let wait = json!({ "ok": false, "parameters": { "retry_after": 7 } });
        assert_eq!(
            answer(429, &wait),
            Err(Fault::Later(Duration::from_secs(7)))
        );
        assert_eq!(answer(401, &json!({})), Err(Fault::Refused));
        assert_eq!(answer(409, &json!({})), Err(Fault::Busy));
        assert_eq!(answer(502, &Value::Null), Err(Fault::Unreachable));
        let bad = json!({ "ok": false, "description": "can't parse entities" });
        assert_eq!(
            answer(400, &bad),
            Err(Fault::Bad("can't parse entities".to_owned()))
        );
    }

    /// That the address, TLS and the answers are as this file has them.
    #[test]
    #[ignore = "asks Telegram itself, with a token of nobody's"]
    fn telegram_refuses_a_made_up_token() {
        let token = SecretString::from("123456789:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA");
        assert_eq!(network()(&token, "getMe", &json!({})), Err(Fault::Refused));
    }
}
