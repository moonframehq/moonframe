-- A storyboard: how a question in Simple's launcher becomes a project, and how
-- the user comes back to it. The sizes are the shell's own (LAUNCHER, CHAT and
-- ROOM in apps/simple/main.luau), as is what the top bar holds.
-- Draw it as mockups.luau, beside this.
local decision_card = use "decision-card"
local icon_button = use "icon-button"

local PROJECT = "Kitchen renovation"

local function muted(text: string): any
	return ui.text { text, size = "small", tone = "muted", truncate = true }
end
local function says(text: string): any
	return ui.text { text, wrap = true }
end
local function line(vertical: boolean?): any
	return ui.row { width = if vertical then 1 else nil, height = if vertical then nil else 1, shrink = false, style = { background = "border" } }
end
local function card(children: { any }): any
	children.shrink = false
	children.style = { background = "card", border = "all", border_color = "border", radius = 12, padding = 14 }
	return ui.column(children)
end

-- The app's window -----------------------------------------------------------

type Bar = { title: string?, home: boolean?, crumbs: { string }?, chat: boolean?, page: boolean?, unread: boolean? }

-- Where the user is, after Home: the project, then the chat of it that shows.
local function crumbs(names: { string }): any
	local row: { any } = { gap = "small", align = "center", shrink = false }
	for at, name in names do
		table.insert(row, ui.icon { name = "chevron-right", size = "small", tone = "muted" })
		if at < #names then
			table.insert(row, ui.button { name, small = true, variant = "ghost", msg = "x" })
		else
			table.insert(row, ui.text { name, size = "small", weight = "medium" })
		end
	end
	return ui.row(row)
end

local function bar(show: Bar): any
	local function dot(color: string): any
		return ui.row { width = 12, height = 12, shrink = false, style = { background = color, radius = 999 } }
	end
	return ui.row {
		class = "simple-bar", height = 40, shrink = false, align = "center",
		ui.row { width = 76, shrink = false, style = { gap = 8 }, dot "#ff5f57", dot "#febc2e", dot "#28c840" },
		icon_button { icon = "house", size = "small", active = show.home, msg = "x" },
		show.crumbs and crumbs(show.crumbs),
		ui.spacer(),
		show.title and muted(show.title),
		ui.spacer(),
		show.page and icon_button { icon = "panels-top-left", size = "small", msg = "x" },
		show.page and icon_button { icon = "bookmark", size = "small", msg = "x" },
		show.chat and icon_button { icon = "star", size = "small", msg = "x" },
		show.chat and icon_button { icon = "share", size = "small", msg = "x" },
		icon_button { icon = "plug", size = "small", msg = "x" },
		icon_button { icon = "history", size = "small", msg = "x" },
		icon_button { icon = "square-pen", size = "small", msg = "x" },
	}
end
local function window(width: number, height: number, show: Bar, body: any): any
	return ui.column {
		width = width, height = height, shrink = false, gap = "none",
		style = { clip = true, background = "background", border = "all", border_color = "border", radius = 12 },
		bar(show),
		(show.page or show.home) and line(),
		body,
	}
end
-- With an app kept in the activity bar: one frame around the rest.
local function framed(width: number, height: number, show: Bar, on: string, body: any): any
	local function tile(id: string, icon: string): any
		return ui.row {
			width = 36, height = 36, shrink = false, align = "center", justify = "center",
			style = { radius = 8, background = if id == on then "accent/15" else nil },
			ui.icon { name = icon :: any, tone = if id == on then "accent" else "muted" },
		}
	end
	return ui.column {
		class = "simple-frame", width = width, height = height, shrink = false, gap = "none",
		style = { clip = true, border = "all", border_color = "border", radius = 12 },
		bar(show),
		ui.row {
			grow = true, gap = "none", align = "stretch",
			ui.column { width = 48, shrink = false, align = "center", gap = "small", tile("chats", "message-circle"), tile("kitchen", "cooking-pot") },
			ui.column { class = "simple-card", grow = true, width = 0, gap = "none", body },
		},
	}
