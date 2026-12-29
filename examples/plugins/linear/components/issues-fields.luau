-- An issue's fields as an issue app shows and changes them: the glyphs and
-- pills, a picker for each, and what a pick changes. `issues_fields {}` gives
-- the functions. The mod keeps which picker is open (`state.pick`).

local avatar = use "avatar"
local date_picker = use "date-picker"
local issues_days = use "issues-days"
local picker = use "picker"
local priority_icon = use "priority-icon"
local status_icon = use "status-icon"
local days: any = issues_days {}

local PRIORITIES = {
	{ id = 1, key = "urgent", name = "Urgent" },
	{ id = 2, key = "high", name = "High" },
	{ id = 3, key = "medium", name = "Medium" },
	{ id = 4, key = "low", name = "Low" },
	{ id = 0, key = "none", name = "No priority" },
}

local ICONS = { urgent = "triangle-alert", high = "signal-high", medium = "signal-medium", low = "signal-low", none = "minus" }
local NAMES = { state = "Status", assignee = "Assignee", priority = "Priority", labels = "Labels", project = "Project", cycle = "Cycle", estimate = "Estimate", due = "Due" }
-- What a new issue being written, and all those checked, are called where an
-- issue's key goes: no key is without a number or a dash.
local NEW, CHECKED = "new", "checked"

local function find(list: { any }?, id: any): any
	for _, one in list or {} do
		if one.id == id then
			return one
		end
	end
	return nil
end

-- What only an issue's own team can say what it may be.
local TEAMS = { state = true, assignee = true, labels = true, project = true, cycle = true, estimate = true }

-- Whether an issue, reached from another, is of a team that isn't the one
-- shown, and so has other statuses, people and so on. `issue.team` is known
-- of an open one alone, as the list has only the team's.
local function foreign(team: any, issue: any): boolean
	return issue.team ~= nil and (team == nil or issue.team.id ~= team.id)
end

-- The status an issue has: one of the team's, else what was read with it.
local function state_of(team: any, issue: any): any
	local own = issue.status
	return find(team and team.states, issue.state) or (if own and own.id == issue.state then own else nil)
end

-- The glyph of a status, by its kind.
local function glyph(state: any): string
	local kind = state and state.type
	if kind == "started" then
		return if string.find(string.lower(state.name), "review", 1, true) then "review" else "progress"
	end
	return if kind == "completed" then "done" elseif kind == "canceled" or kind == "duplicate" then "cancelled" elseif kind == "backlog" or kind == "triage" then "backlog" else "todo"
end

local function priority_key(priority: number): string
	for _, one in PRIORITIES do
		if one.id == priority then
			return one.key
		end
	end
	return "none"
end

local function estimate_name(team: any, value: number?): string?
	if value == nil then
		return nil
	end
	local name = tostring(value)
	return team.estimate_names and team.estimate_names[name] or name
end

-- What a picker offers for `field`, by the team's own lists.
local function options(team: any, field: string): { any }
	local list: { any } = {}
	if field == "state" then
		for _, one in team.states do
			table.insert(list, { id = one.id, label = one.name, dot = one.color })
		end
	elseif field == "assignee" then
		table.insert(list, { id = "none", label = "No one", icon = "circle-user-round" })
		for _, one in team.members do
			table.insert(list, { id = one.id, label = one.name, avatar = one.name })
		end
	elseif field == "priority" then
		for _, one in PRIORITIES do
			table.insert(list, { id = tostring(one.id), label = one.name, icon = ICONS[one.key] })
		end
	elseif field == "labels" then
		for _, one in team.labels do
			table.insert(list, { id = one.id, label = one.name, color = one.color })
		end
	elseif field == "project" then
		table.insert(list, { id = "none", label = "No project", icon = "minus" })
		for _, one in team.projects do
			table.insert(list, { id = one.id, label = one.name, icon = "box" })
		end
	elseif field == "cycle" then
		table.insert(list, { id = "none", label = "No cycle", icon = "minus" })
		if team.cycle then
			table.insert(list, { id = team.cycle.id, label = `{team.cycle.name} (now)`, icon = "iteration-cw" })
		end
	elseif field == "estimate" then
		table.insert(list, { id = "none", label = "No estimate", icon = "minus" })
		for _, value in team.estimates do
			table.insert(list, { id = tostring(value), label = estimate_name(team, value), icon = "triangle" })
		end
	end
	return list
end

