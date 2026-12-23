-- Mockups for keeping a UI in Simple and going back to it. README.md says how
-- to draw them. Each direction is a board of the same four moments, so they
-- can be mixed: "C, with B3".
local chat_box = use "chat-box"
local chat_markdown = use "chat-markdown"
local chat_prompt = use "chat-prompt"
local icon_button = use "icon-button"
local menu = use "menu"
local segmented = use "segmented"
local switch = use "switch"

-- Drawn from pictures.luau: a list, b plan, c calendar, d budget, e packing, f today, g today changed.
local PICTURES = "/private/tmp/simple-frozen/pictures"
local ICE = "#2f93d1"
local W, H, TALK = 900, 560, 340

-- Numbers the inputs of a board, which each need an id of their own.
local seat = 0
local function next_id(): string
	seat += 1
	return `mockup-{seat}`
end

local function small(text: string, tone: string?): any
	return ui.text { text, size = "small", tone = tone or "muted" }
end
local function button(text: string, variant: string?, icon: string?): any
	return ui.button { text, small = true, variant = variant or "outline", icon = icon, msg = "x" }
end
local function flake(size: string?): any
	return ui.icon { name = "snowflake", size = size or "small", style = { color = ICE } }
end

-- A headless render draws no picture from a file: it shows this colour there,
-- which fill.py then replaces with the picture.
local KEYS = { a = "#ff0014", b = "#ff0028", c = "#ff003c", d = "#ff0050", e = "#ff0064", f = "#ff0078", g = "#ff008c" }

-- The picture `letter`, `width` wide and cut at `height`.
local function picture(app: any, letter: string, width: number, height: number?): any
	local full = width * 520 / 560
	local big = width > 500
	-- Inside the window's border, and its round corners.
	return ui.column { width = width, height = (height or full) - (if big then 2 else 0), shrink = false, gap = "none", style = { clip = true, background = KEYS[letter], radius = if not big then 6 elseif width == 558 then { 0, 0, 12, 12 } else { 0, 0, 0, 12 } },
		ui.image { `{PICTURES}/{letter}{if app.dark then "-dark" else ""}.png`, width = width, height = full, fit = "contain" } }
end
local function thumb(app: any, letter: string, width: number, height: number, look: string?): any
	return ui.column { width = width, height = height, shrink = false, gap = "none",
		style = { clip = true, radius = 7, border = "all", border_color = if look == "frozen" then ICE elseif look == "on" then "accent" else "border" },
		picture(app, letter, width - 2, height - 2) }
end

-- The app's window ----------------------------------------------------------
local function lights(): any
	local out: { any } = {}
	for index, color in { "#ff5f57", "#febc2e", "#28c840" } do
		out[index] = ui.row { width = 12, height = 12, shrink = false, style = { background = color, radius = 6 } }
	end
	return ui.row { width = 66, shrink = false, style = { gap = 8 }, table.unpack(out) }
end
local function bar(title: any, ...: any): any
	return ui.row { height = 40, shrink = false, align = "center", gap = "small", style = { padding = { 0, 10, 0, 14 }, border = "bottom", border_color = "border" },
		lights(), ui.spacer(), if type(title) == "string" then small(title) else title, ui.spacer(), ... }
end
local function tool(icon: string, on: boolean?): any
	return icon_button { icon = icon, size = "small", active = on, msg = "x" }
end
-- Today's buttons, after any `first`.
local function tools(first: any, history: boolean?): any
	return ui.row { hug = true, shrink = false, gap = "none", align = "center", first, tool "star", tool "share", tool "plug", tool("history", history), tool "square-pen" }
end
local function window(width: number, height: number, ...: any): any
	return ui.column { width = width, height = height, shrink = false, gap = "none",
		style = { background = "background", border = "all", border_color = "border", radius = 12, clip = true, shadow = "0 10px 34px #00000024" }, ... }
end
local function talk(rows: { any }, field: string, over: any?): any
	return ui.column { width = TALK, grow = true, gap = "none", style = { border = "left", border_color = "border" },
		ui.column { grow = true, justify = "end", style = { padding = { 14, 18 }, gap = 12 }, table.unpack(rows) },
		ui.column { shrink = false, style = { padding = { 0, 14, 12, 14 }, gap = 8 }, over,
			chat_box { settings = { small "Claude", small "  Ask First", small "  Opus 5.6" },
				field = ui.input { id = next_id(), placeholder = field, grow = true, style = { background = "#00000000", border = "none", shadow = "none", padding = { 4, 2 } } } } } }
