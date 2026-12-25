-- A short honest notice in the assistant panel: the agent is not sandboxed.

type Props = { text: string?, icon: string?, tone: Tone? }

return component {
	title = "Assistant Notice",
	category = "Feedback",
	icon = "info",
	description = "An icon and a wrapped line of muted text for notices in Cabinet's assistant.",
	when = "Empty states, missing agents and safety notes in the assistant panel.",
	props = { text = "the words", icon = "icon name (default info)", tone = "'muted' | 'danger' | 'warning'" },
	example = { text = "No agent found." },
	build = function(props: Props)
		return ui.row {
			gap = "small",
			align = "start",
			ui.icon { props.icon or "info", size = "small", tone = props.tone or "muted" },
			ui.column { grow = true, ui.text { props.text or "", size = "small", tone = props.tone or "muted", wrap = true } },
		}
	end,
}
