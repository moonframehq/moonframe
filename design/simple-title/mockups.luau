-- Mockups for what a click on the chat's title in Simple's bar opens: its
-- name, its folder, and the versions of its window. Draw with Simple's look
-- (copy apps/simple/style.luau and components/ui-sketch.luau into an empty
-- folder DIR):
--   moonframe --user DIR mockup render design/simple-title/mockups.luau
local icon_button = use "icon-button"
local menu = use "menu"
local ui_sketch = use "ui-sketch"

local W, H = 860, 560
local NAME = "What's new in Simple"

type Version = { title: string, ago: string, sketch: any, now: boolean?, saved: boolean? }

local function sketch(marks: string): any
	return { width = 880, height = 560, marks = marks }
end

-- Made-up versions, the newest first.
local VERSIONS: { Version } = {
	{ title = "Group them by what to turn on first", ago = "2 min ago", now = true, sketch = sketch "28,30,300,20,foreground/85;28,80,24,24,accent/50;70,82,320,16,foreground/60;28,130,24,24,accent/50;70,132,260,16,foreground/60;28,180,24,24,accent/50;70,182,380,16,foreground/60;28,260,360,20,foreground/85;28,310,24,24,accent/50;70,312,300,16,foreground/60;28,360,24,24,accent/50;70,362,240,16,foreground/60;28,410,24,24,accent/50;70,412,340,16,foreground/60" },
	{ title = "Make it a checklist I can tick", ago = "14 min ago", saved = true, sketch = sketch "28,30,240,20,foreground/85;28,90,824,56,secondary;50,110,300,16,foreground/60;28,160,824,56,secondary;50,180,240,16,foreground/60;28,230,824,56,secondary;50,250,360,16,foreground/60;28,300,824,56,secondary;50,320,280,16,foreground/60;28,370,824,56,secondary;50,390,320,16,foreground/60" },
	{ title = "Show it as cards", ago = "31 min ago", sketch = sketch "28,30,240,20,foreground/85;28,80,260,200,accent/16;310,80,260,200,accent/16;592,80,260,200,accent/16;28,300,260,200,accent/16;310,300,260,200,accent/16;592,300,260,200,accent/16;50,110,160,16,foreground/60;332,110,140,16,foreground/60;614,110,170,16,foreground/60;50,330,150,16,foreground/60;332,330,170,16,foreground/60;614,330,130,16,foreground/60" },
	{ title = "What should I try first?", ago = "38 min ago", sketch = sketch "28,30,420,26,foreground/85;28,90,780,14,foreground/40;28,120,700,14,foreground/40;28,150,740,14,foreground/40;28,210,824,260,secondary;60,250,420,16,foreground/60;60,300,360,16,foreground/60;60,350,460,16,foreground/60" },
}

local function small(text: string): any
	return ui.text { text, size = "small", tone = "muted", truncate = true }
end

local function hairline(): any
	return ui.row { height = 1, shrink = false, style = { background = "border" } }
end

local function button(icon: string, tooltip: string): any
	return icon_button { icon = icon, size = "small", tooltip = tooltip, msg = "x" }
end

local function lights(): any
	local function dot(color: string): any
		return ui.row { width = 12, height = 12, shrink = false, style = { background = color, radius = 999 } }
	end
	return ui.row { gap = "small", shrink = false, align = "center", style = { padding = { 0, 8, 0, 0 } }, dot "#ff5f57", dot "#febc2e", dot "#28c840" }
end

-- A field as it shows with the name selected, ready to type over.
local function field(width: number?): any
	return ui.row {
		width = width, grow = width == nil, align = "center", shrink = false,
		style = { background = "background", border = "all", border_color = "border", radius = 7, padding = { 5, 8 } },
		ui.row { style = { background = "accent/25", radius = 3, padding = { 0, 2 } }, ui.text { NAME } },
	}
end

local function title_button(): any
	return ui.row {
		align = "center", shrink = false, style = { gap = 5, background = "secondary", radius = 7, padding = { 4, 9 } },
		ui.text { NAME, size = "small" },
		ui.icon { name = "chevron-down", size = "small", tone = "muted" },
	}
