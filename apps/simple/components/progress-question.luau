-- Buttons belong to the guarded shell. Only the opaque question id and
-- selected label travel back. A choice never authorizes a tool or a grant.
type Props = { question: any }

return component {
	title = "Progress Question",
	category = "Simple",
	description = "A decision a helper is waiting for.",
	when = "In Simple's shell, on a progress card, in the asks bar or on Home.",
	props = { ["question"] = "the pending question from boards" },
	example = { question = { title = "Import", question = "Keep both?", choices = { "Yes", "No" }, id = "example" } },
	build = function(props: Props)
		local q = props.question
		local buttons: { Element } = {}
		for _, label in q.choices do
			table.insert(buttons, ui.button {
				label, small = true, variant = "outline", to = "provider:boards",
				msg = { progress = { answer = { id = q.id, choice = label } } },
			})
		end
		return ui.column {
			key = q.id, shrink = false,
			style = { padding = 12, radius = 8, gap = 8, background = "secondary" },
			ui.row { gap = "small", align = "center",
				ui.icon { name = "bot", size = "small", tone = "muted" },
				ui.text { "Helper question", size = "small", weight = "semibold" },
				ui.spacer(), ui.text { q.title, size = "small", tone = "muted", truncate = true },
			},
			ui.text { q.question, weight = "medium", wrap = true },
			ui.text { "Your reply goes to the helper. It grants no permissions.", size = "small", tone = "muted", wrap = true },
			ui.row { wrap = true, gap = "small", table.unpack(buttons) },
		}
	end,
}
