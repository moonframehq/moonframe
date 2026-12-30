-- The colors `chat-markdown` draws, declared here once, and what an agent is
-- told of them, the same words in every app. Plain data: nothing is drawn.

-- The host has a hue for each (render/markdown/hue.rs, whose test compares).
local NAMES = { "red", "orange", "yellow", "green", "blue", "purple", "accent" }

local MARKS: { string } = {}
for _, name in NAMES do
	table.insert(MARKS, `\`:{name}[…]\``)
end

local TELL = `Give your answers in this chat some color, as plain black text is hard to scan: {table.concat(MARKS, ", ")} around the words that matter, with bold inside, as in \`:green[**12 passed**]\`. Use it for what the color says (done or good in green, failed or lost in red, careful in orange, a name, key or figure to notice in blue, purple or accent), a few times in an answer, the same color for the same meaning, and never a whole paragraph. Don't put code or links inside. Only your chat answers draw these marks: never write them in a file, a note, a message, a window or anything else you make.`

type Props = { names: boolean?, shows: boolean? }

return component {
	title = "Chat Colors",
	category = "Data",
	icon = "palette",
	description = "What to tell an agent of the colors its answers may use, as a string; with `names`, the colors.",
	when = "In the instructions of an agent whose answers `chat-markdown` (or `agent-chat`) draws: `INSTRUCTIONS .. \"\\n\\n\" .. chat_colors {}`. Not where the answer is kept as a file or drawn by `ui.markdown`, which shows the marks as written; `chat_markdown { plain = answer }` takes them out of one you save.",
	props = {
		["names"] = "give the list of color names instead",
	},
	example = { shows = true },

	build = function(props: Props): any
		if props.shows then
			return ui.text { "Tells an agent which colors it may use", tone = "muted" }
		end
		return if props.names then NAMES else TELL
	end,
}
