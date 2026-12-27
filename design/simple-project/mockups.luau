-- Mockups for a project page in Simple: a folder of chats with one goal, a
-- main chat that hands work to the others, and a page its agent builds.
-- Draw with Simple's look (copy apps/simple/style.luau into an empty DIR):
--   moonframe --user DIR mockup page design/simple-project/mockups.luau
local decision_card = use "decision-card"
local icon_button = use "icon-button"

local W, H = 1200, 780

local function line(vertical: boolean?): any
	return ui.row { width = if vertical then 1 else nil, height = if vertical then nil else 1, shrink = false, style = { background = "border" } }
end
local function muted(text: string): any
	return ui.text { text, size = "small", tone = "muted", truncate = true }
end
local function heading(text: string, count: number?): any
	return ui.row {
		gap = "small", align = "center", shrink = false,
		ui.text { text, weight = "semibold" },
		count ~= nil and muted(tostring(count)),
	}
end
local function card(children: { any }, padding: number?): any
	children.shrink = false
	children.style = { background = "card", border = "all", border_color = "border", radius = 12, padding = padding or 14 }
	return ui.column(children)
end

-- The app's window -----------------------------------------------------------

local function lights(): any
	local function dot(color: string): any
		return ui.row { width = 12, height = 12, shrink = false, style = { background = color, radius = 999 } }
	end
	return ui.row { gap = "small", shrink = false, align = "center", dot "#ff5f57", dot "#febc2e", dot "#28c840" }
end
local function window(body: any): any
	return ui.column {
		width = W, height = H, gap = "none",
		style = { background = "background", border = "all", border_color = "border", radius = 12 },
		ui.row {
			height = 40, shrink = false, align = "center", gap = "small", style = { padding = { 0, 10, 0, 14 } },
			lights(),
			ui.spacer(),
			ui.icon { name = "folder", size = "small", tone = "muted" },
			ui.text { "Kitchen renovation", size = "small", weight = "medium" },
			ui.spacer(),
			icon_button { icon = "history", size = "small", msg = "x" },
			icon_button { icon = "square-pen", size = "small", msg = "x" },
		},
		line(),
		body,
	}
end

-- The project ----------------------------------------------------------------

type Thread = { name: string, state: string, says: string, age: string, made: { { string } }?, checked: string? }

local QUOTES: Thread = { name = "Fitter quotes", state = "waiting", says = "Three quotes in. Which fitter should I book?", age = "4 min", made = { { "table", "Quotes compared" } } }
local TILES: Thread = { name = "Tiles and worktop", state = "working", says = "Checking delivery dates at two shops", age = "now", made = { { "image", "Samples" } } }
local PERMIT: Thread = { name = "Building permit", state = "done", says = "No permit needed for this work", age = "1 h", made = { { "file-text", "Rules that apply" } }, checked = "Checked on the city's own page" }
local BUDGET: Thread = { name = "Budget", state = "done", says = "€870 left once the worktop is ordered", age = "2 h", made = { { "chart-column", "Budget" } }, checked = "Adds up with the 9 receipts" }

local LOOK: { [string]: { icon: string, tone: string } } = {
	waiting = { icon = "circle-help", tone = "accent" },
	working = { icon = "loader-circle", tone = "muted" },
	done = { icon = "circle-check", tone = "success" },
}

local function chip(made: { string }): any
	return ui.row {
		gap = "small", align = "center", shrink = false,
		style = { border = "all", border_color = "border", radius = 8, padding = { 3, 8 }, background = "background" },
		ui.icon { name = made[1] :: any, size = "small", tone = "muted" },
		ui.text { made[2], size = "small" },
	}
end
local function chips(thread: Thread): any
	local row: { any } = { gap = "small", shrink = false }
	for _, made in thread.made or {} do
		table.insert(row, chip(made))
	end
	return ui.row(row)
end
local function proof(thread: Thread): any
	return thread.checked ~= nil and ui.row {
		gap = "small", align = "center", shrink = false,
		ui.icon { name = "check-check", size = "small", tone = "success" },
		muted(thread.checked :: string),
	}
end

