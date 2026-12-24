local slider = use "slider"
local line_chart = use "line-chart"

local WIDTH = 640
local YEARS = 30
local BUY = "accent"
local RENT = "warning"
local ROOM = "success"

-- Example figures, until the user puts in their own.
local DEFAULTS = {
	price = 400000, rent = 2200, years = 7, down = 20,
	rate = 6.5, term = 30, growth = 3, rent_growth = 3,
	invest = 5, upkeep = 2, buying = 3, selling = 6, room = 900,
}

local MAIN = {
	{ key = "price", label = "Home price ($)", min = 50000, max = 2000000, step = 5000 },
	{ key = "rent", label = "Rent for a similar home ($ a month)", min = 300, max = 10000, step = 50 },
	{ key = "years", label = "Years you would stay", min = 1, max = YEARS, step = 1 },
	{ key = "down", label = "Down payment", min = 0, max = 100, step = 1, unit = "%" },
}

local ASSUMPTIONS = {
	{ key = "rate", label = "Mortgage rate", min = 0.5, max = 12, step = 0.1, unit = "%", decimals = 1 },
	{ key = "term", label = "Mortgage length", min = 10, max = 30, step = 1, unit = " years" },
	{ key = "growth", label = "Home price growth a year", min = -3, max = 8, step = 0.1, unit = "%", decimals = 1 },
	{ key = "rent_growth", label = "Rent growth a year", min = 0, max = 8, step = 0.1, unit = "%", decimals = 1 },
	{ key = "invest", label = "Return on savings a year", min = 0, max = 10, step = 0.1, unit = "%", decimals = 1 },
	{ key = "upkeep", label = "Tax, insurance, repairs a year", min = 0, max = 5, step = 0.1, unit = "%", decimals = 1 },
	{ key = "buying", label = "Cost of buying", min = 0, max = 12, step = 0.5, unit = "%", decimals = 1 },
	{ key = "selling", label = "Cost of selling", min = 0, max = 10, step = 0.5, unit = "%", decimals = 1 },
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
		local result = compare(v)
		local let = compare(v, v.room)
		-- Beside the same renter: what the room adds to buying.
		local with_room = {}
		for year = 1, YEARS do
			with_room[year] = result.rent[year] + let.buy[year] - let.rent[year]
		end
		local gap = with_room[years] - result.rent[years]
		local span = if years == 1 then "1 year" else `{years} years`

		local low, high, labels, tips = 0, 1, {}, {}
		for year = 1, YEARS do
			low = math.min(low, result.buy[year], result.rent[year])
			high = math.max(high, with_room[year], result.buy[year], result.rent[year])
			labels[year] = if year % 5 == 0 or year == 1 then tostring(year) else " "
			tips[year] = `Year {year}: buying {money(result.buy[year])}, with the room {money(with_room[year])}, renting {money(result.rent[year])}`
		end

		return ui.column { grow = true, scroll = true, padding = "large",
			ui.column { max_width = WIDTH, style = { gap = 28 },
				ui.column { gap = "small",
					ui.text { `{if gap >= 0 then "With the room, buying" else "Renting"} puts you {money(math.abs(gap))} ahead after {span}`, size = "title", weight = "semibold", wrap = true },
					ui.text {
						`The room brings owning down to {money(let.first)} a month at first, against {money(v.rent)} in rent.`,
						tone = "muted", wrap = true,
					},
				},
				ui.column { gap = "normal",
					ui.row { style = { gap = 20 },
						legend(ROOM, "Buy, rent the room", money(with_room[years])),
						legend(BUY, "Buy", money(result.buy[years])),
						legend(RENT, "Rent", money(result.rent[years])),
					},
					line_chart {
						labels = labels, tips = tips, selected = years, min = low, max = high * 1.05,
						width = WIDTH, height = 200,
						series = {
							{ name = "Rent", points = result.rent, color = RENT },
							{ name = "Buy", points = result.buy, color = BUY },
							{ name = "Room", points = with_room, color = ROOM },
						},
					},
					ui.text { "What you would have, by the year you leave", size = "small", tone = "muted" },
				},
				ui.column { width = WIDTH, padding = "large", style = { background = "success/10", radius = 10, border = true, border_color = "success/40" },
					slider {
						label = "Spare room, rented out ($ a month)", value = v.room, min = 0, max = 2500, step = 50,
						default = DEFAULTS.room, width = WIDTH - 34, change = { set = "room" },
					},
				},
				controls(MAIN, v),
				ui.divider(),
				controls(ASSUMPTIONS, v),
				ui.text { "The starting figures are examples. Tax breaks, mortgage insurance and tax on savings are left out.", size = "small", tone = "muted", wrap = true },
			},
		}
	end,
}
