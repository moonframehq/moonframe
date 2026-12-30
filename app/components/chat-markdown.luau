-- Markdown as a chat answer: a `ui.markdown`, so it reads the same as any
-- document, with source chips for links to `cite:` and a fade on what a
-- streamed answer adds. It reads half-written text too: with `cursor` on, a
-- `**`, `_` or backtick not closed yet in the last paragraph already styles
-- what follows it, so an answer reads right as it grows, and a dot follows the
-- last word. What an agent told of Sheprd's chat marks writes reads too:
-- `:big[214 of 214]` is drawn larger, `:green[pass]` in color. A line that is only a link to a
-- Sheprd virtual machine, `[vm-ubuntu](machine:default)`, shows its screen
-- there, live while it is on screen (`machine-screen`), when the answer has
-- an `id` of its own.

local chat_colors: any = use "chat-colors"

type Props = {
	text: string?,
	plain: string?,
	cursor: boolean?,
	link: any,
	to: string?,
	tooltips: { [string]: string }?,
	id: string?,
}

-- Sizes a span may be set at, as `:big[214 of 214]`.
local SIZES: { [string]: boolean } = { small = true, big = true, huge = true, giant = true }

-- Colors a span may be drawn in, as `:green[pass]`: the theme's own, which
-- the host keeps readable on its background.
local COLORS: { [string]: boolean } = {}
for _, name in chat_colors { names = true } do
	COLORS[name] = true
end

-- Marks a chat may play as an effect: here a line of its own that is one is
-- left out, and a block keeps its title and what it holds.
local EFFECTS: { [string]: boolean } = {
	balloons = true, celebration = true, confetti = true, cue = true, echo = true, fireworks = true,
	lasers = true, love = true, next = true, spotlight = true, wizz = true, zap = true,
}
local BLOCKS: { [string]: boolean } = {
	countdown = true, diff = true, drop = true, gentle = true, ink = true, loud = true, modal = true,
	oauth = true, otp = true, progress = true, runbook = true, secret = true, slam = true,
	spotlight = true, urgent = true,
}

type Span = { name: string, depth: number }

-- The spans still open, outermost first, and whether a `**` in them is, as
-- it may close in another one or on another line. With `plain` their words
-- stay as written, without the marks.
type Open = { spans: { Span }, bold: boolean, plain: boolean }

-- What the open `spans` ask for together, the innermost of each kind: the
-- size, the color, or both as `big.green`.
local function look_of(spans: { Span }): (string, boolean)
	local size: string?, color: string? = nil, nil
	for _, span in spans do
		if COLORS[span.name] then
			color = span.name
		else
			size = span.name
		end
	end
	if size and color then
		return `{size}.{color}`, true
	end
	return size or color or "", color ~= nil
end

-- Words as one picture each, which the host draws in the line at the size
-- and in the color of `look`. One in color stays bold where it was.
local function words(text: string, open: Open): string
	local look, colored = look_of(open.spans)
	local function word(space: string, body: string, after: string): string
		local plain, stars = string.gsub(body, "%*%*", "")
		local strong = open.bold or stars > 0
		if stars % 2 == 1 then
			open.bold = not open.bold
		end
		plain = string.gsub(plain, "%*+", "")
		plain = string.gsub(string.gsub(plain, "^_+", ""), "_+$", "")
		plain = string.gsub(plain, "~~", "")
		if plain == "" then
			return space
		end
		plain = string.gsub(plain, "([%[%]$])", "\\%1")
		local weight = if colored and strong then ".bold" else ""
		local more = if string.find(after, "%S") then "+" else ""
		return `{space}![{plain}](size:{look}{weight}{more} "size")`
	end
	local out: { string } = {}
	local at = 1
	while true do
		local from, to, space, body = string.find(text, "(%s*)(%S+)", at)
		if not from or not to then
			break
		end
		table.insert(out, word(space :: string, body :: string, string.sub(text, to + 1)))
		at = to + 1
	end
	return table.concat(out) .. string.sub(text, at)
end

