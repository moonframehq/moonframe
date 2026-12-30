-- One line over the message box as the user's first window shows: that it is
-- theirs to change, by asking. It goes with their next message or its ×, and
-- never comes back.

local icon_button = use "icon-button"

type Props = { id: string?, prompt: string? }
type State = { prompt: string?, closed: boolean? }

return component {
	title = "Window Hint",
	category = "Simple",
	icon = "sparkles",
	description = "Says once that a chat's window is changed by asking.",
	when = "Over the message box of the chat with the user's first window (components/simple-chat).",
	props = {
		["prompt"] = "the key of the user's last message: another than at first hides it",
	},
	styles = {
		[".window-hint"] = { background = "accent/10", radius = 10, padding = { 6, 6, 6, 12 }, gap = 8 },
	},
	example = { prompt = "p1" },

	init = function(previous: State?, props: Props): State
		return previous or { prompt = props.prompt }
	end,

	update = function(state: State, msg: any): State
		state.closed = state.closed or msg == "close"
		return state
	end,

	build = function(props: Props, state: State)
		if state.closed or props.prompt ~= state.prompt then
			return ui.row { width = 0, shrink = false }
		end
		return ui.row {
			class = "window-hint",
			align = "center",
			ui.icon { name = "sparkles", size = "small", tone = "accent" },
			ui.column { grow = true, ui.text { "This window is yours. Ask here to change anything in it.", size = "small", wrap = true } },
			icon_button { icon = "x", size = "small", tooltip = "Close", msg = "close" },
		}
	end,
}
