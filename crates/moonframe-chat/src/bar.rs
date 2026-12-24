//! What the user keeps in the activity bar of an app with chats, and what they
//! took off it: mod names, the same for every window of the app and at every
//! launch. `{ keep_app = mod }` keeps one, after those kept before it, and
//! `{ drop_app = mod }` takes one off, so it stays off. `app.chat.bar` is
//! `{ kept, hidden }`. Which mods there are is the shell's to say.
use {
    super::{Shared, lock},
    serde_json::{Value, json},
};

/// The most of each: every one is shared at each publish.
const MOST: usize = 100;

#[derive(Default)]
pub(crate) struct Bar {
    /// In the order the bar shows them.
    kept: Vec<String>,
    hidden: Vec<String>,
}

/// A mod's name, which a package's may spell with `:` and `/`.
fn named(name: &str) -> bool {
    (1..=80).contains(&name.len()) && !name.chars().any(char::is_control)
}

impl Bar {
    /// Also the record `restore` reads.
    pub(crate) fn shared(&self) -> Value {
        json!({ "kept": self.kept, "hidden": self.hidden })
    }

    pub(crate) fn restore(record: &Value) -> Self {
        let list = |key: &str| {
            record
                .get(key)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter(|name| named(name))
                .take(MOST)
                .map(str::to_owned)
                .collect()
        };
        Self {
            kept: list("kept"),
            hidden: list("hidden"),
        }
    }

    fn put(&mut self, name: &str, keep: bool) -> Result<(), String> {
        if !named(name) {
            return Err("name an app".to_owned());
        }
        let (to, from) = if keep {
            (&mut self.kept, &mut self.hidden)
        } else {
            (&mut self.hidden, &mut self.kept)
        };
        if !to.iter().any(|one| one == name) {
            if to.len() >= MOST {
                if keep {
                    return Err(format!("{MOST} apps are kept already: remove one first"));
                }
                // The oldest one taken off may come back.
                to.remove(0);
            }
            to.push(name.to_owned());
        }
        from.retain(|one| one != name);
        Ok(())
    }
}

/// `keep_app` or `drop_app`.
pub(crate) fn handle(
    shared: &Shared,
    action: &str,
    message: &Value,
) -> Result<Option<Value>, String> {
    let name = message
        .get(action)
        .and_then(Value::as_str)
        .unwrap_or_default();
    let mut state = lock(shared);
    state.bar.put(name, action == "keep_app")?;
    state.unsaved = true;
    state.dirty = true;
    Ok(Some(json!({ "app": name })))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn kept_and_taken_off_are_one_or_the_other_and_come_back() {
        let mut bar = Bar::default();
        bar.put("window-1", true).unwrap();
        bar.put("timer", true).unwrap();
        bar.put("window-1", true).unwrap();
        assert_eq!(bar.kept, ["window-1", "timer"]);
        bar.put("window-1", false).unwrap();
        assert_eq!(
            (&bar.kept[..], &bar.hidden[..]),
            (&["timer".to_owned()][..], &["window-1".to_owned()][..])
        );
        let again = Bar::restore(&bar.shared());
        assert_eq!(again.shared(), bar.shared());
        assert!(bar.put("", true).is_err());
    }
}
