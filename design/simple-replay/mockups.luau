-- Mockups for: the replay player in Simple. A day of work played again: the
-- window as it was, your pointer in it, and replies streaming at their own
-- pace. Picked 2026-12-30: plans/simple-replay.md. The day is made up. Draw with Simple's look: copy
-- apps/simple/{style.luau,components} into an empty folder DIR, then
--   moonframe --user DIR mockup render design/simple-replay/mockups.luau
local icon_button = use "icon-button"
local segmented = use "segmented"
local switch = use "switch"
local chat_prompt = use "chat-prompt"
local chat_box = use "chat-box"

local W, H = 1180, 760
local FROM, TO = 530, 1100 -- 8:50 AM to 6:20 PM, in minutes
local NOW = 642 -- 10:42 AM
local QUIET = { 742, 812 } -- nothing happened: skipped
local GRAY, VIOLET, TEAL, PINK, AMBER = "#8a8a92", "#7c6cf0", "#12a594", "#e54d8a", "#e0900f"

local function clock(t: number): string
	local hour = t // 60
	return string.format("%d:%02d %s", (hour + 11) % 12 + 1, t % 60, if hour < 12 then "AM" else "PM")
end
local function at(x: number, y: number, element: any): any
	return ui.row { float = { left = x, top = y }, element }
end
local function small(text: string, tone: string?, weight: string?): any
	return ui.text { text, size = 12, tone = tone, weight = weight, truncate = true }
end
local function dot(color: string, size: number): any
	return ui.row { width = size, height = size, shrink = false, style = { background = color, radius = 999 } }
end
local function lights(size: number): any
	return ui.row { shrink = false, align = "center", style = { gap = 7 }, dot("#ff5f57", size), dot("#febc2e", size), dot("#28c840", size) }
end

-- The pointer as it was, with the ring of a click.
local function pointer(x: number, y: number): any
	return ui.row {
		float = { left = x - 20, top = y - 20 }, width = 60, height = 60,
		ui.row { float = { left = 0, top = 0 }, width = 40, height = 40, style = { radius = 999, border = "all", border_color = "accent", background = "accent/15" } },
		ui.row { float = { left = 17, top = 17 }, ui.icon { name = "mouse-pointer-2", size = 22, tone = "accent" } },
	}
end

-- Simple's window at that moment.
local function simple(w: number, h: number): any
	local side = math.floor(w * 0.4)
	local chat = w - side - 48
	local function tile(icon: string, on: boolean?): any
		return ui.row {
			width = 32, height = 32, shrink = false, align = "center", justify = "center",
			style = { radius = 8, background = if on then "accent/15" else nil, color = if on then "accent" else "muted-foreground" },
			ui.icon { name = icon, size = 16 },
		}
	end
	local function step(text: string, state: string): any
		local icon = if state == "done" then "circle-check" elseif state == "now" then "loader-circle" else "circle"
		return ui.row {
			align = "center", style = { gap = 8, padding = { 7, 10 }, radius = 8, background = if state == "now" then "accent/10" else nil },
			ui.icon { name = icon, size = 15, tone = if state == "next" then "muted" else "accent" },
			ui.text { text, size = 13, tone = if state == "next" then "muted" else nil, truncate = true },
		}
	end
	return ui.column {
		width = w, height = h, shrink = false, gap = "none",
		style = { clip = true, background = "background", border = "all", border_color = "border", radius = 12, shadow = "0 4px 16px #00000026" },
		ui.row {
			height = 36, shrink = false, align = "center", style = { gap = 8, padding = { 0, 12 }, border = "bottom", border_color = "border" },
			lights(11), ui.spacer(), small("Old mail search", nil, "semibold"), ui.spacer(),
			ui.icon { name = "history", size = 15, tone = "muted" }, ui.icon { name = "square-pen", size = 15, tone = "muted" },
		},
		ui.row {
			height = h - 38, shrink = false, gap = "none", align = "start",
			ui.column { width = 46, height = h - 38, shrink = false, align = "center", style = { gap = 6, padding = { 8, 0 }, background = "secondary/50" }, tile("message-circle", true), tile "book-open", tile "waypoints", tile "calendar-clock" },
			ui.column {
				width = chat, height = h - 38, shrink = false, gap = "none",
				ui.column {
					grow = true, style = { gap = 12, padding = { 16, 18 }, clip = true },
					chat_prompt { text = "Search misses old mail. Find out why." },
					ui.row { align = "center", style = { gap = 6 }, ui.icon { name = "search", size = 13, tone = "muted" }, small("Looked through 6 files", "muted") },
					ui.text { "The index skips mail older than 90 days, so a search never sees it.", wrap = true },
					ui.row { align = "center", style = { gap = 6 }, ui.icon { name = "file-pen", size = 13, tone = "muted" }, small("Changed 2 files", "muted") },
					ui.text { "I took that limit out. Now I'm adding the mail that is mis▍", wrap = true },
				},
				ui.column { shrink = false, style = { padding = { 0, 14, 10, 14 } }, chat_box {
					field = ui.input { id = `mockup-field-{w}`, placeholder = "Message", grow = true, style = { background = "#00000000", border = "none", shadow = "none", padding = { 4, 2 } } },
					settings = { small("Claude", "muted") }, working = true,
				} },
			},
			ui.column {
				width = side, height = h - 38, shrink = false, style = { border = "left", border_color = "border", padding = 12, gap = 4 },
				ui.row { align = "center", style = { padding = { 2, 10, 6, 10 } }, ui.text { "Fixing search", weight = "semibold" }, ui.spacer(), small("3 of 5", "muted") },
				step("Find where mail is indexed", "done"), step("Write a test with old mail", "done"), step("Take out the 90-day limit", "done"),
				step("Index the missing mail", "now"), step("Run every test", "next"),
			},
		},
		pointer(w - side + math.floor(side * 0.52), 38 + 176),
	}
