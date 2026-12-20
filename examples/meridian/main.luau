-- Both screens share a shell, but each owns its edits. The native provider
-- supplies the visible rectangles in painter's order, in logical pixels.
type State = { print: number, zoom: boolean, press: string, log: string }
type Sound = { track: number, name: string, duration: number, ms: number, playing: boolean, failed: boolean }
type Tool = { mount: string, version: number, seq: string, sound: Sound }
type Item = { item: string, label: string }
type Panel = { id: number, focused: boolean, x: number, y: number, width: number, height: number }
type Screen = { art: boolean, top: number, height: number, windows: { Panel } }
type Carry = { name: string, x: number, playX: number, y: number, width: number, height: number,
	keyboard: boolean, overPin: boolean, overPlay: boolean }
type Desk = { seed: { print: number, zoom: boolean, press: string?, log: string? }, ticket: number, carry: Carry?, studio: string, width: number, height: number, art: boolean, offset: number, bar: number, tab: number,
	split: boolean, pulling: boolean, screens: { Screen }, sound: Sound,
	pinned: boolean, connected: boolean, tracks: { string }, tool: Tool?, toolHeight: number,
	menu: string, notice: string, items: { Item } }

local ink, muted, paper, gold = "#192329", "#545750", "#f1ede4", "#ffca32"
local rule = "#a6a198"
local names = { "Pacific", "Ember", "Lagoon", "Coral", "Graphite", "Dusk" }
local titles = { "Sleeve", "Artwork", "Press notes", "Field recorder", "Clips", "Session log" }
local icons = { "layers", "images", "pencil-line", "audio-lines", "folder", "notebook" }
-- Key bindings are static. Stamp keyboard actions with the instance in
-- the last rendered snapshot. Pointer callbacks retain their original stamp.
local current: Desk? = nil
local initial: State? = nil
local keys: { [string]: any } = {
	["secondary-j"] = { action = "cycle" }, ["secondary-k"] = { action = "peek" },
	["secondary-l"] = { action = "launcher" }, ["secondary-b"] = { action = "shelf" },
	["secondary-7"] = { proofKey = "next" }, ["secondary-8"] = { proofKey = "zoom" },
	["secondary-shift-c"] = { action = "next-clip", shortcut = true },
	["secondary-shift-d"] = { action = "pickup", shortcut = true },
	["secondary-shift-i"] = { action = "drop-pin", shortcut = true },
	["secondary-shift-p"] = { action = "drop-play", shortcut = true },
	["secondary-shift-s"] = { action = "stage", shortcut = true },
	["secondary-shift-r"] = { action = "restart", shortcut = true }, escape = { action = "cancel" },
}
for i = 1, #titles do keys["secondary-" .. i] = { action = "launch", id = i } end

-- Use letters with explicit modifiers. Leave arrows, Space, Return and
-- editing shortcuts to the editor, including during composition.
type Shortcut = { key: string, label: string, kind: string, delta: number? }
local shortcuts: { Shortcut } = {
	{ key = "N", label = "Play / pause in Studio", kind = "studio" },
	{ key = "T", label = "Seek back 1 s in Studio", kind = "studio", delta = -1000 },
	{ key = "G", label = "Seek forward 1 s in Studio", kind = "studio", delta = 1000 },
	{ key = "J", label = "Play / pause in Artwork", kind = "mounted" },
	{ key = "B", label = "Seek back 1 s in Artwork", kind = "mounted", delta = -1000 },
	{ key = "F", label = "Seek forward 1 s in Artwork", kind = "mounted", delta = 1000 },
	{ key = "A", label = "Stop in Artwork", kind = "stop" },
	{ key = "H", label = "Hide / show recorder", kind = "collapse" },
	{ key = "M", label = "Pin or reconnect recorder", kind = "pin" },
	{ key = "O", label = "Remove recorder", kind = "close" },
}
for _, row in shortcuts do
	keys["secondary-shift-" .. string.lower(row.key)] = { recorder = row.kind, delta = row.delta }
end

-- A field needs Escape only while there is something for Meridian to cancel.
local editing = table.clone(keys)
editing.escape = nil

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
			label("⌘ / Ctrl    7 next print    8 zoom", 11, "medium", muted), fill(),
			label("960 × 960 px     /     RGB", 11, "medium", muted, true))
	}
end

