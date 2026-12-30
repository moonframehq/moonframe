-- local store: any = (use "record-db-store") {}
-- Keep only the value returned by store.open(previous, tables) in mod state.
-- insert(db, tableKey, values), update(db, tableKey, id, patch, clearKeys?)
-- and delete(db, tableKey, id) return the written/deleted row or nil, error.
-- get(db, tableKey, id) and query(db, spec) return detached data. See
-- record-db-query and apps/simple/database.md for joins and reporting.

local query = use "record-db-query"
local queries: any = query {}

-- Leave room for schema, row order and an editor draft within Data's
-- 10,000-value budget. A database belongs to one persisted component or mod.
local TABLES, FIELDS, OPTIONS, ROWS = 8, 10, 16, 500
local CELL, TEXT = 4096, 512 * 1024
local KINDS = { text = true, notes = true, number = true, check = true }

local function plain(key: any): boolean
	return type(key) == "string" and #key <= 32 and string.match(key, "^[%w_%-]+$") ~= nil
end

local function label(value: any): boolean
	return type(value) == "string" and #value <= 64 and string.find(value, "%S") ~= nil
end

local array = queries.array

-- Copy only schema metadata. Seeding data must never become a second copy
-- inside the persisted schema.
local function schema(tables: any): (any, string?)
	if not array(tables) or #tables < 1 or #tables > TABLES then
		return nil, `Provide 1 to {TABLES} tables`
	end
	local db: any = { tables = {}, order = {}, next_id = 1, count = 0, bytes = 0, revision = 0 }
	for _, spec in tables do
		if type(spec) ~= "table" or not plain(spec.key) or db.tables[spec.key] or not label(spec.label or spec.key) then
			return nil, "Each table needs a unique short key and a nonempty label"
		end
		if not array(spec.fields) or #spec.fields < 1 or #spec.fields > FIELDS then
			return nil, `{spec.key} needs 1 to {FIELDS} fields`
		end
		local t: any = { key = spec.key, label = spec.label or spec.key, fields = {}, rows = {}, order = {} }
		db.tables[t.key] = t
		table.insert(db.order, t.key)
		local seen: any = {}
		for index, field in spec.fields do
			if type(field) ~= "table" or not plain(field.key) or field.key == "id" or seen[field.key]
				or not label(field.label or field.key) then
				return nil, `{t.label} needs distinct field keys other than id and nonempty labels`
			end
			seen[field.key] = true
			local kind = field.kind or "text"
			if not KINDS[kind] or (field.ref ~= nil and not plain(field.ref))
				or (field.required ~= nil and type(field.required) ~= "boolean")
				or (field.ref and field.options) or ((field.ref or field.options) and kind ~= "text") then
				return nil, `Invalid type for {t.key}.{field.key}`
			end
			if index == 1 and (kind ~= "text" or field.ref or field.options) then
				return nil, `Start {t.label} with a text field for the record name`
			end
			if field.options ~= nil then
				if not array(field.options) or #field.options < 1 or #field.options > OPTIONS then
					return nil, `{field.key} needs 1 to {OPTIONS} choices`
				end
				local choices: any = {}
				for _, option in field.options do
					if not label(option) or choices[option] then
						return nil, `Use unique nonempty choices for {field.key}`
					end
					choices[option] = true
				end
			end
			table.insert(t.fields, {
				key = field.key, label = field.label or field.key, kind = kind,
				required = index == 1 or field.required == true, ref = field.ref,
				options = if field.options then table.clone(field.options) else nil,
			})
		end
	end
	for _, t in db.tables do
		for _, field in t.fields do
			if field.ref and not db.tables[field.ref] then
				return nil, `{t.label} refers to missing table {field.ref}`
			end
		end
	end
	return db, nil
end

local function column(t: any, key: string): any
	for _, field in t.fields do
		if field.key == key then
			return field
		end
	end
	return nil
end

local function size(row: any): number
	local bytes = 0
	for _, value in row do
		if type(value) == "string" then
			bytes += #value
		end
	end
	return bytes
end

local function validate(db: any, t: any, row: any): string?
	for key in row do
		if key ~= "id" and not column(t, key) then
			return `Unknown field in {t.label}: {tostring(key)}`
		end
	end
	for _, field in t.fields do
		local value = row[field.key]
		if value == nil then
			if field.required then
				return `{field.label} is required`
			end
			continue
		end
		if field.kind == "number" then
			if type(value) ~= "number" or not (math.abs(value) < math.huge) then
				return `Enter a finite number for {field.label}`
			end
		elseif field.kind == "check" then
			if type(value) ~= "boolean" then
				return `{field.label} must be true or false`
			end
		elseif type(value) ~= "string" or #value > CELL then
			return `{field.label} must be text up to {CELL} bytes`
		elseif field.required and not string.find(value, "%S") then
			return `{field.label} is required`
		elseif field.ref and not db.tables[field.ref].rows[value] then
			return `Choose an existing record for {field.label}`
		elseif field.options and not table.find(field.options, value) then
			return `Choose a valid option for {field.label}`
		end
	end
	return nil
end

local function next_id(db: any): string
	return `db-{db.next_id}`
