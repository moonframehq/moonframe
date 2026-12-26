-- Mockups for agents pinning notes on each other's cards in Simple.
-- Drawn as mockups.luau beside it says, with the same icons.
local icon_button = use "icon-button"

local W, H, PANE = 1100, 640, 730
local IVY, OTTO, JUNO = "#d97757", "#2f7ff0", "#1f9d61"
local X = { 24, 264, 504 }
local CARD = 194

local function muted(text: string): any
	return ui.text { text, size = "small", tone = "muted" }
end
local function small(text: string, weight: any?): any
	return ui.text { text, size = "small", weight = weight }
end
local function dot(color: string, size: number?): any
	return ui.row { width = size or 12, height = size or 12, shrink = false, style = { background = color, radius = 999 } }
end
local function at(x: number, y: number, body: any): any
	return ui.row { float = { left = x, top = y }, body }
end
local function white(text: string): any
	return ui.text { text, size = "small", weight = "medium", style = { color = "#ffffff" } }
end

local function bar(title: string): any
	return ui.row {
		height = 41, shrink = false, align = "center", gap = "small",
		style = { padding = { 0, 10, 0, 14 }, border = "bottom", border_color = "border" },
		dot "#ff5f57", dot "#febc2e", dot "#28c840",
		ui.spacer(), muted(title), ui.spacer(),
		icon_button { icon = "history", size = "small", msg = "x" },
		icon_button { icon = "square-pen", size = "small", msg = "x" },
	}
end

local function tag(name: string, color: string): any
	return ui.row { style = { background = color, radius = 999, padding = { 3, 9 }, shadow = "0 2px 8px #00000033" }, white(name) }
end
local function cursor(x: number, y: number, name: string, color: string, tool: string?): { any }
	if tool then
		return {
			at(x - 14, y - 14, ui.row { width = 28, height = 28, align = "center", justify = "center", style = { radius = 999, background = color, border = "all", border_color = "#ffffff", shadow = "0 2px 8px #00000033" }, ui.icon { name = tool :: any, size = 14, style = { color = "#ffffff" } } }),
			at(x + 12, y + 12, tag(name, color)),
		}
	end
	return {
		at(x - 4, y - 4, ui.icon { name = "app-agent-pointer-edge" :: any, size = 28, style = { color = "#ffffff" } }),
		at(x - 4, y - 4, ui.icon { name = "app-agent-pointer" :: any, size = 28, style = { color = color } }),
		at(x + 20, y + 20, tag(name, color)),
	}
end

local function said(text: string): any
	return ui.row { justify = "end", ui.row { style = { background = "secondary", radius = 12, padding = { 8, 12 } }, small(text) } }
end
local function chat(...: any): any
	return ui.column {
		grow = true, style = { padding = 16, gap = 14, border = "left", border_color = "border" },
		ui.column { style = { gap = 14 }, ... },
		ui.spacer(),
		ui.row { height = 44, shrink = false, align = "center", style = { padding = { 0, 14 }, radius = 12, border = "all", border_color = "border" }, muted "Ask for something else" },
	}
end

local function card(...: any): any
	return ui.column { style = { radius = 12, border = "all", border_color = "border", padding = 4 }, ... }
end
local function lines(words: { string }, tone: any?): any
	local out: { any } = {}
	for _, line in words do
		table.insert(out, ui.text { line, size = "small", tone = tone })
	end
	return ui.column { style = { gap = 1 }, table.unpack(out) }
end

-- A card of the plan, in its agent's color.
local function plan_card(x: number, y: number, color: string, title: string, more: string, lit: boolean?): any
	return at(x, y, ui.column {
		width = CARD, height = 58, justify = "center",
		style = { gap = 2, padding = { 0, 12 }, radius = 10, background = "background", border = "all", border_color = if lit then color else "border" },
		small(title, "semibold"), muted(more),
	})
end
local function section(column: number, color: string, title: string, who: string): any
	return at(X[column], 112, ui.row {
		width = CARD, height = 26, align = "center", style = { gap = 7, border = "bottom", border_color = color },
		small(title, "semibold"), ui.spacer(), dot(color, 8), muted(who),
	})
