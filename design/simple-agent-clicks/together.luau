-- Mockups for several agents, and several chats, on one UI in Simple.
-- Drawn as mockups.luau beside it says, with the same icons.
local icon_button = use "icon-button"

local W, H, PANE = 1100, 640, 730
local IVY, OTTO, JUNO = "#d97757", "#2f7ff0", "#1f9d61"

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

-- The diagram: groups of boxes at fixed places, and the lines between them.
local BOXES: { { any } } = {
	{ 50, 190, "Cart" }, { 50, 270, "Address" }, { 50, 350, "Review order" },
	{ 290, 190, "Charge card" }, { 290, 270, "Fraud check" }, { 290, 350, "Send receipt" },
	{ 530, 190, "Pick items" }, { 530, 270, "Pack" },
}
local FILL = { "#6366f1", "#f59e0b", "#14b8a6" }

local function diagram(): { any }
	local out: { any } = {}
	for index, box in BOXES do
		local group = if index < 4 then 1 elseif index < 7 then 2 else 3
		table.insert(out, at(box[1], box[2], ui.row {
			width = 150, height = 48, align = "center", justify = "center",
			style = { radius = 10, background = `{FILL[group]}26`, border = "all", border_color = `{FILL[group]}66` },
			small(box[3], "medium"),
		}))
	end
	for index, title in { "Checkout", "Payments", "Shipping" } do
		table.insert(out, at(50 + (index - 1) * 240, 156, small(title, "semibold")))
	end
	local lines: { any } = {}
	for _, x in { 125, 365 } do
		table.insert(lines, { points = { x, 238, x, 268 }, stroke = 1, arrow = "end" })
		table.insert(lines, { points = { x, 318, x, 348 }, stroke = 1, arrow = "end" })
	end
	table.insert(lines, { points = { 605, 238, 605, 268 }, stroke = 1, arrow = "end" })
	table.insert(lines, { points = { 200, 374, 245, 374, 245, 214, 288, 214 }, stroke = 1, radius = 8, arrow = "end" })
	table.insert(lines, { points = { 440, 374, 485, 374, 485, 214, 528, 214 }, stroke = 1, radius = 8, arrow = "end" })
	table.insert(out, 1, ui.row { float = "fill", ui.paths { width = W, height = H, paths = lines } })
	return out
end

-- A part one agent holds: only it writes there, all read it.
local function claim(x: number, h: number, color: string, words: string): { any }
	return {
		at(x, 146, ui.row { width = 182, height = h, style = { radius = 14, border = "all", border_color = color, background = `{color}0d` } }),
		at(x + 1, 147, ui.row { width = 180, height = h - 2, style = { radius = 13, border = "all", border_color = color } }),
		at(x, 146 + h + 6, ui.row { align = "center", style = { gap = 6 }, dot(color, 7), muted(words) }),
	}
end

local function tag(name: string, color: string): any
	return ui.row { style = { background = color, radius = 999, padding = { 3, 9 }, shadow = "0 2px 8px #00000033" }, white(name) }
end
-- An arrow, or a badge with the tool the agent picked.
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

-- Over the diagram: what it is, and who is on it.
local function head(words: string, colors: { string }): any
	local dots: { any } = {}
	for _, color in colors do
		table.insert(dots, dot(color, 12))
	end
	return at(24, 58, ui.row {
		width = PANE - 48, height = 36, align = "center", style = { gap = 12 },
		ui.text { "Order flow", size = "title", weight = "semibold" },
		ui.spacer(),
		ui.row { align = "center", style = { gap = 5 }, table.unpack(dots) },
		muted(words),
	})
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
local function helper(name: string, color: string, job: string, now: string, busy: boolean): any
	return ui.row {
		align = "center", style = { gap = 10, padding = { 9, 10 } },
		dot(color, 10),
		ui.column { grow = true, style = { gap = 1 }, small(`{name}, {job}`, "medium"), muted(now) },
		if busy then icon_button { icon = "square", size = "small", tooltip = "Stop", msg = "x" } else ui.icon { name = "clock", size = "small", tone = "muted" },
	}