-- A span's text drawn as the open `spans` ask. A link, code or math in it
-- keeps its own look.
local function styled(text: string, open: Open): string
	if open.plain or string.find(text, "`", 1, true) or string.find(text, "](", 1, true)
		or string.find(text, "%$[^$]*[^%s$]%$") then
		return text
	end
	return words(text, open)
end

-- `line` with its sizes and colors drawn; a span may be `open` from the line
-- before, and run on to the next one of its paragraph.
local function sizes(line: string, open: Open): string
	local spans = open.spans
	if #spans == 0 and not string.find(line, ":%l+%[") then
		return line
	end
	local out: { string } = {}
	local from, i, length = 1, 1, #line
	local function flush(to: number)
		if to >= from then
			local piece = string.sub(line, from, to)
			table.insert(out, if #spans > 0 then styled(piece, open) else piece)
		end
	end
	while i <= length do
		local c = string.sub(line, i, i)
		local span = spans[#spans]
		if c == "\\" then
			i += 2
		elseif c == "`" then
			local ticks = string.match(line, "^`+", i) :: string
			local _, close = string.find(line, ticks, i + #ticks, true)
			i = (close or i + #ticks - 1) + 1
		elseif c == ":" and not string.match(string.sub(line, i - 1, i - 1), "[%w/]") then
			local name = string.match(line, "^:(%l+)%[", i)
			if name and (SIZES[name] or COLORS[name]) and #spans < 8 then
				flush(i - 1)
				if #spans == 0 then
					open.bold = false
				end
				table.insert(spans, { name = name, depth = 1 })
				i += #name + 2
				from = i
			else
				i += 1
			end
		elseif span and c == "[" then
			span.depth += 1
			i += 1
		elseif span and c == "]" then
			if span.depth == 1 then
				flush(i - 1)
				table.remove(spans)
				from = i + 1
			else
				span.depth -= 1
			end
			i += 1
		else
			i += 1
		end
	end
	flush(length)
	return table.concat(out)
end

-- How far `line` is indented, a tab going on to the next fourth column.
local function indent_of(line: string): number
	local width = 0
	for i = 1, #line do
		local c = string.byte(line, i)
		if c == 32 then
			width += 1
		elseif c == 9 then
			width += 4 - width % 4
		else
			break
		end
	end
	return width
end

-- Tells, line by line, which are code by their indent: four columns more than
-- what they are in, a list item or nothing, and not going on a paragraph.
local function indented_code(): (string) -> boolean
	local items: { number } = {}
	local paragraph = false
	return function(line: string): boolean
		if not string.find(line, "%S") then
			paragraph = false
			return false
		end
		local indent = indent_of(line)
		if paragraph and indent >= 4 and not string.find(line, "^%s*[-*+]%s") and not string.find(line, "^%s*%d+[.)]%s") then
			return false
		end
		while #items > 0 and indent < items[#items] do
			table.remove(items)
		end
		if not paragraph and indent - (items[#items] or 0) >= 4 then
			return true
		end
		local marker = string.match(line, "^%s*([-*+]%s+)%S") or string.match(line, "^%s*(%d+[.)]%s+)%S")
		if marker then
			table.insert(items, indent + #marker)
		end
		paragraph = not string.find(line, "^%s*#+%s") and not string.find(line, "^%s*[`~][`~][`~]")
		return false
	end
end

-- `text` with the marks an agent in a chat writes beside markdown drawn as
-- markdown: sizes, colors, action buttons as links, and effects left out. Code, and
-- a name that is none of them, stays as written.
local function rewritten(text: string, plain: boolean): string
	local lines: { string } = {}
	local open: Open = { spans = {}, bold = false, plain = plain }
	local fence: string? = nil
	local blocks = 0
	local is_code = indented_code()
	for _, line in string.split(text, "\n") do
		local mark = string.match(line, "^%s*(```+)") or string.match(line, "^%s*(~~~+)")
		if fence then
			if mark and string.sub(mark, 1, 1) == string.sub(fence, 1, 1) and #mark >= #fence
				and string.match(line, "^%s*[`~]+%s*$") then
				fence = nil
			end
			table.insert(lines, line)
			continue
		elseif is_code(line) then
			table.insert(lines, line)
			continue
		elseif mark then
			fence = mark
			table.clear(open.spans)
			table.insert(lines, line)
			continue
		end
		if not string.find(line, "%S") then
			table.clear(open.spans)
		end
		local name, title = string.match(line, "^%s*:::(%l+)%s*(.-)%s*$")
		local effect = string.match(line, "^%s*::(%l+)%f[%s\0]")
		local button, tail = string.match(line, "^%s*::button(%[.-%]%b())(.*)$")
		if name and BLOCKS[name] then
			blocks += 1
			line = if title ~= "" then `\n**{title}**\n` else ""
		elseif blocks > 0 and string.match(line, "^%s*:::%s*$") then
			blocks -= 1
			line = ""
		elseif button and string.match(tail or "", "^%s*{?[^{}]*}?%s*$") then
			line = `{button}\n`
		elseif effect and EFFECTS[effect] then
			line = ""
		end
		table.insert(lines, sizes(line, open))
	end
	return table.concat(lines, "\n")
end

-- Whether `text` may hold any of them: most answers don't, and each view asks
-- of every answer, so it looks for plain text only.
local function has_marks(text: string): boolean
	if string.find(text, "::", 1, true) then
		return true
	end
	local at = string.find(text, "[", 1, true)
	while at do
		local name = string.match(string.sub(text, math.max(1, at - 8), at - 1), ":(%l+)$")
		if name and (SIZES[name] or COLORS[name]) then
			return true
		end
		at = string.find(text, "[", at + 1, true)
	end
	return false
end

-- What the last answers with marks were rewritten to, as views draw the same
-- ones again.
local KEPT = 64
local kept: { [string]: string } = {}
local count = 0

local function marked(text: string): string
	if not has_marks(text) then
		return text
	end
	local found = kept[text]
	if not found then
		if count >= KEPT then
			table.clear(kept)
			count = 0
		end
		found = rewritten(text, false)
		kept[text] = found
		count += 1
	end
	return found
end

-- The marks a paragraph leaves open, closed in order, innermost first.
local function closers(paragraph: string): string
	local stack: { string } = {}
	local function flip(mark: string)
		if stack[#stack] == mark then
			table.remove(stack)
		else
			table.insert(stack, mark)
		end
	end
	local i, length = 1, #paragraph
	while i <= length do
		-- Straight to the next mark: most of an answer is plain words.
		local mark = string.find(paragraph, "[\\`*_]", i)
		if not mark then
			break
		end
		i = mark
		local c = string.sub(paragraph, i, i)
		local pair = string.sub(paragraph, i, i + 1)
		if c == "\\" then
			i += 2
		elseif c == "`" then
			local close = string.find(paragraph, "`", i + 1, true)
			if not close then
				table.insert(stack, "`")
				break
			end
			i = close + 1
		elseif pair == "**" or pair == "__" then
			flip(pair)
			i += 2
		elseif c == "*" or c == "_" then
			-- A closing underscore follows a word; an intraword one has a
			-- word on both sides. Only the latter belongs to snake_case.
			local before = string.sub(paragraph, i - 1, i - 1)
			local after = string.sub(paragraph, i + 1, i + 1)
			local closes = stack[#stack] == "_" and before ~= "" and not string.match(before, "%s")
				and (after == "" or string.match(after, "[%s%p]"))
			local opens = after ~= "" and not string.match(after, "%s")
				and (i == 1 or string.match(before, "[%s%p]"))
			if c == "*" or closes or opens then
				flip(c)
			end
			i += 1
		else
			i += 1
		end
	end
	local closing = ""
	for index = #stack, 1, -1 do
		closing ..= stack[index]
	end
	return closing
end

-- Whether a fence is open, or the last nonblank line closed one. A fence
-- only closes with the same mark and at least as many of it.
local function fence_tail(text: string): (boolean, boolean)
	local open: string? = nil
	local closed = false
	for line in string.gmatch(text, "[^\n]+") do
		local mark, rest = string.match(line, "^%s*(```+)(.*)$")
		if not mark then
			mark, rest = string.match(line, "^%s*(~~~+)(.*)$")
		end
		if string.find(line, "%S") then
			closed = false
		end
		if mark then
			if not open then
				open = mark
			elseif string.sub(mark, 1, 1) == string.sub(open, 1, 1) and #mark >= #open
				and string.match(rest or "", "^%s*$") then
				open = nil
				closed = true
			end
		end
	end
	return open ~= nil, closed
end

-- `text` as it should read while still being written.
local function growing(text: string): string
	local open, closed = fence_tail(text)
	if open then
		return text
	end
	local kept = string.gsub(text, "%s+$", "")
	if closed then
		return `{kept}\n\n[](cursor:)`
	end
	-- From the start only: unanchored, an answer of one paragraph is tried
	-- again from each of its characters, at every word it grows by.
	local last = string.match(kept, "^.*\n%s*\n(.*)$") or kept
	local closing = closers(last)
	-- A `*` alone at the start of a line is a list about to begin.
	if string.match(last, "^%s*[%*%-%+]%s*$") then
		closing = ""
	end
	return `{kept}{closing} [](cursor:)`
end

-- Loaded the first time an answer shows a machine: most views that draw
-- answers never do, and need not hold its code.
local machine_screen: any = nil

-- A machine named in a link: letters, digits, `.`, `_` and `-`.
type Part = { text: string?, machine: string?, label: string? }

-- `text` cut where a line is only a link to a machine, outside code; nil
-- when there is none, which is most answers. Each piece is a document of
-- its own, so every one starts with the answer's link definitions, and its
-- footnotes go to the last, which draws them at the end as one would.
local function machine_parts(text: string): { Part }?
	if not string.find(text, "](machine:", 1, true) then
		return nil
	end
	local parts: { Part } = {}
	local kept: { string } = {}
	local fence: string? = nil
	local found = false
	local links: { string } = {}
	local notes: { string } = {}
	-- Code stays code, as `rewritten` reads it: fenced, or indented.
	local is_code = indented_code()
	for _, line in string.split(text, "\n") do
		local mark = string.match(line, "^%s*(```+)") or string.match(line, "^%s*(~~~+)")
		local label, name = string.match(line, "^%s*%[([^%]]*)%]%(machine:(%w[%w%._%-]*)%)%s*$")
		if fence then
			if mark and string.sub(mark, 1, 1) == string.sub(fence, 1, 1) and #mark >= #fence
				and string.match(line, "^%s*[`~]+%s*$") then
				fence = nil
			end
		elseif is_code(line) then
			-- kept as it is
		elseif mark then
			fence = mark
		elseif string.match(line, "^ ? ? ?%[%^[^%]]+%]:") then
			table.insert(notes, line)
			continue
		elseif string.match(line, "^ ? ? ?%[[^%]]+%]:%s*%S") then
			table.insert(links, line)
			continue
		-- `ui.machine` takes names of 64 characters at most: a longer one
		-- stays a link.
		elseif name and #name <= 64 then
			found = true
			if #kept > 0 then
				table.insert(parts, { text = table.concat(kept, "\n") })
				table.clear(kept)
			end
			table.insert(parts, { machine = name, label = label })
			continue
		end
		table.insert(kept, line)
	end
	if not found then
		return nil
	end
	if #kept > 0 then
		table.insert(parts, { text = table.concat(kept, "\n") })
	end
	-- Definitions lead each piece: what streams in grows at its end.
	if #notes > 0 then
		local last = parts[#parts]
		if last.text then
			last.text = table.concat(notes, "\n") .. "\n\n" .. last.text
		else
			table.insert(parts, { text = table.concat(notes, "\n") })
		end
	end
	if #links > 0 then
		local shared = table.concat(links, "\n") .. "\n\n"
		for _, part in parts do
			if part.text then
				part.text = shared .. part.text
			end
		end
	end
	return parts
end

-- `text` as the host draws it, growing when it is the `last` piece of an
-- answer still being written.
local function markdown_of(props: Props, text: string, last: boolean): any
	text = marked(text)
	local grows = props.cursor and last
	return ui.markdown {
		class = "chat-markdown",
		text = if grows then growing(text) else text,
		stream = grows,
		link = props.link,
		to = if props.link then props.to else nil,
		tooltips = props.tooltips,
	}
end

local SAMPLE = [[A reply with **bold**, _italic_ and `code` in the line, a :big[larger] word, one in :green[**color**], a [link](https://example.com) and a source chip [Loomwell +1](cite:loomwell).

| Term | Emphasis |
|---|---|
| Clay Software | Software that keeps taking the shape of your needs |
| Live Software | Changes land at once, with no redeploy |

- **Clay Software** — the most memorable.
- **Self-Rewriting Software** — the most literal.

```lua
local markdown = use "chat-markdown"
```]]

return component {
	title = "Chat Markdown",
	category = "Content",
	icon = "file-text",
	description = "Markdown drawn as rich text: bold, italic, code and links in the line, headings, lists, tables, code blocks, quotes, source chips, words set larger with `:big[…]` (or `small`, `huge`, `giant`), and words in the theme's colors with `:green[…]` (or `red`, `orange`, `yellow`, `blue`, `purple`, `accent`).",
	when = "A chat answer in markdown, including one still streaming in (pass `cursor` while it grows) or citing its sources with `[label](cite:source)` chips. For a whole document, a note or a README use `markdown` (drawn by the host, with links the mod handles); for a file to edit use `markdown-editor`; for plain text use `ui.text`; for a file's source use `code-view`; for ordered steps alone use `numbered-list`.",
	props = {
		["text"] = "the markdown; a `[label](cite:source)` link draws a source chip, and a line that is only `[label](machine:NAME)` that Sheprd virtual machine's screen, live",
		["plain"] = "an answer to give back as a string instead, without the marks only this component draws, code untouched: for one saved as a file",
		["cursor"] = "the text is still being written: new words fade in, open marks style what follows them, and a dot follows the last word",
		["link"] = "message a link click sends, with `url` added, as `markdown` sends it",
		["to"] = "mod to send `link` to, if not the drawing one",
		["id"] = "the answer's own id, unique in the mod (a message's): with it, a line that is only `[label](machine:NAME)` shows that machine's screen; without, it stays a link",
		["tooltips"] = "what a link to each address shows on hover, `{ [url] = text }`, over the link's own title (`[text](url \"title\")`): where a wrapped address leads",
	},
	styles = {
		[".chat-markdown"] = { padding = 0 },
		[".chat-markdown-machine"] = { border = "all", border_color = "border", radius = 10, clip = true },
	},
	example = { text = SAMPLE },

	build = function(props: Props): any
		if props.plain then
			return if has_marks(props.plain) then rewritten(props.plain, true) else props.plain
		end
		local text = props.text or ""
		-- Screens only for an answer with an id of its own: two answers
		-- sharing one would share a screen and who drives it.
		local parts = if props.id then machine_parts(text) else nil
		if not parts then
			return markdown_of(props, text, true)
		end
		machine_screen = machine_screen or use "machine-screen"
		local items: { any } = {}
		for i, part in parts do
			if part.machine then
				table.insert(items, ui.column {
					class = "chat-markdown-machine",
					height = 300,
					max_width = 720,
					shrink = false,
					machine_screen {
						-- An instance id is letters, digits, `-` and `_`, 64 at most.
						id = `{string.sub(string.gsub(props.id or "answer", "[^%w_%-]", "-"), 1, 48)}-machine-{i}`,
						name = part.machine,
						title = if part.label and part.label ~= "" then part.label else nil,
						compact = true,
					},
				})
			else
				table.insert(items, markdown_of(props, part.text or "", i == #parts))
			end
		end
		return ui.column { gap = "normal", table.unpack(items) }
	end,
}
