-- Mockups for: folders, unread chats and an Examples folder in Simple.
-- Draw them with Simple's look: copy examples/simple/style.luau into an empty
-- folder DIR, then `moonframe --user DIR mockup render FILE`.
local chat_box = use "chat-box"
local chat_markdown = use "chat-markdown"
local chat_prompt = use "chat-prompt"
local count_bubble = use "count-bubble"
local group_header = use "group-header"
local icon_button = use "icon-button"
local menu = use "menu"
local slider = use "slider"
local switch = use "switch"

type Chat = { title: string, kind: string, icon: string, reply: string, unread: boolean?, star: boolean?, working: boolean?, plain: boolean? }

-- Demo data -----------------------------------------------------------------
-- The examples but the first are the scenes moonframe.dev/simple runs already.
local EXAMPLES: { Chat } = {
	{ title = "Plan a weekend in Big Sur", kind = "Map", icon = "map", reply = "Three stops and one night in Big Sur. Drag the map, or click a stop for its notes.", unread = true },
	{ title = "Compare two job offers", kind = "Job offers", icon = "scale", reply = "Fennel is ahead, because you'd get a day a week back. Drag what matters to you and watch it change.", unread = true },
	{ title = "Train for a 10k", kind = "Calendar", icon = "calendar", reply = "Here's a plan with three runs a week. Tick each run as you do it.", unread = true },
	{ title = "Plan a move together", kind = "Board", icon = "square-kanban", reply = "I made you a board. Book the van first: March 13 is a Saturday, and those go early.", unread = true },
	{ title = "Practice Spanish verbs", kind = "Cards", icon = "languages", reply = "Five verbs that trip everyone up, one card at a time.", unread = true },
	{ title = "Write a wedding toast", kind = "Editor", icon = "pen-line", reply = "The soup is the whole toast, so I built it around that. Type straight into it.", unread = true },
}
local LOOSE: { Chat } = {
	{ title = "Three days in Lisbon", kind = "Map", icon = "map", reply = "Your hotel is in Alfama, so day one stays on foot.", star = true },
	{ title = "Is a heat pump worth it here?", kind = "Chat", icon = "message-square", reply = "Yes, if your roof insulation is done first. I compared both over ten years.", unread = true, plain = true },
}
local WORK: { Chat } = {
	{ title = "Q1 hiring plan", kind = "Table", icon = "table", reply = "Two roles moved to February, so March is over budget by one.", unread = true },
	{ title = "Changelog for 1.10", kind = "Editor", icon = "pen-line", reply = "Drafted from the merged pull requests.", working = true },
}
local HOME: { Chat } = {
	{ title = "Kitchen paint and tiles", kind = "Compare", icon = "columns-2", reply = "Sage next to the oak, with the white tile." },
	{ title = "Meals for the week", kind = "Checklist", icon = "list-checks", reply = "Five dinners, and one shopping list." },
}

-- Pieces --------------------------------------------------------------------
local function small(text: string): any
	return ui.text { text, size = "small", tone = "muted", wrap = true }
end

local function quiet(text: string): any
	return ui.text { text, size = "small", tone = "muted", style = { padding = { 2, 5 } } }
end

local function light(color: string): any
	return ui.row { width = 12, height = 12, shrink = false, style = { background = color, radius = 6 } }
end

-- The app's bar. `badge` marks the history button: a count, or "dot".
local function bar(title: string?, badge: any, listed: boolean, ...: any): any
	return ui.row {
		class = "simple-bar", height = 40, shrink = false, align = "center",
		ui.row { width = 76, shrink = false, style = { gap = 8 }, light "#ff5f57", light "#febc2e", light "#28c840" },
		...,
		ui.spacer(),
		title and ui.text { title, size = "small", tone = "muted", truncate = true },
		ui.spacer(),
		icon_button { icon = "plug", size = "small", tooltip = "Tools", msg = "x" },
		ui.row {
			hug = true, shrink = false,
			icon_button { icon = "history", size = "small", tooltip = "Earlier chats (⌘Y)", active = listed, msg = "x" },
			type(badge) == "number" and count_bubble { count = badge, float = { top = -5, right = -5 } },
			badge == "dot" and ui.row { width = 8, height = 8, float = { top = 2, right = 2 }, style = { background = "accent", radius = 4 } },
		},
		icon_button { icon = "square-pen", size = "small", tooltip = "New chat (⌘N)", msg = "x" },
	}
end

