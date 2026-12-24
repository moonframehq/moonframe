local slider = use "slider"
local line_chart = use "line-chart"

local WIDTH = 640
local YEARS = 30
local RENT = "warning"

-- Example figures, until the user puts in their own.
local DEFAULTS = {
	price = 400000, rent = 2200, years = 7, down = 20,
	rate = 6.5, term = 30, growth = 3, rent_growth = 3,
	invest = 5, upkeep = 2, buying = 3, selling = 6, room = 900, second = 520000,
}

local SHARED = {
	{ key = "room", label = "Spare room, rented out ($ a month)", min = 0, max = 2500, step = 50 },
	{ key = "years", label = "Years you would stay", min = 1, max = YEARS, step = 1 },
}

local HOMES = {
	{ key = "price", name = "First home", color = "accent" },
	{ key = "second", name = "Second home", color = "success" },
}

local function money(value)
	local digits = tostring(math.floor(math.abs(value) + 0.5))
	local text = string.reverse((string.gsub(string.reverse(digits), "(%d%d%d)", "%1,")))
	text = string.gsub(text, "^,", "")
	return (if value <= -0.5 then "-$" else "$") .. text
end

-- Both start with the same cash and spend the same each month: whoever has
-- the cheaper month saves the difference. What each would have after each year.
-- `room` is what a rented spare room brings in a month; it rises with rents.
local function compare(v, room)
	local loan = v.price * (1 - v.down / 100)
	local monthly = v.rate / 100 / 12
	local payment = loan * monthly / (1 - (1 + monthly) ^ (-v.term * 12))
	local save = (1 + v.invest / 100) ^ (1 / 12)
	local grow = (1 + v.growth / 100) ^ (1 / 12)
	local home, balance, rent = v.price, loan, v.rent
	local income = room or 0
	local renter = v.price * (v.down + v.buying) / 100
	local buyer = 0
	local result = { buy = {}, rent = {}, first = payment + v.price * v.upkeep / 100 / 12 - income }
	for year = 1, YEARS do
		for month = 1, 12 do
			local pay = if (year - 1) * 12 + month <= v.term * 12 then payment else 0
			local own = pay + home * v.upkeep / 100 / 12 - income
			renter = renter * save + math.max(0, own - rent)
			buyer = buyer * save + math.max(0, rent - own)
			balance = math.max(0, balance * (1 + monthly) - pay)
			home = home * grow
		end
		rent = rent * (1 + v.rent_growth / 100)
		income = income * (1 + v.rent_growth / 100)
		result.buy[year] = home * (1 - v.selling / 100) - balance + buyer
		result.rent[year] = renter
		if not result.even and result.buy[year] >= result.rent[year] then
			result.even = year
		end
	end
	return result
end

local function controls(list, values)
	local rows = {}
	for index = 1, #list, 2 do
		local pair = {}
		for offset = 0, 1 do
			local item = list[index + offset]
			if item then
				table.insert(pair, slider {
					label = item.label, value = values[item.key], min = item.min, max = item.max,
					step = item.step, unit = item.unit, decimals = item.decimals,
					default = DEFAULTS[item.key], width = 296, change = { set = item.key },
				})
			end
		end
		table.insert(rows, ui.row { style = { gap = 48 }, table.unpack(pair) })
	end
	return ui.column { style = { gap = 18 }, table.unpack(rows) }
end

local function legend(color, label, value)
	return ui.row { gap = "small", align = "center",
		ui.row { width = 8, height = 8, style = { background = color, radius = 4 } },
		ui.text { label, size = "small", tone = "muted" },
		ui.text { value, size = "small", weight = "medium" },
	}
end

return mod {
	tab = { title = "Rent or buy", icon = "house", props = { chat = "right", width = 380 } },
	agents = true,
	init = function(previous)
		local state = previous or {}
		state.values = state.values or {}
		for key, value in DEFAULTS do
			if state.values[key] == nil then
				state.values[key] = value
			end
		end
		return state
	end,
	update = function(state, msg)
		if type(msg) ~= "table" then
			return
		end
		if msg.set and tonumber(msg.value) then
			state.values[msg.set] = tonumber(msg.value)
		elseif msg.point then
			state.values.years = msg.point
		end
	end,
	view = function(state, app)
		local v = state.values
		local years = math.clamp(math.floor(v.years + 0.5), 1, YEARS)
		local span = if years == 1 then "1 year" else `{years} years`

		-- Each home against renting: what you would have more, by year.
		local low, high, series, homes = 0, 1, {}, {}
		for index, home in HOMES do
			local figures = table.clone(v)
			figures.price = v[home.key]
			local result = compare(figures, v.room)
			local ahead = {}
			for year = 1, YEARS do
				ahead[year] = result.buy[year] - result.rent[year]
				low, high = math.min(low, ahead[year]), math.max(high, ahead[year])
			end
			series[index] = { name = home.name, points = ahead, color = home.color }
			homes[index] = { home = home, price = figures.price, result = result, ahead = ahead[years] }
		end
		local best = if homes[1].ahead >= homes[2].ahead then 1 else 2

		local cards = {}
		for index, item in homes do
			local wins = index == best
			cards[index] = ui.column {
				width = 312, padding = "large",
				style = {
					gap = 14, radius = 12, border = true,
					background = `{item.home.color}/{if wins then 12 else 4}`,
					border_color = if wins then item.home.color else "border",
				},
				ui.row { align = "center", gap = "small",
					ui.text { item.home.name, weight = "semibold" },
					ui.spacer(),
					if wins then ui.badge "Better for you" else nil,
				},
				ui.column { style = { gap = 2 },
					ui.text { money(item.ahead), size = "title", weight = "semibold" },
					ui.text { `ahead of renting after {span}`, size = "small", tone = "muted" },
				},
				ui.row { ui.text { "Monthly cost, less the room", size = "small", tone = "muted" }, ui.spacer(), ui.text { money(item.result.first), size = "small", weight = "medium" } },
				ui.row { ui.text { "Cash you need", size = "small", tone = "muted" }, ui.spacer(), ui.text { money(item.price * (v.down + v.buying) / 100), size = "small", weight = "medium" } },
				slider {
					label = "Price ($)", value = item.price, min = 200000, max = 1000000, step = 5000,
					default = DEFAULTS[item.home.key], width = 278, change = { set = item.home.key },
				},
			}
		end

		local labels = {}
		for year = 1, YEARS do
			labels[year] = if year % 5 == 0 or year == 1 then tostring(year) else " "
		end

		return ui.column { grow = true, scroll = true, padding = "large",
			ui.column { max_width = WIDTH, style = { gap = 24 },
				ui.text { `The {string.lower(HOMES[best].name)} leaves you {money(math.abs(homes[1].ahead - homes[2].ahead))} better off after {span}`, size = "title", weight = "semibold", wrap = true },
				ui.row { style = { gap = 16 }, table.unpack(cards) },
				controls(SHARED, v),
				ui.column { gap = "normal",
					line_chart { labels = labels, selected = years, min = low, max = high * 1.05, width = WIDTH, height = 150, series = series },
					ui.text { `How far ahead of renting at {money(v.rent)} a month, by the year you leave`, size = "small", tone = "muted" },
				},
			},
		}
	end,
}
