-- The line over a new chat that offers the chats the user had with their
-- agents in other apps. It names the agents that have some, which is all that
-- is known before the user asks to see them (components/past-chats).

local icon_button = use "icon-button"

type Props = { apps: { any }? }

-- Names said in full; one more would not fit beside the button.
local NAMED = 2

local function names(apps: { any }): string
	local said: { string } = {}
	for index = 1, math.min(#apps, NAMED) do
		table.insert(said, apps[index].name)
	end
	local others = #apps - #said
	if others == 1 then
		return `{table.concat(said, ", ")} or {apps[#apps].name}`
	elseif others > 1 then
		return `{table.concat(said, ", ")} or {others} others`
	end
	return table.concat(said, " or ")
end

return component {
	title = "Past Offer",
	category = "Simple",
	icon = "history",
	description = "One line that offers to continue a chat from Claude Code, Codex, Copilot and other agents.",
	when = "Over a new chat in Simple, until the user used it or sent it away: it draws nothing while no agent has chats. As it is mounted it asks `provider:past` to look again, so give it a new `id` for each new chat. It tells its mod `past` when clicked, and `past-dismissed`.",
	props = {
		["apps"] = "`app.past.apps`: { id, name }, those that have chats here",
	},
	styles = {
		[".past-offer"] = { gap = 6, radius = 7, padding = { 3, 6 } },
		[".past-offer:hover"] = { background = "list-hover" },
	},
	example = { apps = { { id = "claude", name = "Claude Code" }, { id = "codex", name = "Codex" }, { id = "copilot", name = "Copilot" } } },

	-- An agent may have kept its first chat since the app started.
	init = function(_: any, _: Props, _: boolean)
		return {}, { { to = "provider:past", msg = { look = true } } }
	end,

	-- With a state of its own it hears its clicks, which are its parent's.
	update = function(state: any, msg: any)
		if msg == "past" or msg == "past-dismissed" then
			return state, { { to = "parent", msg = msg } }
		end
		return state, nil
	end,

	build = function(props: Props)
		local apps = props.apps or {}
		if #apps == 0 then
			return ui.row { width = 0, shrink = false }
		end
		return ui.row {
			shrink = false,
			align = "center",
			ui.row {
				class = "past-offer",
				align = "center",
				msg = "past",
				ui.icon { name = "history", size = "small", tone = "muted" },
				ui.text { `Continue something from {names(apps)}`, size = "small", tone = "accent", truncate = true },
			},
			ui.spacer(),
			icon_button { icon = "x", size = "small", tooltip = "Don't show this again", msg = "past-dismissed" },
		}
	end,
}
