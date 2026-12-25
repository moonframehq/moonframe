-- Mockups for seeing an agent click and type in a window of Simple.
-- Draw with Simple's look: copy examples/simple/{style.luau,components} and
-- this folder's icons into an empty folder DIR, then
--   moonframe --user DIR mockup render design/simple-agent-clicks/mockups.luau
local icon_button = use "icon-button"

local W, H = 1000, 600
local PANE = 640
local HUE = "#d97757" -- the agent's own color, not the app's accent

local DAYS = { "Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun" }
local WEEKS = { { 4, 3, 5 }, { 4, 4, 6 }, { 5, 4, 6 }, { 5, 4, 7 }, { 5, 5, 8 }, { 6, 5, 8 } }
local COLORS = { "success", "warning", "accent" }

-- Where things land, in pixels from the window's top left corner.
local function cell(week: number, day: number): (number, number)
	return 60 + (day - 1) * 80, 203 + (week - 1) * 52
end

local function muted(text: string): any
	return ui.text { text, size = "small", tone = "muted" }
end

local function dot(color: string): any
	return ui.row { width = 12, height = 12, shrink = false, style = { background = color, radius = 999 } }
end

local function bar(): any
	return ui.row {
		height = 41, shrink = false, align = "center", gap = "small",
		style = { padding = { 0, 10, 0, 14 }, border = "bottom", border_color = "border" },
		dot "#ff5f57", dot "#febc2e", dot "#28c840",
		ui.spacer(), muted "Train for a 10k", ui.spacer(),
		icon_button { icon = "history", size = "small", msg = "x" },
		icon_button { icon = "square-pen", size = "small", msg = "x" },
	}
end

-- The window the agent built. `done` weeks and days are ticked.
local function plan(done: { [string]: boolean }): any
	local head: { any } = { ui.row { width = 24, shrink = false } }
	for _, day in DAYS do
		table.insert(head, ui.row { width = 72, shrink = false, justify = "center", muted(day) })
	end
	local lines: { any } = {}
	for week, kms in WEEKS do
		local line: { any } = { ui.row { width = 24, shrink = false, muted(tostring(week)) } }
		for day = 1, 7 do
			local run = if day == 2 then 1 elseif day == 4 then 2 elseif day == 6 then 3 else nil
			local ticked = done[`{week}-{day}`]
			table.insert(line, ui.row {
				width = 72, height = 44, shrink = false, align = "center", justify = "center",
				style = { radius = 10, background = if run then `{COLORS[run]}/{if ticked then 45 else 16}` else "secondary/50" },
				if ticked then ui.icon "check" else ui.text { if run then tostring(kms[run]) else "", weight = "medium" },
			})
		end
		table.insert(lines, ui.row { height = 44, shrink = false, align = "center", style = { gap = 8 }, table.unpack(line) })
	end
	return ui.column {
		width = PANE, shrink = false, style = { padding = 28, gap = 18 },
		ui.row { height = 36, shrink = false, align = "center", ui.text { "Kilometers a day", size = "title", weight = "semibold" } },
		ui.row {
			height = 36, shrink = false, align = "center", style = { gap = 8 },
			ui.row { width = 90, shrink = false, muted "Goal time" },
			ui.row { width = 150, height = 36, align = "center", style = { padding = { 0, 12 }, radius = 8, border = "all", border_color = "border" }, muted "60:00" },
		},
		ui.column {
			style = { gap = 8 },
			ui.row { height = 18, shrink = false, align = "center", style = { gap = 8 }, table.unpack(head) },
			table.unpack(lines),
		},
	}
end

-- One thing the agent did, or does now, in the chat.
local function step(n: number, text: string, now: boolean?): any
	return ui.row {
		align = "center", style = { gap = 10, padding = { 6, 10 }, radius = 8, background = if now then `{HUE}22` else nil },
		if now
			then ui.icon { name = "loader-circle", size = "small" }
			else ui.icon { name = "check", size = "small", tone = "muted" },
		ui.text { text, size = "small", tone = if now then nil else "muted", weight = if now then "medium" else nil },
		ui.spacer(),
		muted(tostring(n)),
	}
end

local STEPS = { "Ticked Tuesday, 4 km", "Ticked Thursday, 4 km", "Ticking Saturday, 6 km" }

local function chat(body: any): any
	return ui.column {
		grow = true, style = { padding = 16, gap = 14, border = "left", border_color = "border" },
		ui.row {
			justify = "end",
			ui.row { style = { background = "secondary", radius = 12, padding = { 8, 12 } }, ui.text { "I ran all of week 2, tick it off", size = "small" } },
		},
		body,
		ui.spacer(),
		ui.row { height = 44, shrink = false, align = "center", style = { padding = { 0, 14 }, radius = 12, border = "all", border_color = "border" }, muted "Ask for something else" },
	}
end

local function steps(count: number, live: boolean): any
	local rows: { any } = {}
	for n = 1, count do
		table.insert(rows, step(n, if live or n < 3 then STEPS[n] else "Ticked Saturday, 6 km", live and n == count))
	end
	return ui.column { style = { gap = 2 }, table.unpack(rows) }
end

-- Over everything, at a place in the window.
local function at(x: number, y: number, body: any): any
	return ui.row { float = { left = x, top = y }, body }
end

