//! Whether a mod takes back what it kept: its `init` gets the state of the
//! last launch, or of the file before an edit, as `previous`. One that never
//! looks at it starts over each time, and what the user did there is lost.

use {
    super::Module,
    crate::{Data, Error},
};

/// Runs `init` twice and answers whether either run used `previous`: first
/// with a stand-in that notices being read, then with a plain copy holding
/// one field more, for an `init` that copies it over in a way the stand-in
/// can't notice (`pairs`). An `init` that fails on one of them did look.
const USES: &str = r#"
local init, kept, props = ...
local MARK = "\0kept"
local used = false
local watch = {
	__index = function(_, key)
		used = true
		return kept[key]
	end,
	__iter = function()
		used = true
		return next, kept
	end,
	__len = function()
		used = true
		return #kept
	end,
}
local watched = setmetatable({}, watch)
local ran, state = pcall(init, watched, props, true)
if not ran or used or state == watched or (type(state) == "table" and getmetatable(state) == watch) then
	return true
end
local copy = table.clone(kept)
copy[MARK] = true
ran, state = pcall(init, copy, props, true)
return not ran or (type(state) == "table" and state[MARK] == true)
"#;

impl Module {
    /// Whether it keeps state that its `init` then ignores, so each launch
    /// and each edit loses it. It runs `init`, so call it on a module made
    /// for this ([`Module::stage`]). False without an `update` (nothing the
    /// user does changes it) or without an `init` (the state is handed back
    /// as it was).
    pub(crate) fn forgets(&self, first: &Data) -> Result<bool, Error> {
        let (Some(init), Some(_)) = (&self.definition.init, &self.definition.update) else {
            return Ok(false);
        };
        let mlua::Value::Table(kept) = first.to_lua(&self.lua)? else {
            return Ok(false);
        };
        self.meter.reset();
        let used = self.lua.load(USES).set_name("=kept").call::<bool>((
            init.clone(),
            kept,
            self.props.clone(),
        ))?;
        Ok(!used)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, crate::component::Library};

    fn forgets(fields: &str) -> bool {
        let source = format!("return mod {{ {fields}, view = function() return ui.text('') end }}");
        let library = Library::default();
        let first = Module::load("test", &source, None, false, None, &library)
            .unwrap()
            .state()
            .unwrap();
        Module::stage("test", &source, &first, &Data::Nil, &library)
            .unwrap()
            .forgets(&first)
            .unwrap()
    }

    #[test]
    fn an_init_that_ignores_previous_forgets() {
        for init in [
            "function() return { done = {} } end",
            "function(previous) return { done = {} } end",
            "function(previous) local state = { done = {}, week = 1 } return state end",
            "function() return {} end",
        ] {
            assert!(
                forgets(&format!("init = {init}, update = function() end")),
                "{init}"
            );
        }
    }

    #[test]
    fn an_init_that_uses_previous_in_any_way_does_not() {
        for init in [
            "function(previous) return previous or { done = {} } end",
            "function(previous) local s = previous or {} s.done = s.done or {} return s end",
            "function(previous) return { done = previous and previous.done or {} } end",
            "function(previous) return table.clone(previous or { done = {} }) end",
            "function(previous) local s = { done = {} } for k, v in previous or {} do s[k] = v end return s end",
            "function(previous) local s = { done = {} } for k, v in pairs(previous or {}) do s[k] = v end return s end",
        ] {
            assert!(
                !forgets(&format!("init = {init}, update = function() end")),
                "{init}"
            );
        }
    }

    #[test]
    fn a_mod_with_nothing_to_lose_does_not() {
        for fields in [
            "title = 'A map'",
            "update = function() end",
            "init = function() return { a = 1 } end",
            "init = function() end, update = function() end",
        ] {
            assert!(!forgets(fields), "{fields}");
        }
    }
}
