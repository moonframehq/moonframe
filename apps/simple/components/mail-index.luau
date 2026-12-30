-- Immutable, per-snapshot search index. One thread is one list row, even
-- when a match is in a participant or attachment several messages back.
local function add_files(names: { string }, files: any)
	for _, file in files or {} do
		table.insert(names, file.name or "Attachment")
	end
end

local function entry(thread: any): any
	local messages = thread.messages
	if not messages or #messages == 0 then
		messages = { thread }
	end
	local latest = messages[#messages]
	local from = thread.sender or thread.from or latest.from or "Unknown sender"
	local subject = thread.subject or latest.subject or "(No subject)"
	local senders = { from, thread.email or "" }
	local recipients = { thread.to or "", thread.cc or "" }
	local bodies = { thread.preview or "", thread.tag or "" }
	local files = {}
	for _, m in messages do
		table.insert(senders, m.from or "")
		table.insert(senders, m.email or "")
		table.insert(recipients, m.to or "")
		table.insert(recipients, m.cc or "")
		table.insert(bodies, m.body or m.text or "")
		add_files(files, m.attachments)
	end
	if latest ~= thread then
		add_files(files, thread.attachments)
	end
	local preview = thread.preview or latest.body or latest.text or ""
	return {
		id = thread.id, from = from, subject = subject, time = thread.time or latest.time,
		preview = (string.gsub(string.sub(preview, 1, (utf8.offset(preview, 161) or (#preview + 1)) - 1), "%s+", " ")),
		messages = messages, original = thread, files = #files > 0,
		folder = thread.folder or "inbox",
		unread = thread.unread == true, starred = thread.starred == true,
		fields = {
			from = string.lower(table.concat(senders, "\n")), to = string.lower(table.concat(recipients, "\n")),
			body = string.lower(table.concat(bodies, "\n")), subject = string.lower(subject),
			file = string.lower(table.concat(files, "\n")),
		},
	}
end

local function index(threads: { any }): any
	local rows, seen, folders = {}, {}, {}
	for _, thread in threads do
		if type(thread.id) ~= "string" or thread.id == "" or seen[thread.id] then
			return { problem = "Give each conversation a unique text id." }
		end
		if thread.folder == "drafts" or thread.folder == "starred" or thread.folder == "all" then
			return { problem = "Use a folder such as inbox or archive. Drafts, Starred and All mail are automatic." }
		end
		local row = entry(thread)
		table.insert(rows, row)
		seen[row.id] = true
		folders[row.folder] = true
	end
	return { rows = rows, folders = folders }
end

local function matches(row: any, terms: { any }): boolean
	for _, term in terms do
		if term.file_only then
			if not row.files then
				return false
			end
		elseif term.key and row.fields[term.key] then
			if not string.find(row.fields[term.key], term.value, 1, true) then
				return false
			end
		else
			local found = false
			for _, field in row.fields do
				if string.find(field, term.word, 1, true) then
					found = true
					break
				end
			end
			if not found then
				return false
			end
		end
	end
	return true
end

-- Flags are an in-memory overlay, scoped to the account like the drafts.
local function filter(box: any, flags: any, folder: string, query: string, unread_only: boolean): any
	local terms = {}
	for word in string.gmatch(string.lower(query), "%S+") do
		local key, value = string.match(word, "^(%a+):(.+)$")
		table.insert(terms, { key = key, value = value, word = word, file_only = word == "has:attachment" })
	end
	local rows, positions = {}, {}
	local counts: { [string]: number } = {}
	for _, item in box.rows do
		local flag = flags[item.id]
		local unread = if flag and flag.unread ~= nil then flag.unread else item.original.unread
		local starred = if flag and flag.starred ~= nil then flag.starred else item.original.starred
		local location = (flag and flag.folder) or item.folder
		counts.all = (counts.all or 0) + 1
		counts[location] = (counts[location] or 0) + 1
		if starred then
			counts.starred = (counts.starred or 0) + 1
		end
		if folder ~= "all" and folder ~= location and not (folder == "starred" and starred) then
			continue
		end
		if (unread_only and not unread) or (#terms > 0 and not matches(item, terms)) then
			continue
		end
		local row = item
		if flag then
			row = table.clone(item)
			row.unread, row.starred, row.folder = unread, starred, location
		end
		table.insert(rows, row)
		positions[item.id] = #rows
	end
	return { rows = rows, positions = positions, counts = counts }
end

local api = { index = index, filter = filter }

return component {
	title = "Mail Index",
	category = "Simple",
	description = "Searchable local conversations for mail-workspace.",
	example = { preview = true },
	build = function(props: any): any
		return if props.preview then ui.text "Conversation search" else api
	end,
}