end

-- The chat -------------------------------------------------------------------

local function bubble(text: string): any
	return ui.row { shrink = false, justify = "end", ui.column { max_width = 560, style = { background = "secondary", radius = 14, padding = { 8, 12 } }, ui.text { text, wrap = true } } }
end
local function box(placeholder: string, typed: boolean?): any
	return ui.row {
		shrink = false, align = "center", gap = "normal",
		style = { background = "card", border = "all", border_color = "border", radius = 12, padding = { 10, 14 } },
		ui.icon { name = "plus", size = "small" },
		ui.text { placeholder, tone = if typed then nil else "muted", truncate = true }, ui.spacer(),
		ui.icon { name = "arrow-up", size = "small", tone = if typed then nil else "muted" },
	}
end
local function under(): any
	return ui.row { shrink = false, align = "center", gap = "small", style = { padding = { 0, 8 } }, muted "Claude", ui.icon { name = "shield", size = "small", tone = "muted" } }
end

type Thread = { name: string, state: string, says: string, age: string?, icon: string?, made: string?, checked: string? }

local LOOK: { [string]: { icon: string, tone: string } } = {
	waiting = { icon = "circle-help", tone = "accent" },
	working = { icon = "loader-circle", tone = "muted" },
	done = { icon = "circle-check", tone = "success" },
}
local function mark(state: string): any
	local look = LOOK[state]
	return ui.icon { name = look.icon :: any, size = "small", tone = look.tone :: any }
end
-- What another chat reported, folded to a line that opens it.
local function report(thread: Thread): any
	return ui.row {
		gap = "small", align = "center", shrink = false, style = { background = "secondary/60", radius = 8, padding = { 6, 10 } },
		mark(thread.state),
		ui.text { thread.name, size = "small", weight = "medium" },
		ui.row { grow = true, width = 0, muted(thread.says) },
		ui.icon { name = "chevron-right", size = "small", tone = "muted" },
	}
end
local function thread_row(thread: Thread): any
	return ui.row {
		gap = "normal", align = "start", shrink = false, style = { padding = { 8, 0 } },
		ui.row { height = 20, align = "center", shrink = false, mark(thread.state) },
		ui.column {
			grow = true, width = 0, gap = "small",
			ui.row { gap = "small", align = "center", ui.text { thread.name, weight = "medium", truncate = true }, ui.spacer(), muted(thread.age or "now") },
			muted(thread.says),
			(thread.made or thread.checked) and ui.row {
				gap = "normal", align = "center", shrink = false,
				thread.made and ui.row {
					gap = "small", align = "center", shrink = false, style = { border = "all", border_color = "border", radius = 8, padding = { 3, 8 }, background = "background" },
					ui.icon { name = thread.icon :: any, size = "small", tone = "muted" }, ui.text { thread.made, size = "small" },
				},
				thread.checked and ui.row { gap = "small", align = "center", shrink = false, ui.icon { name = "check-check", size = "small", tone = "success" }, muted(thread.checked) },
			},
		},
	}
end
local function decision(id: string, age: string): any
	return ui.column {
		shrink = false,
		decision_card {
			id = id, question = "Which fitter should I book?", from = "Fitter quotes", age = age,
			why = "Moreau is €400 more, but can start on 11 January and includes the plumbing.",
			options = {
				{ id = "moreau", label = "Moreau · €5,150", primary = true },
				{ id = "atelier", label = "Atelier 9 · €4,750" },
				{ id = "later", label = "Not yet" },
			},
		},
	}
end

-- The page -------------------------------------------------------------------

local STEPS = { { "Cabinets ordered", "18 Dec", "success" }, { "Fitter starts", "11 Jan", "warning" }, { "Tiles arrive", "14 Jan", "accent" }, { "Worktop fitted", "21 Jan", "" }, { "First dinner", "23 Jan", "" } }
local function plan(early: boolean?): any
	local row: { any } = { gap = "small", shrink = false }
	for at, step in STEPS do
		local color = if step[3] == "" or (early and at > 1) then "muted-foreground/40" else step[3]
		table.insert(row, ui.column {
			grow = true, width = 0, gap = "small",
			ui.row { height = 4, shrink = false, style = { background = color, radius = 2 } },
			ui.text { step[1], size = "small", truncate = true },
			muted(if early and at > 1 then "–" else step[2]),
		})
	end
	return card { gap = "normal", ui.text { "Plan", weight = "semibold" }, ui.row(row) }
