-- Mockups for: a window in Simple showing the user's Linear issues.
-- All data is made up. Draw with Simple's look (its style.luau and components
-- in a folder DIR): moonframe --user DIR mockup render design/simple-linear/mockups.luau
local avatar = use "avatar"
local filter_dropdown = use "filter-dropdown"
local group_header = use "group-header"
local icon_button = use "icon-button"
local kanban_column = use "kanban-column"
local picker = use "picker"
local pill = use "pill"
local priority_icon = use "priority-icon"
local search_field = use "search-field"
local segmented = use "segmented"
local status_icon = use "status-icon"

local W, H = 1180, 760
local LINEAR = "#5e6ad2"

local PEOPLE = {
	nadia = "Nadia Okafor",
	theo = "Theo Lind",
	mia = "Mia Chen",
	ray = "Ray Ortiz",
}
local LABELS = { Bug = "#ef4444", Feature = "#a855f7", Improvement = "#3b82f6", Design = "#ec4899", Sync = "#14b8a6" }
local STATUS = {
	{ id = "progress", name = "In Progress", color = "#f59e0b" },
	{ id = "review", name = "In Review", color = "#22c55e" },
	{ id = "todo", name = "Todo", color = "#94a3b8" },
	{ id = "backlog", name = "Backlog", color = "#64748b" },
}

local ISSUES = {
	{ key = "APP-214", title = "Sign-in loops after the session expires", status = "progress", priority = "urgent", who = "nadia", labels = { "Bug" }, project = "Sign-in rewrite", estimate = 3, due = "Today", late = true, comments = 6, sub = { 2, 5 }, pr = "#482" },
	{ key = "APP-209", title = "Offline edits lost when two devices reconnect", status = "progress", priority = "high", who = "theo", labels = { "Bug", "Sync" }, project = "Offline mode", estimate = 5, due = "Jan 6", comments = 3 },
	{ key = "APP-221", title = "Keyboard shortcuts for the issue list", status = "progress", priority = "medium", who = "mia", labels = { "Feature" }, project = "Polish", estimate = 2, comments = 1 },
	{ key = "APP-198", title = "Export a report as PDF", status = "review", priority = "high", who = "ray", labels = { "Feature" }, project = "Reports", estimate = 3, due = "Jan 4", comments = 4, pr = "#479" },
	{ key = "APP-203", title = "Empty states for new workspaces", status = "review", priority = "low", who = "mia", labels = { "Design" }, project = "Polish", estimate = 1, comments = 2, pr = "#475" },
	{ key = "APP-226", title = "Rate-limit password resets", status = "todo", priority = "high", labels = { "Improvement" }, project = "Sign-in rewrite", estimate = 2, due = "Jan 8", comments = 0 },
	{ key = "APP-227", title = "Search ignores accents in names", status = "todo", priority = "medium", who = "theo", labels = { "Bug" }, project = "Search", estimate = 2, comments = 2 },
	{ key = "APP-230", title = "Show who else is viewing a page", status = "todo", priority = "none", labels = { "Feature" }, project = "Offline mode", estimate = 5, comments = 0 },
	{ key = "APP-187", title = "Import from CSV with a column preview", status = "backlog", priority = "medium", who = "ray", labels = { "Feature" }, project = "Reports", estimate = 8, comments = 5 },
	{ key = "APP-176", title = "Smaller download for the desktop app", status = "backlog", priority = "low", who = "ray", labels = { "Improvement" }, project = "Polish", comments = 1 },
}

local function muted(text: string, extra: any?): any
	local props: any = { text, size = "small", tone = "muted", truncate = true }
	for key, value in extra or {} do
		props[key] = value
	end
	return ui.text(props)
end

local function icon(name: string, size: number?): any
	return ui.icon { name = name :: any, size = size or 14, tone = "muted" }
end

local function face(who: string?, size: string?): any
	if not who then
		return ui.icon { name = "circle-user-round", size = 18, tone = "muted", tooltip = "No one yet" }
	end
	return avatar { name = PEOPLE[who], shape = "circle", size = (size or "small") :: any }
end

local function label(name: string): any
	return ui.row {
		align = "center", shrink = false, hug = true,
		style = { gap = 5, padding = { 1, 8 }, radius = 999, border = "all", border_color = "border" },
		ui.row { width = 8, height = 8, shrink = false, style = { background = LABELS[name], radius = 999 } },
		ui.text { name, size = "small" },
	}
end

