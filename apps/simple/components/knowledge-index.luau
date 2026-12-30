-- Keep the source offsets for every occurrence so preview and rename
-- agree on what constitutes a link.
local function trim(text: string): string
	local start = string.find(text, "%S")
	if not start then return "" end
	local last = #text
	while last > start and string.match(string.sub(text, last, last), "%s") do last -= 1 end
	return string.sub(text, start, last)
end

local function short(text: string): string
	local cut = utf8.offset(text, 81)
	return if cut then string.sub(text, 1, cut - 1) .. "…" else text
end

local function scan(meta: any, line: string, offset: number)
	for at, raw, after in string.gmatch(line, "()%[%[([^%[%]]+)%]%]()") do
		if not at or not raw or not after then continue end
		if at > 1 and string.sub(line, at - 1, at - 1) == "\\" then continue end
		local target, suffix = string.match(raw, "^([^|]+)(.*)$")
		if not target then continue end
		local title = trim(target)
		if title == "" or #title > 120 then continue end
		local key = string.lower(title)
		if not meta.targets[key] then
			meta.targets[key] = title
			table.insert(meta.links, key)
		end
		table.insert(meta.spans, { start = offset + at, after = offset + after, key = key, suffix = suffix })
	end
	for at, tag in string.gmatch(line, "()#([%w_\128-\255][%w_/%-\128-\255]*)") do
		if not at or not tag then continue end
		if #tag > 64 or (at > 1 and not string.match(string.sub(line, at - 1, at - 1), "[%s%(,]")) then continue end
		local key = "#" .. string.lower(tag)
		if meta.tags[key] then continue end
		meta.tags[key] = true
		table.insert(meta.labels, key)
	end
end

