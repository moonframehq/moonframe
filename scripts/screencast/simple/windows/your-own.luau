-- The closing screen's last tile: a picture no component draws, beside the
-- code that draws it. SOURCE is `year` below, so change them together.
local code_view = use "code-view"

local SOURCE = [[
local rays = {}
for week, loaves in baked do
  local turn = week / 52 * 2 * math.pi
  local x, y = math.sin(turn), -math.cos(turn)
  rays[week] = ray(x, y, 34, 34 + loaves)
end
return ui.paths { paths = rays }]]

local MIDDLE = 105

local baked = {}
for week = 1, 52 do
	baked[week] = 34 + 20 * math.sin(week / 52 * 4 * math.pi - 1) + 11 * math.sin(week * 2.3)
end

local function ray(x: number, y: number, from: number, to: number)
	local warm = math.clamp((to - from) / 66, 0, 1)
	return {
		points = { MIDDLE + x * from, MIDDLE + y * from, MIDDLE + x * to, MIDDLE + y * to },
		stroke = 5,
		color = string.format("#%02x%02x%02x", 255, 90 + math.floor(130 * warm), 70 + math.floor(40 * warm)),
	}
end

local function year()
	local rays = {}
	for week, loaves in baked do
		local turn = week / 52 * 2 * math.pi
		local x, y = math.sin(turn), -math.cos(turn)
		rays[week] = ray(x, y, 34, 34 + loaves)
	end
	return ui.paths { paths = rays, width = 2 * MIDDLE, height = 2 * MIDDLE }
end

return {
	ask = "a UI of your own",
	variants = {
		{
			name = "your-own",
			width = 600,
			height = 250,
			body = ui.row {
				gap = "normal",
				align = "center",
				ui.column { grow = true, height = 210, code_view { text = SOURCE, language = "lua", numbers = false } },
				year(),
			},
		},
	},
}
