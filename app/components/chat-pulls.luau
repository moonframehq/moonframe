-- The pull requests an agent worked on, each a small button that opens it.

type Props = {
	pulls: { any }?,
}

return component {
	title = "Chat Pulls",
	category = "Data",
	icon = "git-pull-request",
	description = "The pull requests an agent worked on in a chat, as small buttons with their number and state that open them in the browser.",
	when = "A chat of your own on the `chat` provider; `agent-chat` draws it already.",
	props = {
		["pulls"] = "a chat view's `pull_requests`: { url, repo, number, state? }",
	},
	example = {
		pulls = { { url = "https://github.com/moonframehq/moonframe/pull/42", repo = "moonframehq/moonframe", number = 42, state = "Merged" } },
	},

	build = function(props: Props)
		local chips: { any } = {}
		for _, pull in props.pulls or {} do
			table.insert(chips, ui.button {
				`#{pull.number}` .. (if pull.state then ` · {pull.state}` else ""),
				icon = if pull.state == "Merged" then "git-merge" else "git-pull-request",
				small = true,
				variant = "outline",
				tooltip = `{pull.repo}#{pull.number}`,
				to = "app:open",
				msg = pull.url,
			})
		end
		return ui.row { gap = "small", wrap = true, align = "center", table.unpack(chips) }
	end,
}
