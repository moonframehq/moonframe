-- The stateful record-database wraps this editor. A mod can also use it
-- directly for a custom dashboard and the same editable data. In init call
-- editor.init(previous, props), forward editor messages to editor.update and
-- draw editor.view(state, title). Query state.db with record-db-store.
local checkbox = use "checkbox"
local picker = use "picker"
local record_db_query = use "record-db-query"
local record_db_store = use "record-db-store"
local search_field = use "search-field"
local table_view = use "table"
local tabs = use "tabs"
local queries: any = record_db_query {}
local store: any = record_db_store {}

local function init(previous: any, props: any): any
	local state = previous or { search = "", seq = 0 }
	local db, err = store.open(state.db, props.tables)
	state.fault = err
	if not db then
		-- An incompatible schema must not erase the previous snapshot.
		return state
	end
	state.db = db
	state.active = state.active or props.start or db.order[1]
	if not db.tables[state.active] then
		state.active = db.order[1]
	end
	state.confirm, state.picking, state.sort = nil, nil, nil
	return state
end

local function browse(state: any, name: string, link: any?)
	state.active, state.link = name, link
	state.search, state.sort = "", nil
	state.draft, state.picking, state.error, state.confirm = nil, nil, nil, nil
end

local function begin(state: any, t: any, id: string?)
	local values = {}
	if id then
		local row = store.get(state.db, t.key, id)
		if not row then
			return
		end
		values = row
		values.id = nil
	else
		for _, field in t.fields do
			if field.kind == "check" then
				values[field.key] = false
			elseif field.options and field.required then
				values[field.key] = field.options[1]
			end
		end
		if state.link then
			values[state.link.key] = state.link.id
		end
	end
	state.seq += 1
	state.draft = { id = id, values = values }
	state.confirm, state.error, state.picking = nil, nil, nil
end

local function save(state: any, t: any)
	local draft = state.draft
	local values, clear = {}, {}
	for _, field in t.fields do
		local key = field.key
		local value = draft.values[key]
		if draft.oversize and draft.oversize[key] then
			state.error = `Keep {field.label} within {store.cell_limit} bytes`
			return
		end
		if field.kind == "number" and type(value) == "string" then
			if value ~= "" and not tonumber(value) then
				state.error = `Enter a number for {field.label}`
				return
			end
			value = tonumber(value)
		end
		if value == nil then
			table.insert(clear, key)
		else
			values[key] = value
		end
	end
	local row, err
	if draft.id then
		row, err = store.update(state.db, t.key, draft.id, values, clear)
	else
		row, err = store.insert(state.db, t.key, values)
	end
	state.error = err
	if row then
		state.draft, state.picking, state.confirm = nil, nil, nil
		state.search = ""
		if state.link and row[state.link.key] ~= state.link.id then
			state.link = nil
		end
	end
end

local function set(state: any, t: any, key: string, value: any)
	for _, field in t.fields do
		if field.key ~= key then
			continue
		end
		if type(value) == "string" and #value > store.cell_limit then
			state.draft.oversize = state.draft.oversize or {}
			state.draft.oversize[key] = true
			state.draft.dirty = true
			state.error = `Keep {field.label} within {store.cell_limit} bytes`
			return
		end
		if field.ref and value ~= nil and not state.db.tables[field.ref].rows[value] then
			return
		end
		if field.options and value ~= nil and not table.find(field.options, value) then
			return
		end
		if (field.kind == "check" and type(value) ~= "boolean") or (field.kind ~= "check" and value ~= nil and type(value) ~= "string") then
			return
		end
		if state.draft.oversize then
			state.draft.oversize[key] = nil
		end
		state.draft.values[key] = value
		state.draft.dirty, state.error, state.confirm = true, nil, nil
		return
	end
end