end

local function title(...: any): any
	return ui.row {
		height = 40, shrink = false, align = "center", style = { gap = 8, padding = { 0, 10, 0, 14 }, border = "bottom", border_color = "border" },
		lights(12), ui.spacer(), small("Replay", nil, "semibold"), small("Tuesday, December 29", "muted"), ui.spacer(), ...,
	}
end
local function save(): any
	return ui.button { "Save video", icon = "download", small = true, variant = "primary", msg = "x" }
end
local function speeds(): any
	return segmented { small = true, selected = "60", options = { { id = "1", label = "1×" }, { id = "10", label = "10×" }, { id = "60", label = "60×" }, { id = "300", label = "300×" } } }
end
local function play(size: number): any
	return ui.row {
		width = size, height = size, shrink = false, align = "center", justify = "center", tooltip = "Pause",
		style = { radius = 999, background = "accent", color = "#ffffff" }, ui.icon { name = "pause", size = math.floor(size * 0.45) },
	}
end
local function moment(): any
	return ui.column { width = 84, shrink = false, style = { gap = 0 }, ui.text { clock(NOW), size = 17, weight = "semibold" }, small("1 h 52 in", "muted") }
end

local function x_of(t: number, wide: number): number
	return (t - FROM) / (TO - FROM) * wide
end
local function quiet(t: number): boolean
	return t >= QUIET[1] and t < QUIET[2]
end
-- How busy the day was, with the moment shown and the hours under it.
local function scrubber(wide: number, tall: number): any
	local paths: { any }, out: { any } = {}, {}
	local count = wide // 6
	for index = 0, count - 1 do
		local t = FROM + index / count * (TO - FROM)
		if not quiet(t) then
			local busy = math.abs(math.sin(index * 0.41) * math.cos(index * 0.13)) * 0.7 + math.abs(math.sin(index * 1.7)) * 0.3
			local high = 3 + busy * (tall - 5)
			table.insert(paths, { points = { index * 6 + 2, tall, index * 6 + 2, tall - high }, stroke = 3.5, color = if t <= NOW then "accent" else `{GRAY}/45` })
		end
	end
	local now = x_of(NOW, wide)
	table.insert(out, ui.row { float = "fill", ui.paths { width = wide, height = tall + 4, paths = paths } })
	table.insert(out, at(x_of(QUIET[1], wide) + 2, tall - 17, ui.row {
		width = x_of(QUIET[2], wide) - x_of(QUIET[1], wide) - 4, height = 17, justify = "center", align = "center", style = { gap = 4, radius = 5, background = "secondary" },
		ui.icon { name = "fast-forward", size = 11, tone = "muted" }, ui.text { "1 h 10", size = 11, tone = "muted" },
	}))
	for hour = 9, 18 do
		table.insert(out, at(x_of(hour * 60, wide) - 20, tall + 5, ui.row { width = 40, justify = "center", ui.text { `{(hour + 11) % 12 + 1}`, size = 11, tone = "muted" } }))
	end
	table.insert(out, at(now - 1, 0, ui.row { width = 2, height = tall + 2, style = { background = "foreground" } }))
	table.insert(out, at(now - 6, tall - 4, ui.row { width = 12, height = 12, style = { background = "foreground", radius = 999, border = "all", border_color = "background" } }))
	return ui.row { width = wide, height = tall + 22, shrink = false, gap = "none", table.unpack(out) }
end

local function window(...: any): any
	return ui.column { width = W, height = H, shrink = false, gap = "none", style = { background = "background", clip = true }, ... }
end