-- The option an issue has, or the list of them for labels.
local function chosen(issue: any, field: string): any
	if field == "labels" then
		local ids: { string } = {}
		for _, one in issue.labels do
			table.insert(ids, one.id)
		end
		return ids
	elseif field == "state" then
		return issue.state
	elseif field == "priority" then
		return tostring(issue.priority)
	elseif field == "due" then
		return issue.due or "none"
	elseif field == "estimate" then
		return if issue.estimate then tostring(issue.estimate) else "none"
	end
	return if issue[field] then issue[field].id else "none"
end

-- Makes the pick on `issue`, and gives it for the plugin to send on: { field,
-- value }, whose value is nil for one cleared, or for a label { field, added }
-- or { field, removed }. Nil where the pick changes nothing or is not one of
-- the team's.
local function set(team: any, issue: any, field: string, id: string): any
	if TEAMS[field] and foreign(team, issue) then
		return nil
	elseif field == "due" then
		local due = if id == "none" then nil else id
		if due == issue.due or (due and not days.day_of(due)) then
			return nil
		end
		issue.due = due
		return { field = field, value = due }
	elseif not find(options(team, field), id) then
		return nil
	elseif field == "labels" then
		local labels = table.clone(issue.labels)
		issue.labels = labels
		for index, one in labels do
			if one.id == id then
				table.remove(labels, index)
				return { field = field, removed = id }
			end
		end
		table.insert(labels, find(team.labels, id))
		return { field = field, added = id }
	elseif chosen(issue, field) == id then
		return nil
	elseif field == "state" then
		issue.state = id
		return { field = field, value = id }
	elseif field == "priority" then
		issue.priority = tonumber(id) :: number
		return { field = field, value = issue.priority }
	elseif field == "estimate" then
		issue.estimate = tonumber(id)
		return { field = field, value = issue.estimate }
	elseif field == "assignee" then
		issue.assignee = find(team.members, id)
		return { field = field, value = issue.assignee and id }
	elseif field == "project" then
		issue.project = find(team.projects, id)
		return { field = field, value = issue.project and id }
	elseif field == "cycle" then
		issue.cycle = if id == "none" then nil else { id = team.cycle.id, name = team.cycle.name }
		return { field = field, value = issue.cycle and id }
	end
	return nil
end

-- Drawing -----------------------------------------------------------------

local function muted(text: string, extra: any?): any
	local props: any = { text, size = "small", tone = "muted", truncate = true }
	for key, value in extra or {} do
		props[key] = value
	end
	return ui.text(props)
end

local function icon(name: string, size: number?): any
	return ui.icon { name = name :: any, size = size or 13, tone = "muted" }
end

local function face(person: any, size: string?): any
	if not person then
		return ui.icon { name = "circle-user-round", size = 18, tone = "muted", tooltip = "No one yet" }
	end
	return avatar { name = person.name, shape = "circle", size = (size or "small") :: any }
end

local function label(one: any): any
	return ui.row {
		align = "center", shrink = false, hug = true, class = "issues-label",
		ui.row { width = 8, height = 8, shrink = false, style = { background = one.color, radius = 999 } },
		ui.text { one.name, size = "small" },
	}
end

local function count(name: string, value: any, tooltip: string): any
	return ui.row { align = "center", shrink = false, tooltip = tooltip, style = { gap = 4 }, icon(name, 12), muted(tostring(value)) }
end

local function status(team: any, issue: any, named: boolean?): any
	local state = state_of(team, issue)
	return status_icon { status = glyph(state), color = state and state.color, tooltip = state and state.name, label = if named and state then state.name else nil }
end

local function over(team: any, issue: any): boolean
	local state = state_of(team, issue)
	return state ~= nil and (state.type == "completed" or state.type == "canceled")
end

local function late(team: any, issue: any, today: number?): boolean
	local day = days.day_of(issue.due)
	return day ~= nil and today ~= nil and day <= today and not over(team, issue)
end

local function due(team: any, issue: any, today: number?): any
	local tone = if late(team, issue, today) then "danger" else "muted"
	return issue.due and ui.row {
		align = "center", shrink = false, style = { gap = 4 },
		ui.icon { name = "calendar", size = 12, tone = tone :: any },
		ui.text { days.short_day(issue.due, today), size = "small", tone = tone :: any },
	}
end

-- Pickers -----------------------------------------------------------------

