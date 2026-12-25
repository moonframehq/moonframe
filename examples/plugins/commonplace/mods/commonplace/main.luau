-- Generated from apps/moonbase/crates/moonbase/embed/main.luau by `just commonplace-plugin`: edit that file.

local library_view = use "library-view"
local journal_view = use "journal-view"
local workspace_view = use "workspace-view"
local segmented = use "segmented"
local icon_button = use "icon-button"

local PROVIDER = "provider:notes"
local PAGE = 200
local TREE_PAGE = 500

type State = {
	layout: string,
	section: string,
	tag: string?,
	query: string,
	ws_query: string,
	open: string?,
	tab: string,
	tabs: { string },
	folded: { [string]: boolean? },
	pages: number,
	offset: number,
	ws_offset: number,
	seen: { first: number, last: number }?,
	ws_seen: { first: number, last: number }?,
	pick: number?,
	round: number,
	sent: { [string]: string },
	retry: { text: string, card: string }?,
	enhancing: boolean?,
	notice: { text: string, tone: string?, open: string?, save: string? }?,
	journal_notice: { text: string, card: string }?,
	views: { [string]: any },
}

local FOLDERS: { [string]: string } = {
	all = "",
	notes = "notes",
	journal = "journal",
	wiki = "wiki",
	raw = "raw",
}

local function folder_of(section: string): string
	return FOLDERS[section] or "notes"
end

local function page_id(page: number): string
	return if page == 1 then "all" else `all-{page}`
end

local function list_watch(state: State): any
	if state.query ~= "" or state.tag then
		local q = state.query
		if state.tag then
			q = `tag:{state.tag} {q}`
		end
		return { to = PROVIDER, msg = { watch = { id = "list", kind = "search", q = q, offset = state.offset, limit = PAGE } } }
	end
	return { to = PROVIDER, msg = { watch = { id = "list", kind = "list", folder = folder_of(state.section), offset = state.offset, limit = PAGE } } }
end

local function ws_page_watch(page: number): any
	return { to = PROVIDER, msg = { watch = { id = page_id(page), kind = "list", folder = "", order = "title", offset = (page - 1) * TREE_PAGE, limit = TREE_PAGE } } }
end

local function ws_search_watch(state: State): any
	return { to = PROVIDER, msg = { watch = { id = "ws_search", kind = "search", q = state.ws_query, offset = state.ws_offset, limit = PAGE } } }
end

local function note_watches(state: State): { any }
	if not state.open then
		return {}
	end
	return {
		{ to = PROVIDER, msg = { watch = { id = "note", kind = "note", path = state.open } } },
		{ to = PROVIDER, msg = { watch = { id = "context", kind = "context", path = state.open } } },
	}
end

local function watches(state: State, again: boolean?): { any }
	local sends: { any } = { { to = PROVIDER, msg = { watch = { id = "summary", kind = "summary" } } } }
	if state.layout == "journal" then
		table.insert(sends, { to = PROVIDER, msg = { watch = { id = "days", kind = "journal", days = 4 } } })
		table.insert(sends, { to = PROVIDER, msg = { watch = { id = "inbox", kind = "note", path = "inbox.md" } } })
	elseif state.layout == "workspace" then
		table.insert(sends, { to = PROVIDER, msg = { watch = { id = "health", kind = "health", folder = "wiki", limit = 12 } } })
		table.insert(sends, { to = PROVIDER, msg = { watch = { id = "log", kind = "note", path = "log.md" } } })
		for page = 1, state.pages do
			table.insert(sends, ws_page_watch(page))
		end
		if state.ws_query ~= "" then
			table.insert(sends, ws_search_watch(state))
		end
		for _, send in note_watches(state) do
			table.insert(sends, send)
		end
	else
		table.insert(sends, list_watch(state))
		for _, send in note_watches(state) do
			table.insert(sends, send)
		end
	end
	if again then
		for _, send in sends do
			send.msg.again = true
		end
	end
	return sends
end

local function open_note(state: State, path: string): (State, { any })
	if not table.find(state.tabs, path) then
		table.insert(state.tabs, path)
		while #state.tabs > 8 do
			table.remove(state.tabs, 1)
		end
	end
	if state.open == path and state.views.note then
		return state, {}
	end
	state.open = path
	state.notice = nil
	state.views.note = nil
	state.views.context = nil
	local sends = note_watches(state)
	for _, send in sends do
		send.msg.again = true
	end
	return state, sends
