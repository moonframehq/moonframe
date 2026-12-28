-- One issue, open: its words, sub-issues and activity, with its fields on the
-- right, or over them where there is no room.

local composer = use "composer"
local icon_button = use "icon-button"
local issues_days = use "issues-days"
local issues_fields = use "issues-fields"
local issues_rows = use "issues-rows"
local priority_icon = use "priority-icon"
local status_icon = use "status-icon"
local days: any = issues_days {}
local fields: any = issues_fields {}
local rows: any = issues_rows {}

type Props = { c: any }

local function web(url: any): any
	local address = tostring(url)
	return if string.match(address, "^https://") then address else nil
end

-- A row of the issues beside the one open.
local function beside(c: any, issue: any): any
	return ui.column {
		class = "issues-beside", height = 56, shrink = false, selected = issue.key == c.state.open, msg = { open = issue.key },
		ui.row { align = "center", style = { gap = 8 }, fields.status(c.team, issue), ui.text { issue.title, weight = "medium", truncate = true } },
		ui.row { align = "center", style = { gap = 8, padding = { 0, 0, 0, 22 } }, fields.muted(issue.key), priority_icon { priority = fields.priority_key(issue.priority), size = 12 }, fields.due(c.team, issue, c.today), ui.spacer(), fields.face(issue.assignee) },
	}
end

local function value(glyph: any, text: string?): any
	return ui.row { align = "center", style = { gap = 6 }, glyph, ui.text { text or "None", size = "small", tone = if text then nil else "muted", truncate = true } }
end

-- The fields: { name, what changes it }.
local function properties(c: any, issue: any, detail: any): { any }
	local list: { any } = {}
	-- Another team's cycles and estimates are not this one's.
	local foreign = fields.foreign(c.team, issue)
	local function add(field: string, trigger: any)
		table.insert(list, { name = fields.NAMES[field], body = fields.control(c, issue, issue.key, field, trigger, if c.rail then "end" else nil) })
	end
	local labels: any = { wrap = true, align = "center", style = { gap = 4 } }
	for _, one in issue.labels do
		table.insert(labels, (fields.label(one)))
	end
	if #issue.labels == 0 then
		table.insert(labels, value(fields.icon "tag"))
	end
	add("state", fields.status(c.team, issue, true))
	add("priority", priority_icon { priority = fields.priority_key(issue.priority), label = true })
	add("assignee", value(fields.face(issue.assignee), issue.assignee and issue.assignee.name))
	add("labels", ui.row(labels))
	add("project", value(fields.icon "box", issue.project and issue.project.name))
	if issue.cycle or (c.team.cycle and not foreign) then
		add("cycle", value(fields.icon "iteration-cw", issue.cycle and issue.cycle.name))
	end
	if foreign and issue.estimate then
		add("estimate", value(fields.icon "triangle", tostring(issue.estimate)))
	elseif #c.team.estimates > 0 and not foreign then
		add("estimate", value(fields.icon "triangle", fields.estimate_name(c.team, issue.estimate)))
	end
	table.insert(list, { name = "Due", body = fields.due_control(c, issue, issue.key, if c.rail then "end" else nil) })
	for _, one in detail.relations or {} do
		table.insert(list, { name = one.name, body = ui.row { class = "issues-control", hug = true, msg = { open = one.key }, tooltip = one.title, ui.text { one.key, size = "small" } } })
	end
	for _, one in detail.links or {} do
		local url = web(one.url)
		if url then
			table.insert(list, { name = "Link", body = ui.row { class = "issues-control", align = "center", style = { gap = 5 }, to = "app:open", msg = url, tooltip = url, fields.icon(if string.find(url, "/pull/", 1, true) or string.find(url, "/merge_requests/", 1, true) then "git-pull-request" else "link", 12), ui.text { one.title or url, size = "small", truncate = true } } })
		end
	end
	return list
end

