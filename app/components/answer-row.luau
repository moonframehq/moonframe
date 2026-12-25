-- A decision the user made: the question, the answer, what came of it, and
-- a way to take it back while nothing did.

type Props = {
	question: string,
	answer: string,
	result: string?,
	age: string?,
	undo: any,
	undo_label: string?,
	to: string?,
}

return component {
	title = "Answer Row",
	category = "Lists",
	icon = "check-check",
	description = "A question the user answered, their answer, what came of it and when, with a link to take it back.",
	when = "The list of decisions already made, under the `decision-card`s that still wait. For events in order use `timeline`; for a comment use `comment-card`.",
	props = {
		["question"] = "what was asked",
		["answer"] = 'the answer, with the note given ("Yes: go ahead")',
		["result"] = 'what came of it, or who has it ("With Strategy, no result yet")',
		["age"] = 'when, as text ("44 min ago")',
		["undo"] = "message the Take back link sends; no link without it, once it is too late",
		["undo_label"] = 'the link\'s text (default "Take back")',
		["to"] = "mod to send it to, if not the drawing one",
	},
	styles = {
		[".answer-row"] = { padding = { 16, 0 }, gap = 24, border = "bottom", border_color = "border" },
		[".answer-row-quiet"] = { color = "muted-foreground" },
		[".answer-row-undo"] = { color = "muted-foreground", border = "bottom", border_color = "muted-foreground/60" },
		[".answer-row-undo:hover"] = { color = "foreground", border_color = "foreground" },
	},
	example = {
		question = "Switch on a paid plan straight away if it didn't switch on by itself",
		answer = "Yes: okay then yes",
		result = "With Strategy, no result yet",
		age = "2 h ago",
		undo = "take-back",
	},

	build = function(props: Props)
		return ui.row {
			class = "answer-row",
			align = "start",
			ui.column {
				grow = true,
				width = 0,
				gap = "small",
				ui.text { props.question, weight = "semibold" },
				ui.text { props.answer, class = "answer-row-quiet" },
				props.result and ui.text { props.result, class = "answer-row-quiet" },
			},
			ui.column {
				shrink = false,
				align = "end",
				gap = "small",
				props.age and ui.text { props.age, class = "answer-row-quiet", size = "small", wrap = false },
				props.undo ~= nil and ui.row {
					class = "answer-row-undo",
					hug = true,
					msg = props.undo,
					to = props.to,
					ui.text { props.undo_label or "Take back", size = "small", wrap = false },
				},
			},
		}
	end,
}
