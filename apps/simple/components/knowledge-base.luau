-- One persisted notebook per parent and id. No provider requests, file
-- paths or callbacks to the parent. See apps/simple/knowledge.md.
local library = use "knowledge-library"
local reader = use "knowledge-reader"
local graph: any = use "knowledge-index" {}

type Props = { id: string, title: string?, notes: { { title: string, body: string? } }? }
local NOTES, BODY, TOTAL = 400, 32 * 1024, 512 * 1024

-- Per instance, outside serialized state. Edits invalidate the graph, but
-- navigation, search and scrolling share it. No subscriptions or timers.
local index: any = nil
local today: string? = nil
local query = ""
local listSeq = 0

local function indexOf(vault: any): any
	if not index then index = graph.build(vault, {}) end
	return index
end

local function changed(vault: any, note: any)
	local at = table.find(vault.notes, note)
	if at and at > 1 then
		table.remove(vault.notes, at)
		table.insert(vault.notes, 1, note)
	end
	vault.version += 1
	index = graph.build(vault, if index then index.meta else {})
end

local function fresh(name: string): any
	return { name = name, notes = {}, views = {}, version = 0 }
end

local function titleOf(value: any): string?
	if type(value) ~= "string" or #value > 120 or string.find(value, "[%c%[%]|`]") then return nil end
	local name = graph.trim(value)
	return if name ~= "" then name else nil
end

local function add(state: any, vault: any, name: string, body: string): any
	state.next += 1
	state.bytes += #body
	state.count += 1
	local note = { id = state.next, title = name, body = body }
	table.insert(vault.notes, note)
	return note
end

local function init(previous: any, props: Props): any
	index, query = nil, ""
	if previous and not previous.fault then
		previous.narrow, previous.browse, previous.menu = nil, nil, nil
		previous.overflow, previous.confirm, previous.writing = nil, nil, nil
		return previous
	end
	local vault = fresh(titleOf(props.title) or "Notebook")
	local state: any = { vaults = { vault }, active = 1, next = 0, count = 0, bytes = 0, pages = {}, session = 0 }
	local seen = {}
	if props.notes ~= nil and type(props.notes) ~= "table" then return { fault = "Provide a list of notes." } end
	for i, seed in props.notes or {} do
		if i ~= state.next + 1 or type(seed) ~= "table" then return { fault = "Provide an ordered list of notes." } end
		local name = titleOf(seed.title)
		if not name or seen[string.lower(name)] then return { fault = "Give each note a distinct, valid title." } end
		local body = if seed.body == nil then "" else seed.body
		if type(body) ~= "string" or #body > BODY or state.bytes + #body > TOTAL or state.count >= NOTES then
			return { fault = "Use up to 400 notes with 32 KiB each and 512 KiB total." }
		end
		seen[string.lower(name)] = true
		add(state, vault, name, body)
	end
	if vault.notes[1] then vault.selected = vault.notes[1].id end
	return state
end

local function show(state: any, vault: any, note: any)
	state.session += 1
	state.form, state.error, state.menu, state.confirm = nil, nil, nil, nil
	state.preview, state.browse, state.pages, state.writing = false, false, {}, nil
	vault.selected = if note then note.id else nil
end

local function begin(state: any, kind: string, text: string)
	state.form, state.error, state.browse, state.confirm = { kind = kind, text = text }, nil, false, nil
	state.session += 1
end

local function create(state: any, vault: any, name: string, day: string?): string?
	if state.count >= NOTES then return "This notebook has reached 400 notes." end
	local note = add(state, vault, name, "")
	note.day = day
	changed(vault, note)
	query = ""
	show(state, vault, note)
	state.writing = true
	return nil
end

-- Prepare the entire rename before applying any part of it. Repeated links
-- can otherwise grow a source beyond its limit half way through a rename.
local function rename(state: any, vault: any, note: any, name: string): string?
	local key = string.lower(note.title)
	local bytes, changes = state.bytes, {}
	for _, source in vault.notes do
		local meta = index.meta[source.id]
		if not meta.targets[key] then continue end
		local body = graph.rewrite(meta, key, name)
		if #body > BODY then return "Renaming would make a linked note exceed 32 KiB." end
		bytes += #body - #source.body
		changes[source.id] = body
	end
	if bytes > TOTAL then return "Renaming would exceed 512 KiB." end
	for id, body in changes do index.byId[id].body = body end
	note.title, state.bytes = name, bytes
	changed(vault, note)
	show(state, vault, note)
	return nil
