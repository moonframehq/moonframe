-- Mockups for: a project's Beads issues in Simple, in the look of the Linear
-- app (examples/plugins/linear), with what is ready and what holds up what.
-- All data is made up. Draw with Simple's look (its style.luau and components
-- in a folder DIR): moonframe --user DIR mockup render design/simple-beads/mockups.luau
local avatar = use "avatar"
local filter_dropdown = use "filter-dropdown"
local group_header = use "group-header"
local icon_button = use "icon-button"
local kanban_column = use "kanban-column"
local priority_icon = use "priority-icon"
local search_field = use "search-field"
local segmented = use "segmented"
local status_icon = use "status-icon"

-- The board is taller, so that no column has to scroll.
local W, H, TALL = 1240, 780, 950

local PEOPLE = {
	you = { name = "Nadia Okafor" },
	claude = { name = "claude-1", initial = "C", color = "#d97757" },
	codex = { name = "codex-1", initial = "X", color = "#0f766e" },
}
local TYPES = { bug = "#ef4444", feature = "#a855f7", task = "#3b82f6", chore = "#94a3b8", decision = "#f59e0b" }
local GROUPS = {
	{ id = "progress", name = "In progress", color = "#f59e0b" },
	{ id = "ready", name = "Ready", color = "#22c55e" },
	{ id = "blocked", name = "Blocked", color = "#ef4444" },
	{ id = "deferred", name = "Deferred", color = "#64748b" },
	{ id = "closed", name = "Closed", color = "#5e6ad2" },
}
local LEVELS = { [0] = "urgent", "high", "medium", "low", "none" }

-- `waits` are the open issues that block it; `holds` counts all that wait for
-- it, however far down.
local ISSUES = {
	{ key = "hb-k2d", title = "Choose how two edits merge", at = "progress", p = 0, type = "decision", who = "you", epic = "Offline mode", age = "2h", holds = 3 },
	{ key = "hb-7vt", title = "Keep sessions alive across restarts", at = "progress", p = 0, type = "bug", who = "claude", epic = "Sign-in", age = "14m", holds = 1 },
	{ key = "hb-2ne", title = "Reindex search in the background", at = "progress", p = 1, type = "task", who = "codex", epic = "Search", age = "38m" },
	{ key = "hb-w8r", title = "Queue edits made offline", at = "ready", p = 1, type = "feature", epic = "Offline mode", holds = 3 },
	{ key = "hb-4jd", title = "Rate-limit password resets", at = "ready", p = 1, type = "task", epic = "Sign-in" },
	{ key = "hb-f60", title = "Search ignores accents in names", at = "ready", p = 2, type = "bug", epic = "Search" },
	{ key = "hb-u3b", title = "Shorter first-run guide", at = "ready", p = 3, type = "chore" },
	{ key = "hb-9qx", title = "Send queued edits on reconnect", at = "blocked", p = 0, type = "feature", epic = "Offline mode", waits = { "hb-k2d", "hb-w8r" }, holds = 2 },
	{ key = "hb-m41", title = "Show conflicts side by side", at = "blocked", p = 1, type = "feature", epic = "Offline mode", waits = { "hb-9qx" }, holds = 1 },
	{ key = "hb-c05", title = "Sign out everywhere", at = "blocked", p = 2, type = "feature", epic = "Sign-in", waits = { "hb-7vt" } },
	{ key = "hb-z7p", title = "Write the offline guide", at = "blocked", p = 3, type = "chore", epic = "Offline mode", waits = { "hb-m41" } },
	{ key = "hb-e19", title = "Import from CSV", at = "deferred", p = 3, type = "feature", till = "Jan 12" },
	{ key = "hb-1ac", title = "Give each edit a revision", at = "closed", p = 1, type = "task", who = "claude", epic = "Offline mode" },
}
local BY: { [string]: any } = {}
for _, issue in ISSUES do
	BY[issue.key] = issue
end

local function muted(text: string, extra: any?): any
	local props: any = { text, size = "small", tone = "muted", truncate = true }
	for key, value in extra or {} do
		props[key] = value
	end
	return ui.text(props)
end

local function icon(name: string, size: number?, tone: string?): any
	return ui.icon { name = name :: any, size = size or 14, tone = (tone or "muted") :: any }