-- A thread as a row: its state, what it last said, what it made, and for a
-- finished one what proves it.
local function thread_row(thread: Thread, plain: boolean?): any
	local look = LOOK[thread.state]
	return ui.row {
		gap = "normal", align = "start", shrink = false, style = { padding = { 9, 0 } },
		ui.row { height = 20, align = "center", shrink = false, ui.icon { name = look.icon :: any, size = "small", tone = look.tone :: any } },
		ui.column {
			grow = true, width = 0, gap = "small",
			ui.row { gap = "small", align = "center", ui.text { thread.name, weight = "medium", truncate = true }, ui.spacer(), muted(thread.age) },
			muted(thread.says),
			not plain and ui.row { gap = "normal", align = "center", shrink = false, chips(thread), proof(thread) },
		},
	}
end

local function decision(id: string): any
	return decision_card {
		id = id,
		question = "Which fitter should I book?",
		from = "Fitter quotes",
		age = "4 min ago",
		why = "Moreau is €400 more, but can start on 11 January and includes the plumbing.",
		options = {
			{ id = "moreau", label = "Moreau · €5,150", primary = true },
			{ id = "atelier", label = "Atelier 9 · €4,750" },
			{ id = "later", label = "Not yet" },
		},
	}
end

local function bar(name: string, spent: string, part: number, width: number): any
	return ui.column {
		gap = "small", shrink = false,
		ui.row { ui.text { name, size = "small" }, ui.spacer(), muted(spent) },
		ui.row {
			width = width, height = 6, shrink = false, gap = "none", style = { background = "muted-foreground/20", radius = 3 },
			ui.row { width = math.floor(width * part), height = 6, shrink = false, style = { background = "accent", radius = 3 } },
		},
	}
end
local function budget(width: number): any
	return card {
		gap = "normal",
		ui.row { align = "center", ui.text { "Budget", weight = "semibold" }, ui.spacer(), muted "€11,130 of €12,000" },
		bar("Fitting", "€5,150 of €5,500", 0.94, width - 30),
		bar("Cabinets", "€4,200 of €4,200", 1, width - 30),
		bar("Tiles and worktop", "€1,780 of €2,300", 0.77, width - 30),
	}
end

local STEPS = {
	{ "Cabinets ordered", "18 Dec", "done" },
	{ "Fitter starts", "11 Jan", "waiting" },
	{ "Tiles arrive", "14 Jan", "working" },
	{ "Worktop fitted", "21 Jan", "next" },
	{ "First dinner", "23 Jan", "next" },
}
local function step_color(state: string): string
	return if state == "done" then "success" elseif state == "next" then "muted-foreground/40" elseif state == "waiting" then "warning" else "accent"
end
local function plan_down(): any
	local out: { any } = { gap = "normal", ui.text { "Plan", weight = "semibold" } }
	for _, step in STEPS do
		table.insert(out, ui.row {
			gap = "normal", align = "center", shrink = false,
			ui.row { width = 8, height = 8, shrink = false, style = { background = step_color(step[3]), radius = 999 } },
			ui.text { step[1], size = "small" }, ui.spacer(), muted(step[2]),
		})
	end
	return card(out)
end
local function plan_across(): any
	local row: { any } = { gap = "small", shrink = false }
	for _, step in STEPS do
		table.insert(row, ui.column {
			grow = true, width = 0, gap = "small",
			ui.row { height = 4, shrink = false, style = { background = step_color(step[3]), radius = 2 } },
			ui.text { step[1], size = "small", truncate = true }, muted(step[2]),
		})
	end
	return card { gap = "normal", ui.text { "Plan", weight = "semibold" }, ui.row(row) }
end

-- The main chat --------------------------------------------------------------

local function bubble(text: string): any
	return ui.row { shrink = false, justify = "end", ui.row { style = { background = "secondary", radius = 14, padding = { 8, 12 } }, ui.text { text, wrap = true } } }
end
local function says(text: string): any
	return ui.text { text, wrap = true }
end
-- What a thread reported, folded to a line that opens it.
local function report(thread: Thread): any
	local look = LOOK[thread.state]
	return ui.row {
		gap = "small", align = "center", shrink = false, style = { background = "secondary/60", radius = 8, padding = { 6, 10 } },
		ui.icon { name = look.icon :: any, size = "small", tone = look.tone :: any },
		ui.text { thread.name, size = "small", weight = "medium" },
		ui.row { grow = true, width = 0, muted(thread.says) },
		ui.icon { name = "chevron-right", size = "small", tone = "muted" },
	}
