-- store.query(db, { from = "deals", join = { "customer" },
--     where = { { key = "customer.city", value = "Paris" } },
--     sort = "amount", descending = true, sum = { "amount" }, group_by = "stage" })
-- A reference keeps its id. Joined fields use dotted keys, e.g.
-- result.rows[1]["customer.name"]. Nothing in the result aliases stored rows.

local function array(value: any): boolean
	if type(value) ~= "table" then
		return false
	end
	local n = 0
	for key in value do
		if type(key) ~= "number" or key < 1 or key % 1 ~= 0 or key > #value then
			return false
		end
		n += 1
	end
	return n == #value
end

local function test(value: any, condition: any): boolean
	local op, wanted = condition.op or "eq", condition.value
	if op == "eq" then
		return value == wanted
	elseif op == "ne" then
		return value ~= wanted
	elseif value == nil then
		return false
	elseif op == "contains" then
		return string.find(string.lower(value), string.lower(wanted), 1, true) ~= nil
	elseif op == "lt" then
		return value < wanted
	elseif op == "le" then
		return value <= wanted
	elseif op == "gt" then
		return value > wanted
	end
	return value >= wanted
end

local function matches(row: any, spec: any, search: string): boolean
	for _, condition in spec.where or {} do
		if not test(row[condition.key], condition) then
			return false
		end
	end
	if search == "" then
		return true
	end
	for _, key in spec.search_in do
		local value = row[key]
		if type(value) == "boolean" then
			value = if value then "Yes" else "No"
		end
		if value ~= nil and string.find(string.lower(tostring(value)), search, 1, true) then
			return true
		end
	end
	return false
end

local function columns(t: any, types: any, prefix: string)
	types[prefix .. "id"] = "string"
	for _, field in t.fields do
		types[prefix .. field.key] = if field.kind == "number" then "number" elseif field.kind == "check" then "boolean" else "string"
	end
end

local function valid(condition: any, types: any): boolean
	if type(condition) ~= "table" or not types[condition.key] then
		return false
	end
	local kind = types[condition.key]
	local op = condition.op or "eq"
	if condition.value == nil then
		return op == "eq" or op == "ne"
	end
	if type(condition.value) ~= kind then
		return false
	end
	if op == "eq" or op == "ne" then
		return true
	elseif op == "contains" then
		return kind == "string"
	end
	return kind ~= "boolean" and (op == "gt" or op == "ge" or op == "lt" or op == "le")
end

local function plan(db: any, t: any, spec: any): (any, string?)
	for _, key in { "join", "where", "search_in", "sum" } do
		if spec[key] ~= nil and not array(spec[key]) then
			return nil, `Provide a list for {key}`
		end
	end
	local types: any = {}
	columns(t, types, "")
	local targets: any = {}
	for _, field in t.fields do
		if field.ref then
			targets[field.key] = db.tables[field.ref]
		end
	end
	local joins: any = {}
	for _, key in spec.join or {} do
		local target = targets[key]
		if not target or joins[key] then
			return nil, "Join each reference field at most once"
		end
		local prefix = key .. "."
		columns(target, types, prefix)
		joins[key] = { rows = target.rows, prefix = prefix, name = target.fields[1].key }
	end
	for _, condition in spec.where or {} do
		if not valid(condition, types) then
			return nil, "Invalid filter column, operation or value"
		end
	end
	if spec.sort ~= nil and not types[spec.sort] then
		return nil, "Unknown sort column"
	end
	if spec.group_by ~= nil and not types[spec.group_by] then
		return nil, "Unknown grouping column"
	end
	if spec.search ~= nil and (type(spec.search) ~= "string" or not spec.search_in) then
		return nil, "Provide search text and search_in columns"
	end
	for _, key in spec.search_in or {} do
		if not types[key] then
			return nil, "Unknown search column"
		end
	end
	local seen: any = {}
	for _, key in spec.sum or {} do
		if types[key] ~= "number" or seen[key] then
			return nil, "Sum distinct numeric columns"
		end
		seen[key] = true
	end
	return joins, nil
end