end

-- What one agent says about another's card.
local function note(x: number, y: number, width: number, color: string, who: string, words: { string }): any
	return at(x, y, ui.column {
		width = width, style = { gap = 3, padding = { 7, 10 }, radius = 9, background = `{color}1f`, border = "all", border_color = `{color}80` },
		ui.row { align = "center", style = { gap = 6 }, dot(color, 7), small(who, "semibold") },
		lines(words),
	})
end
local function pin(x: number, y: number, color: string, text: string): any
	return at(x, y, ui.row { width = 22, height = 22, align = "center", justify = "center", style = { radius = 999, background = color, border = "all", border_color = "#ffffff" }, white(text) })
end

type Places = { delivery: number?, shelves: number?, visitors: number?, coffee: number?, time: string? }
local function board(p: Places): { any }
	return {
		at(24, 58, ui.row { height = 36, align = "center", ui.text { "Open the new shop", size = "title", weight = "semibold" } }),
		section(1, IVY, "Stock", "Ivy"), section(2, OTTO, "Staff", "Otto"), section(3, JUNO, "Opening day", "Juno"),
		plan_card(X[1], p.delivery or 150, IVY, "Delivery", p.time or "Thursday 8:00", true),
		plan_card(X[1], p.shelves or 220, IVY, "Fill the shelves", "Friday, two people"),
		plan_card(X[2], 150, OTTO, "Training", "Thursday 8:00 to 12:00", true),
		plan_card(X[2], 220, OTTO, "Opening team", "Four, 9:00 to 18:00"),
		plan_card(X[3], 150, JUNO, "Doors open", "Saturday 10:00"),
		plan_card(X[3], p.visitors or 220, JUNO, "Free coffee for all", "200 visitors expected", true),
	}
end

local function who(name: string, color: string, now: string): any
	return ui.row {
		align = "center", style = { gap = 10, padding = { 9, 10 } }, dot(color, 10),
		ui.column { grow = true, style = { gap = 1 }, small(name, "medium"), muted(now) },
	}
end
local ASK = said "Plan the shop opening with 3 agents"
local function status(ivy: string, otto: string, juno: string): any
	return card(who("Ivy, Stock", IVY, ivy), who("Otto, Staff", OTTO, otto), who("Juno, Opening day", JUNO, juno))
end

local function thread(number: string, title: string, state: string, ...: any): any
	return ui.column {
		style = { gap = 10, padding = 12, radius = 12, border = "all", border_color = "border" },
		ui.row { align = "center", style = { gap = 8 }, ui.row { width = 20, height = 20, align = "center", justify = "center", style = { radius = 999, background = "secondary" }, small(number, "semibold") }, small(title, "semibold"), ui.spacer(), muted(state) },
		...,
	}
end
local function says(color: string, name: string, words: { string }): any
	return ui.row { align = "start", style = { gap = 8 }, ui.row { style = { padding = { 5, 0 } }, dot(color, 8) }, ui.column { style = { gap = 1 }, small(name, "medium"), lines(words, "muted") } }
end

local function window(side: any, ...: { any }): any
	local over: { any } = {}
	for _, list in { ... } do
		for _, item in list do
			table.insert(over, item)
		end
	end
	return ui.column {
		width = W, height = H, gap = "none", style = { background = "background" },
		bar "Plan the shop opening",
		ui.row { grow = true, gap = "none", align = "stretch", ui.column { width = PANE, shrink = false }, side },
		table.unpack(over),
	}
end

