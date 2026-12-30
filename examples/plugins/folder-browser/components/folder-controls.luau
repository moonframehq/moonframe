-- Presentation only. The guarded mod supplies the live tab, and hears all
-- messages itself. A review displays the provider's exact proposed change.
local dropdown = use "dropdown"
local icon_button = use "icon-button"
local nav_buttons = use "nav-buttons"
local search = use "search-field"

local function name(path: string): string
	return string.match(path, "([^/]+)$") or path
end

local function tool(icon: string, title: string, msg: any, disabled: boolean?, active: boolean?): Element
	return icon_button { icon = icon, size = "small", tooltip = title, msg = msg, disabled = disabled, active = active }
end

local function strip(p: any): Element?
	if #p.tabs < 2 then return nil end
	local items: { any } = {}
	for index, tab in p.tabs do
		table.insert(items, ui.row {
			key = `tab{index}`, class = "folders-tab", selected = index == p.active, align = "center",
			shrink = false, gap = "small",
			ui.row {
				msg = { tab = index }, max_width = 175, align = "center", gap = "small", tooltip = tab.at,
				ui.icon { name = "folder", size = "small" },
				ui.text { name(tab.at), size = "small", truncate = true },
			},
			tool("x", "Close Tab", { close = index }),
		})
	end
	return ui.row {
		class = "folders-bar", height = 34, shrink = false, align = "center",
		scroll = "x", scrollbar = false, scroll_to = `tab{p.active}`, table.unpack(items),
	}
end

local function location(p: any): Element
	local t = p.tab
	local crumbs: { any } = {}
	for index, path in p.folders do
		if index > 1 then
			table.insert(crumbs, ui.icon { name = "chevron-right", size = "small", tone = "muted" })
		end
		table.insert(crumbs, ui.row {
			class = "folders-crumb", key = `c{index}`, shrink = false, msg = { go = path }, tooltip = path,
			ui.text { name(path), size = "small", tone = if index < #p.folders then "muted" else nil },
		})
	end
	return ui.row {
		class = "folders-bar", height = 36, shrink = false, align = "center", gap = "small",
		nav_buttons { small = true, can_back = t.position > 1, can_forward = t.position < #t.history },
		tool("arrow-up", "Enclosing Folder", "up", t.at == "/"),
		ui.row {
			grow = true, gap = "none", align = "center", scroll = "x", scrollbar = false,
			scroll_to = `c{#p.folders}`, table.unpack(crumbs),
		},
		tool("refresh-cw", "Refresh", "refresh"),
		tool("external-link", "Show in the System's File Browser", "reveal"),
		tool("plus", "New Tab", "new-tab", p.full),
	}
end

local function tools(p: any): Element
	local t = p.tab
	return ui.row {
		class = "folders-bar", height = 40, shrink = false, align = "center", gap = "small",
		ui.row {
			align = "center", gap = "none",
			tool("list", "List", { mode = "list" }, false, t.mode == "list"),
			tool("layout-grid", "Grid", { mode = "grid" }, false, t.mode == "grid"),
			tool("columns-3", "Columns", { mode = "columns" }, false, t.mode == "columns"),
		},
		dropdown {
			plain = true, open = p.sorting, width = 155, toggle = "sorting", dismiss = "dismiss-sort",
			selected = t.sort, event = "sort", options = {
				{ id = "name", label = "Name" }, { id = "modified", label = "Modified" },
				{ id = "size", label = "Size" }, { id = "kind", label = "Kind" },
			},
		},
		tool(if t.descending then "arrow-down" else "arrow-up", "Reverse Sort Order", "reverse"),
		search {
			id = "folder-query", icon = true, grow = true, placeholder = "Filter by name", value = t.query,
			change = "filter", cancel = "clear", previous = "previous", next = "next",
		},
		t.query ~= "" and tool("x", "Clear Filter", "clear"),
		tool(if t.hidden then "eye" else "eye-off", if t.hidden then "Hide Hidden Files" else "Show Hidden Files", "hidden", false, t.hidden),
		tool("panel-right", "Toggle Preview", "inspect", false, t.inspect),
	}
end

local function prompt(edit: any): Element
	if edit.confirming then
		return ui.row {
			class = "folders-review", shrink = false,
			ui.text { "Applying change…", size = "small", tone = "muted" },
		}
	end
	if edit.waiting then
		return ui.row {
			class = "folders-review", align = "center", shrink = false,
			ui.text { "Checking the folder…", size = "small", tone = "muted" }, ui.spacer(),
			ui.button { "Cancel", small = true, variant = "ghost", msg = "cancel" },
		}
	end
	local review = edit.review
	if review then
		return ui.column {
			class = "folders-review", gap = "small", shrink = false,
			ui.text { review.directory, size = "small", tone = "muted", wrap = true },
			review.from and ui.text { `From “{review.from}”`, wrap = true },
			ui.text { if review.from then `To “{review.name}”` else `New folder “{review.name}”`, weight = "medium", wrap = true },
			ui.row {
				justify = "end", gap = "small",
				ui.button { "Cancel", variant = "ghost", msg = "cancel" },
				ui.button {
					if review.action == "undo" then "Undo Rename" elseif review.from then "Rename Item" else "Create Folder",
					msg = { confirm = review.review },
				},
			},
		}
	end
	return ui.row {
		class = "folders-review", align = "center", shrink = false, gap = "small",
		ui.text { if edit.action == "rename" then "Rename" else "New Folder", size = "small" },
		ui.input {
			id = "folder-name", grow = true, focus = true, value = edit.name, placeholder = "Name",
			change = "name", submit = "prepare", keys = { escape = "cancel" },
		},
		ui.button { "Cancel", small = true, variant = "ghost", msg = "cancel" },
		ui.button { "Review", small = true, variant = "outline", msg = "prepare", disabled = edit.name == "" },
	}
end

return component {
	title = "Folder Controls",
	category = "Simple",
	icon = "folder",
	description = "The tab strip, path, view controls and change review for folder-window.",
	when = "Internal to the guarded folder browser. Mount folder-window to browse files.",
	props = { tab = "active tab from the browser" },
	example = {},
	styles = {
		[".folders-bar"] = { padding = { 0, 8 }, border = "bottom", border_color = "border" },
		[".folders-review"] = { padding = 10, border = "bottom", border_color = "border", background = "muted" },
		[".folders-tab"] = { padding = { 0, 3, 0, 9 }, radius = 6 },
		[".folders-tab:selected"] = { background = "accent/15", color = "accent" },
		[".folders-tab:hover"] = { background = "list-hover" },
		[".folders-crumb"] = { padding = { 2, 6 }, radius = 6 },
		[".folders-crumb:hover"] = { background = "list-hover" },
	},
	build = function(p: any)
		if not p.tab then return ui.column {} end
		return ui.column {
			shrink = false, gap = "none",
			not p.edit and strip(p), not p.edit and location(p), not p.edit and tools(p),
			p.edit and prompt(p.edit),
			p.error and ui.row {
				class = "folders-review", align = "center", shrink = false, tooltip = p.error,
				ui.text { p.error, tone = "danger", size = "small", truncate = true },
				ui.spacer(), tool("x", "Dismiss", "dismiss"),
			},
		}
	end,
}
