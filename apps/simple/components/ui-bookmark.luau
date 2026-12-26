-- The bookmark beside a chat's name, and its panel: saves the chat's window as
-- a UI to use again, and goes back to an earlier version of it. The `chat`
-- provider keeps the versions, one at each change (crates/moonframe-chat/src/
-- versions.rs). Going back makes a version live again in the same chat, which
-- goes on from there; a saved UI stays as it was saved until it is updated.

local checkbox = use "checkbox"
local icon_button = use "icon-button"
local relative_time = use "relative-time"
local ui_sketch = use "ui-sketch"

type Props = { chat: string, title: string?, mod: string, version: any, busy: boolean?, icon: string?, hidden: boolean? }

type State = {
	open: boolean,
	-- The user is naming one to save beside those there are.
	naming: boolean,
	home: boolean?,
	name: string,
	-- The versions, the newest first, and the UI it is saved as.
	list: { any },
	saved: any,
	-- How the window looks now.
	now: any,
	waiting: boolean,
	problem: string?,
}

-- Asks what the window keeps now, to go with what is done next.
local function look(props: Props, act: any): { any }
	return { { to = "app:window-state", msg = { mod = props.mod, id = "shown", sketch = true, reply = { act = act } } } }
end

local function list(props: Props): any
	return { to = "provider:chat", msg = { versions_of = props.chat } }
end

local function restore(mod: string, state: any): any
	return { to = "app:window-restore", msg = { mod = mod, id = "shown", state = state } }
end

local function small(text: string): Element
	return ui.text { text, size = "small", tone = "muted", truncate = true }
end

local function line(): Element
	return ui.row { height = 1, shrink = false, style = { background = "border" } }
end

-- A row of the versions, in pixels.
local ROW = 60

