-- "Report issue" in the line under the chat, as in Sheprd's status bar. A
-- click shows what a report holds: the versions, the system, the agent and the
-- last error, which can be left out. **Continue on GitHub** opens the bug
-- report form there, filled in; nothing is posted until the user submits it.
--
-- It can't read chats: the app gives it only their list. What it says of a
-- failed one is how it stands, never what was said in it.

local checkbox = use "checkbox"

type State = {
	open: boolean,
	-- What the user wrote, kept while the panel is closed.
	text: string,
	-- The user leaves the last error out.
	without: boolean,
	-- Simple's own chat, and the one in an app's panel while it shows, which
	-- goes first.
	chat: string?,
	panel: string?,
}

type Report = { title: string, rows: { { string } }, fields: { { string } }, problem: string? }

local FORM = "https://github.com/moonframehq/moonframe/issues/new?template=bug_report.yml"
-- The longest address `app:open` takes.
local LONGEST = 2048
-- The most of it an error may use, so that the user's own words have room.
local ERROR_ROOM = 600

-- The apps the form lists (.github/ISSUE_TEMPLATE/bug_report.yml).
local APPS: { [string]: boolean } = { Moonframe = true, Simple = true }
local AGENTS: { [string]: string } = { claude = "Claude Code", codex = "Codex", copilot = "Copilot", gemini = "Gemini", opencode = "OpenCode", pi = "Pi" }
local PLATFORMS: { [string]: string } = { macos = "macOS", linux = "Linux", windows = "Windows" }

local function encode(text: string): string
	return (string.gsub(text, "[^%w%-%._~]", function(char)
		return string.format("%%%02X", string.byte(char))
	end))
end

-- As much of `text` as `room` bytes of an address hold, never half a
-- character, and whether that is all of it.
local function fitting(text: string, room: number): (string, boolean)
	local parts, used = {}, 0
	for char in string.gmatch(text, "[%z\1-\127\194-\244][\128-\191]*") do
		local part = encode(char)
		used += #part
		if used > room then
			return table.concat(parts), false
		end
		table.insert(parts, part)
	end
	return table.concat(parts), true
end

local function shown_chat(state: State, service: any): any
	local shown = state.panel or state.chat
	for _, chat in (service and service.chats) or {} do
		if chat.id == shown then
			return chat
		end
	end
	return nil
end

-- What went wrong last, as far as a plugin may know: the agent of the chat
-- shown, then a part of the app, then the app itself the last time it ran.
-- An `ended` chat is no error: one asleep is that too.
local function last_error(app: App, chat: any): string?
	if chat then
		local at = chat.view and chat.view.status
		if chat.status == "failed" then
			return "The chat could not start"
		elseif chat.status == "live" and (at == "failed" or at == "exited") then
			return "The chat's agent stopped"
		end
	end
	local names: { string } = {}
	for name, run in app.providers or {} do
		if run.why == "trapped" or run.why == "failed" then
			table.insert(names, name)
		end
	end
	table.sort(names)
	local name = names[1]
	if name then
		local run = (app.providers :: any)[name]
		return `{name}: {run.reason or run.why}`
	end
	return if app.crash then `It quit unexpectedly: {app.crash.message}` else nil
end

local function report_of(state: State, app: App): Report
	local about, service = app.about, app.chat
	local title = app.title or "Moonframe"
	local chat = shown_chat(state, service)
	local agent = if chat then chat.agent else service and service.default
	agent = if agent then AGENTS[agent] or agent else nil
	local system = (about and about.system) or PLATFORMS[app.window.platform] or app.window.platform
	local version = if about then about.app else nil
	if about and about.moonframe ~= about.app then
		version = `{about.app} (Moonframe {about.moonframe})`
	end
	local rows = { { title, version or "…" }, { "System", system } }
	local fields = { { "app", if APPS[title] then title else "Another app made with Moonframe" }, { "version", version or "" }, { "system", system } }
	if agent then
		table.insert(rows, { "Agent", agent })
		table.insert(fields, { "agent", agent })
	end
	return { title = title, rows = rows, fields = fields, problem = last_error(app, chat) }
end