local function said(c: any, one: any): any
	local day = days.short_day(one.at, c.today)
	if one.text then
		return ui.row { shrink = false, align = "center", style = { gap = 10, padding = { 0, 0, 0, 5 } }, fields.icon(one.icon), fields.muted(`{one.who} {one.text} · {day}`) }
	end
	return ui.row {
		shrink = false, align = "start", style = { gap = 10 },
		fields.face({ name = one.who }, "normal"),
		ui.column {
			grow = true, width = 0, style = { gap = 2 },
			ui.row { gap = "small", align = "center", ui.text { one.who, size = "small", weight = "medium" }, fields.muted(day) },
			ui.markdown { one.body, link = "link" },
		},
	}
end

local function subs(c: any, detail: any): any
	local done = 0
	local list: any = { class = "issues-subs", shrink = false, gap = "none" }
	for _, one in detail.subs do
		done += if one.state and one.state.type == "completed" then 1 else 0
	end
	table.insert(list, ui.row { class = "issues-subs-head", height = 32, shrink = false, align = "center", ui.text { "Sub-issues", size = "small", weight = "medium" }, fields.muted(`{done} of {#detail.subs}`) })
	for _, one in detail.subs do
		local over = one.state and one.state.type == "completed"
		table.insert(list, ui.row {
			class = "issues-sub", height = 32, shrink = false, align = "center", msg = { open = one.key },
			status_icon { status = fields.glyph(one.state), color = one.state and one.state.color },
			fields.muted(one.key, { wrap = false }), ui.row { grow = true, width = 0, ui.text { one.title, truncate = true, tone = if over then "muted" else nil } }, fields.face(one.assignee),
		})
	end
	return ui.column(list)
end

local function words(c: any, issue: any, detail: any): any
	local writing = c.work.writing
	if writing and writing.key == issue.key then
		return ui.column {
			shrink = false, gap = "small",
			ui.input { id = `issues-text-{issue.key}`, value = writing.text, multiline = true, rows = 5, max_rows = 18, prose = true, focus = true, change = "text", submit = "save-text", keys = { escape = "leave-text" } },
			ui.row { gap = "small", justify = "end", ui.button { "Cancel", small = true, variant = "ghost", msg = "leave-text" }, ui.button { "Save", small = true, variant = "primary", msg = "save-text" } },
		}
	elseif not detail.text then
		return fields.muted "Loading…"
	end
	return ui.row {
		shrink = false, align = "start", gap = "small",
		ui.column { grow = true, width = 0, if string.match(detail.text, "%S") then ui.markdown { detail.text, link = "link" } else fields.muted "No description" },
		icon_button { icon = "pencil", size = "small", tooltip = "Edit the description", msg = "write-text" },
	}
end

