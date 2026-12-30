-- Answers the launcher's queries that are sums. It draws nothing: it passes
-- each query to its WebAssembly provider, and the answer back as a row.
return mod<<{ text: string }>> {
	subscribe = { "launcher/query", "provider/calculator" },
	init = function()
		return { text = "" }
	end,
	update = function(state, msg)
		if type(msg) ~= "table" then
			return
		end
		if msg.topic == "launcher/query" then
			state.text = msg.value.text
			return state, { { to = "provider:calculator", msg = { sum = state.text } } }
		elseif msg.topic == "provider/calculator" then
			local found = msg.value
			local rows = {}
			if found.answer then
				rows[1] = { id = "answer", title = found.answer, detail = "Return copies it", icon = "calculator", copy = found.answer }
			end
			return state, { { to = "topic:launcher/rows/calculator", msg = { query = found.sum, rows = rows } } }
		end
		return state
	end,
	view = function()
		return ui.row {}
	end,
}