end
local function card(...: any): any
	return ui.column { style = { radius = 12, border = "all", border_color = "border", padding = 4 }, ... }
end

local function window(title: string, side: any, ...: { any }): any
	local over = diagram()
	for _, list in { ... } do
		for _, item in list do
			table.insert(over, item)
		end
	end
	return ui.column {
		width = W, height = H, gap = "none", style = { background = "background" },
		bar(title),
		ui.row { grow = true, gap = "none", align = "stretch", ui.column { width = PANE, shrink = false }, side },
		table.unpack(over),
	}
end

local function lesson(): { any }
	local shade, l, t, r, b = "#00000059", 289, 269, 441, 319
	local function block(x: number, y: number, w: number, h: number): any
		return at(x, y, ui.row { width = w, height = h, style = { background = shade } })
	end
	local function ring(out: number): any
		return at(l - out, t - out, ui.row { width = r - l + 2 * out, height = b - t + 2 * out, style = { radius = 10 + out, border = "all", border_color = IVY } })
	end
	return {
		block(0, 41, PANE, t - 41), block(0, b, PANE, H - b), block(0, t, l, b - t), block(r, t, PANE - r, b - t),
		ring(2), ring(3),
		at(220, 336, ui.column {
			width = 300,
			style = { gap = 10, padding = 14, radius = 12, background = "background", border = "all", border_color = "border", shadow = "0 8px 24px #00000040" },
			ui.row { align = "center", dot(IVY, 8), muted "Ivy, step 2 of 3" },
			small("Double-click a box to rename it", "medium"),
			ui.row { align = "center", style = { gap = 6 }, ui.button { "Do it for me", small = true, msg = "x" }, ui.spacer(), ui.button { "Back", small = true, msg = "x" }, ui.button { "Next", small = true, variant = "primary", msg = "x" } },
		}),
	}
end

return {
	ask = "several agents on one UI",
	width = W,
	height = H,
	variants = {
		{
			name = "Three agents", note = "One ask, three helpers, each holding a part.",
			body = window("Design the order flow", chat(
				said "Get 3 agents to finish this diagram",
				small "I split it into three parts:",
				card(
					helper("Ivy", IVY, "Checkout", "Renaming Review order", true),
					helper("Otto", OTTO, "Payments", "Adding a refund path", true),
					helper("Juno", JUNO, "Shipping", "Waiting to change Send receipt", false)
				)
			), { head("3 agents working", { IVY, OTTO, JUNO }) },
				claim(34, 268, IVY, "Ivy is editing"), claim(274, 268, OTTO, "Otto is editing"), claim(514, 188, JUNO, "Juno is editing"),
				cursor(150, 376, "Ivy", IVY), cursor(425, 300, "Otto", OTTO, "pencil"), cursor(650, 216, "Juno", JUNO, "hand")),
		},
		{
			name = "Second chat joins", note = "A new chat opens the same live diagram.",
			body = window("Add returns", chat(
				said "Open the order flow and add returns",
				card(ui.row {
					align = "center", style = { gap = 10, padding = { 9, 10 } },
					ui.icon { name = "workflow", size = "small" },
					ui.column { grow = true, style = { gap = 1 }, small("Order flow", "medium"), muted "Live, also in Design the order flow" },
					ui.button { "Leave", small = true, msg = "x" },
				}),
				small "Otto is editing Payments, so I'll start in",
				small "Shipping and add the refund link after."
			), { head("Open in 2 chats", { OTTO, JUNO }) },
				claim(274, 268, OTTO, "Otto, in the other chat"), claim(514, 188, JUNO, "Juno, in this chat"),
				cursor(425, 300, "Otto", OTTO, "pencil"), cursor(650, 296, "Juno", JUNO)),
		},
		{
			name = "Showing you how", note = "It points and waits; you click.",
			body = window("Design the order flow", chat(
				said "How do I rename a box?",
				small "Here, on your diagram. Try it as we go."
			), { head("Ivy is showing you", { IVY }) }, lesson()),
		},
	},
}