local function action(text: string, message: Data, active: boolean?): Element
	local style = bevel(active)
	style.padding = { x = 10 }
	return ui.row { pointer = message, cursor = "pointer", height = 27, align = "center",
		style = style, label(text, 12, "bold") }
end

local function transport(tool: Tool, studio: string, op: string, ms: number?): Data
	return { action = "transport", studio = studio, op = op, mount = tool.mount, seq = tool.seq, version = tool.version, duration = tool.sound.duration, ms = ms }
end

-- Resolve the same stamped command as the visible control. In particular,
-- never fall back to Studio when the mounted view is hidden or revoked.
local function recorderKey(d: Desk, kind: string, delta: number?): Data
	-- Artwork owns its slot even when Studio could not restart.
	if d.carry or (d.studio == "" and kind ~= "close") then return nil end
	local function seek(sound: Sound): number
		return math.clamp(sound.ms + (delta or 0), 0, sound.duration)
	end
	if kind == "studio" then
		if d.art and not d.split then return nil end
		return { action = "sound", studio = d.studio, id = 4, shortcut = true,
			op = if delta then "seek" else "toggle", ms = if delta then seek(d.sound) else nil }
	elseif kind == "mounted" or kind == "stop" then
		local tool = d.tool
		if not tool then return nil end
		local op = if delta then "seek" elseif kind == "stop" then "stop" elseif tool.sound.playing then "pause" else "resume"
		return transport(tool, d.studio, op, if delta then seek(tool.sound) else nil)
	elseif (kind == "pin" and not d.connected and (d.pinned or d.split or not d.art))
		or (kind == "collapse" and d.connected) or (kind == "close" and d.pinned) then
		return { action = kind, studio = d.studio }
	end
	return nil
end

local function mounted(d: Desk, w: number): Element
	local tool = d.tool
	if not tool then
		return strip(icon("audio-lines"), label("Field recorder", 13, "bold"), fill(),
			if d.studio == "" then action("Restart Studio", { action = "restart", studio = d.studio })
			elseif d.connected then action("Expand", { action = "collapse", studio = d.studio }) else action("Connect", { action = "pin", studio = d.studio }),
			button("x", "Remove recorder", { action = "close", studio = d.studio }))
	end
	local sound = tool.sound
	local width = w - 22
	local ms = sound.ms
	return ui.column { height = d.toolHeight, shrink = false, style = { gap = 5, background = "#003f49" },
		strip(button(if sound.playing then "pause" else "play", if sound.playing then "Pause in Artwork" else "Play in Artwork",
				transport(tool, d.studio, if sound.playing then "pause" else "resume"), sound.playing),
			button("square", "Stop in Artwork", transport(tool, d.studio, "stop")),
			label(if sound.failed then "Output unavailable" else sound.name .. ".wav", 13, "bold"),
			fill(), label(string.format("0:%02d.%d", math.floor(ms / 1000), math.floor(ms / 100) % 10), 13, "bold", ink, true),
			button("minus", "Collapse recorder", { action = "collapse", studio = d.studio }),
			button("x", "Remove recorder", { action = "close", studio = d.studio })),
		ui.row { align = "center", justify = "center",
			ui.row { width = width, height = 17, cursor = "crosshair", tooltip = "Seek in Artwork", accessibility_label = "Seek in Artwork recording",
				pointer = transport(tool, d.studio, "seek"), style = { background = "#34717a", radius = 3, clip = true },
				ui.row { width = math.max(2, math.floor(width * ms / sound.duration)), height = 17, style = { background = gold } } },
		},
	}
end

local function gallery(s: State, w: number, h: number, d: Desk): Element
	if d.pinned then h -= if d.tool then d.toolHeight else 39 end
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
		d.pinned and mounted(d, w),
		strip(icon("folder-open"), label("Low Tide   /   Proofs", 13, "semibold"), fill(), icon("layout-grid")),
		ui.column { grow = true, align = "center", justify = "center", style = { gap = 10 }, row(1), row(4) },
		foot(label("6 prints", 11, "medium", muted), fill(), label(names[s.print] .. ".jpg", 11, "bold"))
	}
end

