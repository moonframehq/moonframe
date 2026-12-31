-- The place of the app's own question in the chat whose agent asks it: "Delete
-- the chat “Trip to Lisbon”?". The app draws the card there and hears its
-- answer; this only gives it room, as tall as the app says it needs. A shell
-- that shows no place for it leaves the card over the whole window.

type Props = { id: string?, question: { window: string, height: number } }

return component {
	title = "App Question",
	category = "Agents",
	icon = "shield-question-mark",
	description = "Where the app asks the user about something this chat's agent wants to do, with a button named after it and Cancel.",
	when = "Above the message box of the chat whose window is `app.question.window`, in the shell alone. In any other chat, or a mod of its own, the app asks over the window instead.",
	props = {
		["question"] = "`app.question`, of { window, height }",
	},
	example = { question = { window = "window-3", height = 120 } },

	-- An instance, which hears nothing: only one can be handed to a chat, in
	-- its `above`.
	update = function(state: any): any
		return state
	end,

	build = function(props: Props)
		local question = props.question
		return ui.row {
			height = question.height,
			shrink = false,
			ui.view { name = "app-question", id = "question", props = { window = question.window } },
		}
	end,
}
