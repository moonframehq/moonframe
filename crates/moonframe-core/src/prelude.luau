-- The `ui` library and `mod`, set up in every module's state before it is
-- sealed, so a module can call them but not change them. Each `ui` function
-- tags a table with its element type; the host checks the rest.

local caller_line, raw_type, raw_isfrozen, raw_clone, record_guard, record_width = ...

local function element(kind: string, primary: string?)
	return function(props: any)
		local tag = raw_type(props)
		if tag == "table" then
			if raw_isfrozen(props) then
				props = table.clone(props)
			end
		elseif props == nil then
			props = {}
		elseif tag == "string" and primary then
			props = { [primary] = props }
		elseif type(props) == "table" then
			-- Read-only app proxies also present as tables to mods.
			props = table.clone(props)
		else
			error(`ui.{kind} takes a table`, 2)
		end
		-- `ui.text { "hi", tone = "muted" }` reads as `text = "hi"`.
		if primary and props[1] ~= nil and props[primary] == nil then
			props[primary] = props[1]
			props[1] = nil
		end
		props.type = kind
		props.__line = caller_line()
		return props
	end
end

local ui = {}
for _, kind in { "row", "column", "panel", "hsplit", "vsplit", "pane", "divider", "spacer", "popover", "overlay", "input", "line", "paths", "cells", "hatch", "progress", "map", "list", "revision_timeline" } do
	ui[kind] = element(kind)
end
ui.text = element("text", "text")
ui.badge = element("badge", "text")
ui.icon = element("icon", "name")
ui.image = element("image", "src")
ui.terminal = element("terminal", "id")
ui.browser = element("browser", "url")
ui.document = element("document", "html")
ui.video = element("video", "source")
ui.machine = element("machine", "name")
ui.markdown = element("markdown", "text")
ui.view = element("view", "name")
ui.luau = element("luau", "source")
-- `ui.diagram { id = "main", shapes = ..., links = ... }`: the built-in
-- `diagram` view (the `diagram` feature); every key but `id`, `class` and
-- `style` is its props.
ui.diagram = function(props: any)
	if type(props) ~= "table" then
		error("ui.diagram takes a table", 2)
	end
	local inner = {}
	for key, value in props do
		if key ~= "id" and key ~= "class" and key ~= "style" then
			inner[key] = value
		end
	end
	return {
		type = "view",
		name = "diagram",
		id = props.id,
		class = props.class,
		style = props.style,
		props = inner,
		__line = caller_line(),
	}
end
-- `ui.agent_map { id = "map", data = json, group = "project" }`: agent
-- sessions over time (the `agent-map` feature); every key but `id`, `class`
-- and `style` is its props.
ui.agent_map = function(props: any)
	if type(props) ~= "table" then
		error("ui.agent_map takes a table", 2)
	end
	local inner = {}
	for key, value in props do
		if key ~= "id" and key ~= "class" and key ~= "style" then
			inner[key] = value
		end
	end
	return {
		type = "view",
		name = "agent_map",
		id = props.id,
		class = props.class,
		style = props.style,
		props = inner,
		__line = caller_line(),
	}
end
-- `ui.web_view { id = "plan", folder = "../web", data = ... }`: a page this
-- package brings (the `web-view` feature, macOS); every key but `id`, `class`
-- and `style` is its props.
ui.web_view = function(props: any)
	if type(props) ~= "table" then
		error("ui.web_view takes a table", 2)
	end
	local inner = {}
	for key, value in props do
		if key ~= "id" and key ~= "class" and key ~= "style" then
			inner[key] = value
		end
	end
	return {
		type = "view",
		name = "web_view",
		id = props.id,
		class = props.class,
		style = props.style,
		props = inner,
		__line = caller_line(),
	}