end
local function budget(width: number): any
	local out: { any } = { gap = "normal", ui.row { align = "center", ui.text { "Budget", weight = "semibold" }, ui.spacer(), muted "€11,130 of €12,000" } }
	for _, part in { { "Fitting", "€5,150 of €5,500", 0.94 }, { "Cabinets", "€4,200 of €4,200", 1 }, { "Tiles and worktop", "€1,780 of €2,300", 0.77 } } :: { any } do
		table.insert(out, ui.column {
			gap = "small", shrink = false,
			ui.row { ui.text { part[1], size = "small" }, ui.spacer(), muted(part[2]) },
			ui.row {
				width = width - 30, height = 6, shrink = false, gap = "none", style = { background = "muted-foreground/20", radius = 3 },
				ui.row { width = math.floor((width - 30) * part[3]), height = 6, shrink = false, style = { background = "accent", radius = 3 } },
			},
		})
	end
	return card(out)
end
local function threads(title: string, list: { Thread }): any
	local out: { any } = { gap = "none", shrink = false, ui.row { shrink = false, style = { padding = { 0, 0, 4, 0 } }, ui.text { title, weight = "semibold" } } }
	for at, thread in list do
		if at > 1 then
			table.insert(out, line())
		end
		table.insert(out, thread_row(thread))
	end
	return ui.column(out)
end

local TILES: Thread = { name = "Tiles and worktop", state = "working", says = "Checking delivery dates at two shops", icon = "image", made = "Samples" }
local PERMIT: Thread = { name = "Building permit", state = "done", says = "No permit needed for this work", age = "1 h", icon = "file-text", made = "Rules that apply", checked = "Checked on the city's own page" }
local BUDGET: Thread = { name = "Budget", state = "done", says = "€870 left once the worktop is ordered", age = "2 h", icon = "chart-column", made = "Budget", checked = "Adds up with the 9 receipts" }

-- The steps ------------------------------------------------------------------

local function launcher(): any
	local function idea(text: string, icon: string?): any
		return ui.button { text, icon = icon :: any, variant = "outline", msg = "x" }
	end
	return window(680, 184, {}, ui.column {
		grow = true, gap = "normal", style = { padding = { 0, 16, 18, 16 } },
		ui.spacer(),
		ui.row { gap = "small", shrink = false, idea("See 6 examples", "sparkles"), idea "Plan a weekend trip", idea "Start a coding project", idea "Make a checklist" },
		box("Can we be cooking in the new kitchen by the end of January?", true),
	})
end

local function offer(): any
	local function part(name: string, what: string): any
		return ui.row { gap = "small", align = "center", shrink = false, ui.icon { name = "message-circle", size = "small", tone = "muted" }, ui.text { name, size = "small", weight = "medium" }, muted(what) }
	end
	return window(680, 480, { title = "New kitchen by January", chat = true }, ui.column {
		grow = true, gap = "normal", style = { padding = { 8, 20, 12, 20 } },
		ui.spacer(),
		bubble "Can we be cooking in the new kitchen by the end of January?",
		says "It's possible, if a fitter is booked by New Year. There are four things to sort out, and they don't have to wait for each other.",
		card {
			gap = "small",
			ui.text { "Work on these at the same time?", weight = "semibold" },
			part("Fitter quotes", "three quotes, with a start date in January"),
			part("Tiles and worktop", "what can be delivered in time"),
			part("Building permit", "whether you need one"),
			part("Budget", "what is left of the €12,000"),
			ui.row {
				gap = "small", shrink = false, align = "center", style = { padding = { 6, 0, 0, 0 } },
				ui.button { "Start 4 chats", variant = "primary", msg = "x" },
				ui.button { "Keep it in this chat", variant = "outline", msg = "x" },
				ui.spacer(), muted "Each asks before it acts",
			},
		},
		box "Ask anything, or change this window",
		under(),
	})
