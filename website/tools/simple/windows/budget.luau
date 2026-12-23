local slider = use "slider"

local TITLE = "Budget"
local PEOPLE = 2
local ITEMS = {
}

local function money(value)
	local cents = math.floor(value * 100 + 0.5)
	local whole, rest = math.floor(cents / 100), cents % 100
	local text = string.reverse((string.gsub(string.reverse(tostring(whole)), "(%d%d%d)", "%1,")))
	text = string.gsub(text, "^,", "")
	return if rest == 0 then `${text}` else `${text}.{string.format("%02d", rest)}`
end

return mod {
	tab = { title = "Budget", icon = "wallet", props = { chat = "right", width = 380 } },
	agents = true,
	init = function(previous)
		local state = previous or {}
		state.amount = state.amount or {}
		if state.asked ~= PEOPLE then
			state.asked, state.people = PEOPLE, PEOPLE
		end
		return state
	end,
	update = function(state, msg)
		if type(msg) == "table" and msg.people and tonumber(msg.value) then
			state.people = tonumber(msg.value)
		elseif type(msg) == "table" and msg.amount and tonumber(msg.value) then
			state.amount[msg.amount] = tonumber(msg.value)
		end
	end,
	view = function(state, app)
		local rows, total = {}, 0
		for _, item in ITEMS do
			local cost = state.amount[item.name] or item.cost
			total += cost
			table.insert(rows, ui.row { align = "center", style = { gap = 24 },
				slider { label = item.name, value = cost, min = 0, max = math.max(20, item.cost * 2), width = 420, change = { amount = item.name } },
				ui.spacer(),
				ui.text { money(cost), size = "large", weight = "medium" },
			})
		end
		return ui.column { grow = true, scroll = true, style = { padding = 40, gap = 28 },
			ui.column { style = { gap = 4 },
				ui.text { TITLE, tone = "muted" },
				ui.text { money(total), size = "display", weight = "semibold" },
				ui.text { `{money(total / state.people)} each, for {state.people}`, size = "large", tone = "accent" },
			},
			slider { label = "People", value = state.people, min = 1, max = math.max(12, PEOPLE), width = 420, change = { people = true } },
			ui.divider {},
			ui.column { style = { gap = 20 }, table.unpack(rows) },
		}
	end,
}