end

local function commit(state: any, vault: any, note: any): string?
	local form = state.form
	local name = titleOf(form.text)
	if not name then return "Use 1–120 bytes without brackets, backticks, pipes or line breaks." end
	local key = string.lower(name)
	if form.kind == "vault" then
		if #state.vaults >= 8 then return "This notebook has reached 8 vaults." end
		for _, other in state.vaults do
			if string.lower(other.name) == key then return "That vault already exists." end
		end
		local nextVault = fresh(name)
		table.insert(state.vaults, nextVault)
		state.active, index, query = #state.vaults, nil, ""
		show(state, nextVault, nil)
		return nil
	end
	local target = index.byTitle[key]
	if target and (form.kind ~= "rename" or target ~= note) then return "That note already exists." end
	if form.kind == "rename" and note then return rename(state, vault, note, name) end
	return create(state, vault, name, nil)
end

local function journal(state: any, vault: any)
	if not today then return end
	for _, note in vault.notes do
		if note.day == today then
			show(state, vault, note)
			return
		end
	end
	local existing = index.byTitle[today]
	if existing then
		existing.day = today
		changed(vault, existing)
		show(state, vault, existing)
		return
	end
	state.error = create(state, vault, today, today)
end

local function edit(state: any, vault: any, note: any, body: string)
	local bytes = state.bytes + #body - #note.body
	if #body > BODY or bytes > TOTAL then
		-- The input keeps the user's buffer. Block navigation until they
		-- shorten it or explicitly revert to the last accepted text.
		state.overflow = if #body > BODY then "Over 32 KiB for this note" else "Over 512 KiB for this notebook"
		return
	end
	state.overflow, state.writing = nil, nil
	if note.body == body then return end
	state.bytes, note.body = bytes, body
	vault.version += 1
	index = graph.edit(vault, note, index)
end

local function filter(state: any, text: string)
	state.browse, state.menu, state.error = true, nil, nil
	listSeq += 1
	query = text
end

