-- The home asked for in the film: what the agents did overnight, and what
-- waits on you. The agents and the figures are examples.
local avatar = use "avatar"

local ASKS = {
	{ id = "login", from = "Remy", color = "#4ade80", question = "Ship the login fix?", why = "Tests pass. It signs nobody out." },
	{ id = "storage", from = "Juno", color = "#f472b6", question = "Pay for more photo storage?", why = "91% full. The next size is $18 a month more." },
}
local SHIPPED = {
	{ what = "Offline sync", who = "Otto", color = "#fbbf24", at = "2:40", added = 412, removed = 96 },
	{ what = "Faster search", who = "Mika", color = "#38bdf8", at = "3:15", added = 88, removed = 140 },
	{ what = "Weekly email", who = "Remy", color = "#4ade80", at = "4:52", added = 57, removed = 12 },
	{ what = "Security notes", who = "Vera", color = "#a78bfa", at = "6:08", added = 31, removed = 4 },
}
local NIGHT = { 2, 5, 9, 14, 12, 17, 21, 16, 19, 13, 9, 11, 6, 8, 4, 3 }

return mod {
	tab = { title = "Good morning", icon = "sunrise", props = { chat = "right", width = 360 } },
	agents = true,
	styles = {
		[".home-card"] = { padding = 20, gap = 14, radius = 14, border = "all" },
		[".home-ask"] = { padding = 16, gap = 8, radius = 12, background = "warning/8", border = "all", border_color = "warning/40" },
	},
	init = function(previous)
		return previous or { yes = {} }
	end,
	update = function(state, msg)
		if type(msg) == "table" and msg.yes then
			state.yes[msg.yes] = msg.answer
		end
	end,
	view = function(state)
		local asks: { any }, open = { style = { gap = 12 }, ui.text { "Needs you", size = "large", weight = "semibold" } }, 0
		for _, ask in ASKS do
			local answer = state.yes[ask.id]
			open += if answer then 0 else 1
			table.insert(asks, ui.column { class = "home-ask",
				ui.row { align = "center", gap = "small", avatar { name = ask.from, size = "small", shape = "circle", color = ask.color },
					ui.text { ask.question, weight = "semibold" } },
				ui.text { ask.why, tone = "muted", size = "small" },
				if answer then ui.text { answer, tone = "success" } else ui.row { gap = "small",
					ui.button { "Yes", small = true, variant = "primary", msg = { yes = ask.id, answer = "You said yes" } },
					ui.button { "Not now", small = true, msg = { yes = ask.id, answer = "Later, then" } } } })
		end
		local shipped: { any } = { class = "home-card", ui.text { "Shipped overnight", size = "large", weight = "semibold" } }
		for _, item in SHIPPED do
			table.insert(shipped, ui.row { align = "center", gap = "normal",
				avatar { name = item.who, shape = "circle", color = item.color },
				ui.column { gap = "none", grow = true, ui.text { item.what, weight = "medium" },
					ui.text { `{item.who}, {item.at} AM`, tone = "muted", size = "small" } },
				ui.text { `+{item.added}`, tone = "success", size = "small" }, ui.text { `−{item.removed}`, tone = "danger", size = "small" } })
		end
		local bars: { any } = { height = 64, align = "end", style = { gap = 6 } }
		for _, count in NIGHT do
			table.insert(bars, ui.row { grow = true, height = count * 3, style = { gradient = "180deg, #818cf8, #c084fc", radius = 3 } })
		end
		return ui.column { grow = true, scroll = true, align = "center", justify = "center", padding = "large",
			ui.column { width = 740, style = { gap = 24 },
				ui.column { gap = "small", ui.text { "Good morning", size = "headline", weight = "semibold" },
					ui.text { `Four things shipped overnight, and {if open == 1 then "one needs" else if open == 0 then "nothing needs" else "two need"} you.`, tone = "muted", size = "large" } },
				ui.row { style = { gap = 20 }, align = "start",
					ui.column { width = 340, ui.column(asks) }, ui.column { width = 380, ui.column(shipped) } },
				ui.column { class = "home-card",
					ui.row { ui.text { "While you slept", weight = "semibold" }, ui.spacer(), ui.text { "11 PM to 7 AM", tone = "muted", size = "small" } },
					ui.row(bars) } },
		}
	end,
}