local function frame(width: number, height: number, ...: any): any
	return ui.column {
		width = width, height = height, shrink = false, gap = "none",
		style = { clip = true, background = "background", border = "all", border_color = "border", radius = 12 },
		...,
	}
end

local function row(chat: Chat, now: boolean?, selected: boolean?): any
	return ui.row {
		class = "past-row", shrink = false, align = "start", selected = selected == true, msg = "x",
		-- The gutter an unread one's dot sits in, as in Mail.
		not now and ui.row {
			width = 8, height = 24, shrink = false, align = "center",
			chat.unread and ui.row { width = 8, height = 8, shrink = false, style = { background = "accent", radius = 4 } },
		},
		ui.row { width = 22, height = 24, shrink = false, justify = "center", align = "center", ui.icon { name = chat.icon :: any, tone = if chat.plain then "muted" else "accent" } },
		ui.column {
			grow = true, gap = "none",
			ui.row {
				height = 24, align = "center",
				ui.text { chat.title, truncate = true, weight = if chat.unread and not now then "semibold" else nil },
				ui.spacer(),
				chat.working and ui.icon { name = "loader-circle", size = "small" },
				ui.text { chat.kind, size = "small", tone = "muted" },
				(now or chat.star) and icon_button { icon = "star", size = "small", tooltip = "Favorite", active = chat.star, msg = "x" },
				now and icon_button { icon = "trash-2", size = "small", tooltip = "Delete this chat", msg = "x" },
				selected and icon_button { icon = "ellipsis", size = "small", tooltip = "More", active = true, msg = "x" },
			},
			ui.text { chat.reply, class = "past-reply", size = "small", tone = "muted", lines = if now then 2 else 1 },
		},
	}
end

local function rows(chats: { Chat }, now: boolean?): { any }
	local out: { any } = {}
	for _, chat in chats do
		table.insert(out, row(chat, now))
	end
	return out
end

-- Under the list: the search, then what acts on the list itself.
local function foot(actions: boolean, unread: boolean?): any
	return ui.row {
		shrink = false, align = "center", gap = "small", style = { padding = { 8, 16, 16, 16 } },
		ui.input { id = "mockup-search", class = "past-search", grow = true, placeholder = "Search chats" },
		actions and icon_button { icon = "folder-plus", tooltip = "New folder", msg = "x" },
		actions and icon_button { icon = "check-check", tooltip = "Mark all as read", disabled = unread == false, msg = "x" },
	}
end

local function folder(title: string, icon: string, unread: number, folded: boolean?): any
	return ui.row {
		shrink = false, style = { padding = { 6, 4, 0, 4 } },
		ui.column { grow = true, group_header { title = title, icon = icon :: any, collapsed = folded == true, toggle = "x", detail = if unread > 0 then `{unread} new` else nil } },
	}
end

local function list(...: any): any
	return ui.column { grow = true, gap = "none", style = { clip = true, padding = { 6, 10 } }, ... }
end

-- A picture of each example's window ------------------------------------------
local function box(width: number, height: number, color: string, radius: number?): any
	return ui.row { width = width, height = height, shrink = false, style = { background = color, radius = radius or 2 } }
end