local function update(state: any, msg: any): any
	if state.fault then
		return state
	end
	local db = state.db
	local t = db.tables[state.active]
	local draft = state.draft
	if not draft then
		if msg == "clear-filter" then
			state.search, state.link = "", nil
		elseif type(msg) == "table" then
			if msg.browse and db.tables[msg.browse] then
				browse(state, msg.browse, nil)
			elseif msg.select or msg.new then
				begin(state, t, msg.select)
			elseif msg.search and #msg.value <= store.cell_limit then
				state.search = msg.value
			elseif msg.sort then
				state.descending = state.sort == msg.sort and not state.descending
				state.sort = msg.sort
			end
		end
		return state
	end
	if msg == "dismiss" then
		state.picking = nil
		return state
	elseif type(msg) ~= "table" then
		return state
	end
	local picking = state.picking
	if picking and msg.pick then
		set(state, t, picking.key, msg.pick)
		state.picking = nil
	elseif picking and msg.highlight then
		picking.highlight = msg.highlight
	elseif picking and msg.lookup and #msg.value <= store.cell_limit then
		picking.query, picking.highlight = msg.value, nil
	elseif msg.seq ~= state.seq then
		return state
	elseif msg.edit then
		set(state, t, msg.edit, msg.value)
	elseif msg.choose then
		state.picking = if picking and picking.key == msg.choose then nil else { key = msg.choose, query = "" }
	elseif msg.cancel then
		state.draft, state.error, state.picking, state.confirm = nil, nil, nil, nil
	elseif msg.save then
		save(state, t)
	elseif msg.confirm ~= nil then
		state.confirm = msg.confirm
	elseif msg.delete and state.confirm and draft.id then
		local row, err = store.delete(db, t.key, draft.id)
		state.error, state.confirm = err, nil
		if row then
			state.draft = nil
		end
	elseif not draft.dirty and msg.related and db.tables[msg.related] and draft.id then
		for _, field in db.tables[msg.related].fields do
			if field.key == msg.key and field.ref == t.key then
				browse(state, msg.related, { key = field.key, id = draft.id })
				break
			end
		end
	elseif not draft.dirty and msg.follow then
		for _, field in t.fields do
			if field.key == msg.follow and field.ref and draft.values[field.key] then
				browse(state, field.ref, nil)
				begin(state, db.tables[field.ref], draft.values[field.key])
				break
			end
		end
	end
	return state
end

local function display(value: any): string
	if type(value) == "boolean" then
		return if value then "Yes" else "No"
	end
	return if value == nil then "" else tostring(value)
end

local function name_of(t: any, id: string): string
	return t.rows[id][t.fields[1].key]
end

local function choose(state: any, field: any, value: string?): Element
	local link = field.ref and state.db.tables[field.ref]
	local selected = if link and value then name_of(link, value) else value
	local trigger = ui.row {
		class = "record-db-select", align = "center", grow = true, msg = { seq = state.seq, choose = field.key },
		accessibility_label = `Choose {field.label}`,
		ui.text { selected or `Choose {field.label}`, truncate = true },
		ui.spacer(), ui.icon { name = "chevrons-up-down", size = "small", tone = "muted" },
	}
	local picking = state.picking
	if not picking or picking.key ~= field.key then
		return trigger
	end
	local options: { any } = {}
	if link then
		for _, id in link.order do
			table.insert(options, { id = id, label = name_of(link, id), subtitle = id })
		end
	else
		for _, option in field.options do
			table.insert(options, { id = option, label = option })
		end
	end
	return picker {
		id = "db-lookup", trigger = trigger, options = options, selected = value, open = true,
		dismiss = "dismiss", query = picking.query, search = { lookup = true }, highlighted = picking.highlight,
		empty = if link and #link.order == 0 then `Add a record in {link.label} first` else "No matches",
	}
end

