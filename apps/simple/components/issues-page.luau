-- An issue app's window, for the issues of any service: its bars, what agents
-- proposed, and the view the user picked. A plugin draws it once it has read a
-- `work.team`, keeps the `state` and the `work`, and takes what is clicked:
-- examples/plugins/linear is one.
--
-- `work` has `issues`, and `by` with each by its key; `team`, whose `states`,
-- `members`, `labels` and `projects` the pickers offer; `details`, what one
-- issue open shows more of; and `me`, `teams`, `loading`, `problem`, `said`,
-- `writing` and `creating`. An issue is { key, title, url?, priority, estimate?,
-- due?, state, assignee?, labels, project?, cycle?, subs?, pull? }: its
-- `priority` is 1 for urgent to 4 for low and 0 for none, its `state` the id
-- of one. A state's `type` is backlog, triage, unstarted, started, completed or
-- canceled, which its glyph and what counts as open go by.

local filter_dropdown = use "filter-dropdown"
local icon_button = use "icon-button"
local issues_board = use "issues-board"
local issues_days = use "issues-days"
local issues_draft = use "issues-draft"
local issues_fields = use "issues-fields"
local issues_issue = use "issues-issue"
local issues_list = use "issues-list"
local issues_rows = use "issues-rows"
local search_field = use "search-field"
local segmented = use "segmented"
local days: any = issues_days {}
local fields: any = issues_fields {}
local rows: any = issues_rows {}

type Props = {
	state: any,
	-- The issues, which are not in the state.
	work: any,
	-- Days since 1970-01-01.
	today: number?,
	width: number,
	-- Whose issues they are: its name, and the color of what is checked, being
	-- written or proposed, as "#5e6ad2".
	service: { name: string, color: string },
	-- What lets it ask for the chat panel.
	chat_key: string?,
}

local FILTERS = {
	{ field = "assignee", icon = "user", any = "Anyone" },
	{ field = "priority", icon = "signal-high", any = "Any priority" },
	{ field = "labels", icon = "tag", any = "Any label" },
	{ field = "project", icon = "box", any = "Any project" },
}

-- Which issues there are to look at: { id, name, icon }.
local function scopes(team: any): { any }
	local list: { any } = { { id = "all", name = "All issues", icon = "list-filter" }, { id = "mine", name = "My issues", icon = "user" } }
	if team.cycle then
		table.insert(list, { id = "cycle", name = team.cycle.name, icon = "iteration-cw" })
	end
	local kinds: { [string]: boolean } = {}
	for _, one in team.states do
		kinds[one.type] = true
	end
	if kinds.triage then
		table.insert(list, { id = "triage", name = "Triage", icon = "triangle-alert" })
	end
	if kinds.backlog then
		table.insert(list, { id = "backlog", name = "Backlog", icon = "archive" })
	end
	return list
end

local function sidebar(c: any): any
	local counts = rows.counts(c.work)
	local function item(id: string, name: string, icon: string): any
		local on = c.state.scope == id
		return ui.row {
			class = "issues-scope", height = 30, shrink = false, align = "center", selected = on, msg = { scope = id },
			fields.icon(icon, 15), ui.row { grow = true, width = 0, ui.text { name, weight = if on then "medium" else "normal", truncate = true } }, fields.muted(tostring(counts[id] or 0)),
		}
	end
	local list: any = { width = 206, shrink = false, scroll = true, class = "issues-side" }
	for _, one in scopes(c.team) do
		table.insert(list, item(one.id, one.name, one.icon))
	end
	-- Those with something to do, in the order the team has them.
	local headed = false
	for _, one in c.team.projects do
		if counts[`project:{one.id}`] or c.state.scope == `project:{one.id}` then
			if not headed then
				headed = true
				table.insert(list, ui.row { shrink = false, style = { padding = { 12, 9, 4, 9 } }, fields.muted("Projects", { weight = "medium" }) })
			end
			table.insert(list, item(`project:{one.id}`, one.name, "box"))
		end
	end
	return ui.column(list)
end

local function menu_items(team: any, field: string): { any }
	local items: { any } = {}
	for _, one in fields.options(team, field) do
		table.insert(items, { id = one.id, label = one.label, icon = one.icon, avatar = one.avatar, dot = one.dot or one.color })
	end
	return items
end

local function dropdown(c: any, id: string, icon: string, options: { any }, selected: string?, any_name: string?): any
	return filter_dropdown {
		icon = icon :: any, placeholder = any_name, options = options, selected = selected, event = "choose",
		open = c.state.menu == id, toggle = { menu = id }, dismiss = "dismiss",
		clear = if any_name and selected then { clear = id } else nil, plain = any_name == nil,
	}
end

local function team_menu(c: any): any
	if #(c.work.teams or {}) < 2 then
		return ui.text { c.team.name, weight = "semibold", truncate = true }
	end
	local options: { any } = {}
	for _, one in c.work.teams do
		table.insert(options, { id = one.id, label = one.name })
	end
	return dropdown(c, "team", "users", options, c.team.id)
