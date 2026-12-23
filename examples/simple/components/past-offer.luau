-- The line over a new chat that offers the chats the user had with their
-- agents in other apps. It names the agents that have some, which is all that
-- is known before the user asks to see them (components/past-chats).

local icon_button = use "icon-button"

type Props = { apps: { any } }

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
	when = "Over a new chat in Simple, while `app.past.apps` has any and the user neither used it nor sent it away. It tells its mod `past` when clicked, and `past-dismissed`.",
	props = {
		["apps"] = "`app.past.apps`: { id, name }, those that have chats here",
	},
	styles = {
		[".past-offer"] = { gap = 6, radius = 7, padding = { 3, 6 } },
		[".past-offer:hover"] = { background = "list-hover" },
	},
	example = { apps = { { id = "claude", name = "Claude Code" }, { id = "codex", name = "Codex" }, { id = "copilot", name = "Copilot" } } },

	build = function(props: Props)
		if #props.apps == 0 then
			return nil
		end
		return ui.row {
			shrink = false,
			align = "center",
			ui.row {
				class = "past-offer",
				align = "center",
				msg = "past",
				ui.icon { name = "history", size = "small", tone = "muted" },
				ui.text { `Continue something from {names(props.apps)}`, size = "small", tone = "accent", truncate = true },
			},
			ui.spacer(),
			icon_button { icon = "x", size = "small", tooltip = "Don't show this again", msg = "past-dismissed" },
		}
	end,
}
