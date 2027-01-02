//! Whether a mod takes back what it kept: its `init` gets the state of the
//! last launch, or of the file before an edit, as `previous`. One that never
//! looks at it starts over each time, and what the user did there is lost.

use {
    super::Module,
    crate::{Data, Error},
    mlua::Value,
    std::path::Path,
};

/// Runs `init` on state it kept and answers whether any run used it:
///
/// 1. a stand-in that notices being read, for the usual `previous or {}`;
/// 2. plain copies whose values differ, for a read the stand-in can't notice
///    (`rawget`, `pairs`, `next`): what `init` makes of them differs too.
///
/// An `init` that fails on one of them did look.
const USES: &str = r#"
local init, kept, props = ...
local MARK = "\0kept"

-- `value` again; with `by`, each value in it changed.
local function copy(value: any, by: number?): any
	if type(value) == "table" then
		local new = {}
		for key, item in next, value do
			new[key] = copy(item, by)
		end
		if by then
			new[MARK] = by
		end
		return new
	elseif not by then
		return value
	elseif type(value) == "number" then
		return value + by
	elseif type(value) == "boolean" then
		return not value
	end
	return value .. MARK
end

local function same(a: any, b: any): boolean
	if type(a) ~= "table" or type(b) ~= "table" then
		return a == b or (a ~= a and b ~= b)
	end
	for key, item in next, a do
		if not same(item, rawget(b, key)) then
			return false
		end
	end
	for key in next, b do
		if rawget(a, key) == nil then
			return false
		end
	end
	return true
end

if type(kept) == "table" then
	local used = false
	local seen = copy(kept)
	local watch = {
		__index = function(_, key)
			used = true
			return seen[key]
		end,
		__iter = function()
			used = true
			return next, seen
		end,
		__len = function()
			used = true
			return #seen
		end,
	}
	local ran, state = pcall(init, setmetatable({}, watch), props, true)
	if not ran or used or (type(state) == "table" and getmetatable(state) == watch) then
		return true
	end
end

local ran, before = pcall(init, copy(kept), props, true)
if not ran then
	return true
end
for _, by in { 1, -1 } do
	local worked, after = pcall(init, copy(kept, by), props, true)
	if not worked or not same(before, after) then
		return true
	end
end
return false
"#;

impl Module {
    /// Whether it keeps state that its `init` then ignores, so each launch
    /// and each edit loses it. It runs `init`, so call it on a module made
    /// for this ([`Module::stage`]).
    ///
    /// False when it can't be sure, as a window that works must never fail:
    ///
    /// - without an `update` (nothing the user does changes the state), an
    ///   `init` (the state is handed back as it was) or a first state;
    /// - with `rawget`, which could read a field the first state lacks;
    /// - for a number or text that `init` takes but makes nothing of: it may
    ///   only accept some (`if previous == "week"`).
    pub(crate) fn forgets(&self, first: &Data) -> Result<bool, Error> {
        let source = self.capture_source.as_deref().unwrap_or_default();
        self.forgets_from(first, source)
    }

    /// The same of what it holds now, for a component too, whose text is in
    /// `file`. False when that cannot be read.
    pub(crate) fn forgets_kept(&self, file: Option<&Path>) -> Result<bool, Error> {
        let Some(source) = file.and_then(|file| crate::disk::read_to_string(file).ok()) else {
            return Ok(false);
        };
        self.forgets_from(&self.state()?, &source)
    }

    /// Whether messages change its state.
    pub(crate) fn changes(&self) -> bool {
        self.definition.update.is_some()
    }

    fn forgets_from(&self, first: &Data, source: &str) -> Result<bool, Error> {
        let (Some(init), Some(_)) = (&self.definition.init, &self.definition.update) else {
            return Ok(false);
        };
        if *first == Data::Nil || source.contains("rawget") {
            return Ok(false);
        }
        let kept = first.to_lua(&self.lua)?;
        if matches!(
            kept,
            Value::Integer(_) | Value::Number(_) | Value::String(_)
        ) {
            let info = init.info();
            if info.num_params > 0 || info.is_vararg {
                return Ok(false);
            }
        }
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
            "function() return 0 end",
            "function() return 'week' end",
            "function() return false end",
            "function(previous) return false end",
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
            "function(previous) return { done = previous and rawget(previous, 'done') or {} } end",
            "function(previous) return { open = previous and rawget(previous, 'open') } end",
            "function(previous) local s = { done = {} } for k, v in next, previous or {} do s[k] = v end return s end",
            "function(previous) return previous or 0 end",
            "function(previous) return math.clamp(previous or 3, 1, 3) end",
            "function(previous) return if previous == 'month' then previous else 'week' end",
            "function(previous) return previous == true end",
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
