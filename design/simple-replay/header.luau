-- Mockups for: Replay's Start button and its "on" mark in Simple's header.
local icon_button = use "icon-button"

local W, H = 620, 740
local BAR, BODY = 40, 286
local RED = "#e5484d"
local PANEL = 292

local function small(text: string, tone: string?, weight: string?): any
	return ui.text { text, size = 12, tone = tone, weight = weight, truncate = true }
end
local function dot(size: number, color: string?): any
	return ui.row { width = size, height = size, shrink = false, style = { background = color or RED, radius = 999 } }
end
local function icon(name: string, lit: boolean?): any
	return icon_button { icon = name, size = "small", tooltip = name, active = lit, msg = "none" }
end
local function lights(): any
	return ui.row { shrink = false, align = "center", style = { gap = 8, padding = { 0, 10, 0, 0 } }, dot(12, "#ff5f57"), dot(12, "#febc2e"), dot(12, "#28c840") }
end
local function red(label: string, name: string?): any
	return ui.row {
		align = "center", justify = "center", height = 32, shrink = false, style = { gap = 7, background = RED, color = "#ffffff", radius = 8, padding = { 0, 14 } },
		if name then ui.icon { name = name, size = 14 } else dot(8, "#ffffff"),
		ui.text { label, size = 13, weight = "semibold" },
	}
end
local function plain(label: string, name: string): any
	return ui.row {
		align = "center", justify = "center", grow = true, height = 32, style = { gap = 7, border = "all", border_color = "border", radius = 8 },
		ui.icon { name = name, size = 14 }, ui.text { label, size = 13, weight = "medium" },
	}
end
local function item(name: string, label: string, detail: string?): any
	return ui.row {
		align = "center", height = 32, style = { gap = 9, padding = { 0, 6 } },
		ui.icon { name = name, size = 15, tone = "muted" }, ui.text { label, size = 13 }, ui.spacer(), detail and small(detail, "muted"),
	}
end
local function line(): any
	return ui.row { height = 1, shrink = false, style = { background = "border" } }
end

-- The panel under a button of the header.
local function panel(top: number, ...: any): any
	return ui.column {
		float = { left = W - 32 - PANEL - 12, top = top }, width = PANEL,
		style = { background = "card", border = "all", border_color = "border", radius = 12, shadow = "large", padding = 14, gap = 10 },
		...,
	}
end

local function bar(middle: any, buttons: { any }, look: any?): any
	local style = { padding = { 0, 10, 0, 14 }, gap = 4, border = "bottom", border_color = "border" }
	for key, value in look or {} do
		style[key] = value
	end
	return ui.row {
		height = BAR, shrink = false, align = "center", style = style,
		lights(), icon "house", ui.spacer(), middle, ui.spacer(), table.unpack(buttons),
	}
end
local function title(): any
	return small("Fix the mail search", "muted")
end
local function usual(first: { any }): { any }
	for _, name in { "history", "square-pen", "panel-right" } do
		table.insert(first, icon(name))
	end
	return first
end

-- Simple's window with the header `top`, and `over` on it.
local function window(label: string, top: any, over: any?): any
	return ui.column {
		style = { gap = 7 }, shrink = false,
		small(label, "muted", "semibold"),
		ui.column {
			width = W - 32, height = BAR + BODY, shrink = false,
			style = { background = "background", border = "all", border_color = "border", radius = 12, clip = true },
			top,
			ui.column {
				grow = true, style = { padding = { 16, 18 }, gap = 14 },
				ui.row { style = { background = "secondary", radius = 14, padding = { 8, 13 } }, shrink = false, width = 210, ui.text { "Why does search miss mail?", size = 13 } },
				ui.text { "The index skips old mail.", size = 13 },
				ui.text { "I took that limit out.", size = 13 },
			},
			over,
		},
	}
end
local function both(off: any, on: any): any
	return ui.column { width = W, height = H, style = { padding = 16, gap = 18, background = "muted" }, off, on }