end

local function opened(anchor: any, width: number, content: any): any
	-- A popover aligns to its anchor's start or end only: an anchor as wide as
	-- it is, in the middle of the bar, centres it under the title.
	return ui.row {
		float = { top = 6, left = (W - width) / 2 }, width = width,
		ui.popover { open = true, side = "bottom", align = "start", gap = 6, width = width, content = content, ui.row { width = width, justify = "center", anchor } },
	}
end

local function version_row(version: Version): any
	return ui.row {
		class = "menu-item", align = "center", shrink = false, selected = version.now,
		ui_sketch { sketch = version.sketch, width = 62, height = 40, state = if version.now then "on" else nil },
		ui.column { grow = true, gap = "none", ui.text { version.title, truncate = true }, small(version.ago) },
		version.saved and ui.icon { name = "bookmark", size = "small", tone = "accent" },
		version.now and small "Now",
	}
end

-- An earlier version of the window, as cards.
local function cards(): any
	local function card(name: string, about: string): any
		return ui.column { width = 180, height = 130, shrink = false, style = { background = "accent/12", radius = 10, padding = 12, gap = 4 }, ui.text { name, weight = "medium", truncate = true }, small(about) }
	end
	return ui.column {
		grow = true, gap = "normal", style = { padding = 20 },
		ui.text { "What's new", weight = "semibold" },
		ui.row { shrink = false, style = { gap = 12 }, card("Command palette", "Press ⌘K"), card("Schedules", "A week view"), card("Copy a message", "Hover one") },
		ui.row { shrink = false, style = { gap = 12 }, card("Live disk map", "Ask in a chat"), card("50 app ideas", "In Examples"), card("Voice", "Hold the mic") },
		ui.row { shrink = false, style = { gap = 12 }, card("Browser", "In Plugins"), card("Metrics", "24 h to 30 days"), card("Helpers", "Own cursors") },
	}
end

-- The checklist of the screenshot, and the chat beside it.
local function window(previewed: boolean?): any
	local list: { [any]: any } = { grow = true, gap = "normal", style = { padding = 20 }, ui.text { "Start here, two minutes each", weight = "semibold" } }
	for _, name in { "Command palette", "New Schedules page", "Copy a message", "Live disk map", "50 app ideas", "Agents reaching you elsewhere", "Helpers with their own cursors", "Stacked and Beside", "Browser beside the chat" } do
		table.insert(list, ui.row { gap = "small", align = "center", shrink = false, ui.row { width = 15, height = 15, shrink = false, style = { border = "all", border_color = "muted-foreground/50", radius = 4 } }, ui.text { name } })
	end
	return ui.row {
		grow = true, gap = "none", align = "stretch",
		if previewed then cards() else ui.column(list),
		ui.row { width = 1, shrink = false, style = { background = "border" } },
		ui.column {
			width = 250, shrink = false, style = { padding = 14 },
			ui.text { "I grouped the checklist by what you have to turn on first.", size = "small", wrap = true },
			ui.spacer(),
			ui.row { shrink = false, align = "center", style = { border = "all", border_color = "border", radius = 14, padding = { 10, 12 } }, small "Ask anything", ui.spacer(), ui.icon { name = "arrow-up", size = "small", tone = "muted" } },
		},
	}
end

-- The bar no longer has the bookmark and the star: the title holds them.
local function frame(title: any, previewed: boolean?): any
	return ui.column {
		width = W, height = H, gap = "none", style = { background = "background" },
		ui.row {
			class = "simple-bar", state = "joined", height = 40, shrink = false, align = "center", gap = "small",
			ui.row { width = 210, shrink = false, align = "center", gap = "small", lights(), button("house", "Home") },
			ui.spacer(),
			ui.row { width = 210, shrink = false, align = "center", justify = "end", gap = "small", button("share", "Share"), button("layout-grid", "Plugins"), button("history", "Earlier Chats"), button("square-pen", "New chat"), button("panel-right", "Show the panel") },
		},
		window(previewed),
		title,
	}
end

