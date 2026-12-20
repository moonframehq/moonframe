-- Both screens share a shell, but each owns its edits. The native provider
-- supplies the visible rectangles in painter's order, in logical pixels.
type State = { print: number, zoom: boolean, press: string, log: string }
type Sound = { track: number, ms: number, playing: boolean, failed: boolean }
type Panel = { id: number, focused: boolean, x: number, y: number, width: number, height: number }
type Screen = { art: boolean, top: number, height: number, windows: { Panel } }
type Desk = { width: number, height: number, art: boolean, offset: number, bar: number, tab: number,
	split: boolean, pulling: boolean, screens: { Screen }, sound: Sound }

local ink, muted, paper, gold = "#192329", "#545750", "#f1ede4", "#ffca32"
local rule = "#a6a198"
local names = { "Pacific", "Ember", "Lagoon", "Coral", "Graphite", "Dusk" }
local tracks = { "Breakwater", "Gulls", "Undertow" }
local titles = { "Sleeve", "Artwork", "Press notes", "Field recorder", "Clips", "Session log" }
local icons = { "layers", "images", "pencil-line", "audio-lines", "folder", "notebook" }
local keys = { ["secondary-j"] = { action = "cycle" }, ["secondary-k"] = { action = "peek" }, escape = { action = "cancel" } }

local function label(value: string, size: number?, weight: Weight?, color: string?, mono: boolean?): Element
	return ui.text { value, truncate = true, style = {
		size = size or 13, weight = weight or "medium", color = color or ink, font = if mono then "mono" else "sans",
	} }
end

local function icon(name: string, size: number?): Element
	return ui.icon { name, size = size or 16, style = { color = ink } }
end

local function bevel(active: boolean?): Style
	return {
		gradient = if active then { from = "#ffe67c", to = gold } else { from = "#fffdf7", to = "#cfc9c0" },
		border = true, border_color = if active then "#75561a" else "#8c8881", radius = 4,
	}
end

local function button(name: string, tooltip: string, msg: Data, active: boolean?): Element
	return ui.row { pointer = msg, cursor = "pointer", tooltip = tooltip, width = 32, height = 27,
		align = "center", justify = "center", style = bevel(active), icon(name, 15) }
end

local function strip(...: Child): Element
	return ui.row { height = 39, shrink = false, align = "center",
		style = { padding = { x = 10 }, gap = 7, background = "#dfdbd2", border = "bottom", border_color = rule }, ... }
end

local function fill()
	return ui.row { grow = true }
end

local function foot(...: Child): Element
	return ui.row { height = 26, shrink = false, align = "center",
		style = { padding = { x = 11 }, gap = 10, background = "#e6e1d8", border = "top", border_color = rule }, ... }
end

local function sleeve(s: State, w: number, h: number): Element
	local side = math.max(60, math.min(w - 38, h - 101))
	return ui.column { grow = true, style = { gap = 0 },
		strip(
			button("chevron-left", "Previous print", { step = -1, id = 1 }),
			button("chevron-right", "Next print", { step = 1, id = 1 }),
			label(names[s.print] .. "   /   LT–0" .. s.print, 13, "semibold"), fill(),
			button("scan", "Fit sleeve", { zoom = false, id = 1 }, not s.zoom),
			button("zoom-in", "Inspect print", { zoom = true, id = 1 }, s.zoom)
		),
		ui.column { grow = true, align = "center", justify = "center", style = { background = "#807f79", clip = true },
			ui.column { width = side, height = side, style = { shadow = "0 4px 12px #00000070" },
				ui.image { src = "art/" .. s.print .. ".jpg", width = side, height = side,
					zoom = if s.zoom then side / 540 else nil, fit = "contain" },
			},
		},
		foot(label(if s.zoom then "178%" else "Fit", 11, "bold"), fill(),
			label("960 × 960 px     /     RGB", 11, "medium", muted, true))
	}
end

local function gallery(s: State, w: number, h: number): Element
	local width = math.floor((w - 46) / 3)
	local height = math.max(42, math.floor((h - 104) / 2))
	local function row(start: number): Element
		local cells: { Child } = {}
		for i = start, start + 2 do
			local chosen = s.print == i
			table.insert(cells, ui.column {
				pointer = { print = i, id = 2 }, cursor = "pointer", width = width, height = height,
				align = "center", justify = "center", style = { radius = 4, padding = 4, gap = 4,
					background = if chosen then gold else "#ded9cf", border = true, border_color = if chosen then ink else rule },
				ui.image { src = "art/" .. i .. ".jpg", width = width - 10, height = height - 32, fit = "cover" },
				label(names[i] .. ".jpg", 12, if chosen then "bold" else "medium"),
			})
		end
		return ui.row { style = { gap = 10 }, table.unpack(cells) }
	end
	return ui.column { grow = true, style = { gap = 0 },
		strip(icon("folder-open"), label("Low Tide   /   Proofs", 13, "semibold"), fill(), icon("layout-grid")),
		ui.column { grow = true, align = "center", justify = "center", style = { gap = 10 }, row(1), row(4) },
		foot(label("6 prints", 11, "medium", muted), fill(), label(names[s.print] .. ".jpg", 11, "bold"))
	}
