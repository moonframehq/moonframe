-- A new issue being written, where it will land.

local issues_fields = use "issues-fields"
local fields: any = issues_fields {}

type Props = {
	-- What every view of the app is given: components/issues-page.
	c: any,
}

return component {
	title = "Issues Draft",
	category = "Simple",
	icon = "square-pen",
	description = "A new issue being written: its title, description and fields.",
	when = "Inside the `issues-*` components and the plugins that use them.",
	props = { ["c"] = "what every view of an issue app is given: components/issues-page" },
	styles = {
		[".issues-draft"] = { gap = 8, padding = 12, radius = 10, background = "card", border = "all" },
		[".issues-draft-input"] = { background = "#00000000", border = "none", shadow = "none", padding = 0 },
	},
	example = {},

	build = function(props: Props): any
		local c = props.c
		if not c then
			return ui.text { "A new issue", tone = "muted" }
		end
		local made = c.state.draft
		local ready = string.match(made.title, "%S") ~= nil
		-- What is typed after it was sent would be lost as it is created.
		local sent = c.work.creating ~= nil and c.work.creating == made.id
		local boxes: any = { wrap = true, align = "center", style = { gap = 5 } }
		for _, field in { "state", "priority", "assignee", "labels", "project", "cycle", "estimate" } do
			if (field ~= "cycle" or c.team.cycle) and #fields.options(c.team, field) > 1 then
				table.insert(boxes, (fields.boxed(c, made, fields.NEW, field)))
			end
		end
		table.insert(boxes, (fields.due_control(c, made, fields.NEW)))
		return ui.column {
			class = "issues-draft", shrink = false, style = { border_color = c.service.color } :: any,
			ui.input {
				id = "issues-draft-title", class = "issues-draft-input", value = made.title, placeholder = "What needs doing?", focus = true, disabled = sent,
				change = "draft-title", submit = "create", keys = { escape = "discard" },
			},
			ui.input {
				id = "issues-draft-text", class = "issues-draft-input", value = made.text, placeholder = "Add a description…",
				multiline = true, rows = 2, max_rows = 8, disabled = sent, change = "draft-text", submit = "create", keys = { escape = "discard" },
			},
			ui.row(boxes),
			ui.row {
				align = "center", gap = "small", justify = "end",
				ui.button { "Cancel", small = true, variant = "ghost", msg = "discard" },
				ui.button { if sent then "Creating…" else "Create", small = true, variant = "primary", disabled = not ready or c.work.creating ~= nil, msg = "create" },
			},
		}
	end,
}