end

local function header(c: any): any
	local state = c.state
	return ui.row {
		class = "issues-bar", height = 44, shrink = false, align = "center", gap = "small",
		team_menu(c),
		c.work.loading and ui.icon { name = "loader-circle", spin = true, size = 13, tone = "muted" },
		c.work.more and not c.narrow and fields.muted(`The latest {#c.work.issues} issues`),
		ui.spacer(),
		icon_button { icon = "refresh-cw", size = "small", tooltip = `Read {c.service.name} again`, disabled = c.work.loading, msg = "refresh" },
		c.chat_key and icon_button {
			icon = "message-square", size = "small", active = c.beside, tooltip = if c.beside then "Close the chat" elseif state.open then `Chat about {state.open}` else "Chat about these issues",
			msg = { chat = if c.beside then false else "side", key = c.chat_key },
		},
		if c.narrow then icon_button { icon = "plus", size = "small", variant = "solid", tooltip = "New issue (C)", msg = "new" }
		else ui.button { "New issue", icon = "plus", small = true, variant = "primary", tooltip = "C", msg = "new" },
	}
end

local function views(c: any): any
	return segmented {
		small = true, selected = c.state.view, event = "view",
		options = if c.narrow then { { id = "list", icon = "list", tooltip = "List" }, { id = "board", icon = "square-kanban", tooltip = "Board" } }
			else { { id = "list", label = "List", icon = "list" }, { id = "board", label = "Board", icon = "square-kanban" } },
	}
end

local function toolbar(c: any): any
	local state = c.state
	if c.narrow then
		-- Beside a chat: which issues, and no more.
		local options: { any }, counts = {}, rows.counts(c.work)
		local held = false
		for _, one in scopes(c.team) do
			if one.id ~= "backlog" then
				held = held or one.id == state.scope
				table.insert(options, { id = one.id, label = if one.id == "all" then "All" elseif one.id == "mine" then "Mine" else one.name, count = counts[one.id] })
			end
		end
		return ui.row { class = "issues-bar", shrink = false, align = "center", gap = "small", segmented { small = true, selected = if held then state.scope else nil, event = "scope", options = options }, ui.spacer(), views(c) }
	end
	local parts: any = { class = "issues-bar", shrink = false, align = "center", gap = "small" }
	if state.view == "board" then
		local options: { any } = {}
		for _, one in scopes(c.team) do
			table.insert(options, { id = one.id, label = one.name, icon = one.icon })
		end
		for _, one in c.team.projects do
			table.insert(options, { id = `project:{one.id}`, label = one.name, icon = "box" })
		end
		table.insert(parts, dropdown(c, "scope", "list-filter", options, state.scope))
	end
	for _, one in FILTERS do
		table.insert(parts, dropdown(c, one.field, one.icon, menu_items(c.team, one.field), state.filter[one.field], one.any))
	end
	table.insert(parts, ui.spacer())
	if c.width >= 1040 then
		table.insert(parts, search_field { id = "issues-find", value = state.find or "", placeholder = "Find", icon = true, width = 170, change = "find", cancel = "unfind" })
	end
	table.insert(parts, views(c))
	return ui.row(parts)
end

