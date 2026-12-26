-- Mockups for pins on any UI in Simple: a table, a chart, a diagram.
-- Drawn as mockups.luau beside it says, with the same icons.
local bar_chart = use "bar-chart"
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

local function pin(x: number, y: number, color: string, text: string): any
	return at(x, y, ui.row { width = 22, height = 22, align = "center", justify = "center", style = { radius = 999, background = color, border = "all", border_color = "#ffffff" }, white(text) })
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

local function window(name: string, side: any, ...: { any }): any
	local over: { any } = {}
	for _, list in { ... } do
		for _, item in list do
			table.insert(over, item)
		end
	end
	return ui.column {
		width = W, height = H, gap = "none", style = { background = "background" },
		bar(name),
		ui.row { grow = true, gap = "none", align = "stretch", ui.column { width = PANE, shrink = false }, side },
		table.unpack(over),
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


local function heading(text: string): any
	return at(24, 58, ui.row { height = 36, align = "center", ui.text { text, size = "title", weight = "semibold" } })
end
-- Around what a thread is about, while it is pointed at.
local function ring(x: number, y: number, w: number, h: number, color: string): { any }
	local out: { any } = {}
	for _, by in { 2, 3 } do
		table.insert(out, at(x - by, y - by, ui.row { width = w + 2 * by, height = h + 2 * by, style = { radius = 8 + by, border = "all", border_color = color } }))
	end
	return out
end
-- The thread over the UI: nothing under it moves.
local function over(x: number, y: number, width: number, title: string, state: string, ...: any): { any }
	return { at(x, y, ui.column {
		width = width, style = { gap = 11, padding = 14, radius = 12, background = "background", border = "all", border_color = "border", shadow = "0 8px 24px #00000033" },
		ui.row { align = "center", small(title, "semibold"), ui.spacer(), muted(state) },
		...,
	}) }
end

local ROWS = {
	{ "Bean & Co", "4 Mar", "€1,240", "Paid" }, { "Northlight Signs", "6 Mar", "€860", "Open" },
	{ "Corner Bakery", "9 Mar", "€312", "Paid" }, { "Paper Lane", "11 Mar", "€95", "Paid" },
	{ "Bean and Company", "12 Mar", "€1,240", "Open" }, { "Hallam Joinery", "15 Mar", "€4,700", "Open" },
	{ "City Water", "18 Mar", "€141", "Open" }, { "Fernhill Dairy", "19 Mar", "€388", "Open" },
	{ "Lock & Key", "21 Mar", "€210", "Open" }, { "Oak Street Rent", "28 Mar", "€3,900", "Open" },
}
local function sheet(): { any }
	local function cells(row: { string }, head: boolean?): any
		local out: { any } = {}
		for index, width in { 270, 120, 130, 130 } do
			table.insert(out, ui.row { width = width, shrink = false, justify = if index == 3 then "end" else "start", if head then muted(row[index]) else small(row[index]) })
		end
		return ui.row { height = if head then 32 else 44, width = 682, align = "center", style = { gap = 10, padding = { 0, 10 }, border = "bottom", border_color = "border" }, table.unpack(out) }
	end
	local out = { heading "Supplier invoices", at(24, 106, cells({ "Supplier", "Due", "Amount", "Status" }, true)) }
	for index, row in ROWS do
		table.insert(out, at(24, 138 + (index - 1) * 44, cells(row)))
	end
	return out
end

local WEEKS = { { 210, 60 }, { 260, 80 }, { 290, 90 }, { 310, 120 }, { 150, 40 }, { 330, 130 }, { 360, 150 }, { 120, 30 } }
local function chart(): { any }
	local buckets: { any } = {}
	for index, week in WEEKS do
		buckets[index] = { label = `W{index}`, values = week }
	end
	return {
		heading "Visitors a week",
		at(24, 120, ui.row { width = 682, bar_chart { height = 380, bar = 44, grow = true, ticks = 5, max = 600, buckets = buckets, series = { { name = "Walked in", tone = "accent" }, { name = "Booked", tone = "success" } } } }),
	}
end

return {
	ask = "pins on a table, a chart and a diagram",
	width = W,
	height = H,
	variants = {
		{
			name = "Table", note = "One thread about two rows; another is further down.",
			body = window("Pay this month's bills", chat(
				said "Check these invoices with 2 agents",
				thread("1", "Bean & Co, twice", "Settling", says(OTTO, "Otto", { "Same amount, days apart.", "One of them looks like a copy." }), says(IVY, "Ivy", { "Checking the invoice numbers." })),
				thread("2", "Garden Lights", "Open", says(IVY, "Ivy", { "No due date on this one." }))
			), sheet(), ring(24, 140, 682, 40, OTTO), ring(24, 316, 682, 40, OTTO),
				{ pin(696, 129, OTTO, "1"), pin(696, 305, OTTO, "1") },
				over(392, 372, 290, "Bean & Co, twice", "Settling", says(OTTO, "Otto", { "Same amount, days apart.", "One of them looks like a copy." }), says(IVY, "Ivy", { "Checking the invoice numbers." })),
				{ at(318, 594, ui.row { height = 30, align = "center", style = { gap = 7, padding = { 0, 12, 0, 5 }, radius = 999, background = "background", border = "all", border_color = "border", shadow = "0 4px 14px #00000033" }, ui.row { width = 20, height = 20, align = "center", justify = "center", style = { radius = 999, background = IVY }, white "2" }, small "Further down", ui.icon { name = "arrow-down", size = "small" } }) },
				cursor(210, 340, "Ivy", IVY)),
		},
		{
			name = "Chart", note = "A pin on one bar, with the agent's answer over the chart.",
			body = window("How is the shop doing?", chat(
				said "Why did week 5 drop?",
				thread("1", "Week 5", "Answered", says(JUNO, "Juno", { "Closed Monday and Tuesday", "for the new floor." })),
				thread("2", "Week 8", "Open", says(OTTO, "Otto", { "Only three days so far, so it", "will look low until Sunday." }))
			), chart(), ring(400, 379, 44, 120, JUNO), { pin(434, 367, JUNO, "1"), pin(679, 392, OTTO, "2") },
				over(306, 248, 232, "Week 5", "Answered", says(JUNO, "Juno", { "Closed Monday and Tuesday", "for the new floor." })),
				cursor(424, 440, "Juno", JUNO)),
		},
		{
			name = "Diagram", note = "Two shapes that clash, and a choice only you can make.",
			body = window("Design the order flow", chat(
				said "Check the flow for mistakes",
				thread("1", "Fraud check and Pack", "Yours", says(OTTO, "Otto", { "The check can take an hour." }), says(JUNO, "Juno", { "Then we may pack an order", "that gets refused." }))
			), { heading "Order flow" }, diagram(), ring(290, 270, 150, 48, JUNO), ring(530, 270, 150, 48, JUNO),
				{ pin(430, 258, JUNO, "1"), pin(670, 258, JUNO, "1") },
				over(400, 416, 300, "Hold packing until it's checked?", "Yours",
					lines({ "Safer, but orders leave up to", "an hour later." }, "muted"),
					ui.row { style = { gap = 8 }, ui.button { "Hold packing", small = true, variant = "primary", msg = "x" }, ui.button { "Pack right away", small = true, msg = "x" } }),
				cursor(400, 350, "Otto", OTTO), cursor(632, 326, "Juno", JUNO)),
		},
	},
}
