-- Two questions waiting: answer one and it moves under Your answers, where
-- it can be taken back.
local answer_row = use "answer-row"
local decision_card = use "decision-card"

local ASKED = {
	{ id = "storage", from = "Support", age = "12 min ago", question = "Pay for more storage?", why = "It is 91% full. The next size is $18 a month more.", after = "It is switched tonight." },
	{ id = "talk", from = "Growth", age = "1 h ago", question = "Say yes to the interview?", why = "Twenty minutes, next week.", after = "Growth writes back." },
}

return mod {
	init = function(previous: any): any
		return previous or { answers = {}, notes = {} }
	end,

	update = function(state: any, msg: any)
		if type(msg) ~= "table" then
			return
		end
		if msg.answer then
			state.answers[msg.decision] = msg.answer
		elseif msg.note then
			state.notes[msg.note] = msg.value
		elseif msg.back then
			state.answers[msg.back] = nil
		end
	end,

	view = function(state: any)
		local cards: { any }, rows: { any } = {}, {}
		for _, asked in ASKED do
			local answer, note = state.answers[asked.id], state.notes[asked.id]
			if answer then
				table.insert(rows, answer_row {
					question = asked.question,
					answer = (if answer == "yes" then "Yes" else "No") .. (if note and note ~= "" then `: {note}` else ""),
					result = `With {asked.from}, no result yet`,
					age = "Just now",
					undo = { back = asked.id },
				})
			else
				table.insert(cards, decision_card {
					id = asked.id,
					question = asked.question,
					from = asked.from,
					age = asked.age,
					why = asked.why,
					after = asked.after,
					note = note,
					change = { note = asked.id },
				})
			end
		end
		return ui.column {
			width = 560,
			gap = "large",
			ui.column { gap = "normal", table.unpack(cards) },
			#rows > 0 and ui.column { gap = "none", ui.text { "Your answers", weight = "semibold" }, table.unpack(rows) },
		}
	end,
}
