//! How the user has an app with chats laid out, the same for every window of
//! the app and at every launch: `{ interface = { navigation = "none" } }`
//! picks a style for one of [`PARTS`] (what shows on the left, and how open
//! chats show together), and `false` goes back to the app's own.
//! `app.chat.interface` is what was picked. Which styles there are, and what
//! shows when one is gone, is the shell's to say.
use {
    super::{Shared, lock},
    serde_json::{Map, Value, json},
};

/// What a style may be picked for.
const PARTS: &[&str] = &["layout", "navigation"];

#[derive(Default)]
pub(crate) struct Interface(Map<String, Value>);

/// A style's name: a word, or that of the mod that draws it.
fn named(name: &str) -> bool {
    (1..=80).contains(&name.len()) && !name.chars().any(char::is_control)
}

impl Interface {
    /// Also the record [`Self::restore`] reads.
    pub(crate) fn shared(&self) -> Value {
        Value::Object(self.0.clone())
    }

    pub(crate) fn restore(record: &Value) -> Self {
        let mut interface = Self::default();
        for (part, style) in record.as_object().into_iter().flatten() {
            // One a later version wrote may name what this one has not.
            let _ = interface.pick(part, style);
        }
        interface
    }

    fn pick(&mut self, part: &str, style: &Value) -> Result<(), String> {
        if !PARTS.contains(&part) {
            return Err(format!("`interface` has {}", PARTS.join(", ")));
        }
        match style {
            Value::Bool(false) => {
                self.0.remove(part);
            },
            Value::String(name) if named(name) => {
                self.0.insert(part.to_owned(), style.clone());
            },
            _ => return Err(format!("`{part}` is the name of a style, or false")),
        }
        Ok(())
    }
}

/// `interface`.
pub(crate) fn handle(shared: &Shared, message: &Value) -> Result<Option<Value>, String> {
    let Some(picks) = message["interface"].as_object() else {
        return Err("`interface` is { <part> = <style> }".to_owned());
    };
    let mut state = lock(shared);
    // All of them or none.
    let mut next = Interface(state.interface.0.clone());
    for (part, style) in picks {
        next.pick(part, style)?;
    }
    state.interface = next;
    state.unsaved = true;
    state.dirty = true;
    Ok(Some(json!({ "interface": state.interface.shared() })))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_style_is_picked_kept_and_given_up() {
        let mut interface = Interface::default();
        interface.pick("navigation", &json!("none")).unwrap();
        assert_eq!(interface.shared(), json!({ "navigation": "none" }));
        let again = Interface::restore(&interface.shared());
        assert_eq!(again.shared(), interface.shared());
        interface.pick("layout", &json!("stacked")).unwrap();
        interface.pick("navigation", &json!(false)).unwrap();
        assert_eq!(interface.shared(), json!({ "layout": "stacked" }));
        interface.pick("layout", &json!(false)).unwrap();
        assert_eq!(interface.shared(), json!({}));
    }

    #[test]
    fn what_is_no_style_or_no_part_is_refused_and_not_restored() {
        let mut interface = Interface::default();
        assert!(interface.pick("navigation", &json!("")).is_err());
        assert!(interface.pick("navigation", &json!(3)).is_err());
        assert!(interface.pick("door", &json!("none")).is_err());
        let record = json!({ "door": "none", "navigation": "icons" });
        assert_eq!(
            Interface::restore(&record).shared(),
            json!({ "navigation": "icons" })
        );
        assert_eq!(Interface::restore(&Value::Null).shared(), json!({}));
    }
}