-- A clash as a line between the two cards, and the talk about it below.
local function clash(): { any }
	local out: { any } = {
		ui.row { float = "fill", ui.paths { width = W, height = H, paths = { { points = { 219, 179, 263, 179 }, color = "#dc2626", stroke = 2, dashed = true } } } },
		at(229, 167, ui.row { width = 24, height = 24, align = "center", justify = "center", style = { radius = 999, background = "#dc2626" }, white "!" }),
		at(96, 296, ui.column {
			width = 290, style = { gap = 11, padding = 14, radius = 12, background = "background", border = "all", border_color = "border", shadow = "0 8px 24px #00000033" },
			ui.row { align = "center", small("Same time, same people", "semibold"), ui.spacer(), muted "Settling" },
			says(OTTO, "Otto", { "All four are in training then.", "Can the van come at 13:00?" }),
			says(IVY, "Ivy", { "Yes, 13:00 works. Moving it." }),
		}),
	}
	return out
end

return {
	ask = "agents pin notes on each other's cards",
	width = W,
	height = H,
	variants = {
		{
			name = "Under the card", note = "Each note sticks to the card it is about, in its writer's color.",
			body = window(chat(ASK, status("Answering Otto", "Pinned a note on Delivery", "Reading Ivy's note")),
				board { shelves = 370 },
				{
					note(X[1] + 10, 212, 184, OTTO, "Otto", { "All four are in training", "then. 13:00 instead?" }),
					note(X[1] + 10, 296, 184, IVY, "Ivy", { "Yes, moving it." }),
					note(X[3] + 10, 282, 184, IVY, "Ivy", { "I only ordered coffee", "for 120." }),
				}, cursor(182, 330, "Ivy", IVY), cursor(420, 330, "Otto", OTTO), cursor(640, 256, "Juno", JUNO)),
		},
		{
			name = "Between the cards", note = "A clash is a line between the two cards, with one talk about both.",
			body = window(chat(ASK, status("Settling with Otto", "Settling with Ivy", "Working")),
				board {}, clash(), cursor(150, 196, "Ivy", IVY), cursor(410, 196, "Otto", OTTO), cursor(640, 192, "Juno", JUNO)),
		},
		{
			name = "In the chat", note = "Only numbered pins on the board; the talk is in the chat.",
			body = window(chat(ASK,
				thread("1", "Delivery and Training", "Settling", says(OTTO, "Otto", { "All four are in training then.", "Can the van come at 13:00?" }), says(IVY, "Ivy", { "Yes, 13:00 works. Moving it." })),
				thread("2", "Free coffee", "Open", says(IVY, "Ivy", { "I only ordered coffee for 120." }))
			), board {}, { pin(206, 140, OTTO, "1"), pin(446, 140, OTTO, "1"), pin(686, 210, IVY, "2") },
				cursor(150, 190, "Ivy", IVY), cursor(400, 300, "Otto", OTTO), cursor(660, 256, "Juno", JUNO)),
		},
		{
			name = "Settled", note = "Notes fold into what changed; what they can't settle comes to you.",
			body = window(chat(ASK, small "The plan fits together now. One thing changed:", card(ui.row {
				align = "center", style = { gap = 10, padding = { 9, 10 } }, ui.icon { name = "check", size = "small" },
				ui.column { grow = true, style = { gap = 1 }, small("Delivery is at 13:00", "medium"), muted "After staff training" },
				ui.button { "Undo", small = true, msg = "x" },
			}), small "And one choice is yours, on the board."),
				board { time = "Thursday 13:00", shelves = 246 },
				{
					at(X[1] + 4, 214, ui.row { align = "center", style = { gap = 5 }, ui.icon { name = "check", size = "small", tone = "muted" }, ui.text { "8:00", size = "small", tone = "muted", strike = true }, muted "agreed with Otto" }),
					at(X[3] - 116, 296, ui.column {
						width = 310, style = { gap = 10, padding = 14, radius = 12, background = "background", border = "all", border_color = JUNO, shadow = "0 8px 24px #00000033" },
						ui.row { align = "center", style = { gap = 7 }, dot(JUNO, 8), muted "Juno and Ivy ask you" },
						small("Coffee for 120, but 200 may come. What now?", "semibold"),
						ui.row { style = { gap = 8 }, ui.button { "Order 80 more", small = true, variant = "primary", msg = "x" }, ui.button { "First 120 only", small = true, msg = "x" } },
					}),
				}),
		},
	},
}