local function labelled(label: string, control: any): any
	return ui.row { align = "center", shrink = false, style = { gap = 10 }, ui.row { width = 52, shrink = false, justify = "end", small(label) }, control }
end

local function form(): any
	return ui.column {
		style = { gap = 10 },
		labelled("Name", field()),
		labelled("Folder", ui.row {
			grow = true, align = "center", style = { background = "secondary", radius = 7, padding = { 5, 8 }, gap = 7 },
			ui.icon { name = "folder", size = "small", tone = "accent" }, ui.text "Simple", ui.spacer(), ui.icon { name = "chevrons-up-down", size = "small", tone = "muted" },
		}),
		labelled("Favorite", ui.row { grow = true, align = "center", style = { gap = 7 }, ui.icon { name = "star-fill", size = "small", tone = "accent" }, small "Shown over each new chat" }),
		hairline(),
		ui.row { align = "center", shrink = false, small "Versions of this window", ui.spacer(), small "Show all 9" },
		ui.column { gap = "none", version_row(VERSIONS[1]), version_row(VERSIONS[2]), version_row(VERSIONS[3]) },
		ui.button { "Save This UI…", variant = "outline", icon = "bookmark", msg = "x" },
	}
end

local function strip(): any
	local shots: { [any]: any } = { shrink = false, style = { gap = 10 } }
	for index, version in VERSIONS do
		table.insert(shots, ui.column {
			width = 128, shrink = false, style = { gap = 4 },
			ui_sketch { sketch = version.sketch, width = 128, height = 82, state = if index == 3 then "on" else nil },
			ui.text { version.title, size = "small", truncate = true },
			small(if version.now then "Now" else version.ago),
		})
	end
	return ui.column {
		style = { gap = 12 },
		ui.row {
			align = "center", shrink = false, style = { gap = 8 },
			field(), button("star", "Favorite"), button("bookmark", "Save this UI"),
			ui.button { "Simple", icon = "folder", small = true, variant = "outline", msg = "x" },
		},
		ui.row(shots),
		ui.row {
			align = "center", shrink = false, style = { gap = 8, background = "secondary", radius = 9, padding = { 7, 10 } },
			ui.icon { name = "eye", size = "small", tone = "accent" },
			ui.text { "Previewing “Show it as cards”", size = "small", truncate = true },
			ui.spacer(),
			ui.button { "New Chat from This", small = true, variant = "ghost", msg = "x" },
			ui.button { "Go Back to This", small = true, variant = "primary", msg = "x" },
		},
	}
end

local function compact(): any
	local flyout: { [any]: any } = { gap = "none" }
	for _, version in VERSIONS do
		table.insert(flyout, version_row(version))
	end
	return ui.popover {
		open = true, side = "right", align = "start", gap = 14, width = 300, content = ui.column(flyout),
		ui.column {
			menu {
				items = {
					{ id = "rename", icon = "pencil", label = "Rename…" },
					{ id = "suggest", icon = "sparkles", label = "Suggest a Name" },
					{ id = "favorite", icon = "star", label = "Add to Favorites" },
					{ id = "move", icon = "folder", label = "Move to", items = { { id = "simple", label = "Simple" } } },
					"separator",
					{ id = "versions", icon = "history", label = "Versions", detail = "9", items = { { id = "all", label = "All" } } },
					{ id = "save", icon = "bookmark", label = "Save This UI…" },
					{ id = "lock", icon = "lock", label = "Lock This Window" },
				},
				highlighted = "versions",
			},
		},
	}
end

return {
	ask = "what a click on the chat's title opens in Simple",
	width = W,
	height = H,
	variants = {
		{ name = "Form", note = "The macOS popover, with versions under it. Everything in sight; the tallest.", body = frame(opened(title_button(), 350, form())) },
		{ name = "Filmstrip", note = "Versions first, as large pictures. One click previews, a second goes back; the widest.", body = frame(opened(title_button(), 580, strip()), true) },
		{ name = "Menu", note = "A plain menu, versions in a submenu. Smallest and room to grow; each thing is a click further.", body = frame(opened(title_button(), 230, compact())) },
	},
}