end
-- `ui.html { id = "brief", html = "<h1>Today</h1>", link = { type = "open" } }`:
-- an HTML document laid out off the UI thread (the `html` feature); every
-- key but `id`, `class` and `style` is its props.
ui.html = function(props: any)
	if type(props) ~= "table" then
		error("ui.html takes a table", 2)
	end
	local inner = {}
	for key, value in props do
		if key ~= "id" and key ~= "class" and key ~= "style" then
			inner[key] = value
		end
	end
	return {
		type = "view",
		name = "html",
		id = props.id,
		class = props.class,
		style = props.style,
		props = inner,
		__line = caller_line(),
	}
end
-- `ui.tracks { id = "timeline", document = ..., playhead = ... }`: the
-- built-in multitrack timeline (the `tracks` feature); every key but `id`,
-- `class` and `style` is its props.
ui.tracks = function(props: any)
	if type(props) ~= "table" then
		error("ui.tracks takes a table", 2)
	end
	local inner = {}
	for key, value in props do
		if key ~= "id" and key ~= "class" and key ~= "style" then
			inner[key] = value
		end
	end
	return {
		type = "view",
		name = "tracks",
		id = props.id,
		class = props.class,
		style = props.style,
		props = inner,
		__line = caller_line(),
	}
end
ui.button = element("button", "label")
ui.item = element("item", "label")
ui.region = element("region", "name")
ui.mount = element("mount", "mod")

-- Name a local click once. The public target is also the update message.
-- Keep the caller's element (including a memoized one) untouched.
local function action_target(name: string, id: string)
	if raw_type(name) ~= "string" or raw_type(id) ~= "string" then
		error("ui.action expects an action name and a target id (both strings)", 2)
	end
	return table.freeze({ action = name, id = id })
end

local function bind_action(target, control)
	local kind = if raw_type(control) == "table" then control.type else nil
	if kind ~= "row" and kind ~= "column" and kind ~= "button" and kind ~= "item" then
		error("ui.action expects a row, column, button or item", 2)
	end
	if control.msg ~= nil or control.semantic ~= nil or control.to ~= nil or control.command ~= nil
		or control.browser ~= nil or control.window ~= nil or control.copy ~= nil then
		error("ui.action supplies both semantic and msg and needs a control without another click", 2)
	end
	local result = raw_clone(control)
	result.semantic = target
	result.msg = target
	return result
end

function ui.action(name: string, id: string, control)
	return bind_action(action_target(name, id), control)
end

-- The row and its explanation share the same comparison result. Keep
-- operands (for example paths and conversation ids) in the caller.
function ui.selection(predicate: "keyboard_cursor" | "selected_item" | "open_item", selected: boolean)
	return { predicate = predicate, selected = selected }
end

-- Use one immutable result for the conditional child and the parent
-- control. Never coerce a string into a width, or false into a missing band.
local function width(value)
	if raw_type(value) == "number" and value >= 0 and value <= 100000 then
		return value
	end
	return nil
end

local function identifier(value)
	return raw_type(value) == "string" and #value <= 64 and string.match(value, "^[A-Za-z_][A-Za-z0-9_]*$")
end

function ui.width_decision(spec)
	local feature, constant, minimum, public = spec.feature, spec.constant, width(spec.minimum), spec.public
	if not identifier(feature) or (constant ~= nil and not identifier(constant)) then
		error("width_decision expects ASCII identifiers of at most 64 bytes", 2)
	end
	if not minimum or (public ~= nil and raw_type(public) ~= "boolean") then
		error("width_decision expects a minimum in 0..100000 and optional boolean public", 2)
	end
	local fallback = spec.unknown_shown
	if fallback ~= nil and raw_type(fallback) ~= "boolean" then
		error("width_decision expects boolean unknown_shown", 2)
	end
	local band = spec.band
	return record_width(feature, public == true, constant, minimum, width(spec.prop),
		if raw_type(band) == "boolean" then band else nil, width(spec.measured), caller_line(), fallback == true)
end

