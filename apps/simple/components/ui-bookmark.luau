-- A chat's title over it, and the panel a click on it opens: names the chat
-- and files it (components/chat-form), saves its window as a UI to use again,
-- and goes back to an earlier version of it. The `chat`
-- provider keeps the versions, one at each change (crates/moonframe-chat/src/
-- versions.rs). Going back makes a version live again in the same chat, which
-- goes on from there; a saved UI stays as it was saved until it is updated.

local requirements: any = use "app-spec-editor" {}
local chat_form = use "chat-form"
local checkbox = use "checkbox"
local icon_button = use "icon-button"
local relative_time = use "relative-time"
local ui_sketch = use "ui-sketch"

-- `app.chat.versions[mod]`.
type Window = { current: string?, count: number?, saved: string?, changed: boolean? }
-- One of the answer to `versions_of`, and the UI the window is saved as.
type Version = { id: string, title: string, ago: number, sketch: any, saved: string?, current: boolean }
type Saved = { id: string, name: string, ago: number, sketch: any, changed: boolean? }
type Folder = { id: string, name: string }

type Props = {
	chat: string,
	duplicate: boolean?,
	title: string?,
	mod: string?,
	version: Window?,
	busy: boolean?,
	icon: string?,
	hidden: boolean?,
	compact: boolean?,
	width: number?,
	favorite: boolean?,
	folders: { Folder }?,
}

