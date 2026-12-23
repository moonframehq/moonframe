local slider = use "slider"

local MATTERS = {
	{ key = "pay", label = "Pay", weight = 6 },
	{ key = "time", label = "Free time", weight = 8 },
	{ key = "remote", label = "Working from home", weight = 5 },
	{ key = "growth", label = "Room to grow", weight = 7 },
	{ key = "people", label = "The team", weight = 5 },
}
-- Out of 10: pay, time and remote from what they said, the others are guesses.
local OFFERS = {
	{ key = "harbor", name = "Harbor", about = "$112,000 · 2 days at home · 5-day week", pay = 7, time = 5, remote = 4, growth = 7, people = 7 },
	{ key = "fennel", name = "Fennel", about = "$98,000 · fully remote · 4-day week", pay = 5, time = 9, remote = 10, growth = 6, people = 7 },
}
local BAR = ({ 250, 250, 172, 124 })[#OFFERS] or 124
local SLIDER = 290

return mod {
	tab = { title = "Job offers", icon = "scale", props = { chat = "right", width = 380 } },
	agents = true,
	init = function(previous)
		local state = previous or {}
		state.weight = state.weight or {}
		for _, item in MATTERS do
			state.weight[item.key] = state.weight[item.key] or item.weight
		end
		return state
	end,
	update = function(state, msg)
		if type(msg) == "table" and msg.weigh and tonumber(msg.value) then
			state.weight[msg.weigh] = tonumber(msg.value)
		end
	end,
	view = function(state, app)
		local score, sum = {}, 0
		for _, item in MATTERS do
			local weight = state.weight[item.key]
			sum += weight
			for _, offer in OFFERS do
				score[offer.key] = (score[offer.key] or 0) + weight * (offer[item.key] or 5)
			end
		end
		local best = 0
		for _, offer in OFFERS do
			score[offer.key] = if sum > 0 then math.floor(score[offer.key] / sum * 10 + 0.5) else 0
			best = math.max(best, score[offer.key])
		end

		local cards = {}
		for _, offer in OFFERS do
			local leads = score[offer.key] == best and best > 0
			local color = if leads then "accent" else "muted-foreground/40"
			local rows = {}
			for _, item in MATTERS do
				table.insert(rows, ui.column { style = { gap = 5 },
					ui.row { ui.text { item.label, size = "small", tone = "muted" }, ui.spacer(), ui.text { tostring(offer[item.key] or 5), size = "small" } },
					ui.row { height = 5, width = BAR, style = { background = "secondary", radius = 3 },
						ui.row { height = 5, width = BAR * (offer[item.key] or 5) / 10, style = { background = color, radius = 3 } },
					},
				})
			end
			table.insert(cards, ui.column {
				width = BAR + 48,
				style = { padding = 24, gap = 16, radius = 14, background = "card", border = true, border_color = if leads then "accent" else "border" },
				ui.column { gap = "small",
					ui.text { offer.name, size = "title", weight = "semibold" },
					ui.text { offer.about, size = "small", tone = "muted" },
				},
				ui.text { `{score[offer.key]}%`, size = "display", weight = "semibold", tone = if leads then "accent" else "muted" },
				ui.column { style = { gap = 12 }, table.unpack(rows) },
			})
		end

		local sliders = {}
		for index = 1, #MATTERS, 2 do
			local pair = {}
			for _, item in { MATTERS[index], MATTERS[index + 1] } do
				table.insert(pair, slider { label = item.label, value = state.weight[item.key], min = 0, max = 10, default = item.weight, width = SLIDER, change = { weigh = item.key } })
			end
			table.insert(sliders, ui.row { style = { gap = 20 }, table.unpack(pair) })
		end

		return ui.column { grow = true, scroll = true, style = { padding = 36, gap = 32 },
			ui.row { style = { gap = 20 }, table.unpack(cards) },
			ui.column { style = { gap = 18 },
				ui.text { "How much each matters to you", weight = "semibold" },
				table.unpack(sliders),
			},
		}
	end,
}
