local conversations = use "conversation-list"

return mod {
	init = function()
		return { selected = "", clicks = 0 }
	end,
	update = function(state, msg)
		return { selected = msg.select, clicks = state.clicks + 1 }
	end,
	view = function(state, app)
		return conversations {
			conversations = app.items or {},
			list_id = "threads",
			action = "inbox.open",
			selected = state.selected,
			reuse_rows = app.reuse,
		}
	end,
}
