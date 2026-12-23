-- What an installed package suggests sending, over a chat's message box: whose
-- words are in the box, or, while the box holds the user's own, the words
-- themselves with a button that adds them. Only the user sends any of it.
--
-- `suggestion` is what the app's shell hears on `app/suggested`, `{ n, text,
-- by }`: the app gives `by`, the package's name, whatever the package says. Its
-- messages go to the module that draws it: `{ suggested = suggestion }` once, as
-- one it has not heard of comes, then `{ suggested = suggestion, add = true }`
-- and `{ suggested = false }`.

type Props = {
	id: string?,
	suggestion: any,
	from: string?,
	said: { string }?,
	draft: string?,
	offer: any,
}

-- Whether words suggested are still in the draft, by how each began or ended:
-- once the user wrote others over them, the message is theirs.
local function there(props: Props): boolean
	if props.said == nil or props.draft == nil then
		return true
	end
	for _, text in props.said do
		for _, pattern in { "^%S+%s*%S*%s*%S*", "%S*%s*%S*%s*%S+$" } do
			local part = string.match(text, pattern) or text
			if string.find(props.draft, part, 1, true) then
				return true
			end
		end
	end
	return false
end

local function line(words: string): any
	return ui.row {
		gap = "small",
		align = "center",
		ui.icon { name = "blocks", size = "small", tone = "muted" },
		ui.text { words, size = "small", tone = "muted", truncate = true },
	}
end

return component {
	title = "Chat Suggested",
	category = "Data",
	icon = "blocks",
	description = "A message an installed package suggests, over a chat's box: who suggested the words in it, or the words whole with Add while the box holds the user's own.",
	when = "A chat of your own whose shell hears `app/suggested`; `agent-chat` draws it already. For what the chat's agent suggests use `chat-next`.",
	props = {
		["id"] = "the instance's id, one for each suggestion, so each is told once",
		["suggestion"] = "one to tell the module that draws it of, { n, text, by }",
		["from"] = "whose words are in the box",
		["said"] = "those words, as each was suggested; `from` shows while the draft has some of them",
		["draft"] = "what the box holds now",
		["offer"] = "one that waits, { n, text, by }, as the box held something else",
	},
	styles = {
		[".chat-suggested"] = { background = "secondary", border = true, border_color = "border", radius = 10, padding = { 8, 8, 8, 12 } },
		[".chat-suggested-from"] = { padding = { 0, 4 } },
	},
	example = {
		id = "example",
		offer = { n = 1, text = "Review pull request 12, and say what you would change.", by = "review-queue" },
	},

	init = function(previous: any, props: Props)
		if previous or props.suggestion == nil then
			return previous or {}
		end
		return {}, { { to = "parent", msg = { suggested = props.suggestion } } }
	end,

	update = function(state: any)
		return state
	end,

	build = function(props: Props)
		local offer = props.offer
		return ui.column {
			gap = "small",
			offer and ui.column {
				class = "chat-suggested",
				gap = "small",
				ui.row {
					gap = "small",
					align = "center",
					ui.column { grow = true, line(`{offer.by} suggests`) },
					ui.button { "Add to message", small = true, variant = "outline", to = "parent", msg = { suggested = offer, add = true } },
					ui.button { icon = "close", small = true, variant = "ghost", tooltip = "Put it away", to = "parent", msg = { suggested = false } },
				},
				ui.text { offer.text, wrap = true },
			},
			props.from and there(props) and ui.row { class = "chat-suggested-from", line(`Suggested by {props.from}. Only you can send it.`) },
		}
	end,
}
