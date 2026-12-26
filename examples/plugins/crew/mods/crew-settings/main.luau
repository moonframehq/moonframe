-- Crew's page in Settings: how the faces are drawn. The `crew` mod keeps it and
-- says it on a topic; this shows it, and tells it the one picked.

local segmented = use "segmented"
local settings_row = use "settings-row"

type State = { look: string }

return mod<<State>> {
	region = "settings",
	title = "Crew",
	subscribe = { "crew/crew" },
	styles = { [".crew-settings"] = { padding = { 12, 24 }, gap = 0 } },

	init = function(previous: any)
		return previous or { look = "line" }
	end,

	update = function(state, msg)
		if type(msg) ~= "table" then
			return state
		elseif msg.topic == "crew/crew" and msg.value then
			state.look = msg.value.look
		elseif msg.look then
			return state, { { to = "crew", msg = { msg = "look", value = msg.look } } }
		end
		return state
	end,

	view = function(state)
		return ui.column {
			class = "crew-settings",
			grow = true,
			scroll = true,
			settings_row {
				title = "Faces",
				description = "How your crew is drawn on Home. Each agent drew its face in all three.",
				border = false,
				segmented {
					small = true,
					event = "look",
					selected = state.look,
					options = { { id = "line", label = "Line" }, { id = "round", label = "Round" }, { id = "pixel", label = "Pixel" } },
				},
			},
		}
	end,
}