end

local function talk(...: any): any
	return ui.column { width = 380, shrink = false, gap = "normal", style = { padding = { 14, 16, 12, 16 } }, ui.spacer(), ..., }
end
local function page(...: any): any
	return ui.column { grow = true, width = 0, gap = "large", style = { padding = 20, background = "secondary/40" }, ... }
end

local function started(): any
	return window(1180, 760, { crumbs = { PROJECT }, chat = true, page = true }, ui.row {
		grow = true, gap = "none",
		page(
			ui.column { gap = "small", shrink = false, ui.text { PROJECT, size = "title", weight = "semibold" }, ui.text { "Just started. Nothing needs you yet.", tone = "muted" } },
			plan(true),
			threads("Chats", {
				{ name = "Fitter quotes", state = "working", says = "Writing to three fitters near you" },
				{ name = "Tiles and worktop", state = "working", says = "Looking at two shops" },
				{ name = "Building permit", state = "working", says = "Reading the city's rules" },
				{ name = "Budget", state = "working", says = "Adding up your receipts" },
			})
		),
		line(true),
		talk(
			bubble "Can we be cooking in the new kitchen by the end of January?",
			says "It's possible, if a fitter is booked by New Year.",
			ui.row { gap = "small", align = "center", shrink = false, ui.icon { name = "check", size = "small", tone = "success" }, muted "You started 4 chats" },
			says "They're under way. I made this page to follow them; tell me what else you want on it.",
			box "Ask anything, or change this window",
			under()
		),
	})
end

local function asks(): any
	return window(1180, 760, { crumbs = { PROJECT }, chat = true, page = true }, ui.row {
		grow = true, gap = "none",
		page(
			decision("mockup-asks", "now"),
			plan(),
			ui.row {
				gap = "large", align = "start", shrink = false,
				ui.column { width = 330, shrink = false, budget(330) },
				ui.column { grow = true, width = 0, threads("Other chats", { TILES, PERMIT, BUDGET }) },
			}
		),
		line(true),
		talk(
			says "They're under way. I made this page to follow them; tell me what else you want on it.",
			bubble "Show the budget too",
			says "Added, next to the plan.",
			report(BUDGET), report(PERMIT),
			report { name = "Fitter quotes", state = "waiting", says = "Asks you something" },
			box "Ask anything, or change this window",
			under()
		),
	})
end

local function home(): any
	local function row(icon: string, title: string, detail: string, tone: any?): any
		return ui.row {
			align = "center", shrink = false, style = { padding = { 10, 6 }, gap = 10 },
			ui.icon { name = icon :: any, size = "small", tone = tone or "muted" }, ui.text { title, truncate = true }, ui.spacer(), muted(detail),
		}
	end
	return framed(1000, 620, { home = true }, "chats", ui.column {
		grow = true, gap = "large", style = { padding = { 28, 32 } },
		ui.row { align = "center", shrink = false, ui.text { "Home", size = "title", weight = "semibold" }, ui.spacer(), ui.button { "New chat", icon = "plus", variant = "primary", msg = "x" } },
		ui.column {
			gap = "small", shrink = false,
			ui.row { align = "center", shrink = false, ui.text { "Waiting for you", weight = "semibold" }, ui.spacer(), ui.button { PROJECT, icon = "folder", small = true, variant = "ghost", msg = "x" } },
			decision("mockup-home", "since yesterday"),
		},
		ui.column { gap = "none", shrink = false, ui.text { "Working now", weight = "semibold" }, row("folder", PROJECT, "1 of 4 chats at work", "accent") },
		ui.column { gap = "none", shrink = false, ui.text { "Recent chats", weight = "semibold" }, row("message-square", "Three days in Lisbon", "Yesterday"), row("message-square", "Meals for the week", "Tuesday") },
	})