end

local function about(): any
	return ui.text { "Keeps your clicks, typing and scrolling, so you can play the day again. Only on this Mac. Password fields are never kept.", size = 12, tone = "muted", wrap = true }
end
local function heading(text: string, detail: string?): any
	return ui.row { align = "center", ui.text { text, size = 14, weight = "semibold" }, ui.spacer(), detail and small(detail, "muted") }
end
local function controls(): any
	return ui.row { style = { gap = 8 }, plain("Pause", "pause"), plain("Stop", "square") }
end

return {
	ask = "Replay's Start button and its on mark in the header",
	width = W, height = H,
	variants = {
		{ name = "Red pill with the time", note = "Start is in a panel. While on, the icon turns into a red pill with the time; click it to pause or stop.",
			body = both(
				window("OFF", bar(title(), usual { icon("clapperboard", true) }), panel(BAR + 6, heading "Replay", about(), red "Start recording")),
				window("ON", bar(title(), usual { ui.row { align = "center", height = 26, shrink = false, style = { gap = 7, background = RED, color = "#ffffff", radius = 999, padding = { 0, 11 } }, dot(8, "#ffffff"), ui.text { "1:24:08", size = 12, weight = "semibold" } } }),
					panel(BAR + 6, heading("Recording", "1.7 MB"), controls(), line(), item("eraser", "Forget the last hour"), item("play", "Play today so far")))
			) },
		{ name = "Dot on the icon", note = "One click on the icon starts it. While on, only a red dot sits on the icon: calm, but easy to miss.",
			body = both(
				window("OFF", bar(title(), usual { icon "clapperboard" }), panel(BAR + 6, ui.row { align = "center", style = { gap = 8 }, ui.icon { name = "mouse-pointer-2", size = 14, tone = "muted" }, small "Click to record this day" })),
				window("ON", bar(title(), usual { ui.row { width = 28, height = 28, shrink = false, align = "center", justify = "center", style = { color = RED }, ui.icon { name = "clapperboard", size = 16 }, ui.row { float = { left = 19, top = 2 }, dot(8) } } }),
					panel(BAR + 6, heading("Recording", "1:24:08"), item("pause", "Pause"), item("square", "Stop"), item("eraser", "Forget the last hour")))
			) },
		{ name = "Buttons in the bar", note = "A Record button in words. While on, the time, Pause and Stop stay in the bar: no panel, but the most room.",
			body = both(
				window("OFF", bar(title(), usual { ui.row { align = "center", height = 26, shrink = false, style = { gap = 7, border = "all", border_color = "border", radius = 8, padding = { 0, 10 } }, dot(8), ui.text { "Record", size = 12, weight = "medium" } } })),
				window("ON", bar(title(), usual { ui.row {
					align = "center", height = 28, shrink = false, style = { gap = 8, background = `{RED}22`, border = "all", border_color = `{RED}66`, radius = 8, padding = { 0, 8, 0, 10 } },
					dot(8), ui.text { "1:24:08", size = 12, weight = "semibold" }, ui.row { width = 1, height = 14, style = { background = `{RED}66` } }, ui.icon { name = "pause", size = 14 }, ui.icon { name = "square", size = 13 },
				} }))
			) },
		{ name = "The whole bar turns red", note = "Start is in a panel. While on, the header is tinted and says so beside the title: impossible to miss, all day.",
			body = both(
				window("OFF", bar(title(), usual { icon("clapperboard", true) }), panel(BAR + 6, heading "Replay", about(), red "Start recording")),
				window("ON", bar(ui.row { align = "center", style = { gap = 8 }, dot(8), ui.text { "Recording", size = 12, weight = "semibold", style = { color = RED } }, small("1:24:08 · Fix the mail search", "muted") }, usual { red("Stop", "square") }, { background = `{RED}26`, border_color = RED }))
			) },
	},
}