end
local function said(): { any }
	return { chat_prompt { text = "Show the weeks as a chart, with this week's runs under it." }, chat_markdown { text = "Done. Week 6 is your biggest so far: **32 km**, with 16 km on Sunday." } }
end
local function moved_on(): { any }
	return { chat_prompt { text = "Make it a calendar instead." }, chat_markdown { text = "The window is a calendar now, with every run on its day." } }
end
local function popover(width: number, float: any, ...: any): any
	return ui.column { width = width, float = float, style = { background = "card", border = "all", border_color = "border", radius = 12, padding = 14, gap = 12, shadow = "0 10px 30px #0000002e" }, ... }
end
local function field(id: string, value: string): any
	return ui.input { id = `mockup-{id}`, value = value }
end
local function pick(items: { any }): any
	return menu { items = items }
end
-- The line over a frozen window, and the tint that goes with it.
local function ice(name: string, detail: string, ...: any): any
	return ui.row { height = 40, shrink = false, align = "center", gap = "small", style = { background = `{ICE}22`, padding = { 0, 10, 0, 14 }, border = "bottom", border_color = `{ICE}66` },
		flake(), ui.text { name, weight = "medium" }, small(detail), ui.spacer(), ... }
end

-- The boards ----------------------------------------------------------------
local function moment(number: string, title: string, detail: string, body: any): any
	return ui.column { width = W, shrink = false, style = { gap = 12 },
		ui.row { align = "start", shrink = false, style = { gap = 10 },
			ui.row { width = 34, height = 24, shrink = false, justify = "center", align = "center", style = { background = "foreground", color = "background", radius = 7 }, ui.text { number, size = "small", weight = "semibold" } },
			ui.column { gap = "none", grow = true, ui.text { title, size = "large", weight = "semibold" }, ui.text { detail, tone = "muted", wrap = true } } },
		body }
end
local function board(a: any, b: any, c: any?, d: any?, e: any?, f: any?): any
	seat = 0
	return ui.column { style = { padding = 36, gap = 40, background = "secondary" },
		ui.row { align = "start", style = { gap = 40 }, a, b }, c and ui.row { align = "start", style = { gap = 40 }, c, d }, e and ui.row { align = "start", style = { gap = 40 }, e, f } }
end
local function chat_row(icon: string, title: string, kind: string, reply: string, extra: any?): any
	return ui.column { class = "past-row", shrink = false, ui.row { align = "start", gap = "small", shrink = false,
		ui.row { width = 22, height = 24, shrink = false, justify = "center", align = "center", ui.icon { name = icon, tone = "accent" } },
		ui.column { grow = true, gap = "none", ui.row { height = 24, align = "center", ui.text { title, truncate = true }, ui.spacer(), small(kind), tool "star", tool "trash-2" }, small(reply) } }, extra }
end
local function search(text: string): any
	return ui.row { shrink = false, style = { padding = { 8, 16, 16, 16 } }, ui.input { id = next_id(), class = "past-search", grow = true, placeholder = text } }
end

-- A: today
local function now(app: any): any
	return board(
		moment("A1", "The window today", "The agent's next edit replaces it. The star keeps the chat, not this look.",
			window(W, H, bar("Half marathon", tools()), ui.row { gap = "none", grow = true, picture(app, "b", 560), talk(said(), "Ask anything") })),
		moment("A2", "Earlier chats today", "Each chat opens with its newest window only.",
			window(680, 480, bar("Earlier chats", tools(nil, true)), ui.column { grow = true, gap = "none", style = { padding = { 6, 10 } },
				chat_row("footprints", "Half marathon", "Training", "Week 6 is your biggest so far: 32 km."),
				chat_row("wallet", "Kitchen renovation", "Budget", "Cabinets came in €280 over; the worktop saved €140."),
				chat_row("luggage", "Kyoto in April", "Packing", "I added a rain jacket: April is showery.") }, search "Search chats")))
end