local PICTURES: { [string]: () -> any } = {
	Map = function()
		return ui.row { width = 206, height = 104, shrink = false, style = { background = "success/12" },
			ui.row { width = 60, height = 104, float = { top = 0, left = 0 }, style = { background = "accent/20" } },
			ui.paths { width = 206, height = 104, paths = { { points = { 92, 14, 78, 44, 104, 62, 118, 90 }, stroke = 3, color = "accent" } } },
			ui.row { width = 12, height = 12, float = { top = 8, left = 86 }, style = { background = "accent", radius = 6 } },
			ui.row { width = 12, height = 12, float = { top = 56, left = 98 }, style = { background = "accent", radius = 6 } },
			ui.row { width = 12, height = 12, float = { top = 84, left = 112 }, style = { background = "danger", radius = 6 } },
		}
	end,
	["Job offers"] = function()
		local function offer(score: string, color: string, wide: number): any
			return ui.column { width = 78, style = { padding = 8, gap = 6, radius = 6, background = "card", border = "all", border_color = color },
				ui.text { score, weight = "semibold", style = { color = color } }, box(wide, 4, color), box(wide - 16, 4, color), box(wide - 6, 4, color) }
		end
		return ui.row { width = 196, height = 104, justify = "center", align = "center", gap = "normal", offer("59%", "muted-foreground", 44), offer("75%", "accent", 58) }
	end,
	Calendar = function()
		local weeks: { any } = {}
		for week = 1, 5 do
			local days: { any } = {}
			for day = 1, 7 do
				table.insert(days, box(18, 12, if day == 2 then "success/70" elseif day == 4 then "warning/70" elseif day == 6 then "accent/80" else "muted-foreground/15", 3))
			end
			table.insert(weeks, ui.row { style = { gap = 4 }, table.unpack(days) })
		end
		return ui.column { width = 196, height = 104, align = "center", justify = "center", style = { gap = 4 }, table.unpack(weeks) }
	end,
	Board = function()
		local function column(color: string, count: number): any
			local cards: { any } = { box(20, 4, color) }
			for _ = 1, count do
				table.insert(cards, ui.row { width = 48, height = 18, shrink = false, style = { background = "card", border = "all", border_color = "border", radius = 4 } })
			end
			return ui.column { width = 48, style = { gap = 5 }, table.unpack(cards) }
		end
		return ui.row { width = 196, height = 104, justify = "center", align = "start", style = { gap = 8, padding = { 12, 0 } }, column("warning", 3), column("accent", 2), column("success", 1) }
	end,
	Cards = function()
		return ui.column { width = 196, height = 104, align = "center", justify = "center", style = { gap = 8 },
			ui.text { "fuimos", size = "large", weight = "semibold" },
			ui.row { style = { gap = 6 }, box(46, 16, "success/50", 5), box(46, 16, "muted-foreground/20", 5), box(46, 16, "muted-foreground/20", 5) } }
	end,
	Editor = function()
		return ui.column { width = 196, height = 104, align = "center", justify = "center",
			ui.column { width = 130, height = 84, style = { background = "card", border = "all", border_color = "border", radius = 4, padding = 12, gap = 7 },
				box(60, 6, "foreground/70"), box(104, 4, "muted-foreground/40"), box(96, 4, "muted-foreground/40"), box(104, 4, "muted-foreground/40"), box(52, 4, "accent") } }
	end,
}

local function card(chat: Chat): any
	return ui.column {
		width = 206, shrink = false, gap = "none", msg = "x",
		style = { clip = true, border = "all", border_color = "border", radius = 10, background = "card" },
		ui.column { height = 104, shrink = false, align = "center", style = { clip = true, background = "secondary/60" }, PICTURES[chat.kind]() },
		ui.row { align = "center", style = { padding = { 9, 10 }, gap = 7 },
			chat.unread and box(8, 8, "accent", 4),
			ui.text { chat.title, size = "small", weight = if chat.unread then "semibold" else nil, truncate = true } },
	}
end

-- The variants ----------------------------------------------------------------
local function now(): any
	local all = table.clone(LOOSE)
	for _, chat in WORK do table.insert(all, chat) end
	for _, chat in HOME do table.insert(all, chat) end
	return frame(680, 480, bar("Earlier chats", nil, true), list(table.unpack(rows(all, true))), foot(false))
end

local function sections(): any
	local children: { any } = rows(LOOSE)
	table.insert(children, folder("Work", "folder", 1))
	for _, each in rows(WORK) do table.insert(children, each) end
	table.insert(children, folder("Home", "folder", 0, true))
	table.insert(children, folder("Examples", "sparkles", 4))
	for index = 1, 3 do
		local chat = table.clone(EXAMPLES[index])
		chat.unread = index > 2
		table.insert(children, row(chat))
	end
	return frame(680, 612, bar("Earlier chats", 2, true), list(table.unpack(children)), foot(true))
end

local function rail(): any
	local function place(icon: string, name: string, unread: number, on: boolean?): any
		return ui.row { height = 30, shrink = false, align = "center", msg = "x", style = { padding = { 0, 8 }, radius = 7, gap = 8, background = if on then "secondary" else nil },
			ui.icon { name = icon :: any, size = "small", tone = if on then "accent" else "muted" },
			ui.text { name, truncate = true }, ui.spacer(),
			unread > 0 and ui.text { tostring(unread), size = "small", tone = if on then "accent" else "muted" } }
	end
	return frame(680, 480, bar("Examples", 2, true),
		ui.row { grow = true, gap = "none",
			ui.column { width = 164, shrink = false, style = { padding = { 6, 8 }, gap = 2, border = "right", border_color = "border" },
				place("inbox", "All chats", 2), place("star", "Favorites", 0),
				ui.row { height = 26, shrink = false, align = "end", style = { padding = { 0, 8 } }, small "Folders" },
				place("folder", "Work", 1), place("folder", "Home", 0), place("sparkles", "Examples", 6, true),
				ui.spacer(),
				ui.row { height = 30, shrink = false, align = "center", msg = "x", style = { padding = { 0, 8 }, gap = 8 }, ui.icon { name = "plus", size = "small", tone = "muted" }, ui.text { "New folder", size = "small", tone = "muted" } } },
			ui.column { grow = true, gap = "none", list(table.unpack(rows(EXAMPLES))), 
				ui.row { shrink = false, align = "center", gap = "small", style = { padding = { 8, 16, 16, 16 } },
					ui.input { id = "mockup-rail", class = "past-search", grow = true, placeholder = "Search Examples" },
					icon_button { icon = "check-check", tooltip = "Mark all as read", msg = "x" } } } })