type Moment = { t: number, icon: string, color: string, text: string, note: string }
local MOMENTS: { Moment } = {
	{ t = 548, icon = "message-circle", color = VIOLET, text = "Started “Old mail search”", note = "“Search misses old mail…”" },
	{ t = 600, icon = "message-circle", color = AMBER, text = "Started “Release notes”", note = "“Write this week's notes”" },
	{ t = 624, icon = "shield-check", color = VIOLET, text = "Allowed an edit", note = "Old mail search" },
	{ t = 636, icon = "message-circle", color = TEAL, text = "Started “Crew faces”", note = "“Give each helper a face”" },
	{ t = 641, icon = "columns-2", color = VIOLET, text = "Opened a window", note = "Fixing search" },
	{ t = 668, icon = "circle-check", color = VIOLET, text = "Search is fixed", note = "Old mail search, 44 min" },
	{ t = 738, icon = "circle-check", color = AMBER, text = "Notes are ready", note = "Release notes, 66 min" },
	{ t = 816, icon = "corner-down-right", color = TEAL, text = "Back after a break", note = "Crew faces" },
	{ t = 880, icon = "message-circle", color = PINK, text = "Started “Tour video”", note = "“Cut a 30 second tour”" },
}
local function moments(): any
	local rows: { any } = {}
	for index, item in MOMENTS do
		local on = index == 5
		table.insert(rows, ui.row {
			align = "center", shrink = false, msg = "x", style = { gap = 10, padding = { 7, 10 }, radius = 8, background = if on then "accent/10" else nil, opacity = if item.t > NOW then 0.6 else 1 },
			ui.row { width = 26, height = 26, shrink = false, align = "center", justify = "center", style = { radius = 999, background = `{item.color}/18`, color = item.color }, ui.icon { name = item.icon, size = 14 } },
			ui.column { grow = true, width = 0, style = { gap = 1 }, ui.text { item.text, size = 13, weight = if on then "semibold" else nil, truncate = true }, small(item.note, "muted") },
			ui.text { clock(item.t), size = 11, tone = "muted" },
		})
	end
	return ui.column {
		width = 290, height = 608, shrink = false, style = { gap = 2, padding = { 10, 10 }, border = "left", border_color = "border" },
		ui.row { align = "center", shrink = false, style = { padding = { 2, 10, 6, 10 } }, ui.text { "Moments", weight = "semibold" }, ui.spacer(), small("Click to go there", "muted") },
		table.unpack(rows),
	}
end
-- `open` shows the moments, and the window makes room for them.
local function theater(open: boolean, ...: any): any
	local room = if open then W - 290 else W
	return window(
		title(icon_button { icon = "list", size = "small", active = open, tooltip = if open then "Hide moments" else "Show moments", msg = "x" }, save()),
		ui.row {
			height = 608, shrink = false, gap = "none", align = "start",
			ui.row { width = room, height = 608, shrink = false, align = "center", justify = "center", style = { background = "secondary/60" }, simple(if open then 846 else 1000, 560) },
			open and moments(),
		},
		ui.row {
			grow = true, align = "center", style = { gap = 16, padding = { 0, 18 }, border = "top", border_color = "border" },
			play(42), moment(), scrubber(790, 44),
			ui.column { grow = true, align = "end", style = { gap = 8 }, speeds(), switch { small = true, label = "Skip quiet hours", on = true, msg = "x" } },
		},
		...
	)
end

local function field(label: string, control: any, note: string?): any
	return ui.row { align = "center", shrink = false, height = 34, ui.column { style = { gap = 0 }, ui.text { label, size = 13 }, note and small(note, "muted") }, ui.spacer(), control }
end
local function saving(): any
	return theater(
		false,
		ui.row { float = { left = 0, top = 0 }, width = W, height = H, style = { background = "#00000066" } },
		at((W - 460) / 2, 120, ui.column {
			width = 460, style = { background = "card", radius = 14, border = "all", border_color = "border", shadow = "0 16px 50px #00000050", padding = 20, gap = 12 },
			ui.row { align = "center", ui.text { "Save video", size = 16, weight = "semibold" }, ui.spacer(), icon_button { icon = "x", size = "small", tooltip = "Close", msg = "x" } },
			field("Part", segmented { small = true, selected = "day", options = { { id = "day", label = "Whole day" }, { id = "part", label = "8:50 to 10:42" } } }),
			field("Length", segmented { small = true, selected = "60", options = { { id = "30", label = "30 s" }, { id = "60", label = "1 min" }, { id = "120", label = "2 min" } } }),
			field("Shape", segmented { small = true, selected = "wide", options = { { id = "wide", label = "16:9" }, { id = "square", label = "1:1" }, { id = "tall", label = "9:16" } } }),
			field("Show the clock", switch { small = true, on = true, msg = "x" }),
			field("Show my pointer and clicks", switch { small = true, on = true, msg = "x" }),
			ui.column { style = { background = "secondary/60", radius = 10, padding = { 6, 12 }, gap = 0 },
				field("Blur what chats say", switch { small = true, on = true, msg = "x" }),
				field("Blur names of chats and folders", switch { small = true, on = true, msg = "x" }) },
			ui.row { align = "center", style = { gap = 8 }, small("500 min of work at 500×, MP4, no sound", "muted"), ui.spacer(), ui.button { "Cancel", small = true, msg = "x" }, ui.button { "Save", small = true, variant = "primary", msg = "x" } },
		})
	)
end

return {
	ask = "a player that replays a day of work in Simple, at any speed, and saves it as a video",
	width = W, height = H,
	variants = {
		{ name = "Player", note = "The window as large as it goes. The list button beside Save video opens the moments.", body = theater(false) },
		{ name = "Moments open", note = "What happened, beside it: click one to go there.", body = theater(true) },
		{ name = "Save video", note = "Pick a length; blurring is on from the start.", body = saving() },
	},
}