end

local function notes(s: State, id: number, h: number): Element
	local art = id == 3
	local value = if art then s.press else s.log
	return ui.column { grow = true, style = { gap = 0 },
		ui.column { grow = true, style = { padding = 11, gap = 8, background = "#fff8dd", clip = true },
			label(if art then "LOW TIDE    /    SLEEVE  01" else "NORTH JETTY    /    TAKE  03", 11, "bold", "#796039", true),
			ui.input { id = if art then "press" else "log", value = value, change = { edit = id },
				select = { focus = id }, keys = keys, multiline = true, rows = math.clamp(math.floor((h - 86) / 22), 1, 20),
				style = { background = "#fff8dd", color = ink, size = 14, border = false } },
		},
		foot(icon("pencil", 12), label("Session only", 11, "medium", muted), fill(), label(#value .. " B", 11, "medium", muted, true))
	}
end

local function files(sound: Sound): Element
	local items: { Child } = {}
	for i, name in tracks do
		local active = i == sound.track
		table.insert(items, ui.row { grow = true, align = "center", cursor = "pointer",
			pointer = { op = "track", track = i, id = 5 },
			style = { gap = 10, padding = { x = 13 }, background = if active then "#ffe096" else paper,
				border = "bottom", border_color = "#c7c2b9" },
			icon(if active then "audio-lines" else "music", 21), label(name .. ".wav", 14, "semibold"),
			fill(), label("0:16", 12, "medium", muted, true),
		})
	end
	return ui.column { grow = true, style = { gap = 0 },
		strip(icon("folder-open"), label("Field studies", 13, "semibold"), fill(), label("03", 12, "medium", muted, true)),
		ui.column { grow = true, style = { gap = 0 }, table.unpack(items) },
		foot(label("Synthesized  ·  48 kHz mono", 11, "medium", muted))
	}
end

-- Static envelope guides for the three synthesized swells.
local waves: { { number } } = {}
for track = 1, 3 do
	local points: { number } = {}
	for i = 0, 511 do
		local t = i / 511 * 16
		local tide = 0.55 + 0.38 * math.sin(2 * math.pi * t * (0.19 + (track - 1) * 0.06))
		table.insert(points, tide * (0.75 + 0.25 * math.cos(81 * t)) * (if i % 2 == 0 then 1 else -1))
	end
	waves[track] = points
end

local function recorder(sound: Sound, w: number, h: number): Element
	local width = w - 28
	local ms = sound.ms
	local height = math.max(36, h - 110)
	local marks: { Child } = {}
	for i = 0, 4 do table.insert(marks, label(string.format("0:%02d", i * 4), 10, "medium", muted, true)) end
	return ui.column { grow = true, style = { gap = 0 },
		strip(
			button("skip-back", "Rewind", { op = "seek", ms = 0, id = 4 }),
			button(if sound.playing then "pause" else "play", "Play / pause", { op = "toggle", id = 4 }, sound.playing),
			button("square", "Stop", { op = "stop", id = 4 }),
			label(tracks[sound.track] .. ".wav", 14, "bold"), fill(),
			label(string.format("00:%02d.%01d", math.floor(ms / 1000), math.floor(ms / 100) % 10), 14, "bold", ink, true)
		),
		ui.column { grow = true, justify = "center", style = { padding = { x = 13 }, gap = 4 },
			ui.row { justify = "between", table.unpack(marks) },
			ui.column { width = width, height = height, pointer = { seek = true, id = 4 }, cursor = "crosshair",
				style = { background = "#eae4d6", clip = true },
				ui.line { points = waves[sound.track], min = -1, max = 1, baseline = 0, height = height, width = width,
					stroke = 1.5, style = { color = "#005564", border_color = rule } },
				ui.column { float = { top = 0, left = math.floor(ms / 16000 * (width - 2)) },
					width = 2, height = height, style = { background = "#ed4824" } },
			},
		},
		foot(label(if sound.failed then "Output unavailable" elseif sound.playing then "Playing" else "Paused", 11, "bold"),
			fill(), label("Click the envelope to seek", 11, "medium", muted))
	}
end

local function content(s: State, id: number, w: number, h: number, sound: Sound): Element
	if id == 1 then return sleeve(s, w, h) end
	if id == 2 then return gallery(s, w, h) end
	if id == 4 then return recorder(sound, w, h) end
	if id == 5 then return files(sound) end
	return notes(s, id, h)
end

local function frame(s: State, desk: Desk, screen: Screen, win: Panel): Element
	local id = win.id
	local tab = bevel(win.focused)
	tab.radius = { 7, 7, 0, 0 }
	tab.padding = { x = 12 }
	tab.gap = 8
	tab.border_color = ink
	return ui.column {
		key = "window-" .. id, style = { gap = 0 }, float = { top = win.y, left = win.x }, width = win.width, height = win.height,
		to = "provider:meridian", pointer = { action = "pointer", originX = win.x, originY = screen.top + win.y },
		ui.row { height = desk.tab, shrink = false, cursor = "move", align = "end",
			ui.row { height = desk.tab, align = "center", style = tab,
				icon(icons[id], 15), label(titles[id], 15, "bold"), icon("grip-vertical", 13) },
		},
		ui.column { grow = true, style = { gap = 0, background = paper, border = true, border_color = ink,
			radius = { 0, 6, 6, 6 }, clip = true, shadow = "0 5px 14px #00000060" },
			content(s, id, win.width - 2, win.height - desk.tab - 2, desk.sound),
		},
	}
end

local function bar(d: Desk, art: boolean, front: boolean, y: number): Element
	local grip: { Child } = {}
	for _ = 1, 22 do
		table.insert(grip, ui.column { width = 1, height = 13, style = { background = "#817e77" } })
	end
	return ui.row {
		key = if front then "front" else "rear", float = { top = y, left = 0 }, width = d.width, height = d.bar,
		align = "center", cursor = if front then "ns-resize" else "default",
		to = "provider:meridian", pointer = { action = "pointer", originX = 0, originY = y },
		style = { padding = { x = 15 }, gap = 12, gradient = { from = "#fffdf5", to = "#c9c4bb" },
			border = "bottom", border_color = ink },
		icon("layers", 18), label(if art then "Low Tide" else "Field recordings", 15, "bold"),
		ui.row { pointer = { action = "arrange" }, cursor = "pointer", label("Arrange") },
		fill(),
		ui.row { align = "center", style = { gap = 3 }, table.unpack(grip) },
		front and label(if d.pulling then (if d.offset * 2 >= d.height then "Release to switch" else "Pull halfway to switch") else "Pull down", 12, "medium", muted),
		fill(),
		ui.row { pointer = { action = "peek" }, cursor = "pointer", align = "center", style = { gap = 5 },
			icon("rows-2", 14), label(if d.split then "Close split" else "Split") },
		ui.row { pointer = { action = "cycle" }, cursor = "pointer", align = "center", style = { gap = 5 },
			icon("arrow-down-up", 14), label("Cycle"), label("⌘ / Ctrl J", 11, "medium", muted) },
	}
end

local function screenView(s: State, d: Desk, screen: Screen, front: boolean): Element
	local layers: { Child } = { ui.column { float = { top = 0, left = 0 }, width = d.width, height = d.height,
		ui.image { src = if screen.art then "art/chart.jpg" else "art/brick.jpg", width = d.width, height = d.height, fit = "cover" },
	} }
	if not front then table.insert(layers, bar(d, screen.art, false, 0)) end
	for _, win in screen.windows do table.insert(layers, frame(s, d, screen, win)) end
	return ui.column { key = if screen.art then "art" else "sound",
		float = { top = screen.top, left = 0 }, width = d.width, height = screen.height,
		to = "provider:meridian", pointer = { action = "pointer", originX = 0, originY = screen.top },
		style = { clip = true, background = if screen.art then "#063443" else "#943e24" }, table.unpack(layers) }
end

local function send(s: State, m: Data): (State, { any })
	return s, { { to = "provider:meridian", msg = m } }
end

return mod<<State>> {
	about = { version = "0.1", description = "Two live Meridian screens in one Moonframe window." },
	window = { size = { width = 1180, height = 780 }, remember = false },
	keys = keys,
	init = function()
		return { print = 1, zoom = false,
			press = "Keep the sun in vermilion.\nTry warm stock for the first run.",
			log = "Wind from the west. Breakwater for side A.\nLeave two seconds of room tone." }
	end,
	update = function(s: State, m: any): ...any
		if type(m) ~= "table" or (m.button and m.button ~= "left") then return end
		if m.phase and m.phase ~= "down" then return end
		if m.action then return send(s, { action = m.action, width = m.width, height = m.height }) end
		if m.op or m.seek then
			return send(s, { action = "sound", op = if m.seek then "seek" else m.op, id = m.id,
				track = m.track, ms = if m.seek then m.x * 16000 else m.ms })
		end
		if m.edit == 3 then s.press = m.value
		elseif m.edit == 6 then s.log = m.value
		elseif m.print then s.print = m.print
		elseif m.step then s.print = (s.print - 1 + m.step) % 6 + 1
		elseif m.zoom ~= nil then s.zoom = m.zoom end
		return send(s, { action = "focus", id = m.focus or m.id or m.edit })
	end,
	view = function(s: State, app)
		local d: Desk? = app.meridian
		if not d or not d.screens then return ui.text { "Waiting for the Meridian host…" } end
		local layers: { Child } = { ui.column { float = "fill", scroll = true, scrollbar = false, measure = { action = "resize" } } }
		for _, screen in d.screens do table.insert(layers, screenView(s, d, screen, screen.art == d.art)) end
		-- Keep the capture target keyed and one pixel inside GPUI’s clip
		-- even when M01 omits the fully displaced front screen.
		table.insert(layers, bar(d, d.art, true, math.min(d.offset, d.height - 1)))
		return ui.column { grow = true, style = { clip = true }, table.unpack(layers) }
	end,
}