-- The form's address, filled in, and in full what it holds only the start of.
local function address(report: Report, state: State): (string, string?)
	local url = FORM
	for _, field in report.fields do
		url ..= `&{field[1]}={encode(field[2])}`
	end
	local cut: { string } = {}
	if report.problem and not state.without then
		local problem, whole = fitting(report.problem, ERROR_ROOM)
		url ..= `&error={problem}`
		if not whole then
			table.insert(cut, report.problem)
		end
	end
	if state.text ~= "" then
		local text, whole = fitting(state.text, LONGEST - #url - #"&what=")
		url ..= `&what={text}`
		if not whole then
			table.insert(cut, 1, state.text)
		end
	end
	return url, if cut[1] then table.concat(cut, "\n\n") else nil
end

-- As `key-values`, but a long value wraps: the user must see all that is sent.
local function facts(rows: { { string } }): Element
	local lines: { Element } = {}
	for _, row in rows do
		table.insert(lines, ui.row {
			gap = "small",
			align = "start",
			ui.row { width = 70, shrink = false, ui.text { row[1], size = "small", tone = "muted" } },
			ui.column { grow = true, ui.text { row[2], size = "small", wrap = true } },
		})
	end
	return ui.column { gap = "small", table.unpack(lines) }
end

local function panel(state: State, app: App): Element
	local report = report_of(state, app)
	local url, cut = address(report, state)
	local go = { go = url }
	return ui.column {
		class = "report-issue-panel",
		ui.text { "Report an issue", weight = "medium" },
		ui.input {
			id = "what",
			value = state.text,
			placeholder = "What went wrong?",
			multiline = true,
			rows = 2,
			max_rows = 6,
			focus = true,
			change = "type",
			-- Only the button can copy what the link has no room for.
			submit = if cut then nil else go,
			keys = { escape = "close" },
		},
		facts(report.rows),
		report.problem and checkbox { checked = not state.without, label = "Include the last error", description = report.problem, msg = "error" },
		ui.text {
			if cut
				then "This is too long for a link, so GitHub opens with the start of it. The button copies what was cut in full, for you to paste there."
				else "Your chats are never included. GitHub opens with this filled in; nothing is posted until you submit it there.",
			size = "small",
			tone = if cut then "warning" else "muted",
			wrap = true,
		},
		ui.row { justify = "end", ui.button { "Continue on GitHub", icon = "external-link", small = true, variant = "primary", copy = cut, msg = go } },
	}
end

return mod<<State>> {
	region = "status-right",
	title = "Report Issue",
	-- The last of the line, at the corner.
	order = 90,
	subscribe = { "simple/chats", "shell/panel-chat" },

	styles = {
		[".report-issue"] = { padding = { 2, 6 }, gap = 5, radius = 6, color = "muted-foreground" },
		[".report-issue:hover"] = { background = "list-hover", color = "foreground" },
		[".report-issue:selected"] = { color = "foreground" },
		-- Not the status line's own color.
		[".report-issue-panel"] = { gap = 10, padding = 2, color = "foreground" },
	},

	init = function(previous: any): State
		local state = previous or {}
		return { open = false, text = state.text or "", without = false, chat = state.chat, panel = state.panel }
	end,

	update = function(state, msg): (State?, { any }?)
		if msg == "toggle" then
			state.open = not state.open
			-- Another error may be the last one by now.
			state.without = false
		elseif msg == "close" then
			state.open = false
		elseif msg == "error" then
			state.without = not state.without
		elseif type(msg) ~= "table" then
			return nil, nil
		elseif msg.topic == "simple/chats" then
			local chat = msg.value and msg.value.current
			if chat == state.chat then
				return nil, nil
			end
			state.chat = chat
		elseif msg.topic == "shell/panel-chat" then
			local panel = msg.value or nil
			if panel == state.panel then
				return nil, nil
			end
			state.panel = panel
		elseif msg.msg == "type" then
			state.text = msg.value or ""
		elseif msg.go then
			state.open, state.text = false, ""
			return state, { { to = "app:open", msg = msg.go } }
		else
			return nil, nil
		end
		return state, nil
	end,

	view = function(state, app)
		local function link(...: any): Element
			return ui.row {
				class = "report-issue",
				selected = state.open,
				align = "center",
				shrink = false,
				msg = "toggle",
				accessibility_label = "Report issue",
				ui.icon { name = "circle-dot", size = "small" },
				...,
			}
		end
		return ui.popover {
			open = state.open,
			dismiss = "close",
			side = "top",
			align = "end",
			width = 360,
			-- Read only while it shows: closed, nothing the app does redraws it.
			content = if state.open then panel(state, app) else ui.row {},
			ui.row { fit = "one", link(ui.text { "Report issue", size = "small" }), link() },
		}
	end,
}