end

local function gallery(): any
	local function line(first: number): any
		return ui.row { shrink = false, style = { gap = 11 }, card(EXAMPLES[first]), card(EXAMPLES[first + 1]), card(EXAMPLES[first + 2]) }
	end
	return frame(680, 480, bar("Earlier chats", "dot", true),
		ui.column { grow = true, style = { clip = true, padding = { 8, 20 }, gap = 12 },
			ui.row { shrink = false, align = "center", gap = "small",
				ui.column { grow = true, gap = "none", ui.text { "Examples", weight = "semibold" }, small "Open one and try it. Nothing here uses your agent until you ask." },
				icon_button { icon = "ellipsis", size = "small", tooltip = "Hide examples", msg = "x" } },
			line(1), line(4) },
		foot(true))
end

local function launcher(badge: any, pill: boolean): any
	return frame(680, 184, bar(nil, badge, false),
		ui.column { grow = true, justify = "end", style = { padding = { 0, 20, 14, 20 } },
			ui.row { gap = "small",
				pill and ui.button { "See 6 examples", icon = "sparkles", small = true, variant = "normal", msg = "x" },
				ui.button { "Plan a weekend trip", small = true, variant = "outline", msg = "x" },
				ui.button { "Start a coding project", small = true, variant = "outline", msg = "x" },
				ui.button { "Make a checklist", small = true, variant = "outline", msg = "x" },
				not pill and ui.button { "Compare two options", small = true, variant = "outline", msg = "x" } } },
		ui.column { shrink = false, style = { padding = { 0, 16, 12, 16 } },
			chat_box { field = ui.input { id = `mockup-launch-{pill}`, placeholder = "What's the idea?", grow = true, style = { background = "#00000000", border = "none", shadow = "none", padding = { 4, 2 } } }, settings = { quiet "Claude", quiet "Ask First", quiet "Opus 5.6" } } })
end

local function offers(): any
	local MATTERS = { { "Pay", 7, 5 }, { "Free time", 5, 9 }, { "Working from home", 4, 10 }, { "Room to grow", 7, 6 }, { "The team", 7, 7 } }
	local function offer(name: string, about: string, score: string, at: number, leads: boolean): any
		local color = if leads then "accent" else "muted-foreground/40"
		local bars: { any } = {}
		for _, item in MATTERS do
			table.insert(bars, ui.column { style = { gap = 5 },
				ui.row { ui.text { item[1] :: any, size = "small", tone = "muted" }, ui.spacer(), ui.text { tostring(item[at]), size = "small" } },
				ui.row { height = 5, width = 250, style = { background = "secondary", radius = 3 }, box(25 * (item[at] :: any), 5, color, 3) } })
		end
		return ui.column { width = 298, shrink = false, style = { padding = 24, gap = 16, radius = 14, background = "card", border = "all", border_color = if leads then "accent" else "border" },
			ui.column { gap = "small", ui.text { name, size = "title", weight = "semibold" }, ui.text { about, size = "small", tone = "muted" } },
			ui.text { score, size = "display", weight = "semibold", tone = if leads then "accent" else "muted" },
			ui.column { style = { gap = 12 }, table.unpack(bars) } }
	end
	return ui.column { grow = true, style = { padding = 36, gap = 28 },
		ui.row { style = { gap = 20 }, offer("Harbor", "$112,000 · 2 days at home", "59%", 2, false), offer("Fennel", "$98,000 · fully remote · 4 days", "75%", 3, true) },
		ui.column { style = { gap = 18 },
			ui.text { "How much each matters to you", weight = "semibold" },
			ui.row { style = { gap = 20 }, slider { label = "Pay", value = 6, min = 0, max = 10, width = 290, change = "x" }, slider { label = "Free time", value = 8, min = 0, max = 10, width = 290, change = "x" } } } }
