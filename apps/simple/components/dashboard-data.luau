-- Pure transforms for a Simple window. Keep source rows immutable. Filtering
-- returns references to the original rows, grouping returns new buckets.
type Row = { [string]: any }
type Bucket = { key: any, count: number, numbers: number, value: number? }

local function number(value: any): number?
	if type(value) == "string" then
		value = tonumber(value)
	end
	if type(value) == "number" and math.abs(value) < math.huge then
		return value
	end
	return nil
end

local function key(value: any): any
	return if value == nil then "" else value
end

local function matches(row: Row, where: Row?, query: string, fields: { string }?): boolean
	if where then
		for field, value in where do
			if key(row[field]) ~= value then
				return false
			end
		end
	end
	if query == "" then
		return true
	end
	if fields then
		for _, field in fields do
			if string.find(string.lower(tostring(key(row[field]))), query, 1, true) then
				return true
			end
		end
	else
		for _, value in row do
			if string.find(string.lower(tostring(value)), query, 1, true) then
				return true
			end
		end
	end
	return false
end

local function filter(rows: { Row }, where: Row?, query: string?, fields: { string }?): { Row }
	local needle = string.lower(query or "")
	local out = {}
	for _, row in rows do
		if matches(row, where, needle, fields) then
			table.insert(out, row)
		end
	end
	return out
end

local function add(bucket: Bucket, value: any, op: string)
	bucket.count += 1
	if op == "count" then
		bucket.value = bucket.count
		return
	end
	local n = number(value)
	if not n then
		return
	end
	bucket.numbers += 1
	if op == "min" then
		bucket.value = math.min(n, bucket.value or n)
	elseif op == "max" then
		bucket.value = math.max(n, bucket.value or n)
	else
		bucket.value = (bucket.value or 0) + n
	end
end

local function finish(bucket: Bucket, op: string)
	if op == "avg" and bucket.value then
		bucket.value /= bucket.numbers
	end
end

local function reduce(rows: { Row }, field: string?, op: string): Bucket
	local total: Bucket = { key = "", count = 0, numbers = 0 }
	for _, row in rows do
		add(total, if field then row[field] else nil, op)
	end
	finish(total, op)
	return total
end

local function sum(rows: { Row }, field: string): number
	return reduce(rows, field, "sum").value or 0
end

local function group(rows: { Row }, by: string, field: string?, aggregate: string?): { Bucket }
	local op = aggregate or (if field then "sum" else "count")
	local found: { [any]: Bucket } = {}
	local out: { Bucket } = {}
	for _, row in rows do
		local k = key(row[by])
		local bucket = found[k]
		if not bucket then
			bucket = { key = k, count = 0, numbers = 0 } :: Bucket
			found[k] = bucket
			table.insert(out, bucket)
		end
		add(bucket, if field then row[field] else nil, op)
	end
	for _, bucket in out do
		finish(bucket, op)
	end
	return out
end

-- Scan from separator to separator. Quoted cells can span lines and contain
-- doubled quotes. Leave all values as text so codes such as 001 stay intact.
local function csv(text: string): ({ Row }?, string?, { string }?)
	local headers: { string } = {}
	local rows: { Row } = {}
	local cells: { string } = {}
	local at = if string.sub(text, 1, 3) == "\239\187\191" then 4 else 1
	while at <= #text do
		local stop: number
		local quoted = string.sub(text, at, at) == '"'
		if quoted then
			local end_quote = at
			repeat
				local pos = string.find(text, '"', end_quote + 1, true)
				if not pos then
					return nil, "Unclosed quote in CSV", nil
				end
				end_quote = pos + 1
			until string.sub(text, end_quote, end_quote) ~= '"'
			stop = end_quote
			table.insert(cells, (string.gsub(string.sub(text, at + 1, stop - 2), '""', '"')))
		else
			stop = string.find(text, '[,"\r\n]', at) or (#text + 1)
			table.insert(cells, string.sub(text, at, stop - 1))
		end
		local separator = string.sub(text, stop, stop)
		at = stop + 1
		if separator == "," then
			if at <= #text then
				continue
			end
			table.insert(cells, "")
		elseif separator == "\r" and string.sub(text, at, at) == "\n" then
			at += 1
		elseif separator ~= "" and separator ~= "\r" and separator ~= "\n" then
			return nil, "Unexpected character in CSV", nil
		end
		if not quoted and #cells == 1 and cells[1] == "" then
			cells = {}
			continue
		end
		if #headers == 0 then
			local seen = {}
			for _, name in cells do
				if name == "" or seen[name] then
					return nil, "CSV needs unique, nonempty headers", nil
				end
				seen[name] = true
			end
			headers = cells
		elseif #cells ~= #headers then
			return nil, `Wrong number of cells in CSV record {#rows + 2}`, nil
		else
			local row: Row = {}
			for i, name in headers do
				row[name] = cells[i]
			end
			table.insert(rows, row)
		end
		cells = {}
	end
	if #headers == 0 then
		return nil, "CSV needs a header", nil
	end
	return rows, nil, headers
end

local api = { filter = filter, sum = sum, group = group, csv = csv, reduce = reduce, number = number, key = key }

return component {
	title = "Dashboard Data",
	category = "Simple",
	icon = "table",
	description = "Pure row transforms and CSV parsing for a Simple window.",
	when = "Prepare a small snapshot for data-dashboard or another view. Use the functions returned by calling this component with {}.",
	props = {},
	usage = [[local data: any = use "dashboard-data" {}
local rows, problem, fields = data.csv("team,cost\nEast,2\nWest,3")
-- csv(text) returns rows, nil, ordered fields or nil, error, nil. Cells stay strings.
if rows then
	local east = data.filter(rows, { team = "East" }, "ea", fields)
	local total = data.sum(east, "cost") -- 2
	local groups = data.group(rows, "team", "cost", "avg")
end
-- filter(rows, where?, query?, fields?) ANDs exact typed matches with a
-- case-insensitive literal substring in any listed field (default all).
-- group(rows, by, measure?, aggregate?) gives {key, count, value} in first
-- appearance order. Missing and "" share key "". Default sum with a measure,
-- otherwise count. sum/avg/min/max ignore blanks and non-numbers. An empty
-- numeric group has nil value. sum(rows, field) returns 0 for no numbers.]],
	example = { preview = true },
	build = function(props: any): any
		return if props.preview then ui.text "Filter, group and sum rows" else api
	end,
}