-- `field` of `target`, changed by a click on `trigger`. `c` is what the mod
-- hands each view: { team, state, today }. `issue` is nil for those checked,
-- which have no one value.
local function control(c: any, issue: any, target: string, field: string, trigger: any, align: string?): any
	if issue and TEAMS[field] and foreign(c.team, issue) then
		return ui.row {
			align = "center", hug = true, shrink = false, class = "issues-fixed",
			tooltip = `{NAMES[field]}: of {issue.team.name or "another team"}, changed where that team is shown`, trigger,
		}
	end
	local pick = c.state.pick
	local open = pick ~= nil and pick.of == target and pick.field == field
	local toggle = { pick = field, of = target }
	local shown = ui.row {
		align = "center", hug = true, shrink = false, class = "issues-control", selected = open,
		msg = toggle, accessibility_label = `{NAMES[field]}`, trigger,
	}
	-- A closed one is its trigger alone: a list has several in each row.
	if not open then
		return shown
	end
	return picker {
		id = "issues-pick", options = options(c.team, field), open = true, align = align,
		selected = if issue then chosen(issue, field) else nil, multiple = field == "labels",
		width = 250, event = "set", toggle = toggle, dismiss = "dismiss", trigger = shown,
		query = c.state.query, search = "query", highlighted = c.state.highlighted,
	}
end

local function due_control(c: any, issue: any, target: string, align: string?): any
	local pick = c.state.pick
	local open = pick ~= nil and pick.of == target and pick.field == "due"
	local title: string, weeks: { any } = "", {}
	if open and c.today then
		title, weeks = days.month(c.today, pick.month or 0)
	end
	return date_picker {
		toggle = { pick = "due", of = target }, open = open and c.today ~= nil, dismiss = "dismiss", align = align,
		value = days.short_day(issue.due, c.today), overdue = late(c.team, issue, c.today),
		title = title, weeks = weeks, selected = issue.due, event = "set",
		previous = { month = -1 }, next = { month = 1 },
		presets = if c.today then {
			{ id = days.iso(c.today), label = "Today" },
			{ id = days.iso(c.today + 1), label = "Tomorrow" },
			{ id = days.iso(c.today + 7), label = "In a week" },
			{ id = "none", label = "No date" },
		} else nil,
		preset = "set", presets_side = "bottom",
	}
end

-- The same field as a small box with its value written out, for a new issue.
local function boxed(c: any, issue: any, target: string, field: string): any
	local glyph: any, name: string = nil, NAMES[field]
	if field == "state" then
		local state = find(c.team.states, issue.state)
		glyph, name = status(c.team, issue), if state then state.name else name
	elseif field == "priority" then
		glyph = priority_icon { priority = priority_key(issue.priority), size = 12 }
		name = if issue.priority == 0 then name else find(PRIORITIES, issue.priority).name
	elseif field == "assignee" then
		glyph, name = face(issue.assignee), if issue.assignee then issue.assignee.name else name
	elseif field == "labels" then
		local names: { string } = {}
		for _, one in issue.labels do
			table.insert(names, one.name)
		end
		glyph, name = icon "tag", if #names > 0 then table.concat(names, ", ") else name
	elseif field == "estimate" then
		glyph, name = icon "triangle", estimate_name(c.team, issue.estimate) or name
	else
		glyph, name = icon(if field == "project" then "box" else "iteration-cw"), if issue[field] then issue[field].name else name
	end
	return control(c, issue, target, field, ui.row { align = "center", class = "issues-box", glyph, ui.text { name, size = "small", truncate = true } })
end

local all = {
	NEW = NEW, CHECKED = CHECKED, ICONS = ICONS, NAMES = NAMES,
	PRIORITIES = PRIORITIES, priority_key = priority_key, glyph = glyph, estimate_name = estimate_name,
	find = find, foreign = foreign, state_of = state_of, options = options, chosen = chosen, set = set, over = over,
	muted = muted, icon = icon, face = face, label = label, count = count, status = status, due = due,
	control = control, due_control = due_control, boxed = boxed,
}

return component {
	title = "Issues Fields",
	category = "Simple",
	icon = "square-kanban",
	description = "An issue's fields in an issue app: how each shows, its picker, and what a pick sends.",
	when = "Inside the `issues-*` components and the plugins that use them.",
	props = {},
	styles = {
		[".issues-label"] = { gap = 5, padding = { 1, 8 }, radius = 999, border = "all", border_color = "border" },
		[".issues-control"] = { radius = 6, padding = { 2, 3 } },
		[".issues-fixed"] = { padding = { 2, 3 } },
		[".issues-control:hover"] = { background = "list-hover" },
		[".issues-control:selected"] = { background = "list-hover" },
		[".issues-box"] = { gap = 5, padding = { 1, 7 }, radius = 6, border = "all", border_color = "border" },
	},
	example = { shows = true },

	build = function(props: any): any
		return if props.shows then label { name = "Bug", color = "#ef4444" } else all
	end,
}
