-- 1: one card at a time. 2: all of them on a page.
local STEP = {step}

local CARDS = {
	{ verb = "tener", person = "yo", answer = "tuve", options = { "tení", "tuve", "tenía", "tuvo" }, why = "I had. The stem changes to tuv-." },
	{ verb = "ir", person = "nosotros", answer = "fuimos", options = { "íbamos", "vamos", "fuimos", "fueron" }, why = "We went. Ir and ser share this past tense." },
	{ verb = "hacer", person = "ella", answer = "hizo", options = { "hico", "hacía", "hice", "hizo" }, why = "She did. The c becomes z to keep its sound." },
	{ verb = "decir", person = "ellos", answer = "dijeron", options = { "dijeron", "decieron", "dijieron", "decían" }, why = "They said. After j the i drops out." },
	{ verb = "poder", person = "tú", answer = "pudiste", options = { "podiste", "pudiste", "podías", "pudo" }, why = "You could. The stem changes to pud-." },
}

local function sheet()
	local rows = {}
	for _, card in CARDS do
		table.insert(rows, ui.row { align = "center", style = { gap = 20, padding = { 16, 0 }, border = "bottom", border_color = "border" },
			ui.row { width = 90, ui.text { card.verb, size = "large", weight = "semibold" } },
			ui.row { width = 80, ui.text { card.person, tone = "muted" } },
			ui.row { width = 110, ui.text { card.answer, size = "large", tone = "accent", weight = "medium" } },
			ui.text { card.why, tone = "muted" },
		})
	end
	return ui.column { grow = true, scroll = true, style = { padding = 40, gap = 20 },
		ui.text { "Five verbs that change in the past", size = "headline", weight = "semibold" },
		ui.column { style = { gap = 0 }, table.unpack(rows) },
	}
end

return mod {
	tab = { title = "Spanish verbs", icon = "languages", props = { chat = "right", width = 360 } },
	agents = true,
	init = function(previous)
		local state = previous or {}
		state.card = state.card or 1
		state.right = state.right or 0
		return state
	end,
	update = function(state, msg)
		if type(msg) ~= "table" then
			return
		end
		if msg.pick and not state.picked then
			state.picked = msg.pick
			if msg.pick == CARDS[state.card].answer then
				state.right += 1
			end
		elseif msg.next then
			state.card = state.card % #CARDS + 1
			state.right = if state.card == 1 then 0 else state.right
			state.picked = nil
		end
	end,
	view = function(state, app)
		if STEP == 2 then
			return sheet()
		end
		local card, picked = CARDS[state.card], state.picked
		local dots = {}
		for index = 1, #CARDS do
			table.insert(dots, ui.row { width = 44, height = 5, style = { radius = 3, background = if index <= state.card then "accent" else "secondary" } })
		end
		local options = {}
		for _, option in card.options do
			local right = picked and option == card.answer
			local wrong = picked == option and not right
			table.insert(options, ui.row {
				width = 148, height = 60, align = "center", justify = "center", msg = { pick = option },
				style = { radius = 12, gap = 8, border = true, border_color = if right then "success" elseif wrong then "danger" else "border", background = if right then "success/14" elseif wrong then "danger/14" else "card" },
				ui.text { option, size = "large", weight = "medium" },
			})
		end
		return ui.column { grow = true, align = "center", justify = "center", style = { gap = 34, padding = 32 },
			ui.row { style = { gap = 8 }, table.unpack(dots) },
			ui.column { align = "center", style = { gap = 10 },
				ui.text { card.verb, size = "display", weight = "semibold" },
				ui.text { `{card.person}, in the past`, size = "large", tone = "muted" },
			},
			ui.column { style = { gap = 12 },
				ui.row { style = { gap = 12 }, options[1], options[2] },
				ui.row { style = { gap = 12 }, options[3], options[4] },
			},
			ui.column { align = "center", style = { gap = 16 },
				ui.text { if picked then card.why else "Pick one", tone = "muted" },
				ui.button { "Next verb", msg = { next = true }, variant = "primary" },
				ui.text { `{state.right} right so far`, size = "small", tone = "muted" },
			},
		}
	end,
}