end
local function box(placeholder: string): any
	return ui.row {
		shrink = false, align = "center", gap = "small",
		style = { background = "card", border = "all", border_color = "border", radius = 16, padding = { 12, 14 } },
		ui.icon { name = "plus", size = "small", tone = "muted" },
		ui.text { placeholder, tone = "muted", truncate = true }, ui.spacer(),
		ui.icon { name = "arrow-up", size = "small", tone = "muted" },
	}
end
local function chat(width: number): any
	return ui.column {
		width = width, shrink = false, gap = "large", style = { padding = 18 },
		ui.spacer(),
		bubble "Can we be cooking by the end of January?",
		says "Yes, if the fitter is booked this week. I split the work into four chats:",
		ui.column { gap = "small", shrink = false, report(PERMIT), report(BUDGET), report(TILES), report(QUOTES) },
		says "One thing waits for you: the fitter. Everything after 11 January hangs on it.",
		box "Message Kitchen renovation",
	}
end

-- A: the main chat, and the project's page beside it --------------------------

local function beside(): any
	return window(ui.row {
		grow = true, gap = "none",
		chat(450), line(true),
		ui.column {
			grow = true, width = 0, gap = "large", style = { padding = 20, background = "secondary/40" },
			ui.column { shrink = false, decision "mockup-a" },
			ui.row {
				gap = "normal", align = "start", shrink = false,
				ui.column { width = 340, shrink = false, budget(340) },
				ui.column { grow = true, width = 0, plan_down() },
			},
			ui.column {
				gap = "none", shrink = false,
				heading("Other chats", 3),
				thread_row(TILES), line(), thread_row(PERMIT), line(), thread_row(BUDGET),
			},
		},
	})
end

-- B: the page is the project; the chat is a box under it ----------------------

local function page_first(): any
	local function tile(thread: Thread): any
		local look = LOOK[thread.state]
		return ui.column {
			grow = true, width = 0, gap = "small", shrink = false,
			style = { background = "card", border = "all", border_color = "border", radius = 12, padding = 12 },
			ui.row { gap = "small", align = "center", ui.icon { name = look.icon :: any, size = "small", tone = look.tone :: any }, ui.text { thread.name, size = "small", weight = "medium", truncate = true } },
			muted(thread.says),
			chips(thread),
		}
	end
	return window(ui.column {
		grow = true, align = "center", gap = "none",
		ui.column {
			width = 940, grow = true, gap = "large", style = { padding = { 26, 0, 18, 0 } },
			ui.row {
				align = "end", shrink = false,
				ui.column { gap = "small", ui.text { "Kitchen renovation", size = "title", weight = "semibold" }, ui.text { "On track for 23 January, if the fitter is booked this week.", tone = "muted" } },
				ui.spacer(),
				ui.button { "Open the chat", icon = "message-circle", variant = "outline", msg = "x" },
			},
			decision "mockup-b",
			plan_across(),
			ui.row {
				gap = "large", align = "start", shrink = false,
				ui.column { width = 460, shrink = false, budget(460) },
				ui.column { grow = true, width = 0, gap = "normal", ui.row { gap = "normal", tile(TILES) }, ui.row { gap = "normal", tile(PERMIT) } },
			},
			ui.spacer(),
			box "Ask about the kitchen, or change this page",
		},
	})
end

-- C: the project's chats down the left, one open in the middle ----------------