-- B: versions
local function strip(app: any, on: number, live: number, list: { any }): any
	local cells: { any } = {}
	for index, version in list do
		local frozen = version[3] == true
		table.insert(cells, ui.column { width = 112, shrink = false, style = { gap = 4 }, thumb(app, version[1], 112, 64, if index == on then "on" elseif frozen then "frozen" else nil),
			ui.row { gap = "small", align = "center", shrink = false, frozen and flake(), index == live and ui.row { width = 7, height = 7, shrink = false, style = { background = "success", radius = 4 } }, ui.text { version[2], size = "small", tone = if frozen or index == live then nil else "muted", truncate = true } } })
	end
	return ui.row { height = 106, shrink = false, align = "center", style = { gap = 12, padding = { 8, 14 }, background = "secondary/50", border = "top", border_color = "border" }, table.unpack(cells) }
end
local HISTORY = { { "a", "Mon 9:12" }, { "b", "Training plan", true }, { "c", "Live" } }
local function versions(app: any): any
	local function stage(title: string, letter: string, on: number, over: any, rows: any, list: { any }, live: number, float: any?): any
		return window(W, H, bar(title, tools(tool("gallery-horizontal", true))),
			ui.row { gap = "none", grow = true,
				ui.column { width = 560, shrink = false, gap = "none", over, picture(app, letter, 560, if over then 372 else 412), strip(app, on, live, list), float },
				rows })
	end
	return board(
		moment("B1", "Freeze: pin a version", "Every change is kept by itself, in a strip under the window. Freezing is naming one: it gets a snowflake and is never cleaned up.",
			stage("Half marathon", "b", 2, nil, talk(said(), "Ask anything"), { { "a", "Mon 9:12" }, { "b", "Live" } }, 2,
				popover(264, { bottom = 112, left = 100 }, ui.text { "Freeze this version", weight = "semibold" }, field("b1", "Training plan"), ui.row { gap = "small", ui.spacer(), button "Cancel", button("Freeze", "primary", "snowflake") }))),
		moment("B2", "Browse: inside each chat", "Earlier Chats shows a chat's versions under it. Frozen narrows it to the ones you named.",
			window(680, H, bar("Earlier chats", tools(nil, true)),
				ui.row { shrink = false, style = { padding = { 12, 20, 2, 20 } }, segmented { small = true, selected = "all", options = { { id = "all", label = "All" }, { id = "frozen", label = "Frozen", icon = "snowflake" }, { id = "stars", label = "Favorites", icon = "star" } } } },
				ui.column { grow = true, gap = "none", style = { padding = { 6, 10 } },
					chat_row("footprints", "Half marathon", "3 versions", "The window is a calendar now, with every run on its day.", ui.row { shrink = false, style = { gap = 10, padding = { 4, 0, 0, 30 } }, thumb(app, "c", 118, 76), thumb(app, "b", 118, 76, "frozen"), thumb(app, "a", 118, 76) }),
					chat_row("wallet", "Kitchen renovation", "1 version", "Cabinets came in €280 over; the worktop saved €140.", ui.row { shrink = false, style = { gap = 10, padding = { 4, 0, 0, 30 } }, thumb(app, "d", 118, 76, "frozen") }),
					chat_row("luggage", "Kyoto in April", "1 version", "I added a rain jacket: April is showery.") }, search "Search chats and versions")),
		moment("B3", "Go back: look, then use", "Clicking a version only shows it. Use This Version puts it at the end as the live one; the calendar stays in the strip.",
			stage("Half marathon", "b", 2, ice("Training plan", "Tue 18:02", button "Back to Live", button("Use This Version", "primary")), talk(moved_on(), "Ask anything"), HISTORY, 3)),
		moment("B4", "Reuse: from a version's menu", "A right-click on a version starts a new chat from it, or makes it the first thing Simple shows.",
			stage("Half marathon", "c", 2, nil, talk(moved_on(), "Ask anything"), HISTORY, 3,
				ui.column { width = 236, float = { bottom = 100, left = 150 }, style = { background = "card", border = "all", border_color = "border", radius = 10, shadow = "0 10px 30px #0000002e" },
					pick { { id = "new", label = "Use in a New Chat", icon = "square-pen" }, { id = "start", label = "Start Simple with This", icon = "house" }, "separator", { id = "name", label = "Rename…", icon = "pencil" }, { id = "thaw", label = "Unfreeze", icon = "sun" } } })))
end

-- C: checkpoints, and a shelf of the saved ones. Not frozen: going back makes a
-- version live again, and it goes on changing from there.
local function mark(): any
	return ui.icon { name = "bookmark", size = "small", tone = "accent" }