end

local function face(who: string?): any
	local one = who and PEOPLE[who]
	if not one then
		return ui.icon { name = "circle-user-round", size = 18, tone = "muted", tooltip = "Claimed by no one" }
	end
	return avatar { name = one.name, initial = one.initial, color = one.color, shape = "circle", size = "small" }
end

-- Blocked is not a status you set: it follows from the issues it waits for.
local function glyph(issue: any): any
	if issue.at == "blocked" then
		return icon("lock", 14, "danger")
	elseif issue.at == "deferred" then
		return icon("clock", 14)
	elseif issue.at == "ready" then
		return status_icon { status = "todo", color = "#22c55e" }
	end
	return status_icon { status = if issue.at == "closed" then "done" else "progress" }
end

local function level(issue: any): any
	return ui.row { width = 38, shrink = false, align = "center", style = { gap = 5 }, priority_icon { priority = LEVELS[issue.p] }, muted(`P{issue.p}`) }
end

local function kind(name: string): any
	return ui.row {
		align = "center", shrink = false, hug = true,
		style = { gap = 5, padding = { 1, 8 }, radius = 999, border = "all", border_color = "border" },
		ui.row { width = 8, height = 8, shrink = false, style = { background = TYPES[name], radius = 999 } },
		ui.text { name, size = "small" },
	}
end

local function holds(issue: any): any
	return issue.holds and ui.row {
		align = "center", shrink = false, style = { gap = 4 }, tooltip = "Issues that wait for this one",
		icon("lock-open", 12, "accent"), ui.text { `Unblocks {issue.holds}`, size = "small", tone = "accent" },
	}
end

-- An issue named in another: its glyph and its key.
local function link(key: string): any
	return ui.row {
		align = "center", shrink = false, hug = true,
		style = { gap = 5, padding = { 1, 7, 1, 5 }, radius = 6, background = "secondary" },
		glyph(BY[key]), ui.text { key, size = "small" },
	}
end

local function waits(issue: any): any
	local parts: { any } = { align = "center", shrink = false, style = { gap = 5 }, muted("waits for", { wrap = false }) }
	for _, key in issue.waits do
		table.insert(parts, link(key))
	end
	return ui.row(parts)
end

local function filter(glyph_name: string, value: string): any
	return filter_dropdown { icon = glyph_name :: any, placeholder = value, options = { { id = "x", label = value } }, toggle = "none" }
end

local function page(...: any): any
	return ui.column {
		width = W, grow = true, shrink = false, gap = "none", style = { background = "background", clip = true },
		ui.row {
			height = 46, shrink = false, align = "center", gap = "small", style = { padding = { 0, 14 }, border = "bottom", border_color = "border" },
			icon("folder", 15), ui.text { "harbor", weight = "medium" }, icon("chevron-down", 13), ui.spacer(),
			muted "Demo data",
			icon_button { icon = "refresh-cw", size = "small", tooltip = "Refresh" },
			icon_button { icon = "message-square", size = "small", tooltip = "Chat" },
			ui.button { "New issue", icon = "plus", small = true, variant = "primary" },
		},
		...,
	}
end

local function bar(view: string, ...: any): any
	return ui.row {
		shrink = false, align = "center", gap = "small", style = { padding = { 8, 14 }, border = "bottom", border_color = "border" },
		...,
	}
end

local function switch(view: string): any
	return segmented { small = true, selected = view, options = { { id = "list", icon = "list", label = "List" }, { id = "board", icon = "square-kanban", label = "Board" } } }
end

local function find(): any
	return ui.row { width = 150, shrink = false, search_field { id = "mockup-find", placeholder = "Find", icon = true, grow = true } }
end

