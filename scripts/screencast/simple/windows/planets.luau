local button_group = use "button-group"

-- How far along the window is: 1 the sky, 2 the small planets, 3 the giants, 4 all.
local STAGE = 4

-- Diameters in thousands of km, and the bands of each, from its north.
local PLANETS = {
	{ id = "Mercury", across = 4.9, day = "176 days", bands = { "#b8aea4", "#8f867d" } },
	{ id = "Venus", across = 12.1, day = "117 days", bands = { "#f3dfae", "#dcb875" } },
	{ id = "Earth", across = 12.8, day = "24 hours", bands = { "#eaf4ff", "#4f9de0", "#3f8f6a", "#3b82c9", "#eaf4ff" } },
	{ id = "Mars", across = 6.8, day = "24.7 hours", bands = { "#e88b5d", "#b9532f" } },
	{ id = "Jupiter", across = 143, day = "9.9 hours",
		bands = { "#b59a83", "#e9d8c0", "#b9764f", "#f1e4cf", "#d9b28c", "#a9623f", "#efdcc2", "#c79a76", "#e6d2b8", "#a88c76" } },
	{ id = "Saturn", across = 120.5, day = "10.7 hours",
		bands = { "#c9b27e", "#ead9a6", "#d8bf85", "#f2e5bd", "#dcc48d", "#e8d6a2", "#bfa670" } },
	{ id = "Uranus", across = 51.1, day = "17.2 hours", bands = { "#bfeef0", "#93dbe0", "#7cc9d2" } },
	{ id = "Neptune", across = 49.5, day = "16.1 hours", bands = { "#6fa0f5", "#3f6fe0", "#3459c4" } },
}
local SCALE, WIDTH, HEIGHT, GAP = 1.95, 1110, 300, 25

local function mix(from: string, to: string, part: number)
	local out = "#"
	for at = 2, 6, 2 do
		local a, b = tonumber(string.sub(from, at, at + 1), 16) or 0, tonumber(string.sub(to, at, at + 1), 16) or 0
		out ..= string.format("%02x", math.floor(a + (b - a) * part))
	end
	return out
end

local function sky()
	local paths = {}
	for star = 1, 40 do
		local x, y = (star * 137.5) % WIDTH, (star * 71.3) % HEIGHT
		table.insert(paths, { points = { x, y, x + 1.5, y }, stroke = 1.5, color = if star % 3 == 0 then "#ffffff90" else "#ffffff3c" })
	end
	local x = 6
	for index, planet in PLANETS do
		local radius = planet.across * SCALE / 2
		local ring = planet.id == "Saturn"
		x += radius + (if ring then 36 else 0)
		if (index <= 4 and STAGE >= 2) or STAGE >= 3 then
			local function halo(back: boolean)
				for turn = 0, 4 do
					local points = {}
					for step = 0, 40 do
						local angle = math.pi * step / 40 + (if back then math.pi else 0)
						table.insert(points, x + math.cos(angle) * (radius + 12 + turn * 5))
						table.insert(points, HEIGHT / 2 + math.sin(angle) * (12 + turn * 2.4))
					end
					table.insert(paths, { points = points, stroke = if turn == 3 then 1 else 3.5, color = "#d9c591" })
				end
			end
			if ring then
				halo(true)
			end
			local thick = if radius > 14 then 2 else 1
			for line = -radius, radius, thick do
				local half = math.sqrt(math.max(0, radius * radius - line * line))
				if half > 0.4 then
					local place = (line + radius) / (2 * radius) * (#planet.bands - 1)
					local band = math.min(math.floor(place), #planet.bands - 2)
					table.insert(paths, { points = { x - half, HEIGHT / 2 + line, x + half, HEIGHT / 2 + line }, stroke = thick + 0.4,
						color = mix(planet.bands[band + 1], planet.bands[band + 2], place - band) })
				end
			end
			if ring then
				halo(false)
			end
		end
		x += radius + GAP + (if ring then 30 else 0)
	end
	return ui.paths { paths = paths, width = WIDTH, height = HEIGHT }
end

return mod {
	tab = { title = "Planets", icon = "orbit", props = { chat = "bottom", height = 170 } },
	agents = true,
	init = function(previous)
		local state = previous or {}
		state.pick = state.pick or "Saturn"
		return state
	end,
	update = function(state, msg)
		if type(msg) == "table" and msg.select then
			state.pick = msg.select
		end
	end,
	view = function(state)
		local buttons, picked = {}, PLANETS[1]
		for index, planet in PLANETS do
			buttons[index] = { id = planet.id, label = planet.id }
			picked = if planet.id == state.pick then planet else picked
		end
		local function fact(label: string, value: string)
			return ui.column { width = 200, style = { gap = 4 }, ui.text { label, size = "small", tone = "muted" },
				ui.text { value, size = "title", weight = "semibold" } }
		end
		return ui.column { grow = true, align = "center", justify = "center", style = { padding = 20, gap = 18, background = "#07080f" },
			ui.column { width = WIDTH, style = { gap = 4 },
				ui.text { "The planets, to scale", size = "headline", weight = "semibold" },
				ui.text { "Sizes are real. The distances between them are not.", tone = "muted" } },
			ui.memo("sky", { STAGE }, sky),
			ui.column { width = WIDTH, height = 96, align = "center", style = { gap = 16 },
				STAGE >= 4 and button_group { selected = state.pick, buttons = buttons },
				STAGE >= 4 and ui.row { width = WIDTH, justify = "center",
					fact("Across", if picked.across >= 100 then `{math.floor(picked.across)},000 km` else `{math.floor(picked.across * 10) * 100} km`),
					fact("Beside Earth", string.format("%.1f times as wide", picked.across / 12.8)),
					fact("Noon to noon", picked.day) } },
		}
	end,
}