end
local function card(app: any, letter: string, name: string, detail: string, first: boolean?): any
	return ui.column { width = 204, shrink = false, style = { gap = 6 }, thumb(app, letter, 204, 142),
		ui.row { gap = "small", align = "center", shrink = false, ui.text { name, weight = "medium", truncate = true }, ui.spacer(), first and ui.icon { name = "house", size = "small", tone = "accent" } }, small(detail) }
end
-- A version in the bookmark's list: the words that made it, and when.
local function version(app: any, letter: string, title: string, when: string, saved: boolean?, look: string?): any
	return ui.row { align = "center", shrink = false, style = { gap = 10, padding = 6, radius = 9, background = if look then "secondary" else nil }, thumb(app, letter, 70, 48),
		ui.column { grow = true, gap = "none", ui.text { title, truncate = true, weight = if saved then "medium" else nil }, small(when) },
		saved and mark(), look and small(look) }
end
local function line(): any
	return ui.row { height = 1, shrink = false, style = { background = "border" } }
end
local function heading(text: string): any
	return ui.row { shrink = false, style = { padding = { 0, 6 } }, small(text) }
end
local function shelf(app: any): any
	local function saved_pill(letter: string, name: string): any
		return ui.row { shrink = false, hug = true, align = "center", style = { gap = 8, padding = { 4, 10, 4, 4 }, radius = 9, border = "all", border_color = "border" }, thumb(app, letter, 46, 32), ui.text { name, size = "small" } }
	end
	local function stage(title: string, letter: string, lit: boolean, rows: { any }, over: any): any
		return window(W, H, bar(title, tools(tool("bookmark", lit))), ui.row { gap = "none", grow = true, picture(app, letter, 560), talk(rows, "Ask anything") }, over)
	end
	return board(
		moment("C1", "Save: name a version you like", "The bookmark saves the window as it is now, with what you ticked and typed. The chat goes on.",
			stage("Half marathon", "b", true, said(),
				popover(310, { top = 44, right = 60 }, ui.row { align = "center", shrink = false, style = { gap = 10 }, thumb(app, "b", 84, 60), ui.column { gap = "none", ui.text { "Save this UI", weight = "semibold" }, small "Find it in Saved UIs, ⌘Y" } },
					field("c1", "Training plan"), ui.button { "Save", variant = "primary", icon = "bookmark", msg = "x" },
					line(), heading "Earlier versions", version(app, "a", "Plan my half marathon", "Mon 9:12")))),
		moment("C2", "Go back: pick an earlier version", "Simple keeps a version at each change by itself, named by what you asked. Saved ones have a bookmark.",
			stage("Half marathon", "c", true, moved_on(),
				popover(330, { top = 44, right = 60 }, ui.button { "Save This UI…", variant = "outline", icon = "bookmark", msg = "x" }, line(), heading "Versions of this window",
					version(app, "c", "Make it a calendar", "Today 10:40", false, "Now"), version(app, "b", "Training plan", "Tue 18:02", true), version(app, "a", "Plan my half marathon", "Mon 9:12")))),
		moment("C3", "After: it is live again", "One click, no question. The agent changes it from here; the calendar is now an earlier version, one Undo away.",
			stage("Half marathon", "b", false, { chat_markdown { text = "The window is a calendar now, with every run on its day." }, ui.row { align = "center", shrink = false, gap = "small", ui.icon { name = "undo-2", size = "small", tone = "muted" }, small "You went back to Training plan" }, chat_prompt { text = "Add my heart rate to the chart." } },
				ui.row { float = { bottom = 14, left = 14 }, hug = true, align = "center", style = { background = "card", border = "all", border_color = "border", radius = 999, padding = { 6, 14 }, gap = 10, shadow = "0 4px 16px #0000001f" }, ui.text { "Back to Training plan", size = "small" }, ui.text { "Undo", size = "small", weight = "medium", style = { color = "accent" } } })),
		moment("C4", "Update: the saved one waits for you", "Your window has moved on, so the bookmark gets a dot. The saved UI stays as it was until you press Update.",
			window(W, H, bar("My day", tools(ui.row { hug = true, tool("bookmark", true), ui.row { width = 8, height = 8, float = { top = 3, right = 3 }, style = { background = "warning", radius = 4 } } })),
				ui.row { gap = "none", grow = true, picture(app, "g", 560), talk({ chat_prompt { text = "Let me tick things off." }, chat_markdown { text = "Each one has a box now, with your progress on top." } }, "Ask anything") },
				popover(330, { top = 44, right = 60 }, ui.column { gap = "none", shrink = false, ui.text { "Today has changed", weight = "semibold" }, small "Since you saved it on Monday" },
					ui.row { align = "center", justify = "between", shrink = false, ui.column { width = 136, style = { gap = 4 }, thumb(app, "f", 136, 92), small "Saved" }, ui.icon { name = "arrow-right", size = "small", tone = "muted" }, ui.column { width = 136, style = { gap = 4 }, thumb(app, "g", 136, 92, "on"), small "Now" } },
					ui.button { "Update Saved UI", variant = "primary", msg = "x" }, ui.row { shrink = false, gap = "small", button "Save as New…", ui.spacer(), button "Go Back to Saved" }))),
		moment("C5", "Browse: Saved UIs beside the chats", "A second tab in Earlier Chats, with pictures. The house marks the one Simple starts with.",
			window(680, H, bar(segmented { small = true, selected = "uis", options = { { id = "chats", label = "Chats" }, { id = "uis", label = "Saved UIs", icon = "bookmark" } } }, tools(nil, true)),
				ui.column { grow = true, style = { padding = { 18, 18 }, gap = 20 },
					ui.row { align = "start", shrink = false, style = { gap = 16 }, card(app, "f", "Today", "From My day", true), card(app, "b", "Training plan", "From Half marathon"), card(app, "d", "Budget", "From Kitchen renovation") },
					ui.row { align = "start", shrink = false, style = { gap = 16 }, card(app, "e", "Packing list", "From Kyoto in April"), card(app, "c", "Run calendar", "From Half marathon") } }, search "Search saved UIs")),
		moment("C6", "Reuse: start from one, or start with one", "A new chat gets its own copy, which the agent fits to what you ask. One menu sets what Simple opens on.",
			ui.row { align = "start", style = { gap = 24 },
				window(600, 250, bar("", tools()), ui.column { grow = true, justify = "end", style = { padding = { 14, 18, 18, 18 }, gap = 14 },
					ui.text { "What's the idea?", size = "title", weight = "semibold" },
					ui.row { align = "center", shrink = false, gap = "small", saved_pill("b", "Training plan"), saved_pill("d", "Budget"), saved_pill("e", "Packing list"), tool "ellipsis" },
					chat_box { typed = true, settings = { small "Claude", small "  Ask First" }, field = ui.row { grow = true, align = "center", gap = "small",
						ui.row { hug = true, shrink = false, align = "center", style = { background = "accent/12", radius = 7, padding = { 3, 8 }, gap = 5 }, mark(), ui.text { "Budget", size = "small", weight = "medium" }, ui.icon { name = "x", size = "small", tone = "muted" } }, ui.text "for our wedding, €20,000" } } }),
				ui.column { width = 262, shrink = false, style = { background = "card", border = "all", border_color = "border", radius = 11, shadow = "0 10px 30px #0000002e" },
					pick { { heading = "When Simple opens" }, { id = "last", label = "Where I left off" }, { id = "new", label = "A new chat" }, "separator", { heading = "A saved UI" }, { id = "today", label = "Today", icon = "bookmark", checked = true }, { id = "plan", label = "Training plan", icon = "bookmark" }, { id = "more", label = "All saved UIs…" } } } }))
