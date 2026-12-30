-- What an agent is told of the colors `chat-markdown` draws, the same words
-- in every app, and an answer without them for where they would show as
-- written. Plain strings: nothing here is drawn.
local TELL = "Give your answers in this chat some color, as plain black text is hard to scan: `:green[**12 passed**]`, `:red[…]`, `:orange[…]`, `:yellow[…]`, `:blue[…]`, `:purple[…]` or `:accent[…]` around the words that matter, with bold inside. Use it for what the color says (done or good in green, failed or lost in red, careful in orange, a name, key or figure to notice in blue, purple or accent), a few times in an answer, the same color for the same meaning, and never a whole paragraph. Don't put code or links inside. Only your chat answers draw these marks: never write them in a file, a note, a message, a window or anything else you make."

local COLORS: { [string]: boolean } = {
	accent = true, blue = true, green = true, orange = true, purple = true, red = true, yellow = true,
}

type Props = { plain: string?, shows: boolean? }

local function plain(text: string): string
	local function without(name: string, held: string): string
		local inner = plain(string.sub(held, 2, -2))
		return if COLORS[name] then inner else `:{name}[{inner}]`
	end
	return (string.gsub(text, ":(%l+)(%b[])", without :: any))
end

return component {
	title = "Chat Colors",
	category = "Data",
	icon = "palette",
	description = "What to tell an agent of the colors its answers may use, as a string; with `plain`, a text without them.",
	when = "In the instructions of an agent whose answers `chat-markdown` (or `agent-chat`) draws: `INSTRUCTIONS .. \"\\n\\n\" .. chat_colors {}`. Not where the answer is kept as a file or drawn by `ui.markdown`, which shows the marks as written; `chat_colors { plain = answer }` takes them out of one you save.",
	props = {
		["plain"] = "an answer to give back without its color marks, the words kept",
	},
	example = { shows = true },

	build = function(props: Props): any
		if props.shows then
			return ui.text { "Tells an agent which colors it may use", tone = "muted" }
		end
		return if props.plain then plain(props.plain) else TELL
	end,
}