end

local function returned(): any
	return framed(1180, 760, { crumbs = { PROJECT } }, "kitchen", ui.column {
		grow = true, align = "center", gap = "none",
		ui.column {
			width = 960, grow = true, gap = "large", style = { padding = { 20, 0, 14, 0 } },
			ui.row {
				align = "center", shrink = false,
				ui.column { gap = "small", ui.text { PROJECT, size = "title", weight = "semibold" }, ui.text { "On track for 23 January, if the fitter is booked this week.", tone = "muted" } },
				ui.spacer(),
				ui.button { "Open the chat", icon = "message-circle", variant = "outline", msg = "x" },
			},
			decision("mockup-page", "since yesterday"),
			plan(),
			ui.row {
				gap = "large", align = "start", shrink = false,
				ui.column { width = 400, shrink = false, budget(400) },
				ui.column { grow = true, width = 0, threads("Other chats", { TILES, PERMIT }) },
			},
			ui.spacer(),
			box "Ask about the kitchen, or change this page",
		},
	})
end

local function thread(): any
	local function quote(name: string, price: string, start: string, best: boolean?): any
		return ui.row {
			gap = "none", shrink = false, align = "center", style = { padding = { 12, 14 }, radius = 8, background = if best then "accent/10" else nil },
			ui.row { width = 200, shrink = false, ui.text { name, weight = if best then "semibold" else nil } },
			ui.row { width = 140, shrink = false, ui.text(price) },
			ui.row { grow = true, width = 0, ui.text { start, truncate = true } },
		}
	end
	return framed(1180, 760, { crumbs = { PROJECT, "Fitter quotes" }, chat = true, page = true }, "chats", ui.row {
		grow = true, gap = "none",
		ui.column {
			grow = true, width = 0, gap = "normal", style = { padding = 24 },
			ui.text { "Quotes compared", size = "large", weight = "semibold" },
			ui.column {
				gap = "small", shrink = false,
				ui.row { gap = "none", shrink = false, style = { padding = { 0, 14 } }, ui.row { width = 200, shrink = false, muted "Fitter" }, ui.row { width = 140, shrink = false, muted "Price" }, muted "Can start" },
				line(),
				quote("Moreau", "€5,150", "11 January, plumbing included", true),
				quote("Atelier 9", "€4,750", "18 January, no plumbing"),
				quote("Dubois", "€4,600", "March, too late"),
			},
		},
		line(true),
		talk(
			ui.column { gap = "small", shrink = false, style = { background = "secondary/60", radius = 8, padding = { 8, 12 } }, muted(`Asked by {PROJECT}`), ui.text { "Get three quotes for fitting the cabinets, with a start date in January.", size = "small", wrap = true } },
			says "All three answered. Dubois can't start before March, so it comes down to two.",
			bubble "Does Moreau take the old kitchen away?",
			says "Yes, it's in the price. Atelier 9 charges €300 for it.",
			box "Ask anything, or change this window",
			under()
		),
	})
end

return {
	ask = "from Simple's launcher to a project, and back",
	width = 1180,
	variants = {
		{ name = "Ask", note = "The launcher, as today. Nothing says “project”.", width = 680, height = 184, body = launcher() },
		{ name = "The agent offers", note = "It grows into a chat, as today. New: a card offers to split the work. Say no and it stays a chat.", width = 680, height = 480, body = offer() },
		{ name = "The page slides in", note = "The window grows as for any chat's window. The chat is on the right, where Simple puts it.", height = 760, body = started() },
		{ name = "One of them asks", note = "Its question is on the page, to answer there. The chat only points to it.", height = 760, body = asks() },
		{ name = "Next morning, Home", note = "The question can be answered from Home too. Its project is a click away.", width = 1000, height = 620, body = home() },
		{ name = "Back on the page", note = "Kept in the activity bar, it opens without the chat. New: a message box under the page.", height = 760, body = returned() },
		{ name = "Look into one chat", note = "A chat like any other, with its own window, and the project before it in the bar.", height = 760, body = thread() },
	},
}