local function update(state: any, msg: any, _: Props): any
	if state.fault then return state end
	local vault = state.vaults[state.active]
	local current = indexOf(vault)
	local note = current.byId[vault.selected]
	local m: any = if type(msg) == "table" then msg else {}
	if m.measured then
		state.narrow = m.width < 660
	elseif m.body and note and m.body == note.id and m.session == state.session and not state.form then
		edit(state, vault, note, m.value)
	elseif state.overflow then
		if msg == "revert" then
			state.overflow = nil
			show(state, vault, note)
		end
	elseif state.form then
		if msg == "cancel" then
			state.form, state.error = nil, nil
		elseif m.name and m.session == state.session then
			state.form.text, state.error = m.value, nil
			if m.submit then state.error = commit(state, vault, note) end
		elseif msg == "commit" then
			state.error = commit(state, vault, note)
		end
	elseif msg == "new" then
		begin(state, "note", "")
	elseif msg == "new-vault" then
		begin(state, "vault", "")
	elseif msg == "rename" and note then
		begin(state, "rename", note.title)
	elseif msg == "today" then
		journal(state, vault)
	elseif msg == "brief" then
		show(state, vault, nil)
	elseif msg == "browse" then
		state.browse = true
	elseif msg == "resume" then
		state.browse = false
	elseif m.menu then
		state.menu = if state.menu == m.menu then nil else m.menu
	elseif m.vault and state.vaults[m.vault] then
		state.active, index, query = m.vault, nil, ""
		local nextVault = state.vaults[m.vault]
		show(state, nextVault, indexOf(nextVault).byId[nextVault.selected])
	elseif m.search then
		if #m.value <= 256 then filter(state, m.value) else state.error = "Search up to 256 bytes." end
	elseif m.filter then
		filter(state, m.filter)
	elseif msg == "save-view" then
		local text = graph.trim(query)
		if #vault.views >= 16 then
			state.error = "Remove a saved view first. Each vault holds 16."
		elseif text ~= "" and not table.find(vault.views, text) then
			table.insert(vault.views, text)
			state.menu = "views"
		end
	elseif m.forget and vault.views[m.forget] then
		table.remove(vault.views, m.forget)
	elseif m.open and current.byId[m.open] then
		show(state, vault, current.byId[m.open])
	elseif m.missing then
		begin(state, "note", m.missing)
	elseif m.page then
		state.pages[m.page] = m.at
	elseif m.complete and m.vaultId == state.active and m.version == vault.version and not note and current.tasks then
		local task = current.tasks[m.complete]
		if task then
			local body = task.note.body
			edit(state, vault, task.note, string.sub(body, 1, task.at - 1) .. "x" .. string.sub(body, task.at + 1))
		end
	elseif note then
		if msg == "preview" then
			state.preview = not state.preview
		elseif m.link == note.id and state.preview and type(m.url) == "string" then
			local span = current.meta[note.id].spans[tonumber(string.match(m.url, "^note:(%d+)$") or "")]
			if span then
				local target = current.byTitle[span.key]
				if target then show(state, vault, target) else begin(state, "note", current.meta[note.id].targets[span.key]) end
			end
		elseif msg == "star" then
			note.starred = not note.starred
			vault.version += 1
		elseif msg == "delete" then
			state.confirm = note.id
		elseif msg == "keep" then
			state.confirm = nil
		elseif m.remove == note.id and state.confirm == note.id then
			table.remove(vault.notes, table.find(vault.notes, note))
			state.bytes -= #note.body
			state.count -= 1
			changed(vault, nil)
			show(state, vault, vault.notes[1])
		end
	end
	return state
end

local function build(_: Props, state: any, app: any): Element
	if state.fault then return ui.text { state.fault, tone = "danger", wrap = true } end
	today = app and app.clock and app.clock.today
	local vault = state.vaults[state.active]
	local current = indexOf(vault)
	local sidebar = not state.form and not state.overflow and (not state.narrow or state.browse)
	local reading = not sidebar or not state.narrow
	if reading and not state.form and not vault.selected then graph.brief(vault, current) end
	local list
	if sidebar then
		if state.menu == "views" then graph.tags(vault, current) end
		local rows = ui.memo("notes", { vault, vault.version, query }, function()
			return graph.filter(vault, current, query)
		end)
		list = library { state = state, vault = vault, index = current, rows = rows, query = query, today = today, listSeq = listSeq }
	end
	return ui.column {
		grow = true, gap = "none",
		state.error and ui.text { state.error, tone = "danger", style = { padding = 10 }, wrap = true },
		ui.row {
			grow = true, gap = "none", list,
			reading and reader {
				state = state, vault = vault, index = current, note = current.byId[vault.selected], today = today,
			},
		},
		ui.row { float = { top = 0, left = 0, right = 0 }, height = 1, scroll = "x", scrollbar = false, measure = { measured = true } },
	}
end

return component {
	title = "Knowledge Base", category = "Simple", icon = "notebook-pen",
	description = "Local Markdown vaults with wikilinks, backlinks, tags, saved searches, daily notes and a task briefing.",
	when = "For linked notes saved in a Simple window. Use Commonplace for a private file-backed vault.",
	props = {
		["id"] = "Keep the parent window and this id stable to reopen the same notebook.",
		["title"] = "Optional name of the initial vault.",
		["notes"] = "Optional first-mount list of { title, body? } with unique titles and Markdown bodies.",
	},
	example = {
		id = "field", title = "Field notes", notes = {
			{ title = "March walk", body = "Saw [[Swifts]] by the river. #birds\n\n- [ ] Check the nesting boxes" },
			{ title = "Swifts", body = "Look for a forked tail. #birds" },
		},
	},
	guarded = "alone",
	init = init,
	update = update,
	build = function(props: Props, state: any, app: any) return build(props, state, app) end,
}
