-- Which other computer a chat's agent runs on and, opened, what of this one
-- that agent may use: a switch, off until the user turns it on, the folders
-- they share with the chat, and the tools it need not ask for. What it asks
-- shows in `chat-tool-ask`.

type Props = {
	id: string?,
	chat: string,
	host: any,
	working: boolean?,
	to: string?,
}

type State = {
	open: boolean,
	-- The last call that waited as it opened: one asked later closes it.
	seen: number?,
	error: string?,
}

local switch = use "switch"

-- What the user allowed in this chat, as they read it.
local ALLOWED: { [string]: string } = {
	list_folder = "Lists the shared folders without asking",
	look = "Looks at this chat's window without asking",
	read_file = "Reads files in the shared folders without asking",
}

-- A plugin's tool is called `<plugin>__<tool>`.
local function allowed_of(tool: string): string
	local plugin, name = string.match(tool, "^(.-)__(.+)$")
	return if plugin then `Uses {name} of the plugin {plugin} without asking` else tool
end

-- The number of the last call that waits.
local function last_ask(props: Props): number
	local last = 0
	for _, ask in props.host.tools.asks do
		last = math.max(last, ask.id)
	end
	return last
end

-- Whether it shows: never over a question that came since the user opened it.
local function shows(props: Props, state: State): boolean
	return state.open and last_ask(props) <= (state.seen or 0)
end

local function tell(props: Props, fields: any): any
	fields.tools = props.chat
	fields.id = "chat-tools"
	return { to = props.to or "provider:chat", msg = fields }
end

-- A line with a button at its end that takes it away.
local function row(icon: string, label: string, tip: string, undo: string, msg: any): any
	return ui.row {
		align = "center",
		gap = "small",
		ui.icon { name = icon :: any, size = "small", class = "chat-tools-muted" },
		ui.column { grow = true, ui.text { label, size = "small", wrap = true, tooltip = tip } },
		ui.button { icon = "x", small = true, variant = "ghost", tooltip = undo, msg = msg },
	}
end

return component {
	title = "Chat Tools",
	category = "Data",
	icon = "monitor",
	description = "The other computer a chat's agent runs on, by name; a click opens what of this computer that agent may use: a switch (off at first), the folders shared with the chat, and the tools allowed without asking.",
	when = "`chat-machine` draws it for a chat of the `chat` provider with a `host` that has `tools`.",
	props = {
		["id"] = "the instance's id, one per chat",
		["chat"] = "the chat's id",
		["host"] = "its `host` in `app.chat.chats`",
		["working"] = "its agent works: an agent that must start again to get the tools can't get them now",
		["to"] = "mod to send messages to, if not the chat provider",
	},
	styles = {
		[".chat-tools-name"] = { padding = { 2, 5 }, radius = 6, color = "muted-foreground" },
		[".chat-tools-name:hover"] = { background = "list-hover", color = "foreground" },
		[".chat-tools-name:selected"] = { background = "list-hover", color = "foreground" },
		[".chat-tools-on"] = { color = "accent" },
		[".chat-tools-muted"] = { color = "muted-foreground" },
		[".chat-tools-error"] = { color = "danger" },
		[".chat-tools"] = { padding = 2, gap = 12 },
	},
	example = {
		id = "example",
		chat = "a",
		host = {
			name = "Studio",
			tools = { on = true, folders = { { name = "Taxes", path = "/Users/me/Taxes" } }, allowed = { "look" }, asks = {} },
		},
	},

	init = function(previous: State?, _props: any, restored: boolean)
		return if previous and not restored then previous else { open = false }
	end,

	update = function(state: State, msg: any, props: Props)
		if msg == "toggle" then
			state.open, state.seen, state.error = not shows(props, state), last_ask(props), nil
			return state
		elseif msg == "close" then
			state.open = false
			return state
		elseif msg == "pick" then
			return state, { { to = "app:pick", msg = { kind = "folder", prompt = "Share", reply = { shared = true } } } }
		elseif type(msg) ~= "table" then
			return nil
		elseif msg.shared then
			-- Closed as the system's panel took the focus.
			state.open, state.seen = true, last_ask(props)
			local path = msg.paths and msg.paths[1]
			return state, if path then { tell(props, { add_folder = path }) } else {}
		elseif msg.ask then
			state.error = nil
			return state, { tell(props, msg.ask) }
		elseif msg.reply == "chat-tools" then
			state.error = if msg.ok then nil else msg.error
			return state
		end
		return nil
	end,

	build = function(props: Props, state: State)
		local host = props.host
		local tools = host.tools
		local rows: { any } = {}
		if tools.on then
			for _, folder in tools.folders do
				table.insert(rows, row("folder", folder.name, folder.path, "Stop sharing it", { ask = { drop_folder = folder.name } }))
			end
			table.insert(rows, ui.row {
				ui.button { if #tools.folders == 0 then "Share a folder…" else "Share another folder…", icon = "folder-plus", small = true, variant = "outline", msg = "pick" },
			})
			for _, tool in tools.allowed do
				table.insert(rows, row("check", ALLOWED[tool] or allowed_of(tool), tool, "Ask again each time", { ask = { forget = tool } }))
			end
		end
		local waits = tools.busy or (props.working and not tools.on)
		local note = if tools.busy
			then "Its agent is starting again to get them…"
			elseif props.working and not tools.on then "Its agent is at work. Turn this on once it is done."
			else nil
		local wrong = state.error or tools.error
		return ui.popover {
			open = shows(props, state),
			dismiss = "close",
			side = "top",
			align = "start",
			gap = 4,
			width = 340,
			keys = { escape = "close" },
			content = ui.column {
				class = "chat-tools",
				switch {
					on = tools.on,
					label = "Let it use this computer",
					description = `The agent on {host.name} may ask to look at this chat's window, to read in folders you share, and to use plugins that allow it. You are asked each time, unless you let agents use a plugin without. It can't change your files or run programs here.`,
					msg = { ask = { on = not tools.on } },
					disabled = waits == true,
				},
				note and ui.text { note, size = "small", tone = "muted", wrap = true },
				wrong and ui.text { wrong, size = "small", wrap = true, class = "chat-tools-error" },
				table.unpack(rows),
			},
			ui.row {
				class = "chat-tools-name",
				align = "center",
				gap = "small",
				msg = "toggle",
				selected = shows(props, state),
				tooltip = `The agent runs on {host.name}`,
				ui.icon { name = "monitor", size = "small", class = if tools.on then "chat-tools-on" else nil },
				ui.text { host.name, size = "small", truncate = true },
			},
		}
	end,
}