local function parse(body: string): any
	local _, words = string.gsub(body, "%S+", "")
	local meta: any = {
		body = body, words = words, lower = string.lower(body), tags = {}, labels = {}, targets = {}, links = {}, spans = {},
		tasks = {}, excerpt = "",
	}
	local fence: string? = nil
	for start, line in string.gmatch(body, "()([^\n]*)\n?") do
		if not start or not line then continue end
		local delimiter = string.match(line, "^%s*(~~~+)") or string.match(line, "^%s*(```+)")
		if delimiter then
			if not fence then
				fence = delimiter
			elseif string.sub(delimiter, 1, #fence) == fence then
				fence = nil
			end
			continue
		end
		if fence or line == "" then continue end
		if meta.excerpt == "" then meta.excerpt = short((string.gsub(trim(line), "^#+%s+", ""))) end
		local box, task = string.match(line, "^%s*[%-%*+]%s+%[() %]%s+(.+)")
		if box and task then
			table.insert(meta.tasks, { at = start + box - 1, text = short(task) })
		end
		-- Split off inline code without changing byte offsets.
		local cursor = 1
		while cursor <= #line do
			local first, last = string.find(line, "`+[^`]*`+", cursor)
			if not first or not last then
				scan(meta, string.sub(line, cursor), start + cursor - 2)
				break
			end
			scan(meta, string.sub(line, cursor, first - 1), start + cursor - 2)
			cursor = last + 1
		end
	end
	return meta
end

local function rewrite(meta: any, old: string?, new: string?): string
	local parts: { string } = {}
	local start = 1
	for n, span in meta.spans do
		if old and span.key ~= old then continue end
		table.insert(parts, string.sub(meta.body, start, span.start - 1))
		if new then
			table.insert(parts, "[[" .. new .. span.suffix .. "]]")
		else
			local label = if #span.suffix > 1 then string.sub(span.suffix, 2) else meta.targets[span.key]
			table.insert(parts, "[" .. string.gsub(label, "([\\%[%]])", "\\%1") .. "](note:" .. n .. ")")
		end
		start = span.after
	end
	table.insert(parts, string.sub(meta.body, start))
	return table.concat(parts)
end

-- Notes stay in most recently edited order. Reparse only changed bodies,
-- and drop metadata for deleted notes or another vault on the next rebuild.
local function build(vault: any, previous: any): any
	local index: any = {
		meta = {}, byTitle = {}, byId = {}, incoming = {},
		missing = {}, unresolved = {}, linked = 0,
	}
	for _, note in vault.notes do
		local key = string.lower(note.title)
		index.byTitle[key], index.byId[note.id] = note, note
		local meta = previous[note.id]
		if not meta or meta.body ~= note.body then
			meta = parse(note.body)
		end
		index.meta[note.id] = meta
	end
	local seen = {}
	for _, note in vault.notes do
		local meta = index.meta[note.id]
		for _, key in meta.links do
			local target = index.byTitle[key]
			if not target then
				index.unresolved[note.id] = true
				if not seen[key] then table.insert(index.missing, meta.targets[key]) end
				seen[key] = true
			elseif target ~= note then
				local incoming = index.incoming[target.id] or {}
				table.insert(incoming, note)
				index.incoming[target.id] = incoming
				index.linked += 1
			end
		end
	end
	return index
end

-- A keystroke in the most recently edited note usually changes neither
-- the order nor the link graph. Keep backlinks intact in that case.
local function edit(vault: any, note: any, index: any): any
	if vault.notes[1] ~= note then
		table.remove(vault.notes, table.find(vault.notes, note))
		table.insert(vault.notes, 1, note)
		return build(vault, index.meta)
	end
	local old = index.meta[note.id]
	local meta = parse(note.body)
	index.meta[note.id] = meta
	if #old.links ~= #meta.links then return build(vault, index.meta) end
	for i, key in meta.links do
		if old.links[i] ~= key or old.targets[key] ~= meta.targets[key] then
			return build(vault, index.meta)
		end
	end
	index.tasks, index.tags = nil, nil
	return index
end

-- Materialize only the collections the user has opened.
local function tags(vault: any, index: any)
	if index.tags then return end
	index.tags, index.counts = {}, {}
	for _, note in vault.notes do
		for _, tag in index.meta[note.id].labels do
			if not index.counts[tag] then table.insert(index.tags, tag) end
			index.counts[tag] = (index.counts[tag] or 0) + 1
		end
	end
	table.sort(index.tags)
end

local function brief(vault: any, index: any)
	if index.tasks then return end
	tags(vault, index)
	index.tasks, index.hubs = {}, {}
	for _, note in vault.notes do
		for _, task in index.meta[note.id].tasks do
			table.insert(index.tasks, { note = note, at = task.at, text = task.text })
		end
		if index.incoming[note.id] then table.insert(index.hubs, note) end
	end
	table.sort(index.hubs, function(a: any, b: any)
		local x, y = #index.incoming[a.id], #index.incoming[b.id]
		return if x == y then a.title < b.title else x > y
	end)
end

local function matches(note: any, index: any, term: string): boolean
	local meta = index.meta[note.id]
	if string.sub(term, 1, 1) == "#" then return meta.tags[term] == true end
	if term == "is:journal" then return note.day ~= nil end
	if term == "is:starred" then return note.starred == true end
	if term == "is:open" then return #meta.tasks > 0 end
	if term == "is:missing" then return index.unresolved[note.id] == true end
	if term == "is:unlinked" then return not index.incoming[note.id] and #meta.links == 0 end
	return string.find(string.lower(note.title), term, 1, true) ~= nil or string.find(meta.lower, term, 1, true) ~= nil
end

local function filter(vault: any, index: any, query: string): { any }
	if query == "" then return vault.notes end
	local terms, rows = {}, {}
	for term in string.gmatch(string.lower(query), "%S+") do
		table.insert(terms, term)
	end
	for _, note in vault.notes do
		local keep = true
		for _, term in terms do
			if not matches(note, index, term) then
				keep = false
				break
			end
		end
		if keep then table.insert(rows, note) end
	end
	return rows
end

local api = {
	build = build, edit = edit, tags = tags, brief = brief,
	filter = filter, rewrite = rewrite, trim = trim,
}

return component {
	title = "Knowledge Index", category = "Simple", icon = "network",
	description = "Local Markdown references, tags, tasks and search for knowledge-base.",
	when = "Internal to knowledge-base.",
	props = {}, example = { preview = true },
	build = function(props: any): any
		return if props.preview then ui.text "Markdown index" else api
	end,
}