end

local function opened(): any
	return frame(1100, 700, bar("Compare two job offers", 1, false),
		ui.row { grow = true, gap = "none", style = { border = "top", border_color = "border" },
			offers(),
			ui.column { width = 380, shrink = false, gap = "none", style = { border = "left", border_color = "border" },
				ui.column { grow = true, style = { padding = { 16, 20 }, gap = 14 },
					ui.row { shrink = false, align = "center", gap = "small", ui.icon { name = "sparkles", size = "small", tone = "accent" }, small "Example · made with one message" },
					chat_prompt { text = "I have two job offers. Harbor pays $112k with two days at home. Fennel pays $98k, fully remote, with a 4-day week. Help me choose." },
					chat_markdown { text = "I put them side by side, scored on what usually decides it.\n\n**Fennel is ahead**, because you'd get a day a week back. Drag what matters to you and watch it change." } },
				ui.column { shrink = false, style = { margin = { 0, 16, 12, 16 }, padding = 14, gap = 10, radius = 12, background = "accent/10" },
					ui.column { gap = "none", ui.text { "Now with yours", weight = "semibold" }, small "Starts a new chat of your own. The example stays." },
					ui.row { gap = "small", wrap = true,
						ui.button { "Compare my offers", small = true, variant = "primary", msg = "x" },
						ui.button { "Next example", small = true, variant = "outline", msg = "x" } } },
				ui.column { shrink = false, style = { padding = { 0, 16, 12, 16 } },
					chat_box { field = ui.input { id = "mockup-example", placeholder = "Or say what you'd compare", grow = true, style = { background = "#00000000", border = "none", shadow = "none", padding = { 4, 2 } } }, settings = { quiet "Claude", quiet "Ask First" } } } } })
end

local function filing(): any
	local children: { any } = { row(LOOSE[1]), row(LOOSE[2], false, true), folder("Work", "folder", 1) }
	for _, each in rows(WORK) do table.insert(children, each) end
	table.insert(children, folder("Home", "folder", 0, true))
	table.insert(children, folder("Examples", "sparkles", 6, true))
	local function panel(width: number, top: number, right: number, items: { any }): any
		return ui.column { width = width, float = { top = top, right = right }, style = { background = "card", border = "all", border_color = "border", radius = 10, padding = 4, shadow = "0 8px 30px #00000026" }, menu { items = items } }
	end
	return frame(680, 480, bar("Earlier chats", 2, true), list(table.unpack(children)), foot(true),
		panel(200, 134, 22, {
			{ id = "read", label = "Mark as read", icon = "check" },
			{ id = "star", label = "Add to favorites", icon = "star" },
			{ id = "move", label = "Move to", icon = "folder", detail = "›" },
			"separator",
			{ id = "delete", label = "Delete", icon = "trash-2", danger = true },
		}),
		panel(170, 196, 226, {
			{ id = "work", label = "Work", icon = "folder" },
			{ id = "home", label = "Home", icon = "folder" },
			"separator",
			{ id = "new", label = "New folder…", icon = "folder-plus" },
		}))
end

-- Round two: C, as picked, with the rest in it -----------------------------------
type Dated = { title: string, icon: string, reply: string, when: string, folder: string?, unread: boolean?, star: boolean?, plain: boolean?, working: boolean? }

local RECENT: { { day: string, chats: { Dated } } } = {
	{ day = "Today", chats = {
		{ title = "Changelog for 1.10", icon = "pen-line", reply = "Drafting from the merged pull requests.", when = "now", folder = "Work", working = true },
		{ title = "Is a heat pump worth it here?", icon = "message-square", reply = "Yes, if your roof insulation is done first.", when = "14:20", unread = true, plain = true },
		{ title = "Q1 hiring plan", icon = "table", reply = "Two roles moved to February, so March is over budget by one.", when = "11:05", folder = "Work", unread = true },
	} },
	{ day = "Yesterday", chats = {
		{ title = "Meals for the week", icon = "list-checks", reply = "Five dinners, and one shopping list.", when = "19:42", folder = "Home" },
		{ title = "Three days in Lisbon", icon = "map", reply = "Your hotel is in Alfama, so day one stays on foot.", when = "09:12", folder = "Travel", star = true },
	} },
	{ day = "November", chats = {
		{ title = "Kitchen paint and tiles", icon = "columns-2", reply = "Sage next to the oak, with the white tile.", when = "Nov 28", folder = "Home" },
	} },
}

