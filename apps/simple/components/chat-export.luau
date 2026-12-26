-- The debug export of a chat, a panel under its share button: what should have
-- gone better, in the user's words, and the whole chat in a zip for finding
-- out why. It is not a copy to open again: that is a `.simple` file
-- (crates/moonframe-chat/src/copy.rs). The `chat` provider writes it
-- (crates/moonframe-chat/src/export.rs); nothing leaves the machine but by
-- what the user picks next.

type Props = { chat: string, title: string?, mac: boolean?, hidden: boolean? }

type State = {
	open: boolean,
	note: string,
	busy: boolean,
	-- Where it was saved, or why it was not.
	saved: string?,
	problem: string?,
}

-- A file's name from the chat's: no separators, nor a leading dot.
local function file_name(title: string?): string
	local name = string.gsub(title or "", "[/\\:%c]", " ")
	name = string.match(name, "^[%s%.]*(.-)[%s%.…]*$") or ""
	return `{if name == "" then "Chat" else name} (debug).zip`
end

local function export(props: Props, state: State, more: { [string]: any }): (State, { any })
	state.busy = true
	state.saved = nil
	state.problem = nil
	local msg: { [string]: any } = { export = props.chat, note = state.note, title = props.title }
	for key, value in more do
		msg[key] = value
	end
	return state, { { to = "provider:chat", msg = msg } }
end

return component {
	title = "Chat Export",
	category = "Simple",
	icon = "bug",
	guarded = true,
	description = "A chat's debug export: a note on what should have gone better, and the chat with its tools, window and files in a zip.",
	when = "Simple's shell only: the `chat` provider answers those who own the chat.",
	props = {
		["chat"] = "the `app.chat` chat",
		["title"] = "its name, for the file",
		["mac"] = "the system has a share menu",
		["hidden"] = "draw nothing, and still hear `open`",
	},
	styles = {
		[".chat-export"] = { padding = 6 },
		[".chat-export-note"] = { background = "background", border = true, border_color = "border", radius = 8, padding = { 6, 8 } },
	},
	example = { chat = "example", title = "A road trip", mac = true },

	init = function(previous: any): State
		local state = previous or {}
		return { open = state.open == true, note = state.note or "", busy = false, saved = nil, problem = nil }
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		if msg == "toggle" then
			state.open = not state.open
			state.saved = nil
			state.problem = nil
		elseif msg == "open" then
			state.open = true
			state.saved = nil
			state.problem = nil
		elseif msg == "close" then
			state.open = false
		elseif msg == "share" then
			return export(props, state, { id = "share" })
		elseif msg == "save" then
			return state, { { to = "app:pick", msg = { kind = "save", name = file_name(props.title), prompt = "Export for Debugging", reply = { picked = true } } } }
		elseif type(msg) ~= "table" then
			return nil, nil
		elseif msg.msg == "note" then
			state.note = msg.value or ""
		elseif msg.picked then
			if msg.path then
				return export(props, state, { id = "save", to = msg.path, show = true })
			end
		elseif msg.action == "export" then
			state.busy = false
			if not msg.ok then
				state.problem = msg.error or "It could not be exported."
			elseif msg.reply == "share" then
				return state, { { to = "app:share", msg = { files = { msg.path } } } }
			else
				state.saved = msg.path
			end
		else
			return nil, nil
		end
		return state, nil
	end,

	build = function(props: Props, state: State)
		if props.hidden then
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
				class = "chat-export",
				gap = "small",
				ui.text { "Export for debugging", weight = "semibold" },
				ui.input {
					id = "note",
					class = "chat-export-note",
					value = state.note,
					placeholder = "What should have gone better? (optional)",
					change = "note",
					multiline = true,
					rows = 3,
					max_rows = 8,
					focus = true,
				},
				ui.text {
					"For finding out what went wrong. Simple can't open it again: send a copy for that. The zip holds the whole chat: commands and their output, the window's code, pictures and files. Known keys and your home path are hidden, but look before you send it.",
					size = "small",
					tone = "muted",
					wrap = true,
				},
				state.problem and ui.text { state.problem, size = "small", tone = "danger", wrap = true },
				state.saved and ui.row {
					gap = "small",
					align = "center",
					ui.icon { name = "circle-check", size = "small", tone = "success" },
					ui.column { grow = true, ui.text { "Saved", size = "small" } },
					ui.button { "Copy Path", small = true, variant = "ghost", copy = state.saved },
				},
				ui.row {
					gap = "small",
					justify = "end",
					state.busy and ui.icon { name = "loader-circle", size = "small", spin = true },
					props.mac and ui.button { "Share…", small = true, variant = "outline", disabled = state.busy, msg = "share" },
					ui.button { "Save…", small = true, variant = "primary", disabled = state.busy, msg = "save" },
				},
			},
			-- Opened from the share panel (components/chat-share), or by an agent.
			ui.row { width = 0, height = 24, shrink = false },
		}
	end,
}
