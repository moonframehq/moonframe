-- What the Cabinet assistant will share with the agent, as switches the user
-- turns on one by one (all off by default). Each switch sends
-- `{ consent = key }`; nothing here talks to an agent.

local switch = use "switch"

type Row = { key: string, label: string, description: string, on: boolean, disabled: boolean? }

type Props = { rows: { Row }, summary: string }

return component {
	title = "Assistant Consent",
	category = "Forms",
	icon = "shield-check",
	description = "Switches for what Cabinet's side assistant may share with the agent, and a plain summary of what a message will carry.",
	when = "Above the assistant's message box; the user opts in per kind of context.",
	props = {
		rows = "list of { key, label, description, on, disabled? }",
		summary = "one line: what the next message will send",
	},
	example = {
		summary = "Only your words",
		rows = {
			{ key = "folder", label = "This folder", description = "Its path; the agent starts in it", on = false },
		},
	},
	build = function(props: Props)
		local children: { Element } = {}
		for _, row in props.rows do
			table.insert(
				children,
				switch {
					small = true,
					on = row.on,
					label = row.label,
					description = row.description,
					disabled = row.disabled,
					msg = { consent = row.key },
				}
			)
		end
		return ui.column {
			gap = "small",
			surface = "muted",
			border = "all",
			style = { padding = { 8, 12 }, radius = 8 },
			ui.text { "Share with the agent", size = "small", weight = "semibold", tone = "muted" },
			table.unpack(children),
			ui.text { props.summary, size = "small", tone = "muted", wrap = true },
		}
	end,
}
