type State = { draft: string, opens: number }

return mod {
	init = function(previous: State?): State
		return previous or { draft = "", opens = 0 }
	end,
	update = function(state: State, msg: any)
		if msg == "open" then
			state.opens += 1
		elseif type(msg) == "table" and msg.edit then
			state.draft = msg.value
		end
	end,
	view = function(state: State)
		return ui.column {
			gap = "normal",
			ui.row {
				padding = "small",
				surface = "secondary",
				semantic = { action = "card.open", id = "heading" },
				msg = "open",
				ui.text { weight = "normal", "Field notes" },
			},
			ui.text { `Opened {state.opens} times`, tone = "muted" },
			ui.input { id = "draft", value = state.draft, placeholder = "Add a private note", change = { edit = true } },
		}
	end,
}
