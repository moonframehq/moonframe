-- The closing screen's chart once it is changed: the bars of the
-- `spotlight-bars` demo in other colors, each with its figure.
local MONTHS: { { any } } = {
	{ "JAN", 90 }, { "FEB", 145 }, { "MAR", 117 }, { "APR", 136 },
	{ "MAY", 193 }, { "JUN", 158 }, { "JUL", 112 }, { "AUG", 170 },
}
local COLORS = { "#22d3ee", "#38bdf8", "#60a5fa", "#818cf8", "#a78bfa", "#c084fc", "#e879f9", "#f472b6" }

local columns = {}
for index, month in MONTHS do
	columns[index] = ui.column {
		grow = true,
		gap = "small",
		align = "center",
		ui.text { `${month[2]}k`, style = { font = "mono", size = 11 } },
		ui.column {
			width = 58,
			height = math.floor(month[2] / 193 * 122),
			style = { radius = 12, gradient = `180deg, {COLORS[index]}, {COLORS[index]}66` },
		},
		ui.text { month[1], style = { font = "mono", size = 12 } },
	}
end

return {
	ask = "a changed chart",
	variants = {
		{ name = "charts-changed", width = 600, height = 236, body = ui.row { height = 200, gap = "none", align = "end", table.unpack(columns) } },
	},
}