local function joined(source: any, joins: any, inner: boolean?, names_only: boolean?): any
	local row = table.clone(source)
	for key, join in joins do
		local linked = join.rows[source[key]]
		if not linked and inner then
			return nil
		end
		if linked and names_only then
			row[join.prefix .. join.name] = linked[join.name]
		elseif linked then
			for field, value in linked do
				row[join.prefix .. field] = value
			end
		end
	end
	return row
end

local function sort(rows: { any }, key: string, descending: boolean?)
	table.sort(rows, function(a: any, b: any)
		local x, y = a[key], b[key]
		if x == y then
			return a.id < b.id
		elseif x == nil or y == nil then
			return y == nil
		elseif type(x) == "boolean" then
			return x == (descending == true)
		end
		return if descending then x > y else x < y
	end)
end

local function totals(keys: { string }): any
	local out: any = {}
	for _, key in keys do
		out[key] = 0
	end
	return out
end

local function add(out: any, row: any): boolean
	for key, total in out do
		local n = total + (row[key] or 0)
		if not (math.abs(n) < math.huge) then
			return false
		end
		out[key] = n
	end
	return true
end

local function summarize(rows: { any }, spec: any): (any, string?)
	local keys = spec.sum or {}
	local result: any = { rows = rows, count = #rows, totals = totals(keys), groups = {} }
	local groups: any = {}
	local missing = {}
	for _, row in rows do
		if not add(result.totals, row) then
			return nil, "Numeric total overflow"
		end
		if not spec.group_by then
			continue
		end
		local value = row[spec.group_by]
		local key = if value == nil then missing else value
		local group = groups[key]
		if not group then
			group = { value = value, count = 0, totals = totals(keys) }
			groups[key] = group
			table.insert(result.groups, group)
		end
		group.count += 1
		if not add(group.totals, row) then
			return nil, "Numeric group total overflow"
		end
	end
	return result, nil
end

local function query(db: any, spec: any): (any, string?)
	local t = type(spec) == "table" and db.tables[spec.from]
	if not t then
		return nil, "Choose a table with from"
	end
	local joins, err = plan(db, t, spec)
	if not joins then
		return nil, err
	end
	local search = string.lower(spec.search or "")
	local rows: { any } = {}
	for _, id in t.order do
		local row = joined(t.rows[id], joins, spec.inner)
		if row and matches(row, spec, search) then
			table.insert(rows, row)
		end
	end
	if spec.sort then
		sort(rows, spec.sort, spec.descending)
	end
	return summarize(rows, spec)
end

-- The editor always joins exactly the name of each linked record. Keep
-- only that active projection, outside persistent state. Search and
-- relationship filters run over the same sorted rows on every keystroke.
-- An edit to *any* table (including a name in another table) invalidates it.
local last: any = {}
local function browse(db: any, spec: any): (any, string?)
	local t = db.tables[spec.from]
	if last.source ~= t or last.revision ~= db.revision or last.sort ~= spec.sort or last.descending ~= spec.descending then
		local joins, err = plan(db, t, spec)
		if not joins then
			return nil, err
		end
		local rows: { any } = {}
		for _, id in t.order do
			table.insert(rows, joined(t.rows[id], joins, false, true))
		end
		if spec.sort then
			sort(rows, spec.sort, spec.descending)
		end
		last = { source = t, revision = db.revision, sort = spec.sort, descending = spec.descending, rows = rows }
	end
	if spec.search == "" and not spec.where then
		return summarize(last.rows, spec)
	end
	local rows = {}
	local search = string.lower(spec.search)
	for _, row in last.rows do
		if matches(row, spec, search) then
			table.insert(rows, row)
		end
	end
	return summarize(rows, spec)
end

return component {
	title = "Record Database Query", category = "Simple", icon = "database",
	description = "Join references, filter rows, sort and calculate grouped totals.",
	when = "Inside record-db-store. Use store.query(db, spec) from a window.",
	props = {}, example = { preview = true },
	build = function(props: any): any
		return if props.preview then ui.text "Linked queries" else { query = query, array = array, browse = browse }
	end,
}