local function dot(on: boolean?): any
	return ui.row { width = 8, height = 24, shrink = false, align = "center", on and box(8, 8, "accent", 4) }
end

local function dated(chat: Dated, selected: boolean?): any
	return ui.row {
		class = "past-row", shrink = false, align = "start", selected = selected == true, msg = "x",
		dot(chat.unread),
		ui.row { width = 22, height = 24, shrink = false, justify = "center", align = "center", ui.icon { name = chat.icon :: any, tone = if chat.plain then "muted" else "accent" } },
		ui.column { grow = true, gap = "none",
			ui.row { height = 24, align = "center", gap = "small",
				ui.text { chat.title, truncate = true, weight = if chat.unread then "semibold" else nil },
				chat.star and ui.icon { name = "star", size = "small", tone = "accent" },
				ui.spacer(),
				chat.working and ui.icon { name = "loader-circle", size = "small" },
				chat.folder and ui.text { chat.folder, size = "small", tone = "muted", style = { background = "secondary", radius = 5, padding = { 1, 6 } } },
				ui.row { width = 46, shrink = false, justify = "end", ui.text { chat.when, size = "small", tone = "muted" } } },
			ui.text { chat.reply, class = "past-reply", size = "small", tone = "muted", lines = 1 } },
	}
end

local function side(on: string, drop: string?): any
	local function place(icon: string, name: string, unread: number): any
		local here = on == name
		return ui.row { height = 30, shrink = false, align = "center", msg = "x",
			style = { padding = { 0, 8 }, radius = 7, gap = 8, background = if drop == name then "accent/20" elseif here then "secondary" else nil, border = if drop == name then "all" else nil, border_color = "accent" },
			ui.icon { name = icon :: any, size = "small", tone = if here or drop == name then "accent" else "muted" },
			ui.text { name, truncate = true }, ui.spacer(),
			unread > 0 and ui.text { tostring(unread), size = "small", tone = if here then "accent" else "muted" },
			unread < 0 and box(7, 7, "accent", 4) }
	end
	return ui.column { width = 176, shrink = false, style = { padding = { 6, 8, 12, 8 }, gap = 2, border = "right", border_color = "border" },
		place("clock", "Recent", 2), place("star", "Favorites", 0),
		ui.row { height = 28, shrink = false, align = "end", style = { padding = { 0, 8 } }, small "Folders", ui.spacer(), ui.icon { name = "plus", size = "small", tone = "muted" } },
		place("folder", "Home", 0), place("folder", "Travel", 0), place("folder", "Work", 1),
		ui.spacer(),
		place("sparkles", "Examples", -1) }
end

local function search_line(text: string?, scope: string): any
	return ui.row { shrink = false, align = "center", gap = "small", style = { padding = { 6, 16, 8, 16 } },
		ui.row { grow = true, height = 34, align = "center", style = { gap = 8, padding = { 0, 10 }, radius = 10, border = "all", border_color = if text then "accent" else "border", background = "card" },
			ui.icon { name = "search", size = "small", tone = "muted" },
			ui.text { text or scope, tone = if text then nil else "muted" }, ui.spacer(),
			ui.text { if text then "esc" else "⌘F", size = "small", tone = "muted" } },
		icon_button { icon = "check-check", tooltip = "Mark all as read", msg = "x" } }
end

local function wide(title: string, badge: any, rail_: any, ...: any): any
	return frame(860, 560, bar(title, badge, true), ui.row { grow = true, gap = "none", rail_, ui.column { grow = true, gap = "none", style = { clip = true }, ... } })
end

local function day(name: string): any
	return ui.row { shrink = false, style = { padding = { 8, 10, 2, 10 } }, small(name) }
end

local function recent(): any
	local children: { any } = {}
	for _, group in RECENT do
		table.insert(children, day(group.day))
		for _, chat in group.chats do table.insert(children, dated(chat)) end
	end
	return wide("Earlier chats", 2, side "Recent", search_line(nil, "Search all chats"), list(table.unpack(children)))
end