local function due(issue: any): any
	return issue.due and ui.row {
		align = "center", shrink = false, style = { gap = 4 },
		ui.icon { name = "calendar", size = 12, tone = if issue.late then "danger" else "muted" },
		ui.text { issue.due, size = "small", tone = if issue.late then "danger" else "muted" },
	}
end

local function count(name: string, value: any): any
	return ui.row { align = "center", shrink = false, style = { gap = 4 }, icon(name, 12), muted(tostring(value)) }
end

-- The window every variant sits in.
local function window(title: string, actions: { any }, ...: any): any
	local function dot(color: string): any
		return ui.row { width = 12, height = 12, shrink = false, style = { background = color, radius = 999 } }
	end
	return ui.column {
		width = W, height = H, shrink = false, gap = "none",
		style = { background = "background", border = "all", border_color = "border", radius = 14, clip = true },
		ui.row {
			height = 42, shrink = false, align = "center",
			style = { padding = { 0, 10, 0, 14 }, border = "bottom", border_color = "border" },
			ui.row { width = 220, shrink = false, align = "center", style = { gap = 8 }, dot "#ff5f57", dot "#febc2e", dot "#28c840" },
			ui.spacer(),
			muted(title, { weight = "medium" }),
			ui.spacer(),
			ui.row { width = 220, shrink = false, align = "center", justify = "end", gap = "small", table.unpack(actions) },
		},
		...,
	}
end

local function new_issue(): any
	return ui.button { "New issue", icon = "plus", small = true, variant = "primary" }
end

local function synced(): any
	return muted "Demo data"
end

local function filter(name: string, value: string, glyph: string, on: boolean?): any
	return filter_dropdown { icon = glyph :: any, label = name, placeholder = value, options = { { id = "x", label = value } }, selected = if on then "x" else nil, toggle = "none" }
end

local function people(): { any }
	return {
		{ id = "none", label = "No assignee", icon = "circle-user-round", detail = "0" },
		{ id = "nadia", label = "Nadia Okafor (you)", avatar = PEOPLE.nadia, detail = "1" },
		{ id = "theo", label = PEOPLE.theo, avatar = PEOPLE.theo, detail = "2" },
		{ id = "mia", label = PEOPLE.mia, avatar = PEOPLE.mia, detail = "3" },
		{ id = "ray", label = PEOPLE.ray, avatar = PEOPLE.ray, detail = "4" },
	}
end

-- A · the list ------------------------------------------------------------

local function views(): any
	local function item(glyph: string, name: string, number: string?, on: boolean?): any
		return ui.row {
			height = 30, shrink = false, align = "center",
			style = { gap = 9, padding = { 0, 9 }, radius = 7, background = if on then "secondary" else nil },
			icon(glyph, 15),
			ui.text { name, weight = if on then "medium" else "normal", truncate = true },
			ui.spacer(),
			number and muted(number),
		}
	end
	local function heading(name: string): any
		return ui.row { shrink = false, style = { padding = { 12, 9, 4, 9 } }, muted(name, { weight = "medium" }) }
	end
	return ui.column {
		width = 206, shrink = false,
		style = { gap = 2, padding = { 10, 8 }, background = "secondary/40", border = "right", border_color = "border" },
		item("inbox", "Inbox", "3"),
		item("user", "My issues", "7"),
		heading "App team",
		item("list-filter", "All issues", "10", true),
		item("archive", "Backlog", "2"),
		item("iteration-cw", "Cycle 31", "62%"),
		item("triangle-alert", "Triage", "4"),
		heading "Projects",
		item("box", "Sign-in rewrite", "5"),
		item("box", "Offline mode", "9"),
		item("box", "Reports", "6"),
		ui.spacer(),
		item("refresh-cw", "Linear", "just now"),
	}
end

local function issue_row(issue: any, props: any): any
	local labels: { any } = { gap = "small", shrink = false, align = "center" }
	for _, name in issue.labels do
		table.insert(labels, label(name))
	end
	local assignee = face(issue.who)
	return ui.row {
		height = 38, shrink = false, align = "center",
		style = { gap = 10, padding = { 0, 14 }, border = "bottom", border_color = "border/60", background = if props.checked then `{LINEAR}/10` else nil },
		ui.icon { name = if props.checked then "square-check" else "square", size = 15, tone = if props.checked then "accent" else "muted" },
		priority_icon { priority = issue.priority },
		ui.row { width = 62, shrink = false, muted(issue.key) },
		status_icon { status = issue.status :: any },
		ui.text { issue.title, truncate = true, weight = "medium" },
		issue.sub and count("list-tree", `{issue.sub[1]}/{issue.sub[2]}`),
		ui.spacer(),
		issue.pr and count("git-pull-request", issue.pr),
		ui.row(labels),
		ui.row { width = 112, shrink = false, align = "center", style = { gap = 5 }, icon("box", 12), muted(issue.project) },
		ui.row { width = 58, shrink = false, due(issue) },
		ui.row { width = 18, shrink = false, justify = "end", muted(tostring(issue.estimate or "–")) },
		if props.picking then picker {
			id = "mockup-assignee", options = people(), selected = issue.who, open = true, align = "end", width = 250,
			query = "", search = "search", highlighted = "theo", toggle = "none", dismiss = "none", trigger = assignee,
		} else assignee,
	}