local function input(state: any, field: any): Element
	local value = state.draft.values[field.key]
	local seq = state.seq
	if field.kind == "check" then
		return checkbox { checked = value == true, label = field.label, msg = { seq = seq, edit = field.key, value = value ~= true } }
	end
	local control
	if field.ref or field.options then
		control = ui.row {
			align = "center", gap = "small",
			choose(state, field, value),
			not field.required and value and ui.button {
				icon = "x", variant = "ghost", small = true, tooltip = `Clear {field.label}`, msg = { seq = seq, edit = field.key },
			},
			field.ref and value and not state.draft.dirty and ui.button {
				icon = "arrow-up-right", variant = "outline", small = true,
				accessibility_label = `Open {field.label}`, tooltip = `Open {field.label}`, msg = { seq = seq, follow = field.key },
			},
		}
	else
		control = ui.input {
			id = `db-{field.key}`, value = display(value), placeholder = field.label,
			multiline = field.kind == "notes", change = { seq = seq, edit = field.key },
		}
	end
	return ui.column {
		gap = "small", shrink = false,
		ui.text { field.label .. (if field.required then " *" else ""), size = "small", tone = "muted", weight = "medium" },
		control,
	}
end

local function related(state: any, t: any): Element?
	local draft, db = state.draft, state.db
	if not draft.id or draft.dirty then
		return nil
	end
	local buttons: { Element } = {}
	for _, name in db.order do
		local target = db.tables[name]
		for _, field in target.fields do
			if field.ref ~= t.key then
				continue
			end
			local count = 0
			for _, row in target.rows do
				if row[field.key] == draft.id then
					count += 1
				end
			end
			table.insert(buttons, ui.button {
				`{target.label} · {field.label} ({count})`, icon = "arrow-right", small = true, variant = "outline",
				msg = { seq = state.seq, related = name, key = field.key },
			})
		end
	end
	if #buttons == 0 then
		return nil
	end
	return ui.column {
		gap = "small", shrink = false, ui.text { "Related records", weight = "medium", size = "small" },
		ui.row { wrap = true, gap = "small", table.unpack(buttons) },
	}
end

local function form(state: any, t: any): Element
	local seq, id = state.seq, state.draft.id
	local inputs: { Element } = {}
	for _, field in t.fields do
		table.insert(inputs, input(state, field))
	end
	return ui.column {
		grow = true, gap = "none",
		ui.row {
			class = "record-db-head", align = "center", shrink = false,
			ui.button { if state.draft.dirty or not id then "Cancel" else "Back", icon = "arrow-left", variant = "ghost", small = true, msg = { seq = seq, cancel = true } },
			ui.text { t.label, weight = "semibold", truncate = true }, ui.spacer(),
			ui.button { "Save", variant = "primary", small = true, msg = { seq = seq, save = true } },
		},
		state.error and ui.text { state.error, tone = "danger", wrap = true, style = { padding = 12 } },
		ui.column {
			grow = true, scroll = "y", align = "center", padding = "large",
			ui.column {
				max_width = 560, shrink = false, style = { gap = 18 },
				ui.text { id or "New record", tone = "muted", size = "small" },
				ui.column { shrink = false, style = { gap = 14 }, table.unpack(inputs) },
				related(state, t),
				id and ui.divider(),
				id and (if state.confirm then ui.row {
					align = "center", gap = "small",
					ui.button { "Keep", small = true, variant = "outline", msg = { seq = seq, confirm = false } },
					ui.button { "Delete record", small = true, variant = "danger", asks = "Delete this record?", msg = { seq = seq, delete = true } },
				} else ui.row {
					ui.button { "Delete…", variant = "ghost", icon = "trash-2", small = true, msg = { seq = seq, confirm = true } },
				}),
			},
		},
	}
end

