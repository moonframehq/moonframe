-- The files that go with `agent-chat`'s next message, and the markers a
-- draft names them by: `chat_drops {}` gives the functions. A file dropped
-- in the text is written there as `[photo.png]`. A second file of that name
-- is `[photo.png 2]`, by its place in the list, which is how the agent is
-- told which one each marker means.

-- The most files one message takes.
local MOST = 10

-- The marker of each of `files`, in their order, no two alike: a name that is
-- taken is numbered, even when a file is really called `photo.png 2`.
local function markers(files: { string }): { string }
	local taken: { [string]: boolean } = {}
	local found: { string } = {}
	for index, path in files do
		local name = string.gsub(string.match(path, "([^/\\]+)[/\\]*$") or path, "%c", " ")
		-- Without brackets of its own, no marker is found inside another.
		name = string.gsub(string.gsub(name, "%[", "("), "%]", ")")
		local marker, count = `[{name}]`, 1
		while taken[marker] do
			count += 1
			marker = `[{name} {count}]`
		end
		taken[marker] = true
		found[index] = marker
	end
	return found
end

-- Adds `paths` to `files`, each once, and says which of them it now holds.
-- Past the most, a file is left out, unless it is a `long` paste, whose text
-- is nowhere else.
local function add(files: { string }, paths: { string }?, long: boolean?): { number }
	local held: { number } = {}
	for _, path in paths or {} do
		local at = table.find(files, path)
		if at == nil and (#files < MOST or long) then
			table.insert(files, path)
			at = #files
		end
		if at then
			table.insert(held, at)
		end
	end
	return held
end

-- What to write `caret` bytes into `text` for the files at `held`: their
-- markers, set apart from the words around them. Empty for none.
local function written(text: string, caret: number, files: { string }, held: { number }): string
	if #held == 0 then
		return ""
	end
	local all = markers(files)
	local names: { string } = {}
	for _, at in held do
		table.insert(names, all[at])
	end
	local before = string.find(string.sub(text, caret, caret), "%S") and " " or ""
	local after = string.find(string.sub(text, caret + 1, caret + 1), "%S") and " " or ""
	return before .. table.concat(names, " ") .. after
end

-- Adds the files of the `drop` message of the field `field`, and returns
-- what writes them where they were let go.
local function dropped(files: { string }, msg: any, field: string): any
	local held = add(files, msg.paths)
	return { to = "app:edit", msg = { field = field, insert = written(msg.value, msg.caret, files, held) } }
end

-- `text` without `marker`, nor the space after it when a word would no longer
-- come before that one.
local function without(text: string, marker: string): string
	local from = 1
	while true do
		local first, last = string.find(text, marker, from, true)
		if first == nil or last == nil then
			return text
		end
		local before, after = string.sub(text, 1, first - 1), string.sub(text, last + 1)
		if (before == "" or string.find(before, "%s$")) and string.sub(after, 1, 1) == " " then
			after = string.sub(after, 2)
		end
		text, from = before .. after, #before + 1
	end
end

-- `text` with each `old` as `new`.
local function renamed(text: string, old: string, new: string): string
	return table.concat(string.split(text, old), new)
end

-- Takes the file at `index` off `files`, and returns `text` without its
-- markers and with those of later files of its name renumbered.
local function remove(files: { string }, index: number, text: string): string
	local old = markers(files)
	if old[index] == nil then
		return text
	end
	table.remove(files, index)
	text = without(text, old[index])
	for at, marker in markers(files) do
		-- In order, as each takes the name the one before it left.
		if at >= index and old[at + 1] ~= marker then
			text = renamed(text, old[at + 1], marker)
		end
	end
	return text
end

-- Where the markers of `files` are in `text`, as `ui.input`'s `marks`.
local function marks(text: string, files: { string }): { { number } }
	local found: { { number } } = {}
	for _, marker in markers(files) do
		local length = utf8.len(marker) or #marker
		-- Characters counted, up to the byte `from`: on from there each time,
		-- as this runs with every key.
		local counted, from = 0, 1
		local first, last = string.find(text, marker, 1, true)
		while first and last and #found < 256 do
			counted += utf8.len(text, from, first - 1) or 0
			table.insert(found, { counted + 1, counted + length })
			counted, from = counted + length, last + 1
			first, last = string.find(text, marker, from, true)
		end
	end
	return found
end

local all = {
	MOST = MOST,
	add = add,
	dropped = dropped,
	marks = marks,
	remove = remove,
}

return component {
	title = "Chat Drops",
	category = "Data",
	icon = "paperclip",
	description = "The functions that keep the files of a message being written and the `[photo.png]` markers its text names them by; it draws nothing.",
	when = "Inside `agent-chat` only, or a composer of your own whose field takes dropped files (`ui.input`'s `drop`).",
	props = {},
	example = { shows = true },

	build = function(props: any): any
		return if props.shows then ui.text { "Names dropped files in a message", tone = "muted" } else all
	end,
}