-- Only the target travels as a message. Evaluate availability again in
-- update, since a shortcut or queued click can outlive the drawn control.
function ui.declare_action<T>(spec: {
	action: string,
	id: string,
	available: (T) -> (boolean, string),
	guard_input: string?,
	effects: { string },
})
	local target = action_target(spec.action, spec.id)
	local available = spec.available
	local input = spec.guard_input
	if input ~= nil and not identifier(input) then
		error("guard_input must be an ASCII identifier of at most 64 bytes", 2)
	end
	local effects = table.freeze(raw_clone(spec.effects))
	local line = caller_line()
	local function bind(state: T, control, kind: string)
		local result = bind_action(target, control)
		if result.type ~= kind or result.disabled ~= nil or result.declaration ~= nil then
			error("declared actions need a " .. kind .. " without disabled or declaration", 3)
		end
		if input ~= nil and raw_type(state) ~= "boolean" then
			error("guard_input requires a boolean argument", 3)
		end
		local enabled, reason = available(state)
		if raw_type(enabled) ~= "boolean" then
			error("action availability must return a boolean and a reason", 3)
		end
		local declaration = { enabled = enabled, reason = reason, effects = effects, __line = line }
		if input ~= nil then
			table.freeze(declaration)
			record_guard(declaration, available, { target = target, name = input, value = state })
		elseif not enabled then
			record_guard(declaration, available)
		end
		result.declaration = declaration
		if kind == "button" then
			result.disabled = not enabled
		elseif not enabled then
			result.msg = nil
		end
		return result
	end
	return table.freeze({
		target = target,
		available = available,
		matches = function(msg)
			return type(msg) == "table" and msg.action == target.action and msg.id == target.id
		end,
		button = function(state: T, control)
			return bind(state, control, "button")
		end,
		row = function(state: T, control)
			return bind(state, control, "row")
		end,
	})
end

-- `ui.memo(key, deps, build)`: what `build()` returned the last time this
-- view asked for `key` with equal `deps`, or `build()` now. Dependencies
-- compare with `==`, so a table counts as the same while it is the same
-- table, even if changed inside.
local memos = {}
local memo_count = 0
local MAX_MEMOS = 512

local function same(a: { any }, b: { any }): boolean
	if #a ~= #b then
		return false
	end
	for index = 1, #a do
		if a[index] ~= b[index] then
			return false
		end
	end
	return true
end

function ui.memo(key: string, deps: { any }, build: () -> any)
	if type(key) ~= "string" then
		error("ui.memo takes a key (a string), its dependencies (a list), and a function", 2)
	end
	if type(deps) ~= "table" or type(build) ~= "function" then
		error("ui.memo takes a key, its dependencies (a list), and a function", 2)
	end
	local kept = memos[key]
	if kept and same(kept.deps, deps) then
		return kept.tree
	end
	local tree = build()
	if not kept then
		-- Keys made from data could grow without end: start over instead.
		if memo_count >= MAX_MEMOS then
			memos = {}
			memo_count = 0
		end
		memo_count += 1
	end
	memos[key] = { deps = table.clone(deps), tree = tree }
	return tree
end

local function define(definition)
	if type(definition) ~= "table" then
		error("mod takes a table", 2)
	end
	if type(definition.view) ~= "function" then
		error("mod needs a `view` function", 2)
	end
	return definition
end

local function stylesheet(sheet)
	if type(sheet) ~= "table" then
		error("style takes a table", 2)
	end
	return sheet
end

local function component(definition)
	if type(definition) ~= "table" then
		error("component takes a table", 2)
	end
	if type(definition.build) ~= "function" then
		error("component needs a `build` function", 2)
	end
	return definition
end

-- `send "provider:desk" { watch = id }` is `{ to = "provider:desk", msg =
-- { watch = id } }`, curried so the declarations can type `msg` by `to`.
local function send(to)
	if type(to) ~= "string" then
		error("send takes where to send, a string", 2)
	end
	return function(msg)
		return { to = to, msg = msg }
	end
end

return ui, define, stylesheet, component, send