local function grid(state: any, t: any, title: string?): Element
	local db, link = state.db, state.link
	local columns, keys, join, sum = {}, {}, {}, {}
	local linked
	for _, field in t.fields do
		local key = field.key
		if field.ref then
			local target = db.tables[field.ref]
			table.insert(join, key)
			if link and key == link.key then
				linked = `{field.label} · {name_of(target, link.id)}`
			end
			key ..= "." .. target.fields[1].key
		elseif field.kind == "number" then
			table.insert(sum, key)
		end
		table.insert(columns, {
			key = "cell-" .. key, title = field.label,
			align = if field.kind == "number" then "right" else "left",
		})
		table.insert(keys, key)
	end
	local spec: any = {
		from = t.key, join = join, search = state.search, search_in = keys, sum = sum,
		where = if link then { { key = link.key, value = link.id } } else nil,
		sort = if state.sort then string.sub(state.sort, 6) else nil, descending = state.descending,
	}
	local result, err = queries.browse(db, spec)
	if not result then
		-- Rows must still be editable if summing very large numbers overflows.
		spec.sum, spec.sort = nil, nil
		result = queries.browse(db, spec)
	end
	local summary = { if result.count == 1 then "1 record" else `{result.count} records` }
	for _, field in t.fields do
		if result.totals[field.key] then
			table.insert(summary, `{field.label} total {result.totals[field.key]}`)
		end
	end
	local choices = {}
	for _, name in db.order do
		local other = db.tables[name]
		table.insert(choices, { id = name, label = other.label, badge = tostring(#other.order), closable = false })
	end
	return ui.column {
		grow = true, gap = "none",
		ui.column {
			class = "record-db-head", shrink = false,
			title and ui.text { title, weight = "semibold", truncate = true },
			ui.row { scroll = "x", shrink = false, tabs { tabs = choices, selected = t.key, variant = "underline", event = "browse" } },
			ui.row {
				align = "center", gap = "small",
				search_field {
					id = "db-search", icon = true, grow = true, placeholder = `Search {t.label}`, value = state.search,
					change = { search = true }, cancel = { search = true, value = "" },
				},
				ui.button { "New", icon = "plus", variant = "primary", small = true, msg = { new = true } },
			},
			(linked or state.search ~= "") and ui.row {
				align = "center", linked and ui.text { linked, size = "small", truncate = true },
				ui.button { "Clear filters", small = true, variant = "ghost", msg = "clear-filter" },
			},
			ui.text { err or table.concat(summary, "     ·     "), size = "small", tone = if err then "danger" else "muted", wrap = true },
		},
		table_view {
			id = `db-{t.key}`, columns = columns, count = result.count, grow = true,
			sort = state.sort, descending = state.descending,
			empty = if linked or state.search ~= "" then "No matching records" else "No records yet",
			row = function(index: number)
				local row = result.rows[index]
				local cells: any = { id = row.id }
				for i, key in keys do
					cells[columns[i].key] = display(row[key])
				end
				return cells
			end,
		},
	}
end

local function view(state: any, title: string?): Element
	if state.fault then
		return ui.column {
			padding = "large",
			ui.text { "Check the table definitions", weight = "semibold" },
			ui.text { state.fault, tone = "danger", wrap = true },
			state.db and ui.text { "The saved database is unchanged.", tone = "muted" },
		}
	end
	local t = state.db.tables[state.active]
	if state.draft then
		return form(state, t)
	end
	return grid(state, t, title)
end

local editor = { init = init, update = update, view = view }

return component {
	title = "Record Database Editor", category = "Simple", icon = "database",
	description = "Draw linked tables and their forms from window-owned state.",
	when = "For a custom dashboard next to record-database. See apps/simple/database.md.",
	props = {}, example = { preview = true },
	styles = {
		[".record-db-head"] = { padding = 12, gap = 10, border = "bottom", border_color = "border" },
		[".record-db-select"] = { padding = { 6, 10 }, gap = 6, radius = 7, border = "all", border_color = "border", background = "card" },
		[".record-db-select:hover"] = { background = "list-hover" },
	},
	build = function(props: any): any
		return if props.preview then ui.text "Linked tables" else editor
	end,
}
