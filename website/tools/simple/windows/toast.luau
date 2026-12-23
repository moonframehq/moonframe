local prose_editor = use "prose-editor"

-- 1: the first draft. 2: a shorter one.
local STEP = {step}

local DRAFTS = { [[Maya and Tom,

When I had the flu, my sister drove six hours to bring me soup. It was cold by the time she arrived. She heated it up, told me I looked terrible, and drove home the same night.

That is Maya. She doesn't tell you she loves you. She turns up.

Tom, the first time we met, Maya was late, and you had kept her dinner warm. I remember thinking: good, someone is bringing her the soup now.

So please raise your glasses. To the one who drives through the night, and the one who keeps dinner warm.

To Maya and Tom.]], [[Maya and Tom,

When I had the flu, my sister drove six hours to bring me soup. It arrived cold. So did she.

Tom, the first time we met, you had kept her dinner warm. I knew right then.

To the soup, and to the two of you.]] }

return mod {
	tab = { title = "Toast", icon = "pen-line", props = { chat = "right", width = 360 } },
	agents = true,
	init = function(previous)
		local state = previous or {}
		if state.draft ~= STEP then
			state.draft, state.text = STEP, DRAFTS[STEP]
		end
		return state
	end,
	update = function(state, msg)
		if type(msg) == "table" and msg.write and msg.value then
			state.text = msg.value
		end
	end,
	view = function(state, app)
		local _, words = string.gsub(state.text, "%S+", "")
		return ui.column { grow = true,
			prose_editor { id = "toast", value = state.text, change = { write = true }, measure = 600 },
			ui.row { style = { padding = { 12, 32 } },
				ui.text { `{words} words · about {math.max(1, math.floor(words / 130 + 0.5))} minute aloud`, size = "small", tone = "muted" },
			},
		}
	end,
}
