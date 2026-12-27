-- The issues, on the right: tabs over columns whose cards move by
-- themselves as agents pick issues up and finish them. A card can be
-- dragged to another column too.

local issue_card = use "issue-card"
local menu = use "menu"
local status_icon = use "status-icon"

type State = {
	tab: string,
	open: string?,
	labels: boolean,
	owners: boolean,
	over: string?,
}

type Column = { id: string, title: string, status: string, color: string }

local COLUMNS: { [string]: Column } = {
	backlog = { id = "backlog", title = "Backlog", status = "backlog", color = "muted-foreground" },
	todo = { id = "todo", title = "Todo", status = "todo", color = "#c3c7c9" },
	progress = { id = "progress", title = "In Progress", status = "progress", color = "warning" },
	done = { id = "done", title = "Done", status = "done", color = "violet" },
}

local TABS = {
	{ id = "all", label = "All issues", columns = { "backlog", "todo", "progress", "done" } },
	{ id = "active", label = "Active", columns = { "todo", "progress", "done" } },
	{ id = "backlog", label = "Backlog", columns = { "backlog" } },
}

local LABELS = {
	{ id = "feature", label = "Feature" },
	{ id = "bug", label = "Bug" },
	{ id = "improvement", label = "Improvement" },
}

-- A bordered button that opens a menu under it.
local function menu_button(state: State, id: string, icon: any, label: string, items: { any })
	return ui.popover {
		open = state.open == id,
		dismiss = "close",
		side = "bottom",
		align = "end",
		width = 200,
		content = menu { items = items },
		ui.row {
			class = "control",
			height = 30,
			align = "center",
			selected = state.open == id,
			msg = { open = id },
			ui.icon { name = icon, size = "small" },
			label,
		},
	}
end

local function filter_items(issues: any): { any }
	local items: { any } = { { heading = "Labels" } }
	for _, label in LABELS do
		table.insert(items, {
			id = label.id,
			label = label.label,
			checked = issues.labels[label.id] == true,
			msg = { label = label.id },
			to = "provider:issues",
		})
	end
	table.insert(items, "separator")
	table.insert(items, { id = "urgent", label = "Urgent only", checked = issues.urgent == true, msg = { urgent = true }, to = "provider:issues" })
	return items
end

local function column_view(state: State, column: Column, data: any, width: number)
	local cards: { Element } = {}
	for _, issue in data.cards do
		table.insert(cards, ui.column {
			key = string.lower(issue.id),
			class = "slot",
			shrink = false,
			carry = issue.id,
			issue_card { issue = issue, column = column.id, labels = state.labels, owners = state.owners, compact = width < 270 },
		})
	end
	local id = `column-{column.id}`
	return ui.column {
		class = "lane",
		width = width,
		shrink = false,
		state = if state.over == column.id then "over" else nil,
		accept = { drop = column.id },
		ui.row {
			class = "lane-head",
			height = 40,
			shrink = false,
			align = "center",
			status_icon { status = column.status, color = column.color, size = 15 },
			ui.text { column.title, weight = "medium" },
			ui.text { ui.number(data.count), tone = "muted" },
			ui.spacer(),
			ui.popover {
				open = state.open == id,
				dismiss = "close",
				side = "bottom",
				align = "end",
				width = 180,
				content = menu { items = {
					{ id = "sort", label = "Urgent first", checked = data.urgent_first == true, msg = { sort = column.id }, to = "provider:issues" },
				} },
				ui.row { class = "lane-action", width = 24, height = 24, align = "center", justify = "center", tooltip = "Column options", msg = { open = id }, ui.icon { name = "ellipsis", size = "small" } },
			},
			ui.row { class = "lane-action", width = 24, height = 24, align = "center", justify = "center", tooltip = "Add an issue", msg = { add = column.id }, to = "provider:issues", ui.icon { name = "plus", size = "small" } },
		},
		ui.column { class = "lane-cards", grow = true, scroll = true, scrollbar = false, table.unpack(cards) },
	}
end

return mod {
	styles = {
		[".board-top"] = { padding = { 0, 16 }, gap = 6 },
		[".board-lanes"] = { padding = { 0, 16, 0, 16 }, gap = 12 },
		[".lane"] = { background = "lane", radius = { 8, 8, 0, 0 }, gap = 0 },
		[".lane:over"] = { background = "violet/12" },
		[".lane-head"] = { padding = { 0, 8, 0, 14 }, gap = 9 },
		[".lane-action"] = { radius = 5, color = "muted-foreground" },
		[".lane-action:hover"] = { background = "foreground/8", color = "foreground" },
		[".lane-cards"] = { padding = { 0, 6, 12, 6 }, gap = 0 },
		-- The space under a card goes with it as it arrives and leaves.
		[".slot"] = { padding = { 0, 0, 7, 0 }, gap = 0, transition = "slide-fade 320ms cubic-bezier(0.32, 0.72, 0, 1)" },
	},

	init = function(previous: State?): State
		return {
			tab = if previous then previous.tab else "active",
			open = nil,
			labels = if previous then previous.labels else true,
			owners = if previous then previous.owners else true,
			over = nil,
		}
	end,

	update = function(state: State, msg)
		if msg == "close" then
			state.open = nil
			return
		end
		if type(msg) ~= "table" then
			return
		end
		if msg.tab then
			state.tab = msg.tab
		elseif msg.open then
			state.open = if state.open == msg.open then nil else msg.open
		elseif msg.pick == "labels" then
			state.labels = not state.labels
		elseif msg.pick == "owners" then
			state.owners = not state.owners
		elseif msg.drop then
			state.over = if msg.phase == "over" then msg.drop else nil
			if msg.phase == "drop" and type(msg.carry) == "string" then
				return { to = "provider:issues", msg = { move = msg.carry, column = msg.drop } }
			end
		end
		return
	end,

	view = function(state: State, app)
		local tabs: { Element } = {}
		local shown = TABS[2]
		for _, tab in TABS do
			if tab.id == state.tab then
				shown = tab
			end
			table.insert(tabs, ui.row {
				class = "control",
				height = 30,
				align = "center",
				selected = tab.id == state.tab,
				msg = { tab = tab.id },
				tab.label,
			})
		end

		local issues = app.issues
		if not issues then
			return ui.column { grow = true }
		end

		-- Three columns fill the half; a fourth is reached by scrolling.
		local whole = app.window.width or 1720
		local half = math.max(660, whole - whole // 2)
		local width = math.max(220, math.floor((half - 33 - 24) / 3))
		local lanes: { Element } = {}
		for _, id in shown.columns do
			table.insert(lanes, column_view(state, COLUMNS[id], issues.columns[id], width))
		end

		return ui.column {
			grow = true,
			gap = "none",
			ui.row {
				class = "board-top",
				height = 88,
				shrink = false,
				align = "center",
				drag = true,
				ui.row { style = { gap = 6 }, table.unpack(tabs) },
				ui.spacer(),
				menu_button(state, "filter", "list-filter", "Filter", filter_items(issues)),
				menu_button(state, "display", "sliders-horizontal", "Display", {
					{ id = "labels", label = "Labels", checked = state.labels },
					{ id = "owners", label = "Owners", checked = state.owners },
				}),
			},
			ui.row { class = "board-lanes", grow = true, scroll = "x", scrollbar = false, table.unpack(lanes) },
		}
	end,
}
