-- Simple's guarded share panel. The chat provider owns the live link and
-- copies it on request. Only the chat id, generation and expiry reach this view.

local icon_button = use "icon-button"

type Props = { can_link: boolean?, waiting: boolean?, sharing: { chat: string, generation: string, expires_ms: number? }?, chat: string, title: string?, mod: string?, mac: boolean?, hidden: boolean?, bare: boolean? }

type State = {
	open: boolean,
	copied: string?,
	link_error: string?,
	-- nil until suggested or edited. An empty string is a deliberate omission.
	from: string?,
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
	local from = string.match(state.from or "", "^%s*(.-)%s*$")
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

local function live_panel(props: Props, state: State): Element?
	local sharing = props.sharing
	local active = sharing and sharing.chat == props.chat
	if not props.can_link and not active then
		if not props.waiting then
			return nil
		end
		return ui.column {
			gap = "small",
			ui.row {
				align = "center",
				gap = "small",
				ui.icon { name = "link", size = "small", tone = "muted" },
				ui.text { "Live Link", weight = "semibold" },
			},
			ui.text { "Send or remove waiting prompts to create a link.", size = "small", tone = "muted", wrap = true },
			ui.divider(),
		}
	end
	local generation = if active and sharing then sharing.generation else nil
	local expires = if active and sharing then sharing.expires_ms else nil
	return ui.column {
		gap = "small",
		ui.row {
			align = "center",
			gap = "small",
			ui.icon { name = if expires then "radio" else "link", size = "small", tone = if expires then "success" else "muted" },
			ui.text { "Live Link", weight = "semibold" },
			ui.spacer(),
			if active then ui.button { if expires then "Stop Sharing" else "Cancel", variant = "outline", small = true, msg = { link = "stop", generation = generation }, asks = "Stop sharing this chat?" }
			elseif not sharing then ui.button { "Create Link", variant = "primary", small = true, msg = "start-link", asks = "Create a live link to new messages in this chat?" }
			else nil,
		},
		if sharing and not active then ui.text { "Another chat is live. Stop sharing there to create a link here.", size = "small", tone = "muted", wrap = true }
		elseif active and not expires then ui.row {
			gap = "small", align = "center",
			ui.icon { name = "loader-circle", size = "small", spin = true },
			ui.text { "Connecting to the relay…", size = "small", tone = "muted" },
		}
		else ui.text { "Anyone with the link can read new messages for up to 12 hours while this chat stays connected.", size = "small", tone = "muted", wrap = true },
		expires and ui.row {
			gap = "small", align = "center",
			ui.button { "Copy Link", icon = "copy", small = true, variant = "primary", msg = { link = "copy", generation = generation }, asks = "Copy the private live link to the clipboard?" },
			state.copied == generation and ui.text { "Copied", tone = "success", size = "small" },
		},
		expires and ui.text { "Simple tries to clear the link after 1 minute. Clipboard history may keep a copy.", size = "small", tone = "muted", wrap = true },
		state.link_error and ui.text { state.link_error, size = "small", tone = "danger", wrap = true },
		ui.divider(),
	}
end

return component {
	title = "Chat Share",
	category = "Simple",
	icon = "share",
	guarded = true,
	description = "Share new messages live or send a copy of the conversation and its window.",
	when = "Simple's shell only: the `chat` provider answers those who own the chat, and only a shell may read what a window keeps.",
	props = {
		["chat"] = "the `app.chat` chat",
		["can_link"] = "this is a connected local chat",
		["waiting"] = "only prompts not yet sent keep it from being linked",
		["sharing"] = "the active chat, link generation and expiry once ready",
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
		return { open = state.open == true, from = state.from, busy = false, waiting_pick = false, waiting_state = false, left_out = {} }
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		if msg == "toggle" or msg == "open" then
			state.open = msg == "open" or not state.open
			state.copied = nil
			state.link_error = nil
			clear_results(state)
			if state.open and state.from == nil then
				return state, { { to = "provider:chat", msg = { share_name = true } } }
			end
		elseif msg == "workflow" and state.open then
			state.open = false
			return state, { { to = "parent", msg = "save-workflow" } }
		elseif msg == "close" then
			state.open = false
		elseif msg == "start-link" or (type(msg) == "table" and (msg.link == "stop" or msg.link == "copy")) then
			if not state.open or props.hidden then
				return nil, nil
			end
			local sharing = props.sharing
			if msg == "start-link" then
				if not props.can_link or sharing then
					return nil, nil
				end
			elseif not sharing or sharing.chat ~= props.chat or sharing.generation ~= msg.generation or (msg.link == "copy" and not sharing.expires_ms) then
				return nil, nil
			end
			state.link_error = nil
			state.copied = nil
			if msg == "start-link" then
				return state, { { to = "provider:chat", msg = { live_link = props.chat } } }
			end
			local action = if msg.link == "stop" then "stop_sharing" else "copy_live_link"
			return state, { { to = "provider:chat", msg = { [action] = props.chat, generation = msg.generation } } }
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
		elseif msg.action == "share_name" then
			if not state.open or state.from ~= nil or state.busy or state.waiting_pick or not msg.ok then
				return nil, nil
			end
			state.from = msg.name or ""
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
		elseif msg.action == "live_link" or msg.action == "copy_live_link" or msg.action == "stop_sharing" then
			if (msg.chat and msg.chat ~= props.chat) or (msg.generation and (not props.sharing or msg.generation ~= props.sharing.generation)) then
				return nil, nil
			end
			if not msg.ok then
				state.link_error = msg.error or "The live link is unavailable."
			elseif msg.action == "copy_live_link" and type(msg.generation) == "string" then
				state.copied = msg.generation
			end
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
		local active = props.sharing and props.sharing.chat == props.chat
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
				live_panel(props, state),
				ui.button { "Save as Workflow…", icon = "workflow", small = true, variant = "outline", msg = "workflow" },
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
				ui.row {
					align = "center",
					gap = "small",
					ui.text { "From", size = "small", tone = "muted" },
					ui.input { id = "from", grow = true, class = "chat-share-name", value = state.from or "", placeholder = "Your name (optional)", change = "from" },
				},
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
				elseif active then ui.button { if props.sharing and props.sharing.expires_ms then "Live" else "Connecting…", icon = "radio", variant = "outline", small = true, tooltip = "Manage live link", msg = "toggle" }
				else icon_button { icon = "share", size = "small", tooltip = "Share chat", active = state.open, msg = "toggle" },
		}
	end,
}
