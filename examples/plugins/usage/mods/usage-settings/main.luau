-- Usage's page in Settings: how the status line shows plan usage. The `usage`
-- mod keeps the look and says it on a topic; this draws each look with
-- sample numbers, and tells it the one picked.

local choice_cards = use "choice-cards"
local settings_row = use "settings-row"
local usage_chip = use "usage-chip"

type State = { look: string }

-- Sample services, in the shape `app.usage` publishes, for the previews.
local CALM = {
	id = "claude",
	name = "Claude",
	icon = "agent-claude",
	used = 0.42,
	severity = "normal",
	windows = { { label = "5h 42%", used = 0.42, resets_in = "2h 10m" }, { label = "Week 18%", used = 0.18, resets_in = "4d 6h" } },
	balances = {},
}
local CLOSE = {
	id = "codex",
	name = "Codex",
	icon = "agent-codex",
	used = 0.88,
	severity = "warning",
	windows = { { label = "5h 88%", used = 0.88, resets_in = "1h 20m" }, { label = "Week 61%", used = 0.61, resets_in = "2d 3h" } },
	balances = {},
}

local function preview(look: string): Element
	local chips: { Element }
	if look == "tightest" then
		chips = { usage_chip { provider = CLOSE, look = look } }
	elseif look == "quiet" then
		chips = { usage_chip { look = look }, usage_chip { provider = CLOSE, look = look } }
	else
		chips = { usage_chip { provider = CALM, look = look }, usage_chip { provider = CLOSE, look = look } }
	end
	-- Pills sit side by side, as on the line; the others stack to fit the card.
	if look == "pills" then
		return ui.row { class = "usage-settings-preview", height = 76, align = "center", gap = "small", table.unpack(chips) }
	end
	return ui.column { class = "usage-settings-preview", height = 76, justify = "center", gap = "small", table.unpack(chips) }
end

local LOOKS = {
	{ id = "detailed", title = "Detailed", description = "A bar and two limits per service." },
	{ id = "tightest", title = "Tightest", description = "One meter for the nearest limit." },
	{ id = "pills", title = "Pills", description = "Each service's percentage, colored." },
	{ id = "quiet", title = "Quiet", description = "A dot until a limit is near." },
}

return mod<<State>> {
	region = "settings",
	title = "Usage",
	subscribe = { "usage/look" },
	styles = {
		[".usage-settings"] = { padding = { 12, 24 }, gap = 0 },
		[".usage-settings-preview"] = { padding = { 10, 12 } },
	},

	init = function(previous: any)
		return previous or { look = "detailed" }
	end,

	update = function(state, msg)
		if type(msg) ~= "table" then
			return
		elseif msg.topic == "usage/look" and type(msg.value) == "string" then
			state.look = msg.value
		elseif type(msg.select) == "string" then
			state.look = msg.select
			return state, { { to = "usage", msg = { look = msg.select } } }
		end
	end,

	view = function(state)
		local options = {}
		for index, look in LOOKS do
			options[index] = {
				id = look.id,
				title = look.title,
				description = look.description,
				preview = preview(look.id),
			}
		end
		return ui.column {
			class = "usage-settings",
			grow = true,
			scroll = true,
			settings_row {
				title = "Look",
				description = "How the status line shows each AI service's plan usage. A click on it opens the details.",
				stacked = true,
				border = false,
				choice_cards { selected = state.look, width = 240, options = options },
			},
		}
	end,
}