type State = {
	open: boolean,
	-- The user is naming one to save beside those there are.
	naming: boolean,
	home: boolean?,
	name: string,
	-- The versions, the newest first, and the UI it is saved as.
	list: { Version },
	saved: Saved?,
	-- How the window looks now.
	now: any,
	waiting: boolean,
	problem: string?,
	-- The chat's name as typed, and as it was when the panel opened.
	called: string,
	was: string,
	-- What `was` goes back to if the name sent is refused.
	before: string?,
	select: { number }?,
	-- What the history says of it: the user named it, and its folder.
	about: { named: boolean?, folder: string? }?,
	picking: boolean?,
	-- The name of a new folder to put it in.
	filing: string?,
	-- The one sent, until it is answered.
	making: string?,
	-- Every version shows, not only the newest.
	all: boolean?,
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

-- A row of the versions, in pixels, and how many show at first.
local ROW = 60
local FEW = 3

local function trimmed(text: string): string
	return string.match(text, "^%s*(.-)%s*$") or ""
end

local function chat(msg: any): any
	return { to = "provider:chat", msg = msg }
end

-- Closes the panel, and gives the chat the name typed in it. Emptied, a chat
-- the user named has its agent's title again.
local function close(state: State, props: Props): { any }?
	state.open, state.picking, state.filing = false, false, nil
	local name = trimmed(state.called)
	-- Not known yet, the provider tells: there may be a name to take back.
	local unnamed = state.about ~= nil and not state.about.named
	if name == trimmed(state.was) or (name == "" and unnamed) then
		return nil
	end
	state.before, state.was = state.was, state.called
	return { chat { rename_chat = props.chat, name = name } }
end

-- What the form over the versions sent, and what the provider says of it; nil
-- for anything else.
local function form(state: State, msg: any, props: Props): { any }?
	if msg == "rename" or (type(msg) == "table" and msg.msg == "rename") then
		return close(state, props) or {}
	elseif msg == "folders" then
		state.picking = not state.picking
	elseif msg == "not-filed" then
		state.filing = nil
	elseif msg == "star" then
		return { chat { favorite = props.chat, on = not props.favorite } }
	elseif msg == "file" or (type(msg) == "table" and msg.msg == "file") then
		local name = trimmed(state.filing or "")
		if name == "" then
			state.filing = nil
			return {}
		elseif state.making then
			return {}
		end
		-- The field stays until there is one, for a name that is refused.
		state.making, state.problem = name, nil
		-- In one go: this chat may not show anymore once there is a folder.
		return { chat { new_folder = name, chat = props.chat } }
	elseif type(msg) ~= "table" then
		return nil
	elseif msg.msg == "called" then
		state.called = msg.value or ""
	elseif msg.msg == "filing" then
		state.filing = msg.value or ""
	elseif msg.pick then
		state.picking = false
		if msg.pick == "new" then
			state.filing = ""
			return {}
		end
		return { chat { move = props.chat, folder = if msg.pick == "none" then false else msg.pick } }
	elseif msg.action == "about_chat" then
		state.about = if msg.ok then { named = msg.named, folder = msg.folder } else nil
	elseif msg.action == "rename_chat" or msg.action == "favorite" or msg.action == "move" or msg.action == "new_folder" then
		local making = state.making
		if msg.action == "new_folder" then
			state.making = nil
		end
		if not msg.ok then
			state.open = true
			state.problem = msg.error or "It could not be done."
			if msg.action == "rename_chat" then
				-- The same name can be sent again.
				state.was = state.before or state.was
			elseif msg.action == "new_folder" then
				-- The panel may have closed since.
				state.filing = state.filing or making
			end
			return {}
		end
		state.problem = nil
		if msg.action == "new_folder" then
			state.filing = nil
		end
		return { chat { about_chat = props.chat } }
	else
		return nil
	end
	return {}
end

-- Those that show: all, or the newest, the last of these giving way to how the
-- window is now when that is older.
local function listed(state: State): { Version }
	if state.all or #state.list <= FEW then
		return state.list
	end
	local few = table.move(state.list, 1, FEW, 1, {} :: { Version })
	for index = FEW + 1, #state.list do
		if state.list[index].current then
			few[FEW] = state.list[index]
			break
		end
	end
	return few
end

-- Only the rows that show are drawn: each has a picture.
local function versions(props: Props, state: State, still: boolean): Element
	local rows = listed(state)
	local function row(index: number): Element
		local version = rows[index]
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
	local count = #rows
	return ui.list { id = "versions", count = count, row_height = ROW, row = row, height = math.min(count, 5) * ROW, shrink = false }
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

-- What the shell asks of it, and what the provider says of the versions.
local function heard(state: State, msg: any, props: Props): (State?, { any }?)
	if msg.save_as then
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
			-- A name typed before it was picked is kept too.
			table.move(close(state, props) or {}, 1, 1, #sends + 1, sends)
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
end

return component {
	title = "UI Bookmark",
	category = "Simple",
	icon = "bookmark",
	description = "A chat's title: a click names it, files it, saves its window as a UI to use again, and goes back to an earlier version of it.",
	when = "Simple's shell only: the `chat` provider answers those who own the chat, and only a shell may change what a window keeps.",
	props = {
		["chat"] = "the `app.chat` chat",
		["title"] = "its name, said of a UI saved from it",
		["mod"] = "its window's mod, once it has one",
		["version"] = "the mod's in `app.chat.versions`; without it there is only the chat to change",
		["busy"] = "its agent is at work, and may be changing the window",
		["icon"] = "its window's, for a version with no picture",
		["duplicate"] = "Offer an independent copy of this local conversation",
		["compact"] = "a button alone, where the open chats show by name",
		["width"] = "the most the title takes, in pixels",
		["favorite"] = "whether it is a favorite; nil when it can't be yet",
		["folders"] = "`app.chat.history.folders`",
		["hidden"] = "draw nothing, and still hear `open`, `{ save_as = name }` and `{ use = version }`",
	},
	styles = {
		[".chat-title"] = { padding = { 4, 9 }, gap = 5, radius = 7 },
		[".chat-title:hover"] = { background = "list-hover" },
		[".chat-title:selected"] = { background = "secondary" },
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
		return { open = false, naming = false, name = state.name or "", list = {}, waiting = false, called = "", was = "" }
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		local handled = requirements.update(msg, props, state.open)
		if handled then return state, handled end
		if msg == "close" or (msg == "toggle" and state.open) then
			return state, close(state, props)
		elseif msg == "duplicate" and props.duplicate then
			local sends = close(state, props) or {}
			table.insert(sends, { to = "parent", msg = { branch = { chat = props.chat } } })
			return state, sends
		elseif msg == "toggle" or msg == "open" then
			local title = props.title or ""
			state.open, state.problem, state.about = true, nil, nil
			state.called, state.was, state.select = title, title, { 0, #title }
			state.picking, state.filing, state.making, state.all = false, nil, nil, false
			state.naming, state.name, state.home = false, "", false
			local sends: { any } = { chat { about_chat = props.chat } }
			if props.version then
				table.move(look(props, "look"), 1, 1, 2, sends)
				table.insert(sends, list(props))
			end
			return state, sends
		elseif msg == "cancel" then
			state.open, state.called = false, state.was
		elseif msg == "all" then
			state.all = not state.all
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
		elseif type(msg) == "table" and msg.msg == "name" then
			state.name = msg.value or ""
		else
			local sends = form(state, msg, props)
			if sends then
				return state, sends
			elseif type(msg) ~= "table" then
				return nil, nil
			end
			return heard(state, msg, props)
		end
		return state, nil
	end,

	build = function(props: Props, state: State)
		if props.hidden then
			return ui.row { float = "top-left", width = 0, shrink = false }
		end
		local version: Window = props.version or {}
		local still = props.busy ~= true
		local content: { any } = {}
		local editor = state.open and requirements.view(props)
		if editor then
			table.insert(content, editor)
		elseif state.naming then
			content = offer(props, state, still)
		else
			table.insert(content, chat_form {
				name = state.called,
				select = state.select,
				named = state.about and state.about.named,
				favorite = props.favorite,
				folders = state.about and props.folders,
				folder = state.about and state.about.folder,
				picking = state.picking,
				filing = state.filing,
			})
			if props.duplicate then
				table.insert(content, ui.button { "Duplicate Chat…", icon = "copy", variant = "ghost", small = true, disabled = not still, msg = "duplicate" })
			end
			if props.version then
				table.insert(content, line())
				table.insert(content, ui.button { "App Requirements…", icon = "file-text", variant = "ghost", small = true, disabled = not still or state.waiting, msg = "spec-open" })
				if #state.list > 1 then
					table.insert(content, ui.row {
						align = "center",
						shrink = false,
						small "Versions of this window",
						ui.spacer(),
						#state.list > FEW and ui.button { if state.all then "Show Fewer" else `Show All {#state.list}`, small = true, variant = "ghost", msg = "all" },
					})
					table.insert(content, versions(props, state, still))
				end
				table.move(offer(props, state, still), 1, 8, #content + 1, content)
			end
		end
		if props.version and not still then
			table.insert(content, small "The agent is still changing the window")
		end
		if state.problem then
			table.insert(content, ui.text { state.problem, size = "small", tone = "danger", wrap = true })
		end
		local tooltip = if state.open then nil elseif version.changed then "Changed since you saved it" else "Name this chat, or go back to an earlier window"
		local dot = version.changed and ui.row { class = "ui-bookmark-dot", width = 7, height = 7, shrink = false, float = if props.compact then { top = 3, right = 3 } else nil }
		return ui.popover {
			open = state.open,
			dismiss = "close",
			side = "bottom",
			align = "start",
			gap = 6,
			width = 350,
			-- Taken before the field's own: with a folder being named, only that
			-- is let go.
			keys = { escape = if state.filing then "not-filed" else "cancel" },
			content = ui.column { class = "ui-bookmark", table.unpack(content) },
			if props.compact
				then ui.row { gap = "none", shrink = false, icon_button { icon = "chevron-down", size = "small", tooltip = tooltip, active = state.open, msg = "toggle" }, dot }
				else ui.row {
					class = "chat-title",
					max_width = props.width,
					align = "center",
					selected = state.open,
					tooltip = tooltip,
					-- Else the tooltip would be read in place of the name.
					accessibility_label = props.title or "New chat",
					msg = "toggle",
					ui.text { props.title or "New chat", size = "small", tone = "muted", truncate = true },
					dot,
					ui.icon { name = "chevron-down", size = "small", tone = "muted" },
				},
		}
	end,
}