local function notes(s: State, id: number, h: number, focused: boolean, d: Desk): Element
	local studio = d.studio
	local cancellable = d.split or d.carry ~= nil or d.menu ~= "" or d.notice ~= ""
	local art = id == 3
	local value = if art then s.press else s.log
	return ui.column { grow = true, style = { gap = 0 },
		ui.column { grow = true, style = { padding = 11, gap = 8, background = "#fff8dd", clip = true },
			label(if art then "LOW TIDE    /    SLEEVE  01" else "NORTH JETTY    /    TAKE  03", 11, "bold", "#796039", true),
			ui.input { id = if art then "press" else "log", value = value, focus = focused, change = { edit = id, studio = if art then nil else studio },
				select = { focus = id, studio = if art then nil else studio }, keys = if cancellable then keys else editing, multiline = true, rows = math.clamp(math.floor((h - 86) / 22), 1, 20),
				style = { background = "#fff8dd", color = ink, size = 14, border = false } },
		},
		foot(icon("pencil", 12), label("Local draft", 11, "medium", muted), fill(), label(#value .. " B", 11, "medium", muted, true))
	}
end

local function files(d: Desk): Element
	local sound, tracks, studio = d.sound, d.tracks, d.studio
	local items: { Child } = {}
	for i, name in tracks do
		local active = i == sound.track
		table.insert(items, ui.row { grow = true, align = "center", cursor = "pointer",
			accessibility_label = (if active then "Selected clip " else "Select clip ") .. name,
			pointer = { op = "track", track = i, id = 5, studio = studio },
			style = { gap = 10, padding = { x = 13 }, background = if active then "#ffe096" else paper,
				border = "bottom", border_color = "#c7c2b9" },
			icon(if active then "audio-lines" else "music", 21), label(name .. ".wav", 14, "semibold"),
			fill(), label("0:16", 12, "medium", muted, true),
		})
	end
	return ui.column { grow = true, style = { gap = 0 },
		if d.split then ui.row { key = "carry", height = 39, shrink = false, align = "center", cursor = "move",
			to = "provider:meridian", pointer = { action = "drag-clip", studio = studio, ticket = d.ticket, clip = sound.track },
			accessibility_label = "Pick up " .. sound.name .. " for Artwork",
			tooltip = "Drag the selected clip into Artwork   ·   ⌘ / Ctrl ⇧ D",
			style = { padding = { x = 12 }, gap = 8, background = gold },
			icon("grip-vertical"), label("Drag " .. sound.name .. ".wav", 13, "bold"), fill(),
			label("⌘ / Ctrl ⇧ D", 11, "bold"),
		} else strip(icon("folder-open"), label("Field studies", 13, "semibold"), fill(), label("Split to carry", 12, "medium", muted)),
		ui.column { grow = true, style = { gap = 0 }, table.unpack(items) },
		foot(label("48 kHz mono", 11, "medium", muted), fill(), label("Next   ·   ⌘ / Ctrl ⇧ C", 11, "medium", muted))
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

local function recorder(sound: Sound, w: number, h: number, d: Desk): Element
	local width = w - 28
	local ms = sound.ms
	local height = math.max(36, h - 110)
	local marks: { Child } = {}
	for i = 0, 4 do table.insert(marks, label(string.format("0:%02d", i * 4), 10, "medium", muted, true)) end
	return ui.column { grow = true, style = { gap = 0 },
		strip(
			button("skip-back", "Rewind", { op = "seek", ms = 0, id = 4, studio = d.studio }),
			button(if sound.playing then "pause" else "play", if sound.playing then "Pause in Studio" else "Play in Studio", { op = "toggle", id = 4, studio = d.studio }, sound.playing),
			button("square", "Stop in Studio", { op = "stop", id = 4, studio = d.studio }),
			label(sound.name .. ".wav", 14, "bold"), fill(),
			action("To shelf", { action = "stage", studio = d.studio }, true),
			if d.connected then label("Pinned in Artwork", 12, "bold", muted) else action("Pin in Artwork", { action = "pin", studio = d.studio }),
			label(string.format("00:%02d.%01d", math.floor(ms / 1000), math.floor(ms / 100) % 10), 14, "bold", ink, true)
		),
		ui.column { grow = true, justify = "center", style = { padding = { x = 13 }, gap = 4 },
			ui.row { justify = "between", table.unpack(marks) },
			ui.column { width = width, height = height, accessibility_label = "Seek in Studio recording", pointer = { seek = true, id = 4, studio = d.studio, duration = sound.duration }, cursor = "crosshair",
				style = { background = "#eae4d6", clip = true },
				ui.line { points = waves[sound.track], min = -1, max = 1, baseline = 0, height = height, width = width,
					stroke = 1.5, style = { color = "#005564", border_color = rule } },
				ui.column { float = { top = 0, left = math.floor(ms / sound.duration * (width - 2)) },
					width = 2, height = height, style = { background = "#ed4824" } },
			},
		},
		foot(label(if sound.failed then "Output unavailable" elseif sound.playing then "Playing" else "Paused", 11, "bold"),
			fill(), label("Click the envelope to seek", 11, "medium", muted))
	}
end

local function content(s: State, id: number, w: number, h: number, d: Desk, focused: boolean): Element
	local sound = d.sound
	if id == 1 then return sleeve(s, w, h) end
	if id == 2 then return gallery(s, w, h, d) end
	if (id == 4 or id == 5) and d.studio == "" then
		return ui.column { grow = true, align = "center", justify = "center", style = { gap = 10 },
			label("Studio offline", 15, "bold"), action("Restart Studio", { action = "restart", studio = d.studio }, true) }
	end
	if id == 4 then return recorder(sound, w, h, d) end
	if id == 5 then return files(d) end
	return notes(s, id, h, focused, d)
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
		to = "provider:meridian", pointer = { action = "pointer", originX = win.x, originY = screen.top + win.y, studio = if screen.art then nil else desk.studio },
		ui.row { height = desk.tab, shrink = false, cursor = "move", align = "end",
			ui.row { height = desk.tab, align = "center", style = tab,
				icon(icons[id], 15), label(titles[id], 15, "bold"), icon("grip-vertical", 13) },
		},
		ui.column { grow = true, style = { gap = 0, background = paper, border = true, border_color = ink,
			radius = { 0, 6, 6, 6 }, clip = true, shadow = "0 5px 14px #00000060" },
			content(s, id, win.width - 2, win.height - desk.tab - 2, desk, win.focused),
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
		ui.row { pointer = { action = "launcher" }, cursor = "pointer", align = "center", style = { gap = 5 },
			icon("layout-grid", 16), label("Launch", 13, "bold"), label("⌘ / Ctrl L", 11, "medium", muted), icon("chevron-down", 12) },
		label(if art then "Low Tide" else "Field recordings", 15, "bold"),
		ui.row { pointer = { action = "arrange" }, cursor = "pointer", label("Arrange") },
		fill(),
		ui.row { align = "center", style = { gap = 3 }, table.unpack(grip) },
		front and label(if d.pulling then (if d.offset * 2 >= d.height then "Release to switch" else "Pull halfway to switch") else "Pull down", 12, "medium", muted),
		fill(),
		ui.row { pointer = { action = "shelf" }, cursor = "pointer", align = "center", style = { gap = 6 },
			icon("layers", 15), label("Shelf", 13, "bold"),
			ui.row { align = "center", justify = "center", width = 23, height = 20,
				style = { radius = 4, background = if #d.items > 0 then gold else "#b9b5ae" },
				label(tostring(#d.items), 12, "bold") } },
		ui.row { pointer = { action = "peek" }, cursor = "pointer", align = "center", style = { gap = 5 },
			icon("rows-2", 14), label(if d.split then "Close split" else "Split"), label("⌘ / Ctrl K", 11, "medium", muted) },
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

-- Absorb mouse-down above the backdrop or underlying window. Only the
-- named click (including an accessibility activation) runs the command.
local shield = { shield = true }

local function menuTop(d: Desk, height: number): number
	return math.min(d.offset + d.bar + 4, math.max(0, d.height - height))
end

-- Leave a bar of clearance for the window edge and shadow, even when
-- the open split would place the last command against the bottom.
local function launcherTop(d: Desk): number
	local launch = 39 + 2 * 28 + #titles * 40 + 44
	local recorder = 39 + #shortcuts * 30 + 26
	return menuTop(d, math.max(launch, recorder) + 2 + d.bar)
end

local function recorderMenu(d: Desk): Element
	local rows: { Child } = {
		strip(icon("keyboard"), label("Recorder", 15, "bold"), fill(), label("⌘ / Ctrl + Shift", 12, "bold")),
	}
	for _, row in shortcuts do
		local msg = recorderKey(d, row.kind, row.delta)
		table.insert(rows, ui.row { height = 30, align = "center", to = if msg then "provider:meridian" else nil, msg = msg,
			accessibility_label = row.label, style = { padding = { x = 14 }, border = "bottom", border_color = rule },
			label(row.label, 13, "medium", if msg then ink else muted), fill(), label(row.key, 13, "bold") })
	end
	local hint = if d.split then "Esc to close  ·  C next clip  ·  D pick up" else "Esc to close  ·  ⌘ / Ctrl K to split"
	table.insert(rows, foot(label(hint, 12, "medium", muted)))
	return ui.column { float = { top = launcherTop(d), left = 330 }, width = 290, pointer = shield,
		style = { gap = 0, background = paper, radius = 6, border = true, border_color = ink, clip = true,
			shadow = "0 8px 20px #00000070" }, table.unpack(rows) }
end

local function popover(d: Desk): Element
	local launch = d.menu == "launcher"
	local rows: { Child } = {
		strip(icon(if launch then "layout-grid" else "layers"),
			label(if launch then "Launch" else "Shelf", 15, "bold"), fill(),
			label(if launch then "⌘ / Ctrl L" else "⌘ / Ctrl B", 11, "medium", muted),
			button("x", "Dismiss", { action = "dismiss" })),
	}
	if launch then
		for i, title in titles do
			if i == 1 or i == 4 then
				table.insert(rows, ui.row { height = 28, align = "center", style = { padding = { x = 14 }, background = "#07505b" },
					label(if i == 1 then "ARTWORK    /    LOW TIDE" else "STUDIO    /    FIELD RECORDINGS", 11, "bold", "#fff9de", true) })
			end
			table.insert(rows, ui.row { height = 40, pointer = { action = "launch", id = i, studio = if i < 4 then nil else d.studio }, cursor = "pointer", align = "center",
				style = { padding = { x = 14 }, gap = 10, border = "bottom", border_color = rule },
				icon(icons[i]), label(title, 14, "semibold"), fill(), label("⌘ / Ctrl " .. i, 12, "medium", muted) })
		end
		table.insert(rows, ui.row { height = 44, pointer = { action = "restart", studio = d.studio }, cursor = "pointer",
			tooltip = "Stop playback, clear Studio’s shelf items and disconnect the recorder",
			align = "center", style = { padding = { x = 14 }, gap = 10, background = "#fff1c7" },
			icon("rotate-cw"), label("Restart Studio", 14, "bold"), fill(), label("⌘ / Ctrl ⇧ R", 12, "medium", muted) })
	else
		for _, item in d.items do
			table.insert(rows, ui.row { height = 48, align = "center",
				style = { padding = { x = 10 }, gap = 9, border = "bottom", border_color = rule },
				icon("audio-lines"), label(item.label .. ".wav", 14, "bold"), fill(),
				if d.art then action("Load & pin", { action = "load", item = item.item }, true)
					else action("Go to Artwork", { action = "launch", id = 2 }),
				button("x", "Remove from shelf", { action = "remove", item = item.item }) })
		end
		if #d.items == 0 then
			table.insert(rows, ui.column { align = "center", style = { padding = 16, gap = 10 },
				label("Choose To shelf in the field recorder."), action("Open Studio", { action = "launch", id = 4, studio = d.studio }) })
		end
		table.insert(rows, foot(label("Load replaces the current clip and waits for Play.", 11, "medium", muted)))
	end
	return ui.column { float = { top = if launch then launcherTop(d) else menuTop(d, 350),
			left = if launch then 10 else math.max(0, d.width - 390) }, width = if launch then 310 else 380,
		style = { gap = 0, background = paper, radius = 6, border = true, border_color = ink, clip = true,
			shadow = "0 8px 20px #00000070" }, table.unpack(rows) }
end

local function destination(c: Carry, play: boolean, d: Desk): Element
	local active = if play then c.overPlay else c.overPin
	local hint = if c.keyboard then (if play then "⌘ / Ctrl ⇧ P" else "⌘ / Ctrl ⇧ I") else "Drop here"
	return ui.column { float = { left = if play then c.playX else c.x, top = c.y },
		pointer = if c.keyboard then shield else nil,
		accessibility_label = if play then "Play " .. c.name .. " in Artwork" else "Pin " .. c.name .. " paused in Artwork",
		msg = if c.keyboard then { action = if play then "drop-play" else "drop-pin", studio = d.studio, ticket = d.ticket } else nil,
		cursor = if c.keyboard then "pointer" else nil,
		width = c.width, height = c.height, align = "center", justify = "center",
		style = { gap = 4, background = if active then gold else "#fff8dd",
			border = true, border_color = ink, radius = 6, shadow = "0 4px 14px #00000060" },
		ui.row { align = "center", style = { gap = 6 },
			icon(if play then "play" else "pin"), label(if play then "Play" else "Pin paused", 15, "bold") },
		label(c.name .. "   ·   " .. hint, 12, "semibold", muted),
	}
end

local function send(s: State, m: Data): (State, { any })
	return s, { { to = "provider:meridian", msg = m } }
end

return mod<<State>> {
	about = { version = "0.1", description = "Two live Meridian screens in one Moonframe window." },
	window = { size = { width = 1180, height = 780 }, remember = false },
	keys = keys,
	init = function()
		return { print = 0, zoom = false,
			press = "Keep the sun in vermilion.\nTry warm stock for the first run.",
			log = "Wind from the west. Breakwater for side A.\nLeave two seconds of room tone." }
	end,
	update = function(s: State, m: any): ...any
		if type(m) ~= "table" or m.shield or (m.button and m.button ~= "left") then return end
		if m.phase and m.phase ~= "down" then return end
		local d = current
		if not d or (m.studio and m.studio ~= d.studio) then return end
		if s.print == 0 and initial then
			s = table.clone(initial)
			initial = nil
		end
		if m.proofKey then
			if not d.art or d.carry then return s end
			if m.proofKey == "next" then s.print = s.print % #names + 1 else s.zoom = not s.zoom end
			return send(s, { action = "proof", proof = s.print, zoom = s.zoom })
		end
		if m.recorder then
			local msg = recorderKey(d, m.recorder, m.delta)
			if msg then return send(s, msg) end
			return s
		end
		if m.action then
			return send(s, { action = m.action, width = m.width, height = m.height, id = m.id,
				studio = if m.shortcut then d.studio else m.studio,
				ticket = m.ticket or d.ticket, item = m.item, op = m.op, mount = m.mount, version = m.version, seq = m.seq,
				ms = if m.op == "seek" then math.clamp(m.x, 0, 1) * m.duration else nil })
		end
		if m.op or m.seek then
			return send(s, { action = "sound", studio = m.studio, op = if m.seek then "seek" else m.op, id = m.id,
				track = m.track, ms = if m.seek then m.x * m.duration else m.ms })
		end
		if m.edit == 3 then s.press = m.value
		elseif m.edit == 6 then s.log = m.value
		elseif m.print then s.print = m.print
		elseif m.step then s.print = (s.print - 1 + m.step) % 6 + 1
		elseif m.zoom ~= nil then s.zoom = m.zoom end
		return send(s, { action = "focus", studio = m.studio, id = m.focus or m.id or m.edit,
			draft = if m.edit then m.value else nil, proof = s.print, zoom = s.zoom })
	end,
	view = function(s: State, app)
		local d: Desk? = app.meridian
		if not d or not d.screens then return ui.text { "Waiting for the Meridian host…" } end
		current = d
		if s.print == 0 then
			s = { print = d.seed.print, zoom = d.seed.zoom, press = d.seed.press or s.press, log = d.seed.log or s.log }
			initial = s
		end
		local layers: { Child } = { ui.column { float = "fill", scroll = true, scrollbar = false, measure = { action = "resize" } } }
		for _, screen in d.screens do table.insert(layers, screenView(s, d, screen, screen.art == d.art)) end
		-- Keep the capture target keyed and one pixel inside GPUI’s clip
		-- even when M01 omits the fully displaced front screen.
		table.insert(layers, bar(d, d.art, true, math.min(d.offset, d.height - 1)))
		if d.carry then
			table.insert(layers, destination(d.carry, false, d))
			table.insert(layers, destination(d.carry, true, d))
			table.insert(layers, ui.row { float = { left = d.carry.x, top = d.carry.y + d.carry.height + 6 },
				width = d.carry.playX - d.carry.x + d.carry.width, height = 24, justify = "center", align = "center",
				style = { background = ink, radius = 4 }, label("ARTWORK    /    Pin recorder    ·    Esc cancels", 11, "bold", paper) })
		end
		if d.menu ~= "" then
			table.insert(layers, ui.column { float = "fill", pointer = { action = "dismiss" } })
			table.insert(layers, popover(d))
			if d.menu == "launcher" then table.insert(layers, recorderMenu(d)) end
		end
		if d.notice ~= "" then
			table.insert(layers, ui.row { float = { top = d.bar + 5, left = 340 },
				action(d.notice .. "    ×", { action = "dismiss" }, true) })
		end
		return ui.column { grow = true, style = { clip = true }, table.unpack(layers) }
	end,
}
