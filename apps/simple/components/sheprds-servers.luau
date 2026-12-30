-- The line over a chat's message box when its agent also has the MCP servers
-- set up in Sheprd. Simple has a list of its own and leaves Sheprd's out, but a
-- `sheprd-acp` from before it could be asked to does not.

type Props = { id: string?, app: string?, machine: string? }

type State = { closed: boolean }

return component {
	title = "Sheprd's Servers",
	category = "Simple",
	icon = "plug",
	description = "One line that says a chat's agent also has the MCP servers set up in Sheprd, and how to keep them apart.",
	when = "Over a chat's message box, for a chat with `sheprds`.",
	props = {
		["app"] = "this app's name",
		["machine"] = "the computer the chat runs on, when it is another",
	},
	styles = {
		[".sheprds-servers"] = { background = "card", border = "all", border_color = "border", radius = 12, padding = { 8, 12 }, gap = 12 },
	},
	example = { app = "Simple" },

	init = function(previous: State?): State
		return previous or { closed = false }
	end,

	update = function(state: State, msg: any): (State?, { any }?)
		if msg ~= "close" then
			return nil, nil
		end
		state.closed = true
		return state, nil
	end,

	build = function(props: Props, state: State)
		if state.closed then
			return ui.row { width = 0, shrink = false }
		end
		local there = if props.machine then ` on {props.machine}` else ""
		return ui.row {
			class = "sheprds-servers",
			align = "center",
			ui.icon { name = "plug", tone = "warning" },
			ui.column {
				grow = true,
				gap = "none",
				ui.text { `This chat can also use the MCP servers set up in Sheprd{there}`, weight = "medium", wrap = true },
				ui.text { `They are not in {props.app or "this app"}'s Connections. Update Sheprd{there}, then start a new chat to leave them out.`, size = "small", tone = "muted", wrap = true },
			},
			ui.button { "OK", small = true, variant = "ghost", msg = "close" },
		}
	end,
}
