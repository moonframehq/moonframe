-- A question that waits on the user: what is asked, why, what happens after,
-- the answers to pick, and room for a word with it.

type Option = { id: string, label: string, primary: boolean? }
type Props = {
	id: string,
	question: string,
	from: string?,
	age: string?,
	why: string?,
	after: string?,
	options: { Option }?,
	note: string?,
	change: any,
	event: string?,
	to: string?,
}

local YES_NO: { Option } = { { id = "yes", label = "Yes", primary = true }, { id = "no", label = "No" } }

return component {
	title = "Decision Card",
	category = "Forms",
	icon = "circle-help",
	description = "A question waiting on the user: who asks, why, what happens after, buttons to answer with, and an optional note.",
	when = "Decisions an agent, a team or a process hands to the user, one card each, with the answers given listed under them as `answer-row`. For a question that stops everything use `confirm`; for a vote use `poll-card`; for what a coding agent asks in its chat use `chat-question`.",
	props = {
		["id"] = "the decision's id, sent with its answer",
		["question"] = "what is asked, in one sentence",
		["from"] = "who asks",
		["age"] = 'when, as text ("2 h ago")',
		["why"] = "what the user needs to know to answer",
		["after"] = "what happens once answered",
		["options"] = "{ id, label, primary? }: the answers (default Yes and No)",
		["note"] = "the words typed with the answer, kept from `change`",
		["change"] = "message each edit of the note sends, with `value`; no note field without it",
		["event"] = 'key of the message an answer sends, default "answer": { answer = option id, decision = id }',
		["to"] = "mod to send them to, if not the drawing one",
	},
	styles = {
		[".decision-card"] = { background = "card", border = "all", border_color = "border", radius = 12, padding = 18, gap = 10 },
		[".decision-card-question"] = { size = "large", weight = "semibold" },
		[".decision-card-quiet"] = { color = "muted-foreground", size = "small" },
	},
	example = {
		id = "provider",
		question = "Turn off the provider that gives old answers?",
		from = "Reliability",
		age = "12 min ago",
		why = "26 of its last 142 answers were more than 10 seconds old. The other five gave none.",
		after = "It is turned off on all four machines, and we report back in an hour.",
		change = "note",
	},

	build = function(props: Props)
		local buttons: { any } = {}
		for _, option in props.options or YES_NO do
			table.insert(buttons, ui.button {
				option.label,
				variant = if option.primary then "primary" else "outline",
				msg = { [props.event or "answer"] = option.id, decision = props.id },
				to = props.to,
			})
		end
		return ui.column {
			class = "decision-card",
			(props.from or props.age) and ui.row {
				gap = "normal",
				props.from and ui.text { props.from, class = "decision-card-quiet" },
				ui.spacer(),
				props.age and ui.text { props.age, class = "decision-card-quiet" },
			},
			ui.text { props.question, class = "decision-card-question" },
			props.why and ui.text { props.why },
			props.after and ui.text { props.after, class = "decision-card-quiet" },
			props.change ~= nil and ui.input {
				id = `decision-{props.id}`,
				value = props.note or "",
				placeholder = "Add a note (optional)",
				change = props.change,
				to = props.to,
			},
			ui.row { gap = "normal", wrap = true, table.unpack(buttons) },
		}
	end,
}