-- Only the rows that show are drawn: each has a picture.
local function versions(props: Props, state: State, still: boolean): Element
	local function row(index: number): Element
		local version = state.list[index]
		return ui.row {
			key = `version-{version.id}`,
			class = "ui-version",
			shrink = false,
			align = "center",
			selected = version.current,
			tooltip = if version.current then "The window as it is now" elseif still then "Go back to this version" else nil,
			msg = if version.current or not still then nil else { use = version.id },
			ui_sketch { sketch = if version.current then state.now or version.sketch else version.sketch, width = 70, height = 48, icon = props.icon },
			ui.column {
				grow = true,
				gap = "none",
				ui.text { version.title, truncate = true, weight = if version.saved then "medium" else nil },
				relative_time { seconds = version.ago },
			},
			version.saved and ui.icon { name = "bookmark", size = "small", tone = "accent" },
			version.current and small "Now",
		}
	end
	return ui.list { id = "versions", count = #state.list, row_height = ROW, row = row, height = math.min(#state.list, 5) * ROW, shrink = false }
end

-- What the panel offers over the list: a name to save it under, or what to do
-- with a saved UI that the window moved on from.
local function offer(props: Props, state: State, still: boolean): { any }
	local busy = state.waiting or not still
	if state.naming then
		return {
			ui.row {
				align = "center",
				shrink = false,
				style = { gap = 10 },
				ui_sketch { sketch = state.now, width = 84, height = 60, icon = props.icon },
				ui.column { grow = true, gap = "none", ui.text { "Save this UI", weight = "semibold" }, ui.text { "As it is now, with what you ticked and typed. Find it in Saved UIs.", size = "small", tone = "muted", wrap = true } },
			},
			ui.input { id = "name", class = "ui-bookmark-name", focus = true, value = state.name, placeholder = "Name", change = "name", submit = "save" },
			checkbox { label = "Make this my home when Simple opens", checked = state.home, disabled = busy, msg = "home" },
			ui.button { "Save", variant = "primary", icon = "bookmark", disabled = busy or string.match(state.name, "%S") == nil, msg = "save" },
		}
	end
	local saved = state.saved
	if saved and saved.changed then
		return {
			ui.column { gap = "none", shrink = false, ui.text { `{saved.name} has changed`, weight = "semibold", truncate = true }, relative_time { seconds = saved.ago, prefix = "Since you saved it" } },
			ui.row {
				align = "center",
				justify = "between",
				shrink = false,
				ui.column { style = { gap = 4 }, ui_sketch { sketch = saved.sketch, width = 136, height = 92, icon = props.icon }, small "Saved" },
				ui.icon { name = "arrow-right", size = "small", tone = "muted" },
				ui.column { style = { gap = 4 }, ui_sketch { sketch = state.now, width = 136, height = 92, icon = props.icon, state = "on" }, small "Now" },
			},
			ui.button { "Update Saved UI", variant = "primary", disabled = busy, msg = "update" },
			ui.row {
				shrink = false,
				ui.button { "Save as New…", small = true, variant = "ghost", disabled = busy, msg = "new" },
				ui.spacer(),
				ui.button { "Go Back to Saved", small = true, variant = "ghost", disabled = busy, msg = "use-saved" },
			},
		}
	end
	return { ui.button { if saved then "Save as New…" else "Save This UI…", variant = "outline", icon = "bookmark", disabled = busy, msg = "new" } }
end

return component {
	title = "UI Bookmark",
	category = "Simple",
	icon = "bookmark",
	description = "A chat's bookmark: saves its window as a UI to use again, and goes back to an earlier version of it.",
	when = "Simple's shell only: the `chat` provider answers those who own the chat, and only a shell may change what a window keeps.",
	props = {
		["chat"] = "the `app.chat` chat",
		["title"] = "its name, said of a UI saved from it",
		["mod"] = "its window's mod",
		["version"] = "the mod's in `app.chat.versions`",
		["busy"] = "its agent is at work, and may be changing the window",
		["icon"] = "its window's, for a version with no picture",
		["hidden"] = "draw nothing, and still hear `open`, `{ save_as = name }` and `{ use = version }`",
	},
	styles = {
		[".ui-bookmark"] = { padding = 6, gap = 10 },
		[".ui-bookmark-name"] = { background = "background", border = true, border_color = "border", radius = 8, padding = { 6, 8 } },
		[".ui-bookmark-dot"] = { background = "warning", radius = 4 },
		[".ui-version"] = { gap = 10, padding = 6, radius = 9 },
		[".ui-version:hover"] = { background = "list-hover" },
		[".ui-version:selected"] = { background = "secondary" },
	},
	example = { chat = "example", title = "Half marathon", mod = "window-1", version = { current = "1", count = 2, saved = "saved-1", changed = true } },

	init = function(previous: any): State
		local state = previous or {}
		return { open = false, naming = false, name = state.name or "", list = {}, waiting = false }
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		if msg == "toggle" or msg == "open" then
			state.open = msg == "open" or not state.open
			state.problem = nil
			-- With nothing to go back to, there is only saving it.
			state.naming = (props.version.count or 0) < 2 and not props.version.saved
			state.name = ""
			state.home = false
			if state.open then
				local sends = look(props, "look")
				table.insert(sends, list(props))
				return state, sends
			end
		elseif msg == "close" then
			state.open = false
		elseif msg == "new" then
			state.naming = true
		elseif msg == "home" then
			state.home = not state.home
		elseif msg == "save" or (type(msg) == "table" and msg.msg == "save") then
			if string.match(state.name, "%S") and not state.waiting then
				state.waiting = true
				local ask = { save_ui = props.chat, name = state.name, title = props.title }
				if state.home then
					return state, { { to = "parent", msg = { save_home = ask, mod = props.mod } } }
				end
				return state, look(props, ask)
			end
		elseif msg == "update" then
			state.waiting = true
			return state, look(props, { update_ui = props.chat })
		elseif msg == "use-saved" then
			state.waiting = true
			return state, look(props, { use_saved = props.chat })
		elseif type(msg) ~= "table" then
			return nil, nil
		elseif msg.msg == "name" then
			state.name = msg.value or ""
		elseif msg.save_as then
			return state, look(props, { save_ui = props.chat, name = msg.save_as, title = props.title })
		elseif msg.use then
			state.waiting = true
			return state, look(props, { use_version = props.chat, version = msg.use, id = msg.undo and "undo" })
		elseif msg.act == "look" then
			state.now = msg.sketch
		elseif msg.act then
			local ask: any = msg.act
			ask.state = msg.state
			ask.sketch = msg.sketch
			return state, { { to = "provider:chat", msg = ask } }
		elseif msg.action == "versions_of" then
			state.list = msg.list or {}
			state.saved = msg.saved
		elseif msg.action then
			state.waiting = false
			state.problem = if msg.ok then nil else msg.error or "It could not be done."
			if not msg.ok then
				-- Undo and an agent's ask come with the panel closed.
				state.open = true
				return state, { list(props) }
			end
			local sends: { any } = { list(props) }
			if msg.action == "home_saved" then
				-- The shell has already restored the saved window's state.
				state.naming, state.home = false, false
			elseif msg.action == "save_ui" or msg.action == "update_ui" then
				state.naming, state.home = false, false
				-- The saved one opens with what was ticked, too.
				table.insert(sends, restore(msg.saved, msg.state))
			else
				state.open = false
				-- A version whose ticks nobody kept goes on with those there are.
				if msg.state then
					table.insert(sends, restore(msg.mod, msg.state))
				end
				table.insert(sends, { to = "parent", msg = { went_back = if msg.reply == "undo" then false else { title = msg.title, version = msg.version, replaced = msg.replaced } } })
			end
			return state, sends
		else
			return nil, nil
		end
		return state, nil
	end,

	build = function(props: Props, state: State)
		if props.hidden then
			return ui.row { float = "top-left", width = 0, shrink = false }
		end
		local version = props.version or {}
		local still = props.busy ~= true
		local content: { any } = offer(props, state, still)
		if not still then
			table.insert(content, small "The agent is still changing the window")
		end
		if state.problem then
			table.insert(content, ui.text { state.problem, size = "small", tone = "danger", wrap = true })
		end
		if #state.list > 1 then
			table.insert(content, line())
			table.insert(content, small "Versions of this window")
			table.insert(content, versions(props, state, still))
		end
		return ui.popover {
			open = state.open,
			dismiss = "close",
			side = "bottom",
			align = "end",
			gap = 6,
			width = 340,
			keys = { escape = "close" },
			content = ui.column { class = "ui-bookmark", table.unpack(content) },
			ui.row {
				gap = "none",
				shrink = false,
				icon_button {
					icon = "bookmark",
					size = "small",
					tooltip = if state.open then nil elseif version.changed then "Changed since you saved it" else "Save this UI, or go back",
					active = state.open or (version.saved ~= nil and not version.changed),
					msg = "toggle",
				},
				version.changed and ui.row { class = "ui-bookmark-dot", width = 7, height = 7, float = { top = 3, right = 3 } },
			},
		}
	end,
}
