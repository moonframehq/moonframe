local prose_editor = use "prose-editor"

-- Raise REVISION with each new DRAFT: it then replaces the text on screen.
local REVISION = 2
local DRAFT = [[Good evening, everyone. I've had the privilege of being Maya's sibling all my life, and I've been preparing for this toast for most of it.

A few winters ago I had the flu, and I told Maya not to worry. Six hours later she was at my door, with a pot of soup buckled into the passenger seat.

That is who she is. She doesn't make a speech about it. She just drives.

Then she met Tom, who, I'm told, now checks the seat belt on the soup. Tom, you're getting someone extraordinary, and you're also getting the rest of us. There are no returns.

To Maya and Tom! Cheers!]]

return mod {
	tab = { title = "Wedding toast", icon = "wine", props = { chat = "right", width = 380 } },
	agents = true,
	init = function(previous)
		local state = previous or {}
		if state.text == nil or state.revision ~= REVISION then
			state.text = DRAFT
			state.revision = REVISION
		end
		return state
	end,
	update = function(state, msg)
		if type(msg) == "table" and msg.msg == "edit" then
			state.text = msg.value
		end
	end,
	view = function(state, app)
		local _, words = string.gsub(state.text, "%S+", "")
		-- An unhurried speaking pace, about 130 words a minute.
		local minutes = math.max(0.5, math.round(words / 130 * 2) / 2)
		return ui.column { grow = true, gap = "none",
			prose_editor { id = "toast", value = state.text, change = "edit", markdown = false, placeholder = "Your toast…" },
			ui.row { justify = "center", padding = "normal",
				ui.text { `{words} words, about {minutes} min aloud`, size = "small", tone = "muted" },
			},
		}
	end,
}
