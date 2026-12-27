-- A home for the morning after, made up: what the agents shipped overnight,
-- and what waits on you.
local answer_row = use "answer-row"
local avatar = use "avatar"
local decision_card = use "decision-card"

local ASKS = {
	{ id = "login", from = "Remy", age = "6:31 AM", question = "Ship the login fix?", why = "Tests pass, and it signs nobody out." },
	{ id = "storage", from = "Juno", age = "5:10 AM", question = "Pay for more photo storage?", why = "It is 91% full. The next size is $18 a month more." },
}
local SHIPPED = {
	{ what = "Offline sync", who = "Otto", color = "#fbbf24", at = "2:40", added = 412, removed = 96 },
	{ what = "Faster search", who = "Mika", color = "#38bdf8", at = "3:15", added = 88, removed = 140 },
	{ what = "Weekly email", who = "Remy", color = "#4ade80", at = "4:52", added = 57, removed = 12 },
	{ what = "Security notes", who = "Vera", color = "#a78bfa", at = "6:08", added = 31, removed = 4 },
}
-- Files changed, each half hour from 11 PM.
local NIGHT = { 2, 5, 9, 14, 12, 17, 21, 16, 19, 13, 9, 11, 6, 8, 4, 3 }
local NEEDS = { [0] = "nothing needs you", "one thing needs you", "two things need you" }

return mod {
	tab = { title = "Good morning", icon = "sunrise", props = { app = true, chat = "right", width = 360 } },
	agents = true,
	styles = {
		[".morning"] = { padding = { 32, 28 }, gap = 24 },
		[".morning-columns"] = { gap = 20 },
		[".morning-card"] = { background = "card", padding = 18, gap = 14, radius = 12, border = "all" },
		[".morning-bars"] = { gap = 6 },
		[".morning-bar"] = { gradient = "180deg, #818cf8, #c084fc", radius = 3 },
	},
	init = function(previous)
		return previous or { answers = {} }
	end,
	update = function(state, msg)
		if type(msg) ~= "table" then
			return
		end
		if msg.answer then
			state.answers[msg.decision] = msg.answer
		elseif msg.undo then
			state.answers[msg.undo] = nil
		end
	end,
	view = function(state)
		local open = 0
		local asks: { any } = { grow = true, width = 0, gap = "normal", ui.text { "Needs you", size = "large", weight = "semibold" } }
		for _, ask in ASKS do
			local answer = state.answers[ask.id]
			if not answer then
				open += 1
			end
			table.insert(asks, if answer
				then answer_row { question = ask.question, answer = if answer == "yes" then "Yes" else "No", age = "Just now", undo = { undo = ask.id } }
				else decision_card { id = ask.id, from = ask.from, age = ask.age, question = ask.question, why = ask.why })
		end
		local shipped: { any } = { class = "morning-card" }
		for _, item in SHIPPED do
			table.insert(shipped, ui.row { align = "center", gap = "normal",
				avatar { name = item.who, shape = "circle", color = item.color },
				ui.column { gap = "none", grow = true, width = 0, ui.text { item.what, weight = "medium", truncate = true },
					ui.text { `{item.who}, {item.at} AM`, tone = "muted", size = "small" } },
				ui.text { `+{item.added}`, tone = "success", size = "small" }, ui.text { `−{item.removed}`, tone = "danger", size = "small" } })
		end
		local bars: { any } = { class = "morning-bars", height = 64, align = "end" }
		for _, count in NIGHT do
			table.insert(bars, ui.row { class = "morning-bar", grow = true, height = count * 3 })
		end
		return ui.column { class = "morning", grow = true, scroll = true,
			ui.column { gap = "small", ui.text { "Good morning", size = "headline", weight = "semibold" },
				ui.text { `Four things shipped overnight, and {NEEDS[open]}.`, tone = "muted", size = "large" } },
			ui.row { class = "morning-columns", align = "start",
				ui.column(asks),
				ui.column { grow = true, width = 0, gap = "normal", ui.text { "Shipped overnight", size = "large", weight = "semibold" }, ui.column(shipped) } },
			ui.column { class = "morning-card",
				ui.row { ui.text { "While you slept", weight = "semibold" }, ui.spacer(), ui.text { "11 PM to 7 AM", tone = "muted", size = "small" } },
				ui.row(bars) },
		}
	end,
}
