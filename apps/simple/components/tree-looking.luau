-- In place of a new chat whose worktree `app.projects` has not listed yet.
-- With a state, so that it can be handed on in a chat's props.

type Props = { id: string?, name: string }

return component {
	title = "Tree Looking",
	category = "Simple",
	icon = "git-branch",
	description = "Says that a worktree is being looked for, in place of an empty chat.",
	when = "Simple's components/tree-chat only.",
	props = {
		["name"] = "the worktree's folder",
	},
	example = { id = "example", name = "fix-login" },

	init = function()
		return {}
	end,

	update = function(state)
		return state
	end,

	build = function(props: Props)
		return ui.column { grow = true, align = "center", justify = "center", ui.text { `Looking for the worktree {props.name}…`, tone = "muted" } }
	end,
}