local function threads_left(): any
	local function side(thread: Thread, on: boolean?): any
		local look = LOOK[thread.state]
		return ui.row {
			gap = "small", align = "start", shrink = false, style = { radius = 8, padding = { 8, 10 }, background = if on then "secondary" else nil },
			ui.row { height = 20, align = "center", shrink = false, ui.icon { name = look.icon :: any, size = "small", tone = look.tone :: any } },
			ui.column { grow = true, width = 0, gap = "none", ui.text { thread.name, weight = if on then "semibold" else "normal", truncate = true }, muted(thread.says) },
		}
	end
	return window(ui.row {
		grow = true, gap = "none",
		ui.column {
			width = 260, shrink = false, gap = "small", style = { padding = 10, background = "secondary/50" },
			ui.row {
				gap = "small", align = "center", shrink = false, style = { padding = { 8, 10 } },
				ui.icon { name = "message-circle", size = "small", tone = "muted" }, ui.text { "Main chat" },
			},
			line(),
			ui.row { shrink = false, style = { padding = { 6, 10, 0, 10 } }, muted "Waiting for you" },
			side(QUOTES, true),
			ui.row { shrink = false, style = { padding = { 6, 10, 0, 10 } }, muted "Working" },
			side(TILES),
			ui.row { shrink = false, style = { padding = { 6, 10, 0, 10 } }, muted "Done" },
			side(PERMIT), side(BUDGET),
			ui.spacer(),
			ui.row { gap = "small", align = "center", shrink = false, style = { padding = { 8, 10 } }, ui.icon { name = "plus", size = "small", tone = "muted" }, muted "New chat in this project" },
		},
		line(true),
		ui.column {
			grow = true, width = 0, gap = "large", style = { padding = 20 },
			ui.row { align = "center", shrink = false, ui.text { "Fitter quotes", weight = "semibold", size = "large" }, ui.spacer(), muted "Started by the main chat" },
			ui.spacer(),
			ui.row { shrink = false, style = { background = "secondary/60", radius = 8, padding = { 8, 12 } }, ui.text { "Task: get three quotes for fitting the cabinets, with a start date in January.", size = "small", tone = "muted", wrap = true } },
			says "All three answered. Dubois can't start before March, so I left it out.",
			decision "mockup-c",
			box "Message Fitter quotes",
		},
		line(true),
		ui.column { width = 310, shrink = false, gap = "normal", style = { padding = 14, background = "secondary/40" }, plan_down(), budget(282) },
	})
end

-- D: a board, by who has the next move ----------------------------------------

local function board(): any
	local function column(title: string, count: number, children: { any }): any
		local out: { any } = { grow = true, width = 0, gap = "normal", style = { background = "secondary/60", radius = 14, padding = 12 }, heading(title, count) }
		for _, child in children do
			table.insert(out, child)
		end
		return ui.column(out)
	end
	local function piece(thread: Thread, action: string?): any
		return card {
			gap = "small",
			ui.row { align = "center", ui.text { thread.name, weight = "medium" }, ui.spacer(), muted(thread.age) },
			ui.text { thread.says, size = "small", wrap = true },
			proof(thread),
			chips(thread),
			action ~= nil and ui.row { shrink = false, ui.spacer(), ui.button { action :: string, small = true, variant = "outline", msg = "x" } },
		}
	end
	local function planned(name: string, after: string): any
		return ui.column {
			shrink = false, gap = "small", style = { border = "all", border_color = "border", radius = 12, padding = 14 },
			ui.text { name, tone = "muted" }, muted(after),
		}
	end
	return window(ui.column {
		grow = true, gap = "large", style = { padding = 18 },
		ui.row {
			grow = true, gap = "normal", align = "stretch",
			column("Your move", 1, { decision "mockup-d" }),
			column("Working", 1, { piece(TILES), planned("Order the worktop", "Starts after Tiles and worktop"), planned("Tell the neighbours", "Starts once a fitter is booked") }),
			column("Done, to look over", 2, { piece(PERMIT, "Looks good"), piece(BUDGET, "Looks good") }),
		},
		ui.row { shrink = false, gap = "none", justify = "center", ui.column { width = 700, box "Add work, or ask about the kitchen" } },
	})
end

return {
	ask = "a project page in Simple",
	width = W,
	height = H,
	variants = {
		{ name = "Chat and page", note = "The main chat stays in view, the project's page beside it. Closest to Simple today; the page gets just over half the width.", body = beside() },
		{ name = "Page first", note = "The agent's page is the project, with the chat one click away. Calmest to come back to; hides the conversation.", body = page_first() },
		{ name = "Chats on the left", note = "Every chat of the project in a list, one open. Best for following the work; three columns, so the least simple.", body = threads_left() },
		{ name = "Board", note = "Sorted by whose move it is, with work not started yet. Clear with many chats; empty with one or two.", body = board() },
	},
}
