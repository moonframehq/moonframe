-- A note as a page you edit where you read it: its title, its properties
-- (the frontmatter) and its markdown in blocks (paragraphs, lists, code),
-- [[wikilinks]] drawn as links. Clicking a block turns that block alone into
-- its markdown to edit, styled as typed; Escape or a click elsewhere puts
-- the page back. Each edit sends the note's whole text to the drawing mod.
-- Links with a cached favicon (the notes provider's `favicons`) get it.
-- With `live`, a ```commonplace fence runs as a live block: a `ui.luau`
-- component reading the vault through the notes provider (`live` queries,
-- answered as it changes), its writes sent to the drawing mod as
-- `live_write`. Blocks the provider lists in the note's `live` run; others
-- show as code with Run, which the provider keeps by hash.

-- Where the body starts: after the frontmatter, if any.
local function body_start(text: string): number
	if string.sub(text, 1, 4) ~= "---\n" then
		return 1
	end
	local close = string.find(text, "\n---\n", 4, true)
	return if close then close + 5 else 1
end

type Part = { from: number, to: number }

-- The body's blocks, as byte ranges of `text`: runs of lines between blank
-- lines, a heading on its own, a fenced code block whole.
local function split(text: string): { Part }
	local parts: { Part } = {}
	local pos = body_start(text)
	local from: number? = nil
	local last = 0
	local fenced = false
	local function close()
		if from then
			table.insert(parts, { from = from, to = last })
			from = nil
		end
	end
	while pos <= #text do
		local nl = string.find(text, "\n", pos, true)
		local stop = if nl then nl - 1 else #text
		local line = string.sub(text, pos, stop)
		local fence = string.match(line, "^%s*```") ~= nil or string.match(line, "^%s*~~~") ~= nil
		if fenced then
			last = stop
			-- Closed by a fence alone, as in CommonMark: a ```commonplace
			-- line inside another fence is its text.
			fenced = string.match(line, "^%s*```+%s*$") == nil and string.match(line, "^%s*~~~+%s*$") == nil
		elseif fence then
			from = from or pos
			last = stop
			fenced = true
		elseif string.match(line, "^%s*$") then
			close()
		elseif string.match(line, "^#+%s") then
			close()
			table.insert(parts, { from = pos, to = stop })
		else
			from = from or pos
			last = stop
		end
		pos = stop + 2
	end
	close()
	return parts
end

-- `text` ready for a block after its last: ending in a blank line.
local function ending(text: string): string
	if string.sub(text, body_start(text)) == "" or string.match(text, "\n\n$") then
		return text
	elseif string.sub(text, -1) == "\n" then
		return text .. "\n"
	end
	return text .. "\n\n"
end

type State = {
	-- The note being edited and the block's place: the text before and after
	-- it, so the note's text coming back from a save (split differently)
	-- never moves the edit. When the note changes elsewhere meanwhile, the
	-- block is found again in the new text and these follow it.
	path: string?,
	editing: number?,
	before: string,
	after: string,
	draft: string,
	-- The note's text the edit was last put together from (`before`, the
	-- block as `shown`, `after`): the base sent with each change, so the
	-- notes provider merges it with whatever changed elsewhere since.
	base: string,
	shown: string,
	-- The block is a new one after the last, not one the note had.
	created: boolean,
	-- A link was just clicked: the click on the block around it is not an
	-- edit.
	linked: boolean,
	-- The notes each live block's latest answers name, by block id and
	-- answer: the only ones it may change. Each answer holds at most a
	-- page of rows, and a block at most eight answers.
	seen: { [string]: { [string]: { [string]: boolean } } },
}

-- The note's whole text with `draft` as the block. A new block left empty
-- changes nothing; a block the note had, emptied, is deleted. Text found
-- after a new block (added elsewhere once it was saved) stays.
local function compose(state: State, draft: string): string
	if state.created then
		local head = if draft == "" then state.before else ending(state.before) .. draft
		return head .. state.after
	end
	return state.before .. draft .. state.after
end

