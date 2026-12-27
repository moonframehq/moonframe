-- How far along the window is: 1 the color, 2 the sun, 3 the band, 4 all.
local STAGE = 4

local BACK, SUN, INK = "#ff2f7d", "#ffe14d", "#2b0a4f"
local SIZE = 620

local function sun()
	local paths = {}
	for ray = 1, 28 do
		local turn = ray / 28 * 2 * math.pi
		local long = if ray % 2 == 0 then 300 else 252
		table.insert(paths, { stroke = 22, color = if ray % 2 == 0 then SUN else "#ff9a3d", points = {
			SIZE / 2 + math.cos(turn) * 150, SIZE / 2 + math.sin(turn) * 150,
			SIZE / 2 + math.cos(turn) * long, SIZE / 2 + math.sin(turn) * long } })
	end
	for line = -126, 126, 6 do
		local half = math.sqrt(math.max(0, 128 * 128 - line * line))
		table.insert(paths, { stroke = 6.6, color = if line > 20 and line // 6 % 4 == 0 then BACK else SUN,
			points = { SIZE / 2 - half, SIZE / 2 + line, SIZE / 2 + half, SIZE / 2 + line } })
	end
	return ui.paths { paths = paths, width = SIZE, height = SIZE }
end

local function big(words: string, color: string)
	return ui.text { words, style = { size = 96, weight = "bold", color = color, line_height = 0.95 } }
end

return mod {
	tab = { title = "Gig poster", icon = "megaphone", props = { chat = "float", width = 300, height = 150 } },
	agents = true,
	view = function()
		return ui.row { grow = true, align = "center", style = { gap = 10, padding = { 0, 0, 0, 56 }, background = BACK },
			ui.column { width = 480, style = { gap = 26 },
				STAGE >= 3 and ui.column { style = { gap = 0 }, big("LOUD", "#ffffff"), big("WEATHER", SUN), big("CLUB", "#ffffff") },
				STAGE >= 4 and ui.column { style = { gap = 6 },
					ui.text { "Saturday, January 16", style = { size = 34, weight = "bold", color = INK } },
					ui.text { "The Boiler Room, doors at 8", style = { size = 26, weight = "semibold", color = INK } } } },
			STAGE >= 2 and sun(),
		}
	end,
}