end

-- Open in two passes so a seed can refer to a later table (or its own).
-- Recheck existing data against edited schemas without touching the original.
local function open(previous: any, tables: any): (any, string?)
	local db, err = schema(tables)
	if not db then
		return nil, err
	end
	if previous then
		db.next_id = previous.next_id
		db.revision = previous.revision or 0
		for name, old in previous.tables do
			local fresh = db.tables[name]
			if not fresh then
				return nil, `Restore saved table {name} or choose a new database id`
			end
			for _, field in old.fields do
				local new = column(fresh, field.key)
				if not new or field.kind ~= new.kind or field.ref ~= new.ref then
					return nil, `Restore {name}.{field.key} and its saved type`
				end
			end
			fresh.order, fresh.rows = table.clone(old.order), table.clone(old.rows)
		end
	else
		for _, spec in tables do
			local t = db.tables[spec.key]
			if spec.rows ~= nil and not array(spec.rows) then
				return nil, `Expected a list of rows for {t.label}`
			end
			for _, seed in spec.rows or {} do
				if type(seed) ~= "table" then
					return nil, `Invalid row in {t.label}`
				end
				local row = table.clone(seed)
				if row.id == nil then
					row.id = next_id(db)
					db.next_id += 1
				elseif not plain(row.id) or string.match(row.id, "^db%-%d+$") or t.rows[row.id] then
					return nil, `Use unique plain seed ids outside db-<number> in {t.label}`
				end
				t.rows[row.id] = row
				table.insert(t.order, row.id)
			end
		end
	end
	for _, name in db.order do
		local t = db.tables[name]
		for _, id in t.order do
			local row = t.rows[id]
			local problem = validate(db, t, row)
			if problem then
				return nil, `{name} ({id}): {problem}`
			end
			db.count += 1
			db.bytes += size(row)
		end
	end
	if db.count > ROWS or db.bytes > TEXT then
		return nil, `Database limit is {ROWS} rows and {TEXT} bytes of text`
	end
	return db, nil
end

local function get(db: any, name: string, id: string): (any, string?)
	local t = db.tables[name]
	if not t or not t.rows[id] then
		return nil, "Record not found"
	end
	return table.clone(t.rows[id]), nil
end

local function write(db: any, name: string, id: string?, patch: any, clear: any): (any, string?)
	local t = db.tables[name]
	if not t or (id ~= nil and not t.rows[id]) then
		return nil, "Table or record not found"
	end
	if type(patch) ~= "table" or patch.id ~= nil then
		return nil, "Pass field values without an id"
	end
	if not id and db.count >= ROWS then
		return nil, `Database limit is {ROWS} rows`
	end
	local old = if id then t.rows[id] else nil
	local row: any = if old then table.clone(old) else { id = next_id(db) }
	for key, value in patch do
		row[key] = value
	end
	if clear ~= nil then
		if not array(clear) then
			return nil, "Pass a list of fields to clear"
		end
		for _, key in clear do
			if not column(t, key) or patch[key] ~= nil then
				return nil, "Clear only known fields outside the patch"
			end
			row[key] = nil
		end
	end
	local err = validate(db, t, row)
	if err then
		return nil, err
	end
	local bytes = db.bytes + size(row) - (if old then size(old) else 0)
	if bytes > TEXT then
		return nil, `Database limit is {TEXT} bytes of text`
	end
	-- Commit only after all checks have passed.
	if not old then
		db.count += 1
		db.next_id += 1
		table.insert(t.order, row.id)
	end
	db.bytes = bytes
	db.revision += 1
	t.rows[row.id] = row
	return table.clone(row), nil
end

local function insert(db: any, name: string, values: any): (any, string?)
	return write(db, name, nil, values, nil)
end

local function update(db: any, name: string, id: string, values: any, clear: any?): (any, string?)
	if type(id) ~= "string" then
		return nil, "Provide the id of an existing record"
	end
	return write(db, name, id, values, clear)
end

local function delete(db: any, name: string, id: string): (any, string?)
	local t = db.tables[name]
	if not t or not t.rows[id] then
		return nil, "Record not found"
	end
	for _, source in db.tables do
		for _, field in source.fields do
			if field.ref ~= name then
				continue
			end
			for _, row in source.rows do
				if row[field.key] == id and row ~= t.rows[id] then
					return nil, `Still linked from {source.label}. Reassign or remove the linked records first.`
				end
			end
		end
	end
	local row = t.rows[id]
	table.remove(t.order, table.find(t.order, id))
	t.rows[id] = nil
	db.count -= 1
	db.bytes -= size(row)
	db.revision += 1
	return table.clone(row), nil
end

local api = { open = open, get = get, insert = insert, update = update, delete = delete, query = queries.query, cell_limit = CELL }

return component {
	title = "Record Database Store", category = "Simple", icon = "database",
	description = "Typed local tables with checked references, writes and queries.",
	when = "Use record-db-store {} in a window that owns its database state. See apps/simple/database.md.",
	props = {}, example = { preview = true },
	build = function(props: any): any
		return if props.preview then ui.text "Local tables" else api
	end,
}