end

local function window_offset(view: any, offset: number, first: number, last: number): number?
	if not view or (view.offset or 0) ~= offset then
		return nil
	end
	local count = #(view.rows or {})
	local more = if view.total then view.total > offset + count else count >= PAGE
	if (first <= offset and offset > 0) or (last > offset + count and more) then
		local start = math.max(0, first - PAGE // 4)
		start -= start % 20
		if start ~= offset then
			return start
		end
	end
	return nil
end

local function inbox_items(text: string): { any }
	local out: { any } = {}
	local number = 0
	for line in string.gmatch(text .. "\n", "([^\n]*)\n") do
		number += 1
		local item = string.match(line, "^[-*+] (.*)$")
		if item then
			table.insert(out, { line = number, text = item })
		end
	end
	return out
end

local function handle_save(state: State, msg: any)
	local note: any = state.views.note
	if not msg.ok then
		local where = if msg.path == state.open then "" else ` {msg.path}`
		state.notice = {
			text = `Not saved{where}: {msg.error or "the write failed"}{if msg.kept then " (trying again)" else ""}`,
			tone = "danger",
			save = msg.path,
			open = if msg.path == state.open then nil else msg.path,
		}
		return
	end
	if state.notice and state.notice.save == msg.path then
		state.notice = nil
	end
	if msg.outcome == "merged" and note and note.path == msg.path and msg.path == state.open and type(msg.text) == "string" then
		note.text = msg.text
	elseif msg.outcome == "conflict" and msg.copy then
		state.notice = { text = `Also changed elsewhere: their version is in {msg.copy}`, tone = "warning", open = msg.copy }
	end
end

local function topbar(state: State, notes: any)
	local counts = notes.counts or {}
	local importing = notes.import and notes.import.running
	return ui.row {
		class = "mb-bar",
		align = "center",
		shrink = false,
		ui.icon { "book-open", class = "mb-muted" },
		ui.text { if notes.vault then notes.vault.name else "Commonplace", class = "mb-card-title" },
		counts.all and ui.text { `{counts.all} notes`, class = "mb-muted mb-small" },
		ui.spacer(),
		segmented {
			small = true,
			event = "layout",
			selected = state.layout,
			options = {
				{ id = "library", label = "Library", icon = "layers" },
				{ id = "journal", label = "Journal", icon = "sun" },
				{ id = "workspace", label = "Workspace", icon = "layout-dashboard" },
			} :: { any },
		},
		ui.spacer(),
		icon_button { icon = "square-pen", tooltip = "New note", size = "small", msg = "new" },
		icon_button { icon = "download", tooltip = "Import from Notes.app", size = "small", msg = "import", disabled = importing },
	}
end

return mod {
	region = "activity",
	tab = { title = "Commonplace", icon = "book-open" },
	-- It writes as the person, so no other mod may drive it.
	guarded = true,

	init = function(previous: State?, props: any): (State, { any })
		local state: State = previous or {
			layout = "library",
			section = "notes",
			query = "",
			ws_query = "",
			tab = "links",
			tabs = {},
			folded = {},
			pages = 1,
			offset = 0,
			ws_offset = 0,
			round = 1,
			sent = {},
			views = {},
		}
		state.views = {}
		state.enhancing = nil
		state.notice = nil
		state.journal_notice = nil
		state.sent = {}
		state.retry = nil
		state.offset = 0
		state.ws_offset = 0
		state.seen = nil
		state.ws_seen = nil
		return state, if props and props.shown then watches(state, true) else {}
	end,

	update = function(state: State, msg)
		if type(msg) ~= "table" then
			if msg == "new" then
				return state, { { to = PROVIDER, msg = { create = { path = "notes/Untitled.md", text = "", unique = true }, id = "new" } } }
			elseif msg == "enhance" and state.open then
				state.enhancing = true
				state.notice = nil
				return state, { { to = PROVIDER, msg = { enhance = { path = state.open }, id = "enhance" } } }
			elseif msg == "trash" and state.open then
				local path = state.open
				state.open = nil
				state.views.note = nil
				return state, { { to = PROVIDER, msg = { trash = path, id = "trash" } } }
			elseif msg == "import" then
				return state, { { to = PROVIDER, msg = { import = { source = "apple-notes" }, id = "import" } } }
			elseif msg == "more" then
				state.pages += 1
				return state, { ws_page_watch(state.pages) }
			elseif msg == "sink" then
				state.pick = math.max(1, (state.pick or 1) - 1)
			end
			return
		end
		if msg.layout and (msg.layout == "library" or msg.layout == "journal" or msg.layout == "workspace") then
			state.layout = msg.layout
			return state, watches(state, true)
		end
		if msg.view then
			local data = msg.data
			local current = state.views[msg.view]
			if (msg.view == "note" or msg.view == "context") and data and data.path and data.path ~= state.open then
				return
			end
			if data and data.own and current then
				data.text = current.text
			end
			state.views[msg.view] = data
			if msg.view == "resolve" and data then
				local stop: any = { to = PROVIDER, msg = { unwatch = "resolve" } }
				if data.path then
					if state.layout == "journal" then
						state.layout = "library"
					end
					local _, sends = open_note(state, data.path)
					table.insert(sends, stop)
					return state, sends
				end
				local create: any = { to = PROVIDER, msg = { create = { path = `notes/{data.target}.md`, text = "" }, id = "create-link" } }
				return state, { stop, create }
			end
			if msg.view == "list" then
				local moves: { any } = {}
				if state.seen then
					local start = window_offset(data, state.offset, state.seen.first, state.seen.last)
					if start then
						state.offset = start
						moves = { list_watch(state) }
					end
				end
				if not state.open and data and data.rows and data.rows[1] then
					local _, sends = open_note(state, data.rows[1].path)
					table.move(moves, 1, #moves, #sends + 1, sends)
					return state, sends
				end
				if #moves > 0 then
					return state, moves
				end
			elseif msg.view == "ws_search" and state.ws_seen then
				local start = window_offset(data, state.ws_offset, state.ws_seen.first, state.ws_seen.last)
				if start then
					state.ws_offset = start
					return state, { ws_search_watch(state) }
				end
			elseif msg.view == "all" and not state.open and data and data.rows then
				local newest
				for _, row in data.rows do
					if not newest or (row.mtime or 0) > (newest.mtime or 0) then
						newest = row
					end
				end
				if newest then
					return open_note(state, newest.path)
				end
			end
			return
		end
		if msg.reply ~= nil then
			if msg.action == "save" then
				handle_save(state, msg)
			elseif msg.action == "enhance" then
				state.enhancing = nil
				local done = `{msg.titled or 0} titles, {msg.icons or 0} icons`
				if not msg.ok then
					state.notice = { text = msg.error or "Enhance failed", tone = "danger" }
				elseif msg.conflict then
					state.notice = { text = `{done}; also changed elsewhere: their version is in {msg.conflict}`, tone = "warning", open = msg.conflict }
				else
					state.notice = { text = done }
				end
			elseif msg.reply == "capture-today" or msg.reply == "capture-inbox" or msg.reply == "review" then
				local card = if msg.reply == "capture-today" then "today" else "inbox"
				local line = if msg.reply == "capture-today" or msg.reply == "capture-inbox" then state.sent[card] else nil
				state.sent[card] = nil
				if msg.ok == false then
					state.journal_notice = { text = msg.error or "Not saved", card = card }
					if line then
						state.round += 1
						state.retry = { text = line, card = card }
					end
				elseif state.journal_notice and state.journal_notice.card == card then
					state.journal_notice = nil
				end
			elseif msg.ok == false then
				state.notice = { text = msg.error or `{msg.action or "That"} failed`, tone = "danger" }
			elseif (msg.action == "create" or msg.action == "today") and msg.path then
				if state.layout == "journal" then
					state.layout = "library"
				end
				return open_note(state, msg.path)
			end
			return
		end
		if msg.page then
			state.seen = { first = msg.first or 1, last = msg.last or 1 }
			local start = window_offset(state.views.list, state.offset, msg.first or 1, msg.last or 1)
			if start then
				state.offset = start
				return state, { list_watch(state) }
			end
			return
		elseif msg.ws_page then
			state.ws_seen = { first = msg.first or 1, last = msg.last or 1 }
			local start = window_offset(state.views.ws_search, state.ws_offset, msg.first or 1, msg.last or 1)
			if start then
				state.ws_offset = start
				return state, { ws_search_watch(state) }
			end
			return
		end
		if msg.section then
			state.section = msg.section
			state.tag = nil
			state.query = ""
			state.offset = 0
			state.seen = nil
			if msg.section == "inbox" then
				return open_note(state, "inbox.md")
			elseif msg.section == "today" then
				return state, { { to = PROVIDER, msg = { today = true, id = "today" } } }
			end
			return state, watches(state)
		elseif msg.tag then
			state.tag = if state.tag == msg.tag then nil else msg.tag
			state.offset = 0
			state.seen = nil
			return state, watches(state)
		elseif msg.query then
			state.query = if msg.clear then "" else msg.value or ""
			state.offset = 0
			state.seen = nil
			return state, watches(state)
		elseif msg.ws_query then
			state.ws_query = if msg.clear then "" else msg.value or ""
			state.ws_offset = 0
			state.ws_seen = nil
			return state, watches(state)
		elseif msg.open then
			return open_note(state, msg.open)
		elseif msg.close then
			local at = table.find(state.tabs, msg.close)
			if at then
				table.remove(state.tabs, at)
			end
			if state.open == msg.close then
				local next_tab = state.tabs[math.max(1, (at or 1) - 1)]
				state.open = nil
				state.views.note = nil
				state.views.context = nil
				if next_tab then
					return open_note(state, next_tab)
				end
				return state, {
					{ to = PROVIDER, msg = { unwatch = "note" } },
					{ to = PROVIDER, msg = { unwatch = "context" } },
				}
			end
		elseif msg.fold then
			state.folded[msg.fold] = not state.folded[msg.fold] or nil
		elseif msg.create_wiki then
			return state, { { to = PROVIDER, msg = { create = { path = `wiki/{msg.create_wiki}.md`, text = "" }, id = "create-link" } } }
		elseif msg.tab then
			state.tab = msg.tab
		elseif msg.pick then
			state.pick = msg.pick
		elseif msg.capture and type(msg.value) == "string" and string.match(msg.value, "%S") then
			state.round += 1
			state.retry = nil
			state.sent[msg.capture] = msg.value
			return state, { { to = PROVIDER, msg = { capture = { text = msg.value, to = msg.capture }, id = `capture-{msg.capture}` } } }
		elseif msg.review then
			local items = inbox_items((state.views.inbox or {}).text or "")
			local index = state.pick or #items
			local item = items[index]
			if item then
				if msg.review == "keep" then
					state.pick = index
				else
					state.pick = if index > 1 then index - 1 else nil
				end
				return state, { { to = PROVIDER, msg = { inbox = { op = msg.review, line = item.line, text = item.text }, id = "review" } } }
			end
		elseif msg.edit and state.open then
			if state.views.note then
				state.views.note.text = msg.value
			end
			return state, { { to = PROVIDER, msg = { save = { path = state.open, text = msg.value, base = msg.base }, id = "save" } } }
		elseif msg.resolve_link and type(msg.resolve_link) == "string" then
			return state, { { to = PROVIDER, msg = { watch = { id = "resolve", kind = "resolve", target = msg.resolve_link, from = state.open or "" } } } }
		elseif msg.msg == "link" and type(msg.url) == "string" then
			local target = string.match(msg.url, "^note:(.*)$")
			if target then
				return state, { { to = PROVIDER, msg = { watch = { id = "resolve", kind = "resolve", target = target, from = state.open or "" } } } }
			end
			return state, { { to = "app:open", msg = msg.url } }
		end
	end,

	view = function(state: State, app, props: any)
		if not (props and props.shown) then
			return ui.icon "book-open"
		end
		local notes = state.views.summary
		if not notes then
			return ui.column { grow = true, class = "mb-frame", align = "center", justify = "center", ui.text { "Opening the vault…", class = "mb-muted" } }
		end
		if not notes.available then
			return ui.column { grow = true, class = "mb-frame", align = "center", justify = "center", ui.text { notes.reason or "No vault.", class = "mb-muted" } }
		end
		local content
		if state.layout == "journal" then
			content = journal_view { state = state }
		elseif state.layout == "workspace" then
			content = workspace_view { state = state }
		else
			content = library_view { state = state, notes = notes }
		end
		return ui.column {
			grow = true,
			gap = "none",
			class = "mb-frame",
			topbar(state, notes),
			ui.column { grow = true, gap = "none", content },
		}
	end,
}