local function page(c: any, issue: any, detail: any): any
	local list = properties(c, issue, detail)
	local body: any = { grow = true, scroll = true, class = "issues-page", key = `page-{issue.key}` }
	table.insert(body, ui.row {
		shrink = false, align = "center", gap = "small",
		icon_button { icon = "arrow-left", size = "small", tooltip = "Back (Esc)", msg = "close" },
		detail.parent and ui.row { class = "issues-control", msg = { open = detail.parent.key }, tooltip = detail.parent.title, fields.muted(detail.parent.key) },
		detail.parent and fields.icon("chevron-right", 12),
		fields.muted(issue.key, { wrap = false }),
		ui.spacer(),
		ui.button { icon = "link", small = true, variant = "ghost", tooltip = "Copy the link", copy = issue.url },
		detail.branch and ui.button { icon = "git-branch", small = true, variant = "ghost", tooltip = "Copy the branch name", copy = detail.branch },
		web(issue.url) and icon_button { icon = "arrow-up-right", size = "small", tooltip = `Open in {c.service.name}`, to = "app:open", msg = web(issue.url) },
	})
	table.insert(body, ui.input {
		id = `issues-title-{issue.key}`, class = "issues-title", value = issue.title, multiline = true, rows = 1, max_rows = 4, enter = "submit",
		submit = { title = issue.key }, blur = { title = issue.key },
	})
	if not c.rail then
		local boxes: any = { shrink = false, wrap = true, align = "center", style = { gap = 8 } }
		for _, one in list do
			table.insert(boxes, one.body)
		end
		table.insert(body, ui.row(boxes))
	end
	if detail.problem then
		table.insert(body, ui.text { detail.problem, tone = "danger", size = "small", wrap = true })
	else
		table.insert(body, words(c, issue, detail))
	end
	if detail.subs and #detail.subs > 0 then
		table.insert(body, subs(c, detail))
	end
	if detail.activity then
		table.insert(body, ui.text { "Activity", weight = "semibold" })
		table.insert(body, ui.row { shrink = false, align = "center", style = { gap = 10, padding = { 0, 0, 0, 5 } }, fields.icon "plus", fields.muted(`{detail.creator} created it · {days.short_day(detail.created, c.today)}`) })
		for _, one in detail.activity do
			table.insert(body, said(c, one))
		end
	end
	local rail: any = nil
	if c.rail then
		rail = { width = 268, shrink = false, scroll = true, class = "issues-rail" }
		for _, one in list do
			table.insert(rail, ui.row { shrink = false, align = "center", class = "issues-property", ui.row { width = 72, shrink = false, fields.muted(one.name) }, ui.row { grow = true, width = 0, one.body } })
		end
	end
	return ui.row {
		grow = true, width = 0, gap = "none",
		ui.column {
			grow = true, width = 0, gap = "none", ui.column(body),
			ui.row { shrink = false, style = { padding = { 8, 24, 14, 24 } }, ui.column { grow = true, composer { id = `issues-comment-{issue.key}`, value = c.state.comments[issue.key] or "", placeholder = "Leave a comment…", multiline = true, change = "comment", submit = "say", send = "say" } } },
		},
		rail and ui.column(rail),
	}
end

return component {
	title = "Issues Issue",
	category = "Simple",
	icon = "circle-dot",
	description = "One issue, open: its words, sub-issues, comments and fields.",
	when = "Inside the `issues-*` components and the plugins that use them.",
	props = { ["c"] = "what every view of an issue app is given: components/issues-page" },
	styles = {
		[".issues-beside"] = { gap = 5, padding = { 8, 12 }, radius = 8 },
		[".issues-beside:hover"] = { background = "list-hover" },
		[".issues-beside:selected"] = { background = "secondary" },
		[".issues-besides"] = { border = "right", border_color = "border", padding = 8 },
		[".issues-page"] = { gap = 14, padding = { 14, 24 } },
		[".issues-title"] = { size = "headline", weight = "semibold", background = "#00000000", border = "none", shadow = "none", padding = 0 },
		[".issues-rail"] = { gap = 4, padding = 16, border = "left", border_color = "border" },
		[".issues-property"] = { gap = 6, padding = { 3, 0 } },
		[".issues-subs"] = { border = "all", border_color = "border", radius = 10, clip = true },
		[".issues-subs-head"] = { gap = 8, padding = { 0, 12 }, background = "secondary/50" },
		[".issues-sub"] = { gap = 9, padding = { 0, 12 }, border = "top", border_color = "border/60" },
		[".issues-sub:hover"] = { background = "list-hover" },
	},
	example = {},

	build = function(props: Props): any
		local c = props.c
		if not c then
			return ui.text { "One issue", tone = "muted" }
		end
		local detail = c.work.details[c.state.open] or {}
		local issue = c.work.by[c.state.open] or detail.issue
		local open = if issue then page(c, issue, detail) else ui.column {
			grow = true, align = "center", justify = "center", gap = "small",
			ui.text { detail.problem or `Loading {c.state.open}…`, tone = if detail.problem then "danger" else "muted" },
			ui.button { "Back", small = true, variant = "ghost", msg = "close" },
		}
		if not c.aside then
			return open
		end
		local listed: { any } = {}
		for _, one in rows.rows(c.work, c.state) do
			if one.issue then
				table.insert(listed, one.issue)
			end
		end
		return ui.row {
			grow = true, gap = "none",
			ui.column {
				width = 300, shrink = false, class = "issues-besides",
				ui.list { id = "issues-besides", count = #listed, row_height = 56, row = function(index: number): any return beside(c, listed[index]) end },
			},
			open,
		}
	end,
}
