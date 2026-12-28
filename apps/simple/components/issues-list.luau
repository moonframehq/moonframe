-- The issues as a list: a line each, under their status, every field changed
-- where it shows. In a narrow window, or beside a chat, the lines are taller
-- and hold less.

local group_header = use "group-header"
local icon_button = use "icon-button"
local issues_fields = use "issues-fields"
local issues_rows = use "issues-rows"
local pill = use "pill"
local priority_icon = use "priority-icon"
local fields: any = issues_fields {}
local rows: any = issues_rows {}

type Props = { c: any }

-- A line that is checked, or has a change proposed: in the service's color.
local function marked(c: any): any
	return { background = `{c.service.color}1a` }
end

local function row(c: any, issue: any): any
	local state = c.state
	local checked = state.checked[issue.key] == true
	local wide = c.width >= 1240
	local parts: any = {
		class = "issues-row", height = 38, shrink = false, align = "center",
		state = if state.cursor == issue.key then "cursor" else nil, style = if checked then marked(c) else nil,
		msg = { open = issue.key }, accessibility_label = `{issue.key} {issue.title}`,
		ui.row {
			align = "center", shrink = false, class = "issues-control", msg = { check = issue.key }, accessibility_label = `Select {issue.key}`,
			ui.icon { name = if checked then "square-check" else "square", size = 15, tone = if checked then "accent" else "muted" },
		},
		fields.control(c, issue, issue.key, "priority", priority_icon { priority = fields.priority_key(issue.priority) }),
		ui.row { width = 66, shrink = false, fields.muted(issue.key) },
		fields.control(c, issue, issue.key, "state", fields.status(c.team, issue)),
		-- Takes the room there is, and gives way first.
		ui.row { grow = true, width = 0, align = "center", gap = "small", ui.text { issue.title, truncate = true, weight = "medium" }, issue.subs and fields.count("list-tree", `{issue.subs.done}/{issue.subs.total}`, "Sub-issues done") },
		-- `false`, not nil: more is added after these.
		if state.proposed[issue.key] then pill { label = "Proposed", color = c.service.color } else false,
		if issue.pull then fields.count("git-pull-request", issue.pull.label, "Pull request") else false,
	}
	if c.width >= 1000 then
		for index, one in issue.labels do
			if index > 2 then
				table.insert(parts, (fields.muted(`+{#issue.labels - 2}`, { wrap = false })))
				break
			end
			table.insert(parts, (fields.label(one)))
		end
	end
	if wide then
		table.insert(parts, ui.row { width = 118, shrink = false, align = "center", style = { gap = 5 }, issue.project and fields.icon("box", 12), issue.project and fields.muted(issue.project.name) })
	end
	table.insert(parts, ui.row { width = 74, shrink = false, fields.due(c.team, issue, c.today) })
	table.insert(parts, ui.row { width = 26, shrink = false, justify = "end", issue.estimate and fields.muted(fields.estimate_name(c.team, issue.estimate)) })
	table.insert(parts, (fields.control(c, issue, issue.key, "assignee", fields.face(issue.assignee), "end")))
	return ui.row(parts)
end

local function short(c: any, issue: any): any
	return ui.row {
		class = "issues-row", height = 46, shrink = false, align = "center",
		state = if c.state.cursor == issue.key then "cursor" else nil, style = if c.state.proposed[issue.key] then marked(c) else nil,
		msg = { open = issue.key }, accessibility_label = `{issue.key} {issue.title}`,
		fields.control(c, issue, issue.key, "priority", priority_icon { priority = fields.priority_key(issue.priority) }),
		fields.control(c, issue, issue.key, "state", fields.status(c.team, issue)),
		fields.muted(issue.key, { wrap = false }),
		ui.row { grow = true, width = 0, ui.text { issue.title, weight = "medium", truncate = true } },
		c.state.proposed[issue.key] and pill { label = "Proposed", color = c.service.color },
		fields.due(c.team, issue, c.today),
		fields.control(c, issue, issue.key, "assignee", fields.face(issue.assignee), "end"),
	}
end

local function bulk(c: any, count: number): any
	local parts: any = {
		class = "issues-bulk", align = "center", hug = true, gap = "small",
		ui.text { `{count} selected`, size = "small", weight = "medium" },
	}
	for _, field in { "state", "assignee", "priority", "labels", "project", "cycle" } do
		if #fields.options(c.team, field) > 1 then
			local glyph = if field == "state" then "circle-dot" elseif field == "assignee" then "user" elseif field == "priority" then "signal-high" elseif field == "labels" then "tag" elseif field == "project" then "box" else "iteration-cw"
			table.insert(parts, (fields.control(c, nil, fields.CHECKED, field, ui.row { align = "center", style = { gap = 5 }, fields.icon(glyph), ui.text { fields.NAMES[field], size = "small" } })))
		end
	end
	table.insert(parts, icon_button { icon = "x", size = "small", tooltip = "Select none", msg = "uncheck" })
	return ui.row { float = { at = "bottom", inset = 16 }, justify = "center", ui.row(parts) }
end

return component {
	title = "Issues List",
	category = "Simple",
	icon = "list",
	description = "The issues as a list by status, each field changed in place, and several at once.",
	when = "Inside the `issues-*` components and the plugins that use them.",
	props = { ["c"] = "what every view of an issue app is given: components/issues-page" },
	styles = {
		[".issues-row"] = { gap = 9, padding = { 0, 14 }, border = "bottom", border_color = "border/60" },
		[".issues-row:hover"] = { background = "list-hover" },
		[".issues-row:cursor"] = { background = "secondary/70" },
		[".issues-bulk"] = { padding = { 6, 10 }, radius = 12, background = "card", border = "all", border_color = "border", shadow = "0 8px 30px #00000033" },
	},
	example = {},

	build = function(props: Props): any
		local c = props.c
		if not c then
			return ui.text { "A list of issues", tone = "muted" }
		end
		local shown = rows.rows(c.work, c.state)
		local at: any = nil
		for index, one in shown do
			if one.issue and one.issue.key == c.state.cursor then
				at = index
			end
		end
		local checked = 0
		for _ in c.state.checked do
			checked += 1
		end
		return ui.column {
			grow = true, gap = "none",
			if #shown == 0 then ui.column { grow = true, align = "center", justify = "center", fields.muted "No issues here" }
			else ui.list {
				id = "issues-list", count = #shown, scroll_to = if at then { row = at, seq = c.state.steps } :: any else nil,
				row_height = function(index: number): number
					return if shown[index].group then 34 elseif c.narrow then 46 else 38
				end,
				row = function(index: number): any
					local one = shown[index]
					if one.group then
						return group_header { title = one.group.name, count = one.count, band = true, collapsed = c.state.folded[one.group.id] == true, toggle = { fold = one.group.id }, add = { new = one.group.id }, add_tooltip = "New issue" }
					end
					return if c.narrow then short(c, one.issue) else row(c, one.issue)
				end,
			},
			checked > 0 and not c.narrow and bulk(c, checked),
		}
	end,
}