end

-- D: little apps
local function apps(app: any): any
	local function tile(letter: string, icon: string, name: string): any
		return ui.column { width = 192, shrink = false, align = "center", style = { gap = 8 }, thumb(app, letter, 192, 130), ui.row { hug = true, align = "center", gap = "small", ui.icon { name = icon, size = "small", tone = "accent" }, ui.text { name, weight = "medium" } } }
	end
	return board(
		moment("D1", "Freeze: keep it as an app", "The UI leaves its chat and becomes a little app of yours, with an icon and a name.",
			window(W, H, bar("Half marathon", ui.button { "Keep as App", small = true, variant = "outline", icon = "snowflake", msg = "x" }, tools()), ui.row { gap = "none", grow = true, picture(app, "b", 560), talk(said(), "Ask anything") },
				popover(340, { top = 100, left = 280 }, ui.row { align = "center", shrink = false, style = { gap = 12 },
					ui.row { width = 52, height = 52, shrink = false, justify = "center", align = "center", style = { background = "accent/15", radius = 13 }, ui.icon { name = "footprints", size = "large", tone = "accent" } }, ui.column { grow = true, gap = "none", ui.text { "Keep as an app", weight = "semibold" }, small "Opens without the chat" } },
					field("d1", "Training plan"), switch { on = true, small = true, label = "Start with what I ticked and typed", msg = "x" }, switch { on = false, small = true, label = "Open when Simple starts", msg = "x" },
					ui.row { gap = "small", ui.spacer(), button "Cancel", button("Keep", "primary") }))),
		moment("D2", "Browse: a home", "Simple opens on your apps, with the box over them and chats below. This replaces the small launcher.",
			window(W, H, bar("", tool "plug", tool "history", tool "square-pen"), ui.column { grow = true, style = { padding = { 22, 36 }, gap = 20 },
				ui.column { height = 72, shrink = false, chat_box { settings = { small "Claude", small "  Ask First", small "  Opus 5.6" }, field = ui.input { id = "mockup-d2", placeholder = "What's the idea?", grow = true, style = { background = "#00000000", border = "none", shadow = "none", padding = { 4, 2 } } } } },
				ui.row { align = "start", shrink = false, style = { gap = 20 }, tile("f", "sun", "Today"), tile("b", "footprints", "Training plan"), tile("d", "wallet", "Budget"), tile("e", "luggage", "Packing list") },
				ui.column { gap = "none", shrink = false, ui.row { shrink = false, style = { padding = { 0, 10, 4, 10 } }, small "Earlier chats" }, chat_row("calendar", "Half marathon", "Training", "The window is a calendar now."), chat_row("wallet", "Kitchen renovation", "Budget", "The worktop saved €140.") } })),
		moment("D3", "Go back: open the app", "Only the UI, no chat. Change It opens a chat on a copy; the app stays as it was until you replace it.",
			ui.row { align = "start", style = { gap = 24 },
				window(560, H, bar(ui.row { hug = true, align = "center", gap = "small", ui.icon { name = "footprints", size = "small", tone = "accent" }, small "Training plan" }, tool "house"), picture(app, "b", 558, 518),
					ui.row { float = { bottom = 14, right = 14 }, hug = true, align = "center", style = { background = "foreground", color = "background", radius = 999, padding = { 7, 14 }, gap = 6, shadow = "0 4px 16px #00000033" }, ui.icon { name = "pencil", size = "small" }, ui.text { "Change It", size = "small", weight = "medium" } }),
				ui.column { width = 300, shrink = false, style = { background = "card", border = "all", border_color = "border", radius = 12, padding = 14, gap = 12, shadow = "0 10px 30px #0000002e" },
					small "After you change it", thumb(app, "c", 272, 176, "on"), ui.text { "Replace Training plan with this?", weight = "semibold" }, ui.row { gap = "small", button("Replace", "primary"), button "Keep Both", button "Discard" } } }),
		moment("D4", "Reuse: from the app's menu", "On the home, a right-click. Start with This skips the home and opens straight on the app.",
			window(W, 400, bar("", tool "plug", tool "history", tool "square-pen"), ui.column { grow = true, style = { padding = { 28, 36 }, gap = 20 },
				ui.row { align = "start", shrink = false, style = { gap = 20 }, tile("f", "sun", "Today"), tile("b", "footprints", "Training plan"), tile("d", "wallet", "Budget"), tile("e", "luggage", "Packing list") } },
				ui.column { width = 250, float = { top = 150, left = 400 }, style = { background = "card", border = "all", border_color = "border", radius = 10, shadow = "0 10px 30px #0000002e" },
					pick { { id = "open", label = "Open", icon = "external-link" }, { id = "new", label = "New Chat from This", icon = "square-pen" }, { id = "start", label = "Start with This", icon = "house" }, "separator", { id = "chat", label = "Show Its Chat", icon = "message-square" }, { id = "delete", label = "Delete", icon = "trash-2", danger = true } } })))
end

return {
	ask = "keeping a UI in Simple and going back to it",
	width = 1912,
	variants = {
		{ name = "Now", note = "Simple today, to compare.", body = now },
		{ name = "Versions", note = "Every change is kept in a strip; freezing names one. Nothing is lost, but the strip takes room and saved UIs stay buried in chats.", body = versions },
		{ name = "Checkpoints and saved UIs", height = 2020, note = "Picked. Simple keeps a version at each change; a bookmark puts one in a gallery, where it stays as saved until you update it.", body = shelf },
		{ name = "Little apps", note = "A frozen UI becomes an app without its chat, on a home screen. The boldest; Simple stops opening as a small launcher.", body = apps },
	},
}
