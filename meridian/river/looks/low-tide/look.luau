-- Low Tide: Amiga screens and BeOS tabs, on warm paper and brass.
-- Every function returns shapes. Save the file to see the desktop change.

local icons = use "icons"

local ink, muted, paper = "#1c1a17", "#6d675b", "#f1ede3"
local steel = { from = "#f6f2e8", to = "#cbc4b4" }
local brass = { from = "#ffe27a", to = "#f5b82e" }
local dull = { from = "#d9d2c3", to = "#b3ab9a" }
local dim = { from = "#e6c767", to = "#c9962a" }

local wallpapers = { "chart.jpg", "brick.jpg" }
local TAB, EDGE = 28, 2

-- Close enough to the real width to size a tab. Long titles are shortened.
local function measure(text: string, size: number): number
	return math.ceil((utf8.len(text) or #text) * size * 0.6)
end

local function gadget(x: number, y: number, hit: string?, lit: boolean, zoom: boolean?)
	return {
		x = x, y = y,
		{ kind = "rect", width = 11, height = 11, stroke = ink, stroke_width = 1.3,
			fill = if lit then { from = "#fff6d2", to = "#e29b10" } else { from = "#ffffff", to = "#b9b1a0" } },
		if zoom then { kind = "rect", x = 5, y = 5, width = 6, height = 6, fill = "#1c1a1733" } else false,
		-- Easier to press than it looks.
		if hit then { kind = "rect", x = -6, y = -8, width = 23, height = 27, hit = hit } else false,
	}
end

local function tabWidth(tab): number
	return math.clamp(measure(tab.title, 13) + 56, 96, 230)
end

local function tab(item, index: number, x: number, width: number, focused: boolean)
	local fill = if item.active then (if focused then brass else steel) else (if focused then dim else dull)
	return {
		x = x,
		{ kind = "rect", x = 0.75, y = if item.active then 0.75 else 3.75, width = width - 1.5, height = TAB + 4,
			radius = { 5, 5, 0, 0 }, fill = fill, stroke = ink, stroke_width = 1.5, hit = "tab:" .. index },
		{ kind = "rect", x = 3, y = if item.active then 2 else 5, width = width - 6, height = 1, fill = "#ffffffb0" },
		if item.active then gadget(10, 9, "close:" .. index, focused) else false,
		{ kind = "text", x = if item.active then 29 else 14, y = if item.active then 1 else 4, height = TAB - 2,
			width = width - (if item.active then 56 else 24), text = item.title, size = 13, bold = true,
			fill = if item.active then ink else "#1c1a17b0" },
		if item.active then gadget(width - 21, 9, "zoom", focused, true) else false,
	}
end

local function window(w)
	local natural = 0
	for _, item in w.tabs do
		natural += tabWidth(item)
	end
	-- Share the room when a stack holds more tabs than fit.
	local squeeze = math.min(1, w.width / natural)
	local tabs, x = {}, 0
	local front = false
	for i, item in w.tabs do
		local width = math.floor(tabWidth(item) * squeeze)
		local drawn = tab(item, i, x, width, w.focused)
		if item.active then front = drawn else table.insert(tabs, drawn) end
		x += width
	end
	return {
		{ kind = "shadow", x = 0, y = TAB + 6, width = w.width, height = w.height - TAB - 2, radius = 5, spread = 20,
			fill = if w.focused then "#00000085" else "#00000050" },
		tabs,
		front,
		{ kind = "rect", x = 0.75, y = TAB - 0.75, width = w.width - 1.5, height = w.height - TAB,
			radius = { 0, 4, 3, 3 }, fill = paper, stroke = ink, stroke_width = 1.5 },
		-- Resize handles reach past the frame, into its shadow.
		{ kind = "rect", y = w.height - 3, width = w.width - 14, height = 12, hit = "resize:s" },
		{ kind = "rect", x = w.width - 3, y = TAB, width = 12, height = w.height - TAB - 14, hit = "resize:e" },
		{ kind = "rect", x = w.width - 14, y = w.height - 3, width = 23, height = 12, hit = "resize:se" },
		{ kind = "rect", x = w.width - 3, y = w.height - 14, width = 12, height = 23, hit = "resize:se" },
	}
end

local function ridge(x: number, y: number)
	local lines = { x = x, y = y }
	for i = 0, 19 do
		table.insert(lines, { kind = "rect", x = i * 5, width = 1, height = 14, fill = "#6d675b" })
		table.insert(lines, { kind = "rect", x = i * 5 + 1, width = 1, height = 14, fill = "#ffffff" })
	end
	return lines
end

local function screen(s)
	local items = {}
	for i, app in s.apps do
		table.insert(items, {
			x = 26, y = 52 + (i - 1) * 88,
			icons(app.icon, 14, 0),
			{ kind = "text", x = 1, y = 53, width = 80, height = 18, text = app.title, align = "center", size = 12,
				bold = true, fill = "#000000c0" },
			{ kind = "text", y = 52, width = 80, height = 18, text = app.title, align = "center", size = 12,
				bold = true, fill = "#ffffff" },
			{ kind = "rect", width = 80, height = 74, hit = "open:" .. app.id },
		})
	end
	return {
		{ kind = "image", src = wallpapers[(s.index - 1) % #wallpapers + 1], width = s.width, height = s.height },
		items,
		{ kind = "rect", width = s.width, height = 32, fill = { from = "#fdfaf2", to = "#d6d0c2" }, hit = "pull" },
		{ kind = "rect", width = s.width, height = 1, fill = "#ffffff" },
		{ kind = "rect", y = 31, width = s.width, height = 1.5, fill = ink },
		{ kind = "poly", x = 13, y = 11, points = { 5, 0, 10, 5, 5, 10, 0, 5 }, fill = ink },
		{ kind = "text", x = 32, height = 31, width = 300, text = s.name, size = 14, bold = true, fill = ink },
		ridge(math.floor(s.width / 2) - 50, 9),
		-- The depth gadget brings the screen behind to the front.
		{ kind = "rect", x = s.width - 35, y = 8, width = 13, height = 10, fill = "#a9a294", stroke = ink, stroke_width = 1.5 },
		{ kind = "rect", x = s.width - 29, y = 13, width = 13, height = 10, fill = "#ffffff", stroke = ink, stroke_width = 1.5 },
		{ kind = "rect", x = s.width - 44, width = 44, height = 31, hit = "depth" },
	}
end

local WIDTH, ROW = 176, 30

local function panel(p)
	local rows = {}
	for i, app in p.apps do
		table.insert(rows, {
			y = 73 + (i - 1) * ROW,
			{ kind = "rect", x = 1.5, width = WIDTH - 1.5, height = ROW, hit = "app:" .. app.id,
				fill = if app.focused then "#ffdf86" else "#e4dfd3" },
			{ kind = "rect", x = 1.5, width = WIDTH - 1.5, height = 1, fill = "#b8b1a1" },
			icons(app.icon, 10, 5, 0.42),
			{ kind = "text", x = 44, height = ROW, width = WIDTH - 66, text = app.title, size = 13, bold = app.focused, fill = ink },
			if app.running then { kind = "ellipse", x = WIDTH - 18, y = 12, width = 7, height = 7, fill = "#2f8f5b",
				stroke = ink, stroke_width = 1 } else false,
		})
	end
	local height = 73 + #p.apps * ROW + 2
	return {
		width = WIDTH, height = height,
		{ kind = "rect", x = 0.75, y = -4, width = WIDTH + 4, height = height + 3.25, radius = { 0, 0, 0, 5 },
			fill = "#e4dfd3", stroke = ink, stroke_width = 1.5 },
		{ kind = "rect", x = 1.5, width = WIDTH, height = 38, fill = brass },
		{ kind = "poly", x = 14, y = 14, points = { 5, 0, 10, 5, 5, 10, 0, 5 }, fill = ink },
		{ kind = "text", x = 32, height = 38, width = 120, text = "Meridian", size = 14, bold = true, fill = ink },
		{ kind = "ellipse", x = WIDTH - 27, y = 13, width = 13, height = 13, stroke = ink, stroke_width = 1.8 },
		{ kind = "rect", x = WIDTH - 23, y = 9, width = 5, height = 9, fill = "#fbcd57" },
		{ kind = "rect", x = WIDTH - 21.5, y = 10, width = 2, height = 9, fill = ink },
		{ kind = "rect", x = WIDTH - 36, width = 36, height = 37, hit = "quit" },
		{ kind = "rect", y = 37, width = WIDTH, height = 1.5, fill = ink },
		{ kind = "rect", x = 7, y = 44, width = WIDTH - 13, height = 23, radius = 2, fill = "#d3ccbd", stroke = "#a39c8c" },
		{ kind = "text", x = 14, y = 44, width = 100, height = 23, text = p.front, size = 11, fill = muted },
		{ kind = "text", x = 60, y = 44, width = WIDTH - 74, height = 23, text = p.time, size = 12, bold = true, align = "right", fill = ink },
		rows,
	}
end

-- The tip is the top left corner.
local function cursor()
	return {
		width = 20, height = 26,
		{ kind = "poly", x = 2, y = 3, points = { 0, 0, 0, 18, 5, 14, 8, 21, 12, 19, 9, 13, 15, 13 }, fill = "#00000040" },
		{ kind = "poly", x = 1, y = 1, points = { 0, 0, 0, 18, 5, 14, 8, 21, 12, 19, 9, 13, 15, 13 },
			fill = "#ffffff", stroke = ink, stroke_width = 1.5 },
	}
end

return {
	name = "Low Tide",
	frame = { left = EDGE, top = TAB + 1, right = EDGE, bottom = EDGE, shadow = 24 },
	bar = 32,
	stack = true,
	window = window,
	screen = screen,
	panel = panel,
	cursor = cursor,
}