local function views(on: string): any
	local function item(id: string, glyph_name: string, name: string, number: string): any
		return ui.row {
			height = 30, shrink = false, align = "center",
			style = { gap = 9, padding = { 0, 9 }, radius = 7, background = if id == on then "secondary" else nil },
			icon(glyph_name, 15), ui.text { name, truncate = true, weight = if id == on then "medium" else "normal" }, ui.spacer(), muted(number),
		}
	end
	return ui.column {
		width = 196, shrink = false,
		style = { gap = 2, padding = { 10, 8 }, background = "secondary/40", border = "right", border_color = "border" },
		item("all", "list-filter", "All issues", "12"),
		item("ready", "circle-play", "Ready", "4"),
		item("progress", "circle-dot", "In progress", "3"),
		item("blocked", "lock", "Blocked", "4"),
		item("mine", "user", "Mine", "1"),
		item("later", "clock", "Deferred", "1"),
		ui.row { shrink = false, style = { padding = { 12, 9, 4, 9 } }, muted("Epics", { weight = "medium" }) },
		item("offline", "box", "Offline mode", "1/6"),
		item("signin", "box", "Sign-in", "0/3"),
		item("search", "box", "Search", "0/2"),
	}
end

-- One line of the list. `depth` sets it under what it waits for.
local function line(issue: any, props: any): any
	local depth = props.depth or 0
	return ui.row {
		height = 38, shrink = false, align = "center",
		style = { gap = 10, padding = { 0, 14, 0, 14 + depth * 26 }, border = "bottom", border_color = "border/60", background = if props.hovered then "secondary/50" else nil },
		depth > 0 and icon("corner-down-right", 14),
		level(issue),
		ui.row { width = 54, shrink = false, muted(issue.key) },
		glyph(issue),
		ui.text { issue.title, truncate = true, weight = "medium" },
		props.also and ui.row { shrink = false, align = "center", style = { gap = 5 }, muted("also waits for", { wrap = false }), link(props.also) },
		not props.depth and issue.waits and waits(issue),
		not props.depth and holds(issue),
		ui.spacer(),
		props.hovered and ui.button { "Start a chat", icon = "play", small = true, variant = "outline" },
		issue.age and muted(issue.age, { wrap = false }),
		issue.till and muted(`until {issue.till}`, { wrap = false }),
		kind(issue.type),
		ui.row { width = 104, shrink = false, align = "center", style = { gap = 5 }, issue.epic and icon("box", 12), issue.epic and muted(issue.epic) },
		face(issue.who),
	}
end

-- The list's bar, with what it is grouped by: "state" or "blockers".
local function filters(by: string, open: boolean?): any
	local group = filter_dropdown {
		icon = "layers", label = "Group by", selected = by, plain = true, open = open, width = 250, toggle = "none", dismiss = "none",
		options = {
			{ id = "state", label = "State", icon = "circle-dot" },
			{ id = "blockers", label = "Blockers", icon = "lock-open", detail = "first to finish on top" },
		},
	}
	return bar("list", filter("user", "Anyone"), filter("signal-high", "Any priority"), filter("tag", "Any type"), ui.spacer(), group, find(), switch "list")
end

-- A · the Linear list, grouped by what can move ---------------------------