-- What agents proposed: each change from what is to what would be, and
-- nothing done before the user presses Apply.
local function proposals(c: any): any
	local keys: { string } = {}
	for key in c.state.proposed do
		if c.work.by[key] then
			table.insert(keys, key)
		end
	end
	if #keys == 0 then
		return nil
	end
	table.sort(keys)
	local list: any = { shrink = false, gap = "none", max_height = 260, scroll = true }
	for _, key in keys do
		local issue = c.work.by[key]
		local changes: any = { wrap = true, align = "center", style = { gap = 12 } }
		for _, one in c.state.proposed[key] do
			local function named(id: string): string
				if one.field == "due" then
					return if id == "none" then "No date" else days.short_day(id, c.today) or id
				end
				local option = fields.find(fields.options(c.team, one.field), id)
				return if option then option.label else "Another"
			end
			local before = fields.chosen(issue, one.field)
			table.insert(changes, ui.row {
				align = "center", style = { gap = 6 },
				fields.muted(fields.NAMES[one.field]), ui.text { named(before), size = "small" }, fields.icon("arrow-right", 12), ui.text { named(one.id), size = "small", weight = "semibold" },
			})
		end
		table.insert(list, ui.row {
			class = "issues-proposal", shrink = false, align = "center",
			ui.column {
				grow = true, width = 0, style = { gap = 4 },
				ui.row { align = "center", style = { gap = 8 }, msg = { open = key }, fields.muted(key, { wrap = false }), ui.text { issue.title, weight = "medium", truncate = true } },
				ui.row(changes),
			},
			icon_button { icon = "x", size = "small", tooltip = "Not this one", msg = { drop = key } },
			icon_button { icon = "check", size = "small", variant = "outline", tooltip = `Change {key}`, msg = { apply = key } },
		})
	end
	return ui.column {
		class = "issues-proposals", shrink = false, gap = "none", style = { border_color = c.service.color },
		ui.row {
			shrink = false, align = "center", gap = "small", style = { padding = { 9, 12 } },
			ui.icon { name = "sparkles", size = 15, style = { color = c.service.color } },
			ui.text { `An agent proposes to change {if #keys == 1 then keys[1] else `{#keys} issues`}`, weight = "semibold", truncate = true },
			ui.spacer(),
			ui.button { "Not now", small = true, variant = "outline", msg = "drop-all" },
			ui.button { if #keys == 1 then "Apply" else "Apply all", small = true, variant = "primary", msg = "apply-all" },
		},
		ui.column(list),
	}
end

local function notice(c: any): any
	local said = c.work.said
	local text = if c.work.problem then c.work.problem elseif said then said.text else nil
	return text and ui.row {
		class = "issues-notice", shrink = false, align = "center", gap = "small",
		ui.row { grow = true, width = 0, ui.text { text, size = "small", tone = if c.work.problem or said.tone then "danger" else nil, wrap = true } },
		if c.work.problem then ui.button { "Try again", small = true, variant = "ghost", msg = "refresh" }
		elseif said.key then ui.button { "Open", small = true, variant = "ghost", msg = { open = said.key } } else false,
		said and icon_button { icon = "x", size = "small", tooltip = "Dismiss", msg = "heard" },
	}
end

return component {
	title = "Issues Page",
	category = "Simple",
	icon = "square-kanban",
	description = "An issue app's window: its bars, what agents proposed, and the list, board or issue shown.",
	when = "Inside the `issues-*` components and the plugins that use them.",
	props = {
		["state"] = "the mod's state",
		["work"] = "the issues, which are not in the state",
		["today"] = "days since 1970-01-01",
		["width"] = "the window's width",
		["service"] = "whose issues they are: { name, color }",
		["chat_key"] = "lets it ask for the chat panel",
	},
	styles = {
		[".issues-bar"] = { padding = { 7, 14 }, border = "bottom", border_color = "border" },
		[".issues-side"] = { gap = 2, padding = { 10, 8 }, background = "secondary/40", border = "right", border_color = "border" },
		[".issues-scope"] = { gap = 9, padding = { 0, 9 }, radius = 7 },
		[".issues-scope:hover"] = { background = "list-hover" },
		[".issues-scope:selected"] = { background = "secondary" },
		[".issues-notice"] = { padding = { 6, 14 }, border = "bottom", border_color = "border", background = "secondary/40" },
		[".issues-proposals"] = { margin = 12, border = "all", radius = 12, background = "card", clip = true },
		[".issues-proposal"] = { gap = 8, padding = { 8, 12 }, border = "top", border_color = "border/70" },
	},
	example = {
		width = 900, today = 20815, service = { name = "Linear", color = "#5e6ad2" },
		state = { view = "list", scope = "all", filter = {}, folded = {}, checked = {}, proposed = {}, more = {}, comments = {} },
		work = {
			issues = {
				{ key = "APP-214", title = "Sign-in loops after the session expires", state = "doing", priority = 1, labels = { { id = "bug", name = "Bug", color = "#ef4444" } } },
				{ key = "APP-226", title = "Rate-limit password resets", state = "todo", priority = 2, labels = {} },
			},
			team = {
				id = "app", name = "App team", members = {}, labels = {}, projects = {}, estimates = {},
				states = { { id = "doing", name = "In Progress", type = "started", color = "#f59e0b" }, { id = "todo", name = "Todo", type = "unstarted", color = "#94a3b8" } },
			},
		},
	},

	build = function(props: Props): any
		local state, work = props.state, props.work
		local beside = state.panel == "side"
		-- The panel takes its room from the app.
		local width = if beside then props.width - 400 else props.width
		local c: any = {
			state = state, work = work, team = work.team, today = props.today, service = props.service, chat_key = props.chat_key,
			width = width, beside = beside, narrow = width < 860, rail = width >= 900, aside = width >= 1180,
		}
		if state.open then
			return ui.column { grow = true, gap = "none", header(c), notice(c), proposals(c), issues_issue { c = c } }
		end
		local shown = if state.view == "board" then issues_board { c = c } else issues_list { c = c }
		-- On the board it is written in its column.
		local drafting = state.draft ~= nil and state.view ~= "board"
		return ui.column {
			grow = true, gap = "none",
			header(c),
			ui.row {
				grow = true, gap = "none",
				state.view == "list" and not c.narrow and sidebar(c),
				ui.column {
					grow = true, width = 0, gap = "none",
					toolbar(c), notice(c), proposals(c),
					drafting and ui.column { shrink = false, style = { padding = 12 }, issues_draft { c = c } },
					shown,
				},
			},
		}
	end,
}
