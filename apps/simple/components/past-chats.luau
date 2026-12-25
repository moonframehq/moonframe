-- The place "From other apps" in Earlier Chats: the chats the user had with
-- their agents outside Simple, newest first, to carry one on here.
--
-- Nothing is read until the user says so, once. It asks `provider:past`
-- itself, which answers only what the shell draws (its `readers`). The rows
-- are kept beside the state, in this file's own Luau: state is saved, and
-- what was said in another app is not Simple's to keep.

local segmented = use "segmented"

type Row = { app: string, name: string, session: string, cwd: string, project: string, title: string, reply: string?, age: string, gone: boolean? }
type Props = { apps: { any }, installed: { string }?, rows: { Row }? }
type State = {
	-- The user asked to see them.
	allowed: boolean,
	app: string,
	query: string,
	-- Numbers the questions, so an answer to an older one is dropped.
	seq: number,
	limit: number,
	-- How far back a search goes, in steps of the provider's.
	depth: number,
	problem: string?,
}

local PAGE, MOST = 60, 300

local ICONS: { [string]: string } = {
	claude = "sparkles",
	codex = "square-terminal",
	copilot = "bot",
	gemini = "star",
	opencode = "code",
	pi = "terminal",
}

-- What was answered last, and to which question.
local found: { seq: number, rows: { Row }, more: boolean, older: boolean }? = nil

local function ask(state: State): { any }
	state.seq += 1
	state.problem = nil
	local msg: any = { list = true, id = `past:{state.seq}`, limit = state.limit }
	if state.app ~= "all" then
		msg.app = state.app
	end
	if state.query ~= "" then
		msg.search = state.query
		msg.depth = state.depth
	end
	return { { to = "provider:past", msg = msg } }
end

local function list_of(apps: { any }): string
	local names: { string } = {}
	for _, app in apps do
		table.insert(names, app.name)
	end
	local last = table.remove(names)
	return if #names > 0 then `{table.concat(names, ", ")} and {last}` else last or "other apps"
end

-- Why `row` can't be carried on, if it can't.
local function stuck(row: Row, installed: { string }?): string?
	if row.gone then
		return "Its folder is gone"
	elseif installed and not table.find(installed, row.app) then
		return `{row.name} is not installed`
	end
	return nil
end

local function draw(row: Row, installed: { string }?): Element
	local why = stuck(row, installed)
	local under = `{row.name} · {row.project}`
	if why or row.reply then
		under ..= ` · {why or row.reply}`
	end
	return ui.row {
		key = `past-{row.app}-{(string.gsub(row.session, "[^%w_-]", "-"))}`,
		class = "past-chat",
		state = if why then "stuck" else nil,
		align = "start",
		shrink = false,
		msg = if why then nil else { open = row },
		tooltip = row.cwd,
		ui.row { width = 22, height = 24, shrink = false, justify = "center", align = "center", ui.icon { name = (ICONS[row.app] or "message-square") :: any, size = "small", tone = "muted" } },
		ui.column {
			grow = true,
			gap = "none",
			ui.row {
				height = 24,
				align = "center",
				gap = "small",
				ui.text { row.title, truncate = true },
				ui.spacer(),
				ui.text { row.age, size = "small", tone = "muted" },
			},
			ui.text { under, size = "small", tone = "muted", truncate = true },
		},
	}
end

local function intro(apps: { any }): Element
	return ui.column {
		grow = true,
		align = "center",
		justify = "center",
		ui.column {
			class = "past-intro",
			width = 340,
			align = "start",
			ui.icon { name = "history", size = "large", tone = "accent" },
			ui.text { "Pick up where you left off", size = "title", weight = "semibold" },
			ui.text { `Simple can list your chats from {list_of(apps)}. Carry on with one, or turn it into a window.`, tone = "muted", wrap = true },
			ui.button { "Show My Chats", variant = "primary", msg = "allow" },
			ui.text { "The list stays on this computer. A chat goes to its agent only when you open it.", size = "small", tone = "muted", wrap = true },
		},
	}
end

