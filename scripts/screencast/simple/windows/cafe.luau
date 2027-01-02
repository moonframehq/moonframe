local bar_chart = use "bar-chart"

-- How far along the window is: 1 the figures, 2 the week, 3 the hours, 4 all.
local STAGE = 4

local KINDS = {
	{ name = "Coffee", color = "#7c4dff" }, { name = "Pastries", color = "#ff7a45" }, { name = "Lunch", color = "#12b886" },
}
local WEEK = {
	{ "Mon", 620, 310, 280 }, { "Tue", 580, 290, 340 }, { "Wed", 640, 330, 360 }, { "Thu", 700, 360, 390 },
	{ "Fri", 860, 470, 420 }, { "Sat", 1040, 690, 310 }, { "Sun", 930, 610, 180 },
}
local HOURS = { 22, 58, 91, 74, 49, 63, 82, 55, 37, 30, 18 }
local BEST = { { "Flat white", 412 }, { "Almond croissant", 288 }, { "Soup of the day", 173 } }

local function card(props)
	props.style = { padding = 20, gap = 12, radius = 16, background = "#ffffff", border = true, border_color = "#ebe6f5" }
	return ui.column(props)
end

local function title(words: string)
	return ui.text { words, weight = "semibold", style = { color = "#241c3a" } }
end

return mod {
	tab = { title = "Café sales", icon = "coffee", props = { chat = "right", width = 320 } },
	agents = true,
	view = function()
		local buckets = {}
		for index, day in WEEK do
			buckets[index] = { label = day[1], values = { day[2], day[3], day[4] } }
		end
		local figures = { style = { gap = 16 } }
		for _, figure in { { "This week", "$10,710", "#7c4dff" }, { "Best day", "Saturday", "#ff7a45" }, { "Per customer", "$9.20", "#12b886" } } do
			table.insert(figures, ui.column { grow = true, style = { padding = 18, gap = 4, radius = 16, background = figure[3] },
				ui.text { figure[1], style = { color = "#ffffffd0" } },
				ui.text { figure[2], size = "headline", weight = "semibold", style = { color = "#ffffff" } } })
		end
		local hours = { align = "end", height = 110, style = { gap = 7 } }
		for index, value in HOURS do
			table.insert(hours, ui.column { width = 24, align = "center", justify = "end", height = 110, style = { gap = 4 },
				ui.row { width = 24, height = value * 0.9, style = { radius = 6, background = if value > 80 then "#ff7a45" else "#ffd0bd" } },
				ui.text { tostring(index + 6), size = "small", style = { color = "#8b83a0" } } })
		end
		local best = { grow = true, style = { gap = 12 } }
		for index, item in BEST do
			table.insert(best, ui.column { style = { gap = 5 },
				ui.row { ui.text { item[1], style = { color = "#241c3a" } }, ui.spacer(), ui.text { tostring(item[2]), weight = "semibold", style = { color = "#241c3a" } } },
				ui.row { width = 260 * item[2] / 412, height = 8, style = { radius = 4, background = KINDS[index].color } } })
		end
		return ui.column { grow = true, style = { padding = 24, gap = 16, background = "#f7f4fd" },
			ui.row(figures),
			STAGE >= 2 and card { title "Sales by day", bar_chart { buckets = buckets, series = KINDS, height = 210, bar = 54, grow = true, max = 2100 } },
			ui.row { style = { gap = 16 },
				STAGE >= 3 and card { width = 390, title "Customers by hour", ui.row(hours) },
				STAGE >= 4 and card { grow = true, title "Best sellers", ui.column(best) } },
		}
	end,
}