end

local function list(): any
	local rows: { any } = { grow = true, gap = "none", scroll = true }
	for _, status in STATUS do
		local group: { any } = {}
		for _, issue in ISSUES do
			if issue.status == status.id then
				table.insert(group, issue_row(issue, { checked = issue.key == "APP-226" or issue.key == "APP-227", picking = issue.key == "APP-214" }))
			end
		end
		table.insert(rows, group_header { title = status.name, count = #group, band = true, toggle = { fold = status.id }, add = "none" })
		for _, row in group do
			table.insert(rows, row)
		end
	end
	local function bulk(glyph: string, name: string): any
		return ui.button { name, icon = glyph :: any, small = true, variant = "ghost" }
	end
	return window("App team · All issues", { synced(), new_issue() }, ui.row {
		grow = true, gap = "none",
		views(),
		ui.column {
			grow = true, gap = "none",
			ui.row {
				shrink = false, align = "center", gap = "small", style = { padding = { 8, 14 }, border = "bottom", border_color = "border" },
				filter("Assignee", "Anyone", "user"),
				filter("Priority", "Any", "signal-high"),
				filter("Label", "Any", "tag"),
				filter("Project", "Any", "box"),
				ui.spacer(),
				filter("Group", "Status", "layers"),
				segmented { small = true, selected = "list", options = { { id = "list", icon = "list" }, { id = "board", icon = "square-kanban" } } },
			},
			ui.column(rows),
			ui.row {
				float = { at = "bottom", inset = 16 },
				justify = "center",
				ui.row {
				align = "center", hug = true, gap = "small",
				style = { padding = { 6, 10 }, radius = 12, background = "card", border = "all", border_color = "border", shadow = "0 8px 30px #00000033" },
				ui.text { "2 selected", size = "small", weight = "medium" },
				bulk("circle-dot", "Status"), bulk("user", "Assign"), bulk("signal-high", "Priority"), bulk("tag", "Label"), bulk("iteration-cw", "Cycle"),
				icon_button { icon = "x", size = "small", tooltip = "Clear" },
				},
			},
		},
	})
end

-- B · the board -----------------------------------------------------------

local function card(issue: any, lifted: boolean?): any
	local labels: { any } = { style = { gap = 5 }, wrap = true }
	for _, name in issue.labels do
		table.insert(labels, label(name))
	end
	return ui.column {
		shrink = false,
		style = {
			gap = 9, padding = 12, radius = 10, background = "card", border = "all",
			border_color = if lifted then LINEAR else "border",
			shadow = if lifted then "0 10px 28px #00000040" else "0 1px 2px #0000000d",
		},
		ui.row { align = "center", gap = "small", muted(issue.key), ui.spacer(), face(issue.who) },
		ui.text { issue.title, weight = "medium", lines = 2 },
		ui.row(labels),
		ui.row {
			align = "center", style = { gap = 8 },
			priority_icon { priority = issue.priority },
			issue.estimate and count("triangle", issue.estimate),
			issue.sub and count("list-tree", `{issue.sub[1]}/{issue.sub[2]}`),
			issue.comments > 0 and count("message-square", issue.comments),
			issue.pr and count("git-pull-request", issue.pr),
			ui.spacer(),
			due(issue),
		},
	}
end

-- A new issue, written where it will land.
local function draft(): any
	local function field(glyph: any, name: string): any
		return ui.row { align = "center", hug = true, shrink = false, style = { gap = 5, padding = { 2, 7 }, radius = 6, border = "all", border_color = "border" }, glyph, ui.text { name, size = "small" } }
	end
	return ui.column {
		shrink = false,
		style = { gap = 9, padding = 12, radius = 10, background = "card", border = "all", border_color = LINEAR },
		ui.text { "Remember the last filter", weight = "medium" },
		muted "Add a description…",
		ui.row {
			wrap = true, style = { gap = 5 },
			field(priority_icon { priority = "medium", size = 12 }, "Medium"),
			field(face "mia", "Mia"),
			field(icon("tag", 12), "Label"),
			field(icon("calendar", 12), "Due"),
		},
		ui.row { align = "center", gap = "small", muted "⌘↩", ui.spacer(), ui.button { "Cancel", small = true, variant = "ghost" }, ui.button { "Create", small = true, variant = "primary" } },
	}
end

local function board(): any
	local columns: { any } = { grow = true, style = { gap = 12, padding = 14 } }
	for _, status in STATUS do
		local cards: { any } = {}
		for _, issue in ISSUES do
			if issue.status == status.id then
				table.insert(cards, card(issue, issue.key == "APP-198"))
			end
		end
		local number = #cards
		if status.id == "todo" then
			table.remove(cards)
			number = #cards
			table.insert(cards, 1, draft())
		end
		table.insert(columns, kanban_column {
			title = status.name, color = status.color, count = number, width = 277, over = status.id == "review",
			add = if status.id == "todo" then nil else "none", add_label = "New issue", table.unpack(cards),
		})
	end
	return window("App team · Cycle 31", { synced(), new_issue() },
		ui.row {
			shrink = false, align = "center", gap = "small", style = { padding = { 10, 14 }, border = "bottom", border_color = "border" },
			ui.row { shrink = false, align = "center", style = { gap = 2, padding = { 0, 6, 0, 0 } }, face("nadia", "normal"), face("theo", "normal"), face("mia", "normal"), face("ray", "normal") },
			filter("Priority", "Any", "signal-high"),
			filter("Label", "Any", "tag"),
			filter("Project", "Any", "box"),
			ui.spacer(),
			muted "Cycle 31 · 18 of 29 points · 5 days left",
			ui.row { width = 110, height = 6, shrink = false, style = { background = "secondary", radius = 999 }, ui.row { width = 68, height = 6, style = { background = LINEAR, radius = 999 } } },
			segmented { small = true, selected = "board", options = { { id = "list", icon = "list" }, { id = "board", icon = "square-kanban" } } },
		},
		ui.row(columns)
	)
end

-- C · one issue open ------------------------------------------------------

local function short_row(issue: any, open: boolean): any
	return ui.column {
		shrink = false,
		style = { gap = 5, padding = { 9, 12 }, radius = 8, background = if open then "secondary" else nil },
		ui.row { align = "center", style = { gap = 8 }, status_icon { status = issue.status :: any }, ui.text { issue.title, weight = "medium", truncate = true } },
		ui.row { align = "center", style = { gap = 8, padding = { 0, 0, 0, 22 } }, muted(issue.key), priority_icon { priority = issue.priority, size = 12 }, due(issue), ui.spacer(), face(issue.who) },
	}
end

local function property(name: string, ...: any): any
	return ui.row {
		shrink = false, align = "center", style = { gap = 8, padding = { 5, 0 } },
		ui.row { width = 72, shrink = false, muted(name) },
		...,
	}
end

local function detail(): any
	local left: { any } = { grow = true, style = { gap = 2, padding = 8 }, scroll = true }
	for _, issue in ISSUES do
		table.insert(left, short_row(issue, issue.key == "APP-214"))
	end
	local function sub(done: boolean, name: string, who: string?): any
		return ui.row {
			height = 32, shrink = false, align = "center", style = { gap = 9, padding = { 0, 10 }, border = "bottom", border_color = "border/60" },
			status_icon { status = if done then "done" else "todo" }, ui.text { name, truncate = true, tone = if done then "muted" else nil }, ui.spacer(), face(who),
		}
	end
	local function said(who: string, age: string, text: string): any
		return ui.row {
			shrink = false, align = "start", style = { gap = 10 },
			face(who, "normal"),
			ui.column { grow = true, style = { gap = 2 }, ui.row { gap = "small", align = "center", ui.text { PEOPLE[who], size = "small", weight = "medium" }, muted(age) }, ui.text { text, wrap = true } },
		}
	end
	local function event(glyph: string, text: string): any
		return ui.row { shrink = false, align = "center", style = { gap = 10, padding = { 0, 0, 0, 5 } }, icon(glyph, 13), muted(text) }
	end
	return window("App team · APP-214", { synced(), new_issue() }, ui.row {
		grow = true, gap = "none",
		ui.column {
			width = 300, shrink = false, gap = "none", style = { border = "right", border_color = "border" },
			ui.row { shrink = false, style = { padding = { 10, 10, 2, 10 } }, search_field { id = "mockup-search", placeholder = "Search issues", icon = true, grow = true } },
			ui.column(left),
		},
		ui.column {
			grow = true, style = { gap = 14, padding = { 18, 26 } },
			ui.row {
				shrink = false, align = "center", gap = "small",
				muted "Sign-in rewrite", icon("chevron-right", 12), muted "APP-214", ui.spacer(),
				icon_button { icon = "link", size = "small", tooltip = "Copy link" }, icon_button { icon = "git-branch", size = "small", tooltip = "Copy branch name" }, icon_button { icon = "arrow-up-right", size = "small", tooltip = "Open in Linear" },
			},
			ui.text { "Sign-in loops after the session expires", size = "headline", weight = "semibold", wrap = true },
			ui.text { "After an hour away, Continue sends people back to the sign-in page until they clear their cookies. The refresh answer arrives after the page has already redirected.", wrap = true },
			ui.column {
				shrink = false, gap = "none", style = { border = "all", border_color = "border", radius = 10, clip = true },
				ui.row { height = 32, shrink = false, align = "center", style = { gap = 8, padding = { 0, 10 }, background = "secondary/50", border = "bottom", border_color = "border" }, ui.text { "Sub-issues", size = "small", weight = "medium" }, muted "2 of 5", ui.spacer(), icon("plus", 14) },
				sub(true, "Reproduce with a short session", "nadia"),
				sub(true, "Log the refresh answer", "nadia"),
				sub(false, "Wait for the refresh before redirecting", "nadia"),
				sub(false, "Test on slow connections"),
				sub(false, "Tell support it is fixed"),
			},
			ui.text { "Activity", weight = "semibold" },
			event("signal-high", "Theo changed the priority from High to Urgent · 3h"),
			said("theo", "2h", "Three more reports this morning, all after lunch. Can this go out before the release?"),
			event("git-pull-request", "Nadia linked #482, Wait for the refresh · 40m"),
			said("nadia", "35m", "Yes. The fix is up in #482, I am adding the slow connection test."),
			ui.spacer(),
			ui.row {
				shrink = false, align = "center", style = { gap = 8, padding = { 8, 8, 8, 12 }, radius = 12, border = "all", border_color = "border", background = "card" },
				ui.text { "Leave a comment…", tone = "muted" }, ui.spacer(), icon("paperclip", 15), icon_button { icon = "arrow-up", size = "small", variant = "solid", tooltip = "Send" },
			},
		},
		ui.column {
			width = 262, shrink = false, style = { gap = 2, padding = { 16, 16 }, border = "left", border_color = "border" },
			property("Status", status_icon { status = "progress", label = "In Progress" }),
			property("Priority", priority_icon { priority = "urgent", label = true }),
			property("Assignee", picker {
				id = "mockup-owner", options = people(), selected = "nadia", open = true, align = "end", width = 250,
				query = "", search = "search", highlighted = "theo", toggle = "none", dismiss = "none",
			}),
			ui.row { height = 226, shrink = false },
			property("Labels", label "Bug", icon("plus", 13)),
			property("Project", icon("box", 13), ui.text { "Sign-in rewrite", size = "small" }),
			property("Cycle", icon("iteration-cw", 13), ui.text { "Cycle 31", size = "small" }),
			property("Estimate", icon("triangle", 13), ui.text { "3 points", size = "small" }),
			property("Due", ui.icon { name = "calendar", size = 13, tone = "danger" }, ui.text { "Today", size = "small", tone = "danger" }),
			property("Pull request", pill { label = "#482 · Open", icon = "git-pull-request", tone = "success" }),
			property("Blocks", ui.text { "APP-226", size = "small" }),
		},
	})
end

-- D · beside the chat -----------------------------------------------------

local function beside(): any
	local function mine(text: string): any
		return ui.row { shrink = false, justify = "end", ui.row { max_width = 330, style = { padding = { 9, 13 }, radius = 14, background = "secondary" }, ui.text { text, wrap = true } } }
	end
	local function change(key: string, title: string, ...: any): any
		return ui.column {
			shrink = false, style = { gap = 6, padding = { 9, 12 }, border = "top", border_color = "border/70" },
			ui.row { align = "center", style = { gap = 8 }, muted(key), ui.text { title, weight = "medium", truncate = true } },
			ui.row { align = "center", style = { gap = 7 }, ... },
		}
	end
	local chat = ui.column {
		width = 470, shrink = false, style = { gap = 14, padding = { 18, 20, 16, 20 }, border = "right", border_color = "border" },
		mine "Sort out what nobody owns in this cycle",
		ui.row { shrink = false, align = "center", style = { gap = 7 }, ui.icon { name = "square-kanban", size = 14, style = { color = LINEAR } }, muted "Read 10 issues and who has room in Linear" },
		ui.text { "Two issues have no one. I would give both to people already in that part of the app, and raise APP-230 so it isn't lost. Nothing changes until you say so.", wrap = true },
		ui.column {
			shrink = false, gap = "none", style = { border = "all", border_color = "border", radius = 12, background = "card", clip = true },
			ui.row { shrink = false, align = "center", style = { gap = 8, padding = { 10, 12 } }, ui.icon { name = "square-kanban", size = 15, style = { color = LINEAR } }, ui.text { "Change 2 issues in Linear", weight = "semibold" } },
			change("APP-226", "Rate-limit password resets", face(nil), icon("arrow-right", 12), face "nadia", ui.text { "Nadia", size = "small" }),
			change("APP-230", "Show who else is viewing a page", face(nil), icon("arrow-right", 12), face "theo", ui.text { "Theo", size = "small" }, ui.row { width = 8 }, priority_icon { priority = "none" }, icon("arrow-right", 12), priority_icon { priority = "medium", label = true }),
			ui.row { shrink = false, align = "center", gap = "small", style = { padding = { 10, 12 }, border = "top", border_color = "border" }, ui.button { "Edit", small = true, variant = "ghost" }, ui.spacer(), ui.button { "Not now", small = true, variant = "outline" }, ui.button { "Apply both", small = true, variant = "primary" } },
		},
		ui.spacer(),
		ui.column {
			shrink = false, style = { gap = 10, padding = 12, radius = 14, border = "all", border_color = "border", background = "card" },
			ui.row { align = "center", gap = "small", pill { label = "APP-214", icon = "square-kanban", color = LINEAR }, ui.text { "Ask about this issue…", tone = "muted" } },
			ui.row { align = "center", gap = "small", icon("plus", 16), icon("plug", 15), ui.spacer(), icon_button { icon = "arrow-up", size = "small", variant = "solid", tooltip = "Send" } },
		},
	}
	local rows: { any } = { grow = true, gap = "none", scroll = true }
	for _, issue in ISSUES do
		local proposed = issue.key == "APP-226" or issue.key == "APP-230"
		table.insert(rows, ui.row {
			height = 47, shrink = false, align = "center",
			style = { gap = 10, padding = { 0, 16 }, border = "bottom", border_color = "border/60", background = if proposed then `{LINEAR}/9` elseif issue.key == "APP-214" then "secondary/70" else nil },
			priority_icon { priority = issue.priority },
			status_icon { status = issue.status :: any },
			muted(issue.key, { wrap = false }),
			ui.text { issue.title, weight = "medium", truncate = true },
			ui.spacer(),
			proposed and pill { label = "Proposed", color = LINEAR },
			due(issue),
			face(issue.who),
		})
	end
	return window("Plan the cycle", { synced(), new_issue() }, ui.row {
		grow = true, gap = "none",
		chat,
		ui.column {
			grow = true, gap = "none",
			ui.row {
				shrink = false, align = "center", gap = "small", style = { padding = { 10, 16 }, border = "bottom", border_color = "border" },
				segmented { small = true, selected = "cycle", options = { { id = "mine", label = "Mine", count = 7 }, { id = "cycle", label = "Cycle 31", count = 10 }, { id = "triage", label = "Triage", count = 4 } } },
				ui.spacer(),
				filter("Assignee", "Anyone", "user"),
				icon_button { icon = "list-filter", size = "small", variant = "outline", tooltip = "More filters" },
			},
			ui.column(rows),
		},
	})
end

return {
	ask = "a window for my Linear issues",
	width = W,
	height = H,
	variants = {
		{ name = "List", note = "Everything on one line per issue, grouped by status; change one in place or several at once. Densest, least room for reading.", body = list },
		{ name = "Board", note = "A column per status: drag to move, write a new issue where it lands. Fewer issues fit.", body = board },
		{ name = "Open issue", note = "The list stays beside the whole issue: properties, sub-issues, comments. Best for reading, needs a wide window.", body = detail },
		{ name = "Beside the chat", note = "A short list next to the chat: the agent proposes, you approve. Fewer controls of its own.", body = beside },
	},
}