local function first_launch(): any
	local function line(first: number): any
		return ui.row { shrink = false, style = { gap = 11 }, card(EXAMPLES[first]), card(EXAMPLES[first + 1]), card(EXAMPLES[first + 2]) }
	end
	return wide("Earlier chats", "dot",
		ui.column { width = 176, shrink = false, style = { padding = { 6, 8, 12, 8 }, gap = 2, border = "right", border_color = "border" },
			ui.row { height = 30, shrink = false, align = "center", style = { padding = { 0, 8 }, gap = 8 }, ui.icon { name = "clock", size = "small", tone = "muted" }, ui.text "Recent" },
			ui.row { height = 30, shrink = false, align = "center", style = { padding = { 0, 8 }, gap = 8 }, ui.icon { name = "star", size = "small", tone = "muted" }, ui.text "Favorites" },
			ui.spacer(),
			ui.row { height = 30, shrink = false, align = "center", style = { padding = { 0, 8 }, gap = 8, radius = 7, background = "secondary" }, ui.icon { name = "sparkles", size = "small", tone = "accent" }, ui.text "Examples", ui.spacer(), ui.text { "6", size = "small", tone = "accent" } } },
		ui.column { grow = true, style = { padding = { 12, 20 }, gap = 14 },
			ui.row { shrink = false, align = "center", gap = "small",
				ui.column { grow = true, gap = "none", ui.text { "Examples", size = "large", weight = "semibold" }, small "Open one and try it. Nothing here uses your agent until you ask." },
				icon_button { icon = "check-check", size = "small", tooltip = "Mark all as read", msg = "x" },
				icon_button { icon = "ellipsis", size = "small", tooltip = "Hide examples", msg = "x" } },
			line(1), line(4) })
end

local function searching(): any
	local function hit(icon: string, title: string, place: string, when: string, before: string, found: string, after: string, first: boolean?): any
		return ui.row { class = "past-row", shrink = false, align = "start", selected = first == true, msg = "x",
			ui.row { width = 22, height = 24, shrink = false, justify = "center", align = "center", ui.icon { name = icon :: any, tone = "accent" } },
			ui.column { grow = true, gap = "none",
				ui.row { height = 24, align = "center", gap = "small", ui.text { title, truncate = true }, ui.spacer(),
					ui.text { place, size = "small", tone = "muted", style = { background = "secondary", radius = 5, padding = { 1, 6 } } },
					ui.row { width = 62, shrink = false, justify = "end", ui.text { when, size = "small", tone = "muted" } } },
				ui.row { gap = "none", align = "center",
					ui.text { before, size = "small", tone = "muted" },
					ui.text { found, size = "small", weight = "semibold", style = { background = "warning/30", radius = 3, padding = { 0, 2 } } },
					ui.text { after, size = "small", tone = "muted", truncate = true } } } }
	end
	return wide("Earlier chats", 2, side "Recent", search_line("insul", ""),
		ui.row { shrink = false, align = "center", gap = "small", style = { padding = { 0, 20, 4, 20 } }, small "4 chats, newest first", ui.spacer(), ui.text { "↑↓ to move, ↩ to open", size = "small", tone = "muted" } },
		list(
			hit("message-square", "Is a heat pump worth it here?", "No folder", "14:20", "Yes, if your roof ", "insulation", " is done first. I compared both over ten years.", true),
			hit("table", "Renovation budget", "Home", "Oct 12", "Moved €4,200 from the kitchen to ", "insulation", " and windows."),
			hit("list-checks", "Questions for the builder", "Home", "Mar 3", "You: ask which ", "insulation", " he would put behind the stairs"),
			hit("map", "Cabin weekend in the Jura", "Travel", "Jan 2025", "The hut has no ", "insulation", ", so take the warmer bags.")))
end

local function moving(): any
	local children: { any } = { day "Today" }
	for index, chat in RECENT[1].chats do table.insert(children, dated(chat, index == 2)) end
	table.insert(children, day "Yesterday")
	for _, chat in RECENT[2].chats do table.insert(children, dated(chat)) end
	local shown = wide("Earlier chats", 2, side("Recent", "Home"), search_line(nil, "Search all chats"), list(table.unpack(children)))
	return ui.column { width = 860, height = 560, shrink = false, gap = "none", shown,
		ui.row { float = { top = 158, left = 96 }, hug = true, gap = "small", align = "center", style = { background = "card", border = "all", border_color = "border", radius = 8, padding = { 6, 10 }, shadow = "0 6px 20px #00000033" }, ui.icon { name = "message-square", size = "small", tone = "muted" }, ui.text { "Is a heat pump worth it here?", size = "small" } },
		ui.column { width = 200, float = { top = 214, right = 20 }, style = { background = "card", border = "all", border_color = "border", radius = 10, padding = 4, shadow = "0 8px 30px #00000026" }, menu { items = {
			{ id = "read", label = "Mark as read", icon = "check" },
			{ id = "star", label = "Add to favorites", icon = "star" },
			{ id = "move", label = "Move to", icon = "folder", detail = "›" },
			"separator",
			{ id = "delete", label = "Delete", icon = "trash-2", danger = true },
		} } } }