local function ring(x: number, y: number, w: number, h: number, out: number, color: string): any
	return at(x - out, y - out, ui.row {
		width = w + 2 * out, height = h + 2 * out,
		style = { radius = 10 + out, border = "all", border_color = color },
		ui.row { width = w + 2 * out - 2, height = h + 2 * out - 2, style = { radius = 9 + out, border = "all", border_color = color } },
	})
end

local function tag(text: string): any
	return ui.row { style = { background = HUE, radius = 999, padding = { 3, 9 }, shadow = "0 2px 8px #00000033" }, ui.text { text, size = "small", weight = "medium", style = { color = "#ffffff" } } }
end

-- Its tip at x, y.
local function pointer(x: number, y: number, name: string?): { any }
	return {
		at(x - 4, y - 4, ui.icon { name = "app-agent-pointer-edge" :: any, size = 28, style = { color = "#ffffff" } }),
		at(x - 4, y - 4, ui.icon { name = "app-agent-pointer" :: any, size = 28, style = { color = HUE } }),
		name and at(x + 20, y + 20, tag(name)),
	}
end

local function ripple(x: number, y: number): { any }
	local function circle(r: number, fill: string?, edge: string?): any
		return at(x - r, y - r, ui.row { width = 2 * r, height = 2 * r, style = { radius = 999, background = fill, border = if edge then "all" else nil, border_color = edge } })
	end
	return { circle(26, nil, `{HUE}55`), circle(16, `{HUE}44`, nil) }
end

local function window(done: { [string]: boolean }, side: any, over: { any }): any
	return ui.column {
		width = W, height = H, gap = "none", style = { background = "background" },
		bar(),
		ui.row { grow = true, gap = "none", align = "stretch", plan(done), chat(side) },
		table.unpack(over),
	}
end

local function all(...: { any }): { any }
	local out: { any } = {}
	for _, list in { ... } do
		for _, item in list do
			table.insert(out, item)
		end
	end
	return out
end

local BEFORE = { ["1-2"] = true, ["1-4"] = true, ["1-6"] = true, ["2-2"] = true, ["2-4"] = true }
local AFTER = { ["1-2"] = true, ["1-4"] = true, ["1-6"] = true, ["2-2"] = true, ["2-4"] = true, ["2-6"] = true }
local X, Y = cell(2, 6)
local CX, CY = X + 40, Y + 24

local function spotlight(): { any }
	local shade, m = "#00000059", 1
	local l, t, r, b = X - m, Y - m, X + 72 + m, Y + 44 + m
	local function block(x: number, y: number, w: number, h: number): any
		return at(x, y, ui.row { width = w, height = h, style = { background = shade } })
	end
	return {
		block(0, 41, PANE, t - 41), block(0, b, PANE, H - b), block(0, t, l, b - t), block(r, t, PANE - r, b - t),
		ring(X, Y, 72, 44, 3, HUE),
		at(X - 54, b + 14, tag "Clicking Saturday, 6 km"),
	}
end

local function trail(): { any }
	local points: { number } = {}
	local out: { any } = {}
	for n, day in { 2, 4, 6 } do
		local x, y = cell(2, day)
		table.insert(points, x + 36)
		table.insert(points, y + 22)
		table.insert(out, ring(x, y, 72, 44, 3, HUE))
		table.insert(out, at(x + 60, y - 12, ui.row { width = 22, height = 22, align = "center", justify = "center", style = { radius = 999, background = HUE }, ui.text { tostring(n), size = "small", weight = "semibold", style = { color = "#ffffff" } } }))
	end
	-- Between the cells, not over what they say.
	local lines: { any } = {}
	for i = 1, 2 do
		local x = points[i * 2 - 1]
		local y = points[i * 2]
		table.insert(lines, { points = { x + 42, y, x + 116, y }, color = HUE, stroke = 2, dashed = true, arrow = "end" })
	end
	table.insert(out, 1, ui.row { float = "fill", ui.paths { width = W, height = H, paths = lines } })
	return out
end

local function control(): { any }
	return {
		at(4, 45, ui.row { width = PANE - 9, height = H - 49, style = { radius = 10, border = "all", border_color = `{HUE}99` } }),
		at(150, H - 62, ui.row {
			height = 42, align = "center",
			style = { gap = 10, padding = { 0, 6, 0, 14 }, radius = 999, background = "background", border = "all", border_color = "border", shadow = "0 6px 20px #00000033" },
			ui.row { width = 8, height = 8, style = { radius = 999, background = HUE } },
			ui.text { "Claude is using this window", size = "small", weight = "medium" },
			icon_button { icon = "pause", size = "small", tooltip = "Pause", msg = "x" },
			ui.button { "Stop", small = true, msg = "x" },
		}),
	}
end

return {
	ask = "see where the agent clicks in the window it built",
	width = W,
	height = H,
	variants = {
		{ name = "Pointer", note = "The agent has a pointer of its own that glides to what it clicks.", body = window(BEFORE, steps(3, true), all(ripple(CX, CY), pointer(CX, CY, "Claude"))) },
		{ name = "Spotlight", note = "No pointer: the rest dims and a caption says what it does.", body = window(BEFORE, steps(3, true), spotlight()) },
		{ name = "Trail", note = "Quiet while it works; afterwards each step is numbered on the window.", body = window(AFTER, steps(3, false), trail()) },
		{ name = "Pointer and control", note = "The pointer, an outline on the target, and a pill to pause or stop.", body = window(BEFORE, steps(3, true), all(control(), { ring(X, Y, 72, 44, 3, HUE) }, ripple(CX, CY), pointer(CX, CY, "Claude"))) },
	},
}