return component<<Props>> {
	title = "Past Chats",
	category = "Simple",
	icon = "history",
	description = "The chats the user had with Claude Code, Codex, Copilot, Gemini, OpenCode and Pi in other apps: asks once, then lists them, newest first, with a search.",
	when = "Simple's Earlier Chats only. It tells its parent `{ carry_on = row }`: start `row.app` in `row.cwd` with `load = row.session`.",
	props = {
		["apps"] = "`app.past.apps`: { id, name }, those that have chats here",
		["installed"] = "the ids of the agents that can start here; a chat of another says why it can't be opened",
		["rows"] = "rows to draw instead of asking for them, for a picture",
	},
	styles = {
		[".past-chat"] = { padding = { 8, 10 }, radius = 8, gap = 8 },
		[".past-chat:hover"] = { background = "list-hover" },
		[".past-chat:stuck"] = { opacity = 0.55 },
		[".past-intro"] = { gap = 14 },
		[".past-list"] = { padding = { 0, 10 } },
		[".past-field"] = { background = "card", border = "all", border_color = "border", radius = 12, padding = { 8, 12 } },
	},
	example = {
		apps = { { id = "claude", name = "Claude Code" }, { id = "copilot", name = "Copilot" } },
		rows = {
			{ app = "claude", name = "Claude Code", session = "a", cwd = "/notes", project = "notes", title = "Plan the Japan trip", reply = "Kyoto first, then Naoshima.", age = "2 h" },
			{ app = "copilot", name = "Copilot", session = "b", cwd = "/shop", project = "shop", title = "Name the release", reply = "Harbor.", age = "1 day", gone = true },
		},
	},

	init = function(previous: any, _: Props, _: boolean)
		local kept = previous or {}
		local state: State = {
			allowed = kept.allowed == true,
			app = "all",
			query = "",
			seq = kept.seq or 0,
			limit = PAGE,
			depth = 1,
		}
		if state.allowed then
			return state, ask(state)
		end
		return state
	end,

	update = function(state: State, msg: any): (State?, { any }?)
		local kind = if type(msg) == "table" then msg.msg or "" else msg
		if type(msg) == "table" and msg.action == "list" then
			if msg.reply == `past:{state.seq}` then
				if msg.ok then
					found = { seq = state.seq, rows = msg.rows or {}, more = msg.more == true, older = msg.older == true }
				else
					state.problem = msg.error or "Your chats could not be read."
				end
			end
		elseif kind == "allow" then
			state.allowed = true
			return state, ask(state)
		elseif not state.allowed then
			return state, nil
		elseif type(msg) == "table" and msg.select then
			state.app = msg.select
			state.depth = 1
			state.limit = PAGE
			return state, ask(state)
		elseif kind == "query" then
			state.query = string.match(msg.value or "", "^%s*(.-)%s*$") or ""
			state.depth = 1
			state.limit = PAGE
			return state, ask(state)
		elseif kind == "more" then
			if found and found.seq == state.seq and found.more and state.limit < MOST then
				state.limit = math.min(state.limit + PAGE, MOST)
				return state, ask(state)
			end
		elseif kind == "older" then
			if found and found.seq == state.seq and found.older then
				state.depth += 1
				return state, ask(state)
			end
		elseif type(msg) == "table" and msg.open then
			return state, { { to = "parent", msg = { carry_on = msg.open } } }
		end
		return state, nil
	end,

	build = function(props: Props, state: State)
		if not state.allowed and not props.rows then
			return intro(props.apps)
		end
		local rows = props.rows or (found and found.rows)
		local options: { any } = { { id = "all", label = "All" } }
		for _, app in props.apps do
			table.insert(options, { id = app.id, label = app.name })
		end
		local body: any
		if rows and #rows > 0 then
			body = ui.list {
				id = `past-{state.app}`,
				class = "past-list",
				grow = true,
				count = #rows,
				row_height = 60,
				reach_end = "more",
				row = function(index)
					return draw(rows[index], props.installed)
				end,
			}
		else
			local words = if not rows then "Looking for your chats…" elseif state.query ~= "" then "No chat matches" else "No chats here"
			body = ui.row { grow = true, justify = "center", style = { padding = { 40, 0 } }, ui.text { words, tone = "muted" } }
		end
		return ui.column {
			grow = true,
			gap = "none",
			#props.apps > 1 and ui.row { shrink = false, style = { padding = { 6, 16 } }, segmented { small = true, selected = state.app, options = options } },
			state.problem and ui.row { shrink = false, style = { padding = { 0, 20, 6, 20 } }, ui.text { state.problem, size = "small", tone = "warning", wrap = true } },
			body,
			not props.rows and found and found.older and state.query ~= "" and ui.row {
				shrink = false,
				align = "center",
				gap = "small",
				style = { padding = { 6, 20, 0, 20 } },
				ui.text { "Older chats were not searched.", size = "small", tone = "muted" },
				ui.button { "Search Older", small = true, variant = "outline", msg = "older" },
			},
			ui.row {
				shrink = false,
				style = { padding = { 8, 16, 16, 16 } },
				ui.input { id = "past-apps-search", class = "past-field", grow = true, value = state.query, placeholder = "Search titles and projects", change = "query" },
			},
		}
	end,
}
