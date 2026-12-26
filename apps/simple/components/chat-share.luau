-- The share button beside a chat's name, and its panel: a copy of the chat
-- for someone to open in their own Simple, a `.simple` file. The `chat`
-- provider writes it (crates/moonframe-chat/src/copies.rs), and the user
-- sends it however they like.

local icon_button = use "icon-button"

type Props = { chat: string, title: string?, mod: string?, mac: boolean?, hidden: boolean?, bare: boolean? }

type State = {
	open: boolean,
	-- The name it is sent under.
	from: string,
	busy: boolean,
	-- Pending save destination and in-flight host replies; never read `to` from
	-- an incoming `kept` message.
	pending_to: string?,
	waiting_pick: boolean,
	waiting_state: boolean,
	saved: string?,
	-- What of the chat is not in the one just made.
	left_out: { string },
	problem: string?,
}

-- A file's name from the chat's: no separators, nor a leading dot.
local function file_name(title: string?): string
	local name = string.gsub(title or "", "[/\\:%c]", " ")
	name = string.match(name, "^[%s%.]*(.-)[%s%.…]*$") or ""
	return `{if name == "" then "Chat" else name}.simple`
end

local function clear_results(state: State)
	state.saved = nil
	state.left_out = {}
	state.problem = nil
end

-- Writes the copy, once what its window keeps is known: `to` a file the user
-- named, or for the share menu.
local function send(props: Props, state: State, to: string?, kept: any): { any }
	local from = string.match(state.from, "^%s*(.-)%s*$")
	return { { to = "provider:chat", msg = {
		id = if to then "save" else "share",
		send_copy = props.chat,
		title = props.title,
		from = if from ~= "" then from else nil,
		state = kept,
		to = to,
	} } }
end

local function make(props: Props, state: State, to: string?): { any }
	clear_results(state)
	state.pending_to = nil
	state.waiting_pick = false
	state.waiting_state = false
	state.busy = true
	if props.mod then
		state.pending_to = to
		state.waiting_state = true
		return { { to = "app:window-state", msg = { mod = props.mod, id = "shown", reply = { kept = true } } } }
	end
	return send(props, state, to, nil)
end

local function has(icon: any, text: string, tone: any): Element
	return ui.row { gap = "small", align = "center", ui.icon { name = icon, size = "small", tone = tone }, ui.text { text, size = "small" } }
end

return component {
	title = "Chat Share",
	category = "Simple",
	icon = "share",
	guarded = true,
	description = "A chat's share button: a copy of the conversation and its window, for someone to open in their own Simple.",
	when = "Simple's shell only: the `chat` provider answers those who own the chat, and only a shell may read what a window keeps.",
	props = {
		["chat"] = "the `app.chat` chat",
		["title"] = "its name, for the file and its reader",
		["mod"] = "its window's mod, when it has one",
		["mac"] = "the system has a share menu",
		["hidden"] = "draw nothing, and still hear `open`",
		["bare"] = "no button: the panel alone, once `open` asks for it",
	},
	styles = {
		[".chat-share"] = { padding = 6 },
		[".chat-share-name"] = { background = "background", border = true, border_color = "border", radius = 8, padding = { 6, 8 } },
	},
	example = { chat = "example", title = "A road trip", mod = "window-1", mac = true },

	init = function(previous: any): State
		local state = previous or {}
		return { open = state.open == true, from = state.from or "", busy = false, waiting_pick = false, waiting_state = false, left_out = {} }
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		if msg == "toggle" or msg == "open" then
			state.open = msg == "open" or not state.open
			clear_results(state)
		elseif msg == "close" then
			state.open = false
		elseif msg == "debug" then
			state.open = false
			return state, { { to = "parent", msg = "export-debug" } }
		elseif msg == "share" then
			if state.busy then
				return nil, nil
			end
			return state, make(props, state, nil)
		elseif msg == "save" then
			if state.busy then
				return nil, nil
			end
			state.waiting_pick = true
			return state, { { to = "app:pick", msg = { kind = "save", name = file_name(props.title), prompt = "Save", reply = { picked = true } } } }
		elseif type(msg) ~= "table" then
			return nil, nil
		elseif msg.msg == "from" then
			state.from = msg.value or ""
		elseif msg.picked then
			if not state.waiting_pick then
				return nil, nil
			end
			state.waiting_pick = false
			if msg.path then
				return state, make(props, state, msg.path)
			end
		elseif msg.kept then
			if not state.waiting_state then
				return nil, nil
			end
			local to = state.pending_to
			state.pending_to = nil
			state.waiting_state = false
			return state, send(props, state, to, msg.state)
		elseif msg.action == "send_copy" then
			state.busy = false
			if not msg.ok then
				state.problem = msg.error or "The copy could not be made."
				return state, nil
			end
			state.left_out = msg.left_out or {}
			if msg.reply == "share" then
				return state, { { to = "app:share", msg = { files = { msg.path } } } }
			end
			state.saved = msg.path
		else
			return nil, nil
		end
		return state, nil
	end,

	build = function(props: Props, state: State)
		if props.hidden or (props.bare and not state.open) then
			return ui.row { float = "top-left", width = 0, shrink = false }
		end
		return ui.popover {
			open = state.open,
			dismiss = "close",
			side = "bottom",
			align = "end",
			gap = 6,
			width = 340,
			keys = { escape = "close" },
			content = ui.column {
				class = "chat-share",
				gap = "normal",
				ui.column {
					gap = "none",
					ui.text { "Send a copy", weight = "semibold" },
					ui.text { "Opens in Simple as their own. Nothing they do comes back here.", size = "small", tone = "muted", wrap = true },
				},
				ui.column {
					gap = "small",
					has("check", "The conversation", "success"),
					props.mod and has("check", "The window, as it looks now", "success"),
					has("close", "Files you sent and what tools printed", "muted"),
				},
				ui.input { id = "from", class = "chat-share-name", value = state.from, placeholder = "Your name, for them to see (optional)", change = "from" },
				ui.text { "Keys it recognizes and your home path are hidden, but read the chat over before you send it.", size = "small", tone = "muted", wrap = true },
				state.problem and ui.text { state.problem, size = "small", tone = "danger", wrap = true },
				#state.left_out > 0 and ui.text { `Left out: {table.concat(state.left_out, ", ")}`, size = "small", tone = "muted", wrap = true },
				state.saved and ui.row {
					gap = "small",
					align = "center",
					ui.icon { name = "circle-check", size = "small", tone = "success" },
					ui.column { grow = true, ui.text { "Saved", size = "small" } },
					ui.button { "Copy Path", small = true, variant = "ghost", copy = state.saved },
				},
				ui.row {
					gap = "small",
					align = "center",
					ui.button { "Export for Debugging…", small = true, variant = "ghost", msg = "debug" },
					ui.spacer(),
					state.busy and ui.icon { name = "loader-circle", size = "small", spin = true },
					ui.button { "Save…", small = true, variant = if props.mac then "outline" else "primary", disabled = state.busy, msg = "save" },
					props.mac and ui.button { "Share…", small = true, variant = "primary", disabled = state.busy, msg = "share" },
				},
			},
			-- With no button yet, nothing is drawn over the bar's own.
			if props.bare
				then ui.row { width = 0, height = 24, shrink = false }
				else icon_button { icon = "share", size = "small", tooltip = "Send a copy", active = state.open, msg = "toggle" },
		}
	end,
}