-- The note's text changed elsewhere (another layout, another app): find the
-- block again in `fresh`, as it was last shown, and take the text around it
-- from there. False when the block itself changed.
local function reanchor(state: State, fresh: string): boolean
	local old = state.shown
	if old == "" then
		if state.created then
			state.before = fresh
			state.after = ""
			return true
		end
		-- An emptied block: where the text before it still ends, or the text
		-- after it still starts.
		if string.sub(fresh, 1, #state.before) == state.before then
			state.after = string.sub(fresh, #state.before + 1)
			return true
		elseif #state.after > 0 and string.sub(fresh, -#state.after) == state.after then
			state.before = string.sub(fresh, 1, #fresh - #state.after)
			return true
		end
		return false
	end
	-- The block's text where it occurs nearest to where it was.
	local was = #(if state.created then ending(state.before) else state.before) + 1
	local best: number? = nil
	local from = 1
	while true do
		local at = string.find(fresh, old, from, true)
		if not at then
			break
		end
		if not best or math.abs(at - was) < math.abs(best - was) then
			best = at
		end
		from = at + 1
	end
	if not best then
		return false
	end
	state.before = string.sub(fresh, 1, best - 1)
	state.after = string.sub(fresh, best + #old)
	return true
end

local function wikify(text: string): string
	-- [[Title|alias]] and [[Title]] become markdown links to `note:Title`;
	-- the target goes in <…> so titles with spaces stay one link.
	local out = string.gsub(text, "%[%[([^%]|]+)|([^%]]+)%]%]", "[%2](<note:%1>)")
	out = string.gsub(out, "%[%[([^%]]+)%]%]", "[%1](<note:%1>)")
	return out
end

local function shown(value: any): string
	if type(value) == "table" then
		local parts = {}
		for _, item in value do
			table.insert(parts, tostring(item))
		end
		return table.concat(parts, ", ")
	end
	local text = tostring(value)
	-- An ISO time (`2025-12-27T10:00:00.000Z`) as a date and a time.
	local date, time = string.match(text, "^(%d%d%d%d%-%d%d%-%d%d)T(%d%d:%d%d)")
	if date and time then
		return `{date} {time}`
	end
	return text
end

-- The host a line's only link goes to, when the line is one link (a list
-- item or a paragraph): `- [Title](https://host/…)`, maybe text after.
local function link_host(line: string): string?
	local url = string.match(line, "^%s*[-*+]?%s*%[[^%]]*%]%(<?(https?://[^%s>)]+)")
		or string.match(line, "^%s*[-*+]?%s*<?(https?://[^%s>]+)")
	if not url then
		return nil
	end
	local host = string.match(url, "^https?://([^/:?#]+)")
	return host and string.lower(host)
end

-- A block whose every line is a link, each line a row with the link's
-- favicon; nil when a line isn't one or no favicon is cached.
local function linked_lines(text: string, favicons: { [string]: string }, link: any): any
	local rows: { Element } = {}
	local any_icon = false
	for line in string.gmatch(text, "[^\n]+") do
		local host = link_host(line)
		if not host then
			return nil
		end
		local icon = favicons[host] or favicons[(string.gsub(host, "^www%.", ""))]
		any_icon = any_icon or icon ~= nil
		table.insert(
			rows,
			ui.row {
				class = "note-link-row",
				align = "center",
				if icon
					then ui.image { src = icon, width = 16, height = 16, class = "note-favicon" }
					else ui.icon { name = "globe", class = "note-favicon-none" },
				ui.markdown { wikify((string.gsub(line, "^%s*[-*+]%s+", ""))), link = link, grow = true },
			}
		)
	end
	if not any_icon then
		return nil
	end
	return ui.column { class = "note-links", table.unpack(rows) }
end

local function header(note: any, into: { any })
	-- Properties, sorted by name, without the ids.
	local keys = {}
	local info: any = note.info or {}
	for key in info.props or {} do
		-- Ids are for the app (`id`, an import's `apple-notes_id`), not for reading.
		if key ~= "id" and not string.match(tostring(key), "_id$") then
			table.insert(keys, tostring(key))
		end
	end
	table.sort(keys)
	local rows: { Element } = {}
	for _, key in keys do
		table.insert(
			rows,
			ui.row {
				class = "note-prop",
				ui.text { key, class = "note-prop-key" },
				ui.text { shown(info.props[key]), class = "note-prop-value" },
			}
		)
	end
	if note.path then
		table.insert(into, ui.text { note.path, class = "note-path" })
	end
	table.insert(into, ui.text { note.title or "Untitled", class = "note-title" })
	if #rows > 0 then
		table.insert(into, ui.column { class = "note-props", table.unpack(rows) })
	end
end

local function field(state: State)
	return ui.input {
		id = "note-block",
		class = "note-block-field",
		value = state.draft,
		multiline = true,
		prose = true,
		rows = 1,
		max_rows = 200,
		focus = true,
		placeholder = "Write…",
		change = { draft = true },
		blur = { done = true },
		keys = { escape = { done = true } },
	}
end

-- A live block's source: the lines between its fences, each with its line
-- break (as the notes provider hashes it); nil when `text` is not a closed
-- ```commonplace fence.
local function live_source(text: string): string?
	local lines = string.split(text, "\n")
	if #lines < 2 or not string.match(lines[1], "^ ? ? ?```commonplace%s*$") then
		return nil
	end
	if not string.match(lines[#lines], "^%s*```+%s*$") then
		return nil
	end
	local body = {}
	for at = 2, #lines - 1 do
		table.insert(body, (string.gsub(lines[at], "%s+$", "")) .. "\n")
	end
	return table.concat(body)
end

-- A short key for the note at `path`, so a block's id (and its worker and
-- queries) belongs to one note: the first block of another note with the
-- same source is another block, started over.
local function note_key(path: string?): string
	local hash = 5381
	for at = 1, #(path or "") do
		hash = (hash * 33 + string.byte(path :: string, at)) % 4294967296
	end
	return string.format("%08x", hash)
end

-- A live block: its component, and a button to edit its source.
local function live_view(index: number?, nth: number, source: string, note: any)
	local id = `live-{nth}-{note_key(note.path)}`
	return ui.column {
		class = "note-live",
		ui.row {
			class = "note-live-head",
			align = "center",
			ui.icon { "blocks", class = "note-live-icon" },
			ui.spacer(),
			index and ui.row { class = "note-live-edit", msg = { block = index }, tooltip = "Edit the block's source", ui.icon { "code", size = "small" } },
		},
		ui.luau {
			id = id,
			source = source,
			approved = note.live or {},
			run = { live_run = id },
			send = { live = id },
		},
	}
end

-- The block `index`, as the page shows it: clickable to edit.
local function block_view(index: number, text: string, favicons: { [string]: string })
	local body = linked_lines(text, favicons, "link")
		or ui.markdown { wikify(text), link = "link", images = true }
	return ui.column { class = "note-block", msg = { block = index }, body }
end

-- What a live block may change, through the drawing mod: one per send.
local WRITES = { "set_prop", "task", "link", "unlink" }

-- Keeps the notes the answer `view` names (`data.path`, each row's
-- `path`) as the ones that answer lets the block change, in place of what
-- its last one named.
local function remember(state: State, id: string, view: string, data: any)
	local named: { [string]: boolean } = {}
	if type(data) == "table" then
		if type(data.path) == "string" then
			named[data.path] = true
		end
		if type(data.rows) == "table" then
			for _, row in data.rows do
				if type(row) == "table" and type(row.path) == "string" then
					named[row.path] = true
				end
			end
		end
	end
	state.seen = state.seen or {}
	local answers = state.seen[id] or {}
	answers[view] = named
	state.seen[id] = answers
end

-- Whether one of block `id`'s latest answers names `path`.
local function answered(state: State, id: string, path: string): boolean
	for _, named in (state.seen or {})[id] or {} do
		if named[path] then
			return true
		end
	end
	return false
end

-- Whether the notes provider takes `watch` in place of a block's queries,
-- as its limits say: a table of at most `MAX_QUERIES` queries once names
-- past `MAX_NAME` bytes (which it drops) are left out, or nothing.
local MAX_QUERIES = 8
local MAX_NAME = 64
local function takes(watch: any): boolean
	if watch == nil then
		return true
	elseif type(watch) ~= "table" then
		return false
	end
	local count = 0
	for name in watch do
		if type(name) == "string" and #name <= MAX_NAME then
			count += 1
		end
	end
	return count <= MAX_QUERIES
end

-- A live block's message, or the notes provider's answer to one: queries
-- go to the provider, answers back to the block. Opening a note and
-- changing one only follow a control the person used in the block
-- (`person`), and a change only reaches a note the block's own answers
-- named, so a block that runs can show the vault but never edits it on
-- its own.
local function live_message(state: State, msg: any, note: any): { any }?
	local id = msg.live
	-- A block of the note this page showed before is not answered or heard.
	if type(id) ~= "string" or string.sub(id, -8) ~= note_key(note.path) then
		return nil
	end
	if msg.view ~= nil or msg.error ~= nil then
		if type(msg.view) == "string" then
			remember(state, id, msg.view, msg.data)
		end
		local answer = if msg.view ~= nil then { view = msg.view, data = msg.data } else { error = msg.error }
		return { { to = `luau:{id}`, msg = answer } }
	end
	local data = msg.data
	if type(data) ~= "table" then
		return nil
	elseif data.watch ~= nil then
		-- Its queries are these now: answers to any others are forgotten,
		-- once the provider would take them (else it keeps the old ones).
		local answers: { [string]: { [string]: boolean } }? = if state.seen then state.seen[id] else nil
		if answers and takes(data.watch) then
			for view in answers do
				if type(data.watch) ~= "table" or data.watch[view] == nil then
					answers[view] = nil
				end
			end
		end
		return { { to = "provider:notes", msg = { live = { block = id, note = note.path, watch = data.watch } } } }
	elseif msg.person ~= true then
		return nil
	elseif type(data.open) == "string" then
		return { { to = "parent", msg = { open = data.open } } }
	end
	for _, key in WRITES do
		local write = data[key]
		if type(write) == "table" and type(write.path) == "string" and answered(state, id, write.path) then
			return { { to = "parent", msg = { live_write = { [key] = write } } } }
		end
	end
	return nil
end

return component {
	title = "Note Page",
	category = "Commonplace",
	icon = "file-text",
	description = "A note's title, properties and body, edited in place a block at a time; wikilinks as links, favicons beside web links.",
	when = "The open note in Commonplace. For plain markdown use `markdown`; for a writing surface alone use `prose-editor`.",
	props = {
		id = "keeps the editing state; one per place the page shows",
		note = "the notes provider's `note` view: { path, title, text, info = { props }, favicons }",
		width = "max text width in pixels (default 680)",
		live = "true runs ```commonplace fences as live blocks (the drawing mod relays their `live_write`s to the notes provider)",
	},
	styles = {
		[".note-page"] = { padding = { 28, 40, 40, 40 }, gap = 14 },
		[".note-title"] = { size = "display", weight = "bold" },
		[".note-path"] = { size = "small", color = "muted-foreground" },
		[".note-props"] = { gap = 4, padding = { 10, 0, 12, 0 }, border = "bottom", border_color = "border" },
		[".note-prop"] = { gap = 12 },
		[".note-prop-key"] = { width = 76, size = "small", color = "muted-foreground" },
		[".note-prop-value"] = { size = "small" },
		[".note-body"] = { gap = 2 },
		[".note-block"] = { radius = 6, padding = { 4, 8 } },
		[".note-block:hover"] = { background = "list-hover" },
		[".note-block-field"] = { background = "list-hover", border = "none", radius = 6, padding = { 4, 8 } },
		[".note-block-field:focus"] = { border = "none" },
		[".note-links"] = { gap = 4 },
		[".note-link-row"] = { gap = 8 },
		[".note-favicon"] = { radius = 3 },
		[".note-favicon-none"] = { color = "muted-foreground", size = "small" },
		[".note-more"] = { height = 120 },
		[".note-live"] = { gap = 4, padding = { 8, 10 }, radius = 8, border = "all", border_color = "border", margin = { 4, 0 } },
		[".note-live-head"] = { gap = 6 },
		[".note-live-icon"] = { color = "muted-foreground", size = "small" },
		[".note-live-edit"] = { padding = 2, radius = 4, color = "muted-foreground" },
		[".note-live-edit:hover"] = { background = "list-hover" },
	},
	example = {
		id = "example",
		note = {
			path = "notes/Spaced repetition.md",
			title = "Spaced repetition",
			text = "---\ntype: concept\n---\nReview just before you forget, see [[Forgetting curve]].\n\n- one\n- two\n",
			info = { props = { type = "concept" } },
		},
	},

	init = function(previous: any): State
		local state = previous or {}
		-- An edit doesn't outlive the app: the text is saved as it is typed.
		return { editing = nil, before = "", after = "", draft = "", base = "", shown = "", created = false, linked = false, path = state.path, seen = {} }
	end,

	update = function(state: State, msg: any, props: any)
		if type(msg) ~= "table" then
			return
		end
		local note: any = props.note or {}
		local text: string = note.text or ""
		if msg.live ~= nil then
			local sends = live_message(state, msg, note)
			if sends then
				return state, sends
			end
			return
		elseif msg.live_run then
			-- Run pressed: the provider keeps it by hash, outside the note.
			return state, { { to = "provider:notes", msg = { live_approve = msg.hash } } }
		elseif msg.msg == "link" then
			-- The block around the link hears the same click next.
			state.linked = true
			return state, { { to = "parent", msg = msg } }
		elseif msg.block then
			if state.linked then
				state.linked = false
				return
			end
			local parts = split(text)
			local part = parts[msg.block]
			state.path = note.path
			state.base = text
			if part then
				state.editing = msg.block
				state.created = false
				state.before = string.sub(text, 1, part.from - 1)
				state.after = string.sub(text, part.to + 1)
				state.draft = string.sub(text, part.from, part.to)
			else
				-- After the last block: a new one.
				state.editing = #parts + 1
				state.created = true
				state.before = text
				state.after = ""
				state.draft = ""
			end
			state.shown = state.draft
		elseif msg.draft and state.editing and state.path == note.path then
			state.draft = msg.value or ""
			if text ~= state.base and reanchor(state, text) then
				state.base = text
			end
			-- When the block itself changed elsewhere, the edit still goes
			-- with the text it was made on as its base: the provider keeps
			-- both versions rather than losing either.
			local whole = compose(state, state.draft)
			if whole ~= state.base then
				local base = state.base
				state.base = whole
				state.shown = state.draft
				return state, { { to = "parent", msg = { edit = true, value = whole, base = base } } }
			end
		elseif msg.done then
			state.editing = nil
			state.linked = false
		end
	end,

	build = function(props: any, state: any)
		local note: any = props.note or {}
		local text: string = note.text or ""
		local favicons: { [string]: string } = note.favicons or {}
		local editing = state.editing ~= nil and state.path == note.path
		-- The note changed elsewhere since the last keystroke: the blocks
		-- around the edit as they are now (as they were, when the block
		-- itself changed: the next keystroke's save keeps both versions).
		local around: State = state
		if editing and text ~= state.base then
			local moved = table.clone(state)
			if reanchor(moved, text) then
				around = moved
			end
		end
		local body: { Element } = {}
		-- Live blocks are numbered in the note's order, so each keeps its
		-- place (and state) while blocks around it change.
		local nth = 0
		local function place(index: number?, chunk: string): Element
			local source = if props.live then live_source(chunk) else nil
			if source then
				nth += 1
				return live_view(index, nth, source, note)
			end
			if index then
				return block_view(index, chunk, favicons)
			end
			return linked_lines(chunk, favicons, "link") or ui.markdown { wikify(chunk), link = "link", images = true }
		end
		if editing then
			for index, part in split(around.before) do
				table.insert(body, place(index, string.sub(around.before, part.from, part.to)))
			end
			table.insert(body, field(state))
			-- The block being edited keeps its number, so the blocks after it
			-- keep theirs (and their state) while it is edited.
			if props.live and live_source(state.shown) then
				nth += 1
			end
			-- `after` has no frontmatter of its own: split it as a body.
			local rest = "---\n---\n" .. around.after
			for _, part in split(rest) do
				table.insert(body, place(nil, string.sub(rest, part.from, part.to)))
			end
		else
			for index, part in split(text) do
				table.insert(body, place(index, string.sub(text, part.from, part.to)))
			end
		end
		local page: { any } = {}
		header(note, page)
		table.insert(page, ui.column { class = "note-body", table.unpack(body) })
		if not editing then
			-- Below the last block: a click starts a new one.
			table.insert(page, ui.column { class = "note-more", msg = { block = 0 } })
		end
		return ui.row {
			justify = "center",
			-- Inside a scrolling column: keep its full height, so it scrolls.
			shrink = false,
			ui.column {
				class = "note-page",
				grow = true,
				max_width = props.width or 680,
				table.unpack(page),
			},
		}
	end,
}