end

local function keeping(): any
	local function line(label: string, detail: string, value: any): any
		return ui.row { shrink = false, align = "center", gap = "normal", style = { padding = { 12, 0 }, border = "bottom", border_color = "border" }, ui.column { grow = true, gap = "none", ui.text { label, weight = "medium" }, small(detail) }, value }
	end
	local function pick(text: string): any
		return ui.row { hug = true, shrink = false, align = "center", gap = "small", msg = "x", style = { border = "all", border_color = "border", radius = 8, padding = { 5, 10 } }, ui.text(text), ui.icon { name = "chevron-down", size = "small", tone = "muted" } }
	end
	return frame(560, 420,
		ui.row { height = 40, shrink = false, align = "center", style = { padding = { 0, 14 } }, ui.row { width = 76, shrink = false, style = { gap = 8 }, light "#ff5f57", light "#febc2e", light "#28c840" }, ui.spacer(), ui.text { "Settings", size = "small", tone = "muted" }, ui.spacer(), ui.row { width = 76 } },
		ui.column { grow = true, gap = "none", style = { padding = { 4, 24 } },
			line("Delete old chats", "Counted from the last message in each.", pick "After 90 days"),
			line("Always keep favorites", "However old they are.", ui.row { hug = true, switch { on = true, msg = "x" } }),
			line("Always keep chats in folders", "Only chats you never filed are deleted.", ui.row { hug = true, switch { on = true, msg = "x" } }),
			line("Show examples", "A folder of chats to try.", ui.row { hug = true, switch { on = true, msg = "x" } }),
			ui.column { shrink = false, style = { margin = { 16, 0, 0, 0 }, padding = 12, gap = 8, radius = 10, background = "warning/12" },
				ui.text { "12 chats are older than 90 days and would be deleted now.", size = "small", wrap = true },
				ui.row { gap = "small", ui.button { "Review Them", small = true, variant = "outline", msg = "x" }, ui.button { "Delete 12 Chats", small = true, variant = "danger", msg = "x" }, ui.button { "Cancel", small = true, variant = "ghost", msg = "x" } } } })
end

return {
	ask = "Simple: folders, unread chats and an Examples folder",
	width = 700,
	variants = {
		{ name = "List: now", note = "Today's Earlier chats, for comparison: one flat list, nothing marks what is new.", body = now },
		{ name = "List: folders in place", note = "Folders fold open inside the one list; blue dots mark unread. New folder and Mark all as read sit by the search. The smallest change.", height = 632, body = sections },
		{ name = "List: folder rail", note = "Folders on the left, as in Mail. Best with many folders; costs 164 px and looks heavy with only Examples in it.", body = rail },
		{ name = "List: example gallery", note = "First launch: Examples as pictures, so people see what Simple builds before a click. Needs a picture per example.", body = gallery },
		{ name = "Launcher: count badge", note = "Your idea as asked: the number of unread chats on the history button. Clear, but six looks like a backlog.", height = 200, body = function() return launcher(6, false) end },
		{ name = "Launcher: dot and a button", note = "A quiet dot, plus a first-launch button that says what is there. The button goes once an example was opened.", height = 200, body = function() return launcher("dot", true) end },
		{ name = "An example, opened", note = "A real, clickable window. It ends on a next step: the same thing with your own details, in a new chat.", width = 1120, height = 720, body = opened },
		{ name = "Filing a chat", note = "The ⋯ (or right-click) menu of a row. It takes the place of the trash button on every row; dragging onto a folder works too.", body = filing },
		{ name = "C2: recent first", note = "C, with every chat by date in Recent and its folder as a tag. Folders narrow the list; they never hide what is new.", width = 880, height = 580, body = recent },
		{ name = "C2: first launch", note = "D inside C: with no chats yet, it opens on Examples. No folder headings until there is a folder.", width = 880, height = 580, body = first_launch },
		{ name = "C2: search", note = "Results as you type, in every message of every chat, with the words around the match.", width = 880, height = 580, body = searching },
		{ name = "C2: moving a chat", note = "H inside C: drag onto a folder, or use the row's menu. Both are drawn here at once.", width = 880, height = 580, body = moving },
		{ name = "Settings: how long to keep", note = "Never by default. Picking a limit says what it would delete before it does.", width = 580, height = 440, body = keeping },
	},
}