local function list(open: boolean?): any
	local rows: { any } = { grow = true, gap = "none", scroll = true }
	for _, group in GROUPS do
		if group.id ~= "closed" then
			local lines: { any } = {}
			for _, issue in ISSUES do
				if issue.at == group.id then
					table.insert(lines, line(issue, { hovered = issue.key == "hb-w8r" }))
				end
			end
			table.insert(rows, group_header { title = group.name, count = #lines, band = true, toggle = { fold = group.id } })
			table.move(lines, 1, #lines, #rows + 1, rows)
		end
	end
	return page(ui.row { grow = true, gap = "none", views "all", ui.column { grow = true, gap = "none", filters("state", open), ui.column(rows) } })
end

-- B · what to finish first, with what it frees under it -------------------

local function chains(): any
	local function head(key: string): any
		local issue = BY[key]
		return ui.row {
			height = 42, shrink = false, align = "center",
			style = { gap = 10, padding = { 0, 14 }, border = "bottom", border_color = "border/60", background = "secondary/50" },
			level(issue), ui.row { width = 54, shrink = false, muted(issue.key) }, glyph(issue),
			ui.text { issue.title, truncate = true, weight = "semibold" },
			holds(issue), ui.spacer(),
			issue.at == "ready" and ui.button { "Start a chat", icon = "play", small = true, variant = "outline" },
			issue.age and muted(issue.age, { wrap = false }), kind(issue.type), face(issue.who),
		}
	end
	local function band(title: string, number: number): any
		return group_header { title = title, count = number, band = true, toggle = { fold = title } }
	end
	return page(ui.row {
		grow = true, gap = "none",
		views "all",
		ui.column {
			grow = true, gap = "none",
			filters "blockers",
			ui.column {
				grow = true, gap = "none", scroll = true,
				band("Holding others up", 3),
				head "hb-k2d",
				line(BY["hb-9qx"], { depth = 1, also = "hb-w8r" }),
				line(BY["hb-m41"], { depth = 2 }),
				line(BY["hb-z7p"], { depth = 3 }),
				head "hb-w8r",
				ui.row {
					height = 34, shrink = false, align = "center", style = { gap = 8, padding = { 0, 14, 0, 40 }, border = "bottom", border_color = "border/60" },
					icon("corner-down-right", 14), link "hb-9qx", muted "and the 2 after it, listed above",
				},
				head "hb-7vt",
				line(BY["hb-c05"], { depth = 1 }),
				band("On their own", 4),
				line(BY["hb-2ne"], {}),
				line(BY["hb-4jd"], {}),
				line(BY["hb-f60"], {}),
				line(BY["hb-u3b"], {}),
				band("Deferred", 1),
				line(BY["hb-e19"], {}),
			},
		},
	})
end

-- C and D · the board -----------------------------------------------------

local function card(issue: any, props: any): any
	local blockers: any = nil
	if issue.waits then
		local parts: { any } = { shrink = false, style = { gap = 4, padding = { 7, 8 }, radius = 7, background = "secondary/60" }, muted "Waits for" }
		for _, key in issue.waits do
			table.insert(parts, ui.row { align = "center", style = { gap = 6 }, glyph(BY[key]), ui.text { BY[key].title, size = "small", truncate = true } })
		end
		blockers = ui.column(parts)
	end
	return ui.column {
		shrink = false,
		style = {
			gap = 8, padding = 11, radius = 10, background = "card", border = "all", opacity = if props.faded then 0.4 else nil,
			border_color = props.edge or "border",
			shadow = if props.lifted then "0 10px 28px #00000040" else "0 1px 2px #0000000d",
		},
		ui.row { align = "center", gap = "small", muted(issue.key), props.tag and ui.text { props.tag, size = "small", style = { color = props.edge } }, ui.spacer(), issue.age and muted(issue.age), face(issue.who) },
		ui.text { issue.title, weight = "medium", lines = 2 },
		not props.plain and blockers,
		ui.row { align = "center", style = { gap = 8 }, level(issue), kind(issue.type), issue.till and muted(`until {issue.till}`) },
		issue.holds and issue.at ~= "closed" and ui.row { align = "center", holds(issue) },
	}
end

local ORDER = { "ready", "progress", "blocked", "deferred", "closed" }

local function column(id: string, width: number, cards: { any }, over: boolean?): any
	for _, group in GROUPS do
		if group.id == id then
			return kanban_column {
				title = group.name, color = group.color, count = #cards, width = width, over = over,
				add = if id == "ready" then "none" else nil, add_label = "New issue", table.unpack(cards),
			}
		end
	end
	return nil
end

local function board(): any
	local columns: { any } = { grow = true, style = { gap = 10, padding = 14 } }
	for _, id in ORDER do
		local cards: { any } = {}
		for _, issue in ISSUES do
			if issue.at == id then
				table.insert(cards, card(issue, { lifted = issue.key == "hb-w8r", edge = if issue.key == "hb-w8r" then "accent" else nil }))
			end
		end
		table.insert(columns, column(id, 234, cards, id == "progress"))
	end
	return page(
		bar("board", filter("list-filter", "All issues"), filter("user", "Anyone"), filter("signal-high", "Any priority"), filter("box", "Any epic"), ui.spacer(), find(), switch "board"),
		ui.row(columns)
	)
end

local function traced(): any
	local before, after = "#f59e0b", "#3b82f6"
	local marks: { [string]: any } = {
		["hb-k2d"] = { edge = before, tag = "First" }, ["hb-w8r"] = { edge = before, tag = "First" },
		["hb-9qx"] = { edge = "accent" },
		["hb-m41"] = { edge = after, tag = "Then" }, ["hb-z7p"] = { edge = after, tag = "Then" },
	}
	local columns: { any } = { grow = true, style = { gap = 10, padding = 14 } }
	for _, id in { "ready", "progress", "blocked" } do
		local cards: { any } = {}
		for _, issue in ISSUES do
			if issue.at == id then
				local mark = marks[issue.key] or { faded = true }
				mark.plain = true
				table.insert(cards, card(issue, mark))
			end
		end
		table.insert(columns, column(id, 262, cards))
	end
	local function step(key: string, note: string): any
		local issue = BY[key]
		return ui.row {
			height = 46, shrink = false, align = "center", style = { gap = 9, padding = { 0, 10 }, border = "bottom", border_color = "border/60" },
			glyph(issue),
			ui.column { grow = true, style = { gap = 1 }, ui.text { issue.title, size = "small", weight = "medium", truncate = true }, muted(`{key} · {note}`) },
			face(issue.who),
		}
	end
	local function part(name: string, ...: any): any
		return ui.column {
			shrink = false, gap = "none", style = { border = "all", border_color = "border", radius = 10, clip = true },
			ui.row { height = 30, shrink = false, align = "center", style = { gap = 8, padding = { 0, 10 }, background = "secondary/50", border = "bottom", border_color = "border" }, ui.text { name, size = "small", weight = "medium" }, ui.spacer(), icon("plus", 14) },
			...,
		}
	end
	local function property(name: string, value: any): any
		return ui.row { shrink = false, align = "center", style = { gap = 8, padding = { 3, 0 } }, ui.row { width = 70, shrink = false, muted(name) }, value }
	end
	return page(
		bar("board", filter("list-filter", "All issues"), filter("user", "Anyone"), filter("signal-high", "Any priority"), filter("box", "Any epic"), ui.spacer(), find(), switch "board"),
		ui.row {
			grow = true, gap = "none",
			ui.row(columns),
			ui.column {
				width = 400, shrink = false, scroll = true, style = { gap = 14, padding = { 16, 18 }, border = "left", border_color = "border" },
				ui.row { shrink = false, align = "center", gap = "small", muted "Offline mode", icon("chevron-right", 12), muted "hb-9qx", ui.spacer(), icon_button { icon = "copy", size = "small", tooltip = "Copy id" }, icon_button { icon = "x", size = "small", tooltip = "Close" } },
				ui.text { "Send queued edits on reconnect", size = "title", weight = "semibold", wrap = true },
				ui.text { "When the connection comes back, send what was queued in order, and stop at the first one refused.", wrap = true },
				part("Waits for", step("hb-k2d", "you, for 2h"), step("hb-w8r", "ready, no one on it")),
				part("Holds up", step("hb-m41", "next"), step("hb-z7p", "after hb-m41")),
				ui.column {
					shrink = false, gap = "none",
					property("State", ui.row { align = "center", style = { gap = 6 }, icon("lock", 14, "danger"), ui.text { "Blocked by 2", size = "small" } }),
					property("Priority", level(BY["hb-9qx"])),
					property("Type", kind "feature"),
					property("Claimed by", muted "No one"),
				},
				ui.row { shrink = false, gap = "small", ui.button { "Start a chat on hb-w8r", icon = "play", small = true, variant = "primary" } },
			},
		}
	)
end

return {
	ask = "a project's Beads issues, with what is ready and what holds up what",
	width = W,
	height = H,
	variants = {
		{ name = "List", note = "Grouped by State, as it opens. Blocked lines name what they wait for.", body = function() return list() end },
		{ name = "List by blockers", note = "The same list, grouped by Blockers: what to finish first, with what it frees under it. An issue with two blockers shows in full under one of them.", body = chains },
		{ name = "Board", height = TALL, note = "A column per state. Drag Ready to In progress to claim. Blocked cards say why; Beads works that column out, so nothing drops there.", body = board },
		{ name = "Board, one open", note = "A click lights up its chain and dims the rest, with the issue beside. Room for three columns.", body = traced },
		{ name = "Group by, open", note = "The choice between A and B, kept for each project.", body = function() return list(true) end },
	},
}
