-- The field under an example: what is written there starts a chat of the
-- user's own. It keeps the words as they are typed, for the button.

type Props = { id: string?, placeholder: string?, focus: boolean? }
type State = { draft: string }

return component {
	title = "Example Field",
	category = "Simple",
	icon = "send",
	description = "A field whose words start a new chat.",
	when = "`example-chat` draws it.",
	props = {
		["id"] = "one of its own for each example, so each keeps what was typed",
		["focus"] = "true: takes the keyboard as it appears, when a press opened it",
		["placeholder"] = "the field's grey text. Sent, its words go to the mod as { start_from = words }",
	},
	styles = {
		[".example-box"] = { background = "card", border = "all", border_color = "border", radius = 12, padding = { 6, 8, 6, 12 } },
		[".example-input"] = { background = "#00000000", border = "none", shadow = "none", padding = { 4, 2 } },
		[".example-send"] = { background = "foreground", color = "background", radius = 13 },
		[".example-send:idle"] = { background = "#00000000", color = "muted-foreground" },
	},
	example = { id = "example", placeholder = "Or say what you'd compare" },

	init = function(previous: State?): State
		return previous or { draft = "" }
	end,

	update = function(state: State, msg: any)
		if type(msg) == "table" and msg.msg == "draft" then
			state.draft = msg.value or ""
			return state
		end
		-- Enter brings the words, the button does not.
		local words = if type(msg) == "table" and msg.msg == "send" then msg.value else state.draft
		words = string.match(words or "", "^%s*(.-)%s*$") or ""
		if words == "" then
			return state
		end
		state.draft = ""
		return state, { { to = "parent", msg = { start_from = words } } }
	end,

	build = function(props: Props, state: State)
		local typed = string.match(state.draft, "%S") ~= nil
		return ui.row {
			class = "example-box",
			align = "center",
			ui.input {
				id = "words",
				class = "example-input",
				grow = true,
				focus = props.focus,
				value = state.draft,
				placeholder = props.placeholder or "Or say what you'd like",
				multiline = true,
				enter = "submit",
				rows = 1,
				max_rows = 6,
				change = "draft",
				submit = "send",
			},
			ui.row {
				class = "example-send",
				state = if typed then nil else "idle",
				width = 26,
				height = 26,
				shrink = false,
				align = "center",
				justify = "center",
				msg = "send",
				tooltip = "Start a chat with this (Enter)",
				ui.icon { name = "arrow-up", size = "small" },
			},
		}
	end,
}
