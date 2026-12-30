-- One local collection. The table, list, board and inspector all use the same
-- rows. Mount once in a growing pane, with a stable component id. For example:
--
-- local records = use "record-views"
-- return records {
--     id = "leads", title = "Leads", view = "board", group_by = "stage",
--     fields = {
--         { key = "name", label = "Company" },
--         { key = "stage", label = "Stage", options = { "New", "Trial", "Won" } },
--         { key = "amount", label = "Amount", kind = "number" },
--         { key = "called", label = "Called", kind = "check" },
--         { key = "notes", label = "Notes", kind = "notes" },
--     },
--     rows = { { id = "oak", name = "Oak", stage = "Trial", amount = 240 } },
-- }
--
-- For small, flat collections in this window's persisted state. No files,
-- sync, joins or shared database. A different parent or id has its own copy.
-- Rows seed it only once, even if every row is later deleted. Keep field keys
-- and kinds stable. Labels and order can change, and hiding a field leaves its
-- values intact. Changing the schema doesn't migrate existing values.

local board_card = use "board-card"
local checkbox = use "checkbox"
local kanban_column = use "kanban-column"
local search_field = use "search-field"
local segmented = use "segmented"
local table_view = use "table"

type Field = {
	key: string,
	label: string?,
	kind: string?,
	options: { string }?,
}

type Row = { [string]: any }

type Props = {
	id: string,
	title: string?,
	fields: { Field }?,
	rows: { Row }?,
	group_by: string?,
	view: string?,
}

type State = {
	rows: { Row },
	next_id: number,
	reserved: { [string]: boolean },
	selected: string?,
	view: string,
	query: string,
	narrow: boolean?,
	confirm: boolean?,
	over: string?,
	more: { [string]: number },
	typing: { key: string, text: string, invalid: boolean }?,
}

local DEFAULT: { Field } = {
	{ key = "title", label = "Title" },
	{ key = "status", label = "Status", options = { "To do", "Doing", "Done" } },
}

local function fields_of(props: Props): { Field }
	return if props.fields and #props.fields > 0 then props.fields else DEFAULT
end

local function group_of(props: Props): Field?
	for _, field in fields_of(props) do
		if field.options and #field.options > 0 and (not props.group_by or props.group_by == field.key) then
			return field
		end
	end
	return nil
end

local function allocate(state: State): string
	while true do
		local id = `r{state.next_id}`
		state.next_id += 1
		if not state.reserved[id] then
			return id
		end
		state.reserved[id] = nil
	end
end

local function init(previous: State?, props: Props): State
	if previous then
		previous.confirm, previous.over, previous.typing = nil, nil, nil
		return previous
	end

	local state: State = { rows = {}, next_id = 1, reserved = {}, query = "", view = props.view or "table", more = {} }
	-- Reserve only the supplied ids our counter could issue. Even a row
	-- deleted before the counter reaches its number keeps its identity.
	for _, row in props.rows or {} do
		if type(row.id) == "string" and string.match(row.id, "^r%d+$") then
			state.reserved[row.id] = true
		end
	end
	local seen: { [string]: boolean } = {}
	for _, seed in props.rows or {} do
		local row = table.clone(seed)
		local id = if row.id ~= nil then tostring(row.id) else ""
		row.id = if id == "" or seen[id] then allocate(state) else id
		seen[row.id] = true
		table.insert(state.rows, row)
	end
	return state
end

local function find(state: State, id: string?): (Row?, number?)
	if id then
		for index, row in state.rows do
			if row.id == id then
				return row, index
			end
		end
	end
	return nil, nil
end

local function display(value: any): string
	if type(value) == "boolean" then
		return if value then "Yes" else "No"
	end
	return if value == nil then "" else tostring(value)
end

-- Only shorten ordinary text nodes. Search, storage and the inspector use
-- the complete field, including multi-line notes larger than a text node.
local function preview(text: string): string
	if #text <= 512 then return text end
	local cut = utf8.offset(text, 513)
	return if cut then string.sub(text, 1, cut - 1) .. "…" else text
end

local function matches(row: Row, fields: { Field }, query: string): boolean
	for _, field in fields do
		if string.find(string.lower(display(row[field.key])), query, 1, true) then
			return true
		end
	end
	return false
end

local function select_row(state: State, id: string?)
	state.selected, state.confirm, state.typing = id, nil, nil
end

local function create(state: State, props: Props, column: string?)
	local group = group_of(props)
	local row: Row = { id = allocate(state) }
	for _, field in fields_of(props) do
		if field.key == "id" then
			continue
		elseif field.options then
			row[field.key] = if field == group and column and table.find(field.options, column) then column else field.options[1]
		elseif field.kind == "check" then
			row[field.key] = false
		end
	end
	table.insert(state.rows, 1, row)
	state.query = ""
	select_row(state, row.id)
end

local function edit(state: State, row: Row, field: Field, value: any)
	local key = field.key
	if key == "id" then
		return
	end
	if field.options then
		if table.find(field.options, value) then
			row[key] = value
		end
	elseif field.kind == "check" then
		if type(value) == "boolean" then
			row[key] = value
		end
	elseif type(value) == "string" then
		if field.kind ~= "number" then
			row[key] = value
			return
		end
		-- Keep partial numbers like "-" and "1." in the input only. A bad
		-- edit never replaces the last valid number, and blank clears it.
		local number = tonumber(value)
		local valid = value == "" or (number ~= nil and math.abs(number) < math.huge)
		state.typing = { key = key, text = value, invalid = not valid }
		if valid then
			row[key] = number
		end
	end
end

local function drop(state: State, props: Props, msg: any)
	local group = group_of(props)
	local carry = msg.carry
	if msg.other_window or not group or not group.options or not table.find(group.options, msg.column)
		or type(carry) ~= "table" or carry.collection ~= props.id then
		return
	end
	state.over = if msg.phase == "over" then msg.column else nil
	if msg.phase ~= "drop" then
		return
	end
	local row = find(state, carry.record)
	if row then
		edit(state, row, group, msg.column)
	end
end

local function update(state: State, msg: any, props: Props): State
	if msg == "close" then
		select_row(state, nil)
	elseif msg == "clear" then
		state.query = ""
	elseif type(msg) ~= "table" then
		return state
	elseif msg.measured then
		state.narrow = msg.width < 620
	elseif msg.view then
		state.view, state.confirm, state.over = msg.view, nil, nil
	elseif msg.select then
		if find(state, msg.select) then
			select_row(state, msg.select)
		end
	elseif msg.filter then
		state.query = msg.value
		local selected = find(state, state.selected)
		if selected and not matches(selected, fields_of(props), string.lower(state.query)) then
			select_row(state, nil)
		end
	elseif msg.new then
		create(state, props, msg.column)
	elseif msg.more then
		state.more[msg.more] = msg.limit
	elseif msg.column then
		drop(state, props, msg)
	elseif msg.record and msg.record == state.selected then
		local row, index = find(state, msg.record)
		if not row or not index then
			return state
		end
		if msg.delete and state.confirm then
			table.remove(state.rows, index)
			select_row(state, nil)
		elseif msg.confirm ~= nil then
			state.confirm = msg.confirm
		elseif msg.blur and state.typing and state.typing.key == msg.blur then
			state.typing = nil
		elseif msg.edit then
			state.confirm = nil
			for _, field in fields_of(props) do
				if field.key == msg.edit then
					edit(state, row, field, msg.value)
					break
				end
			end
		end
	end
	return state
end

local function editor(field: Field, index: number, row: Row, state: State): Element
	local key, label = field.key, field.label or field.key
	local value = row[key]
	if field.kind == "check" then
		return checkbox { label = label, checked = value == true, msg = { record = row.id, edit = key, value = value ~= true } }
	end
	local heading = ui.text { label, size = "small", weight = "medium", tone = "muted" }
	if field.options then
		local choices: { Element } = {}
		for _, option in field.options do
			table.insert(choices, ui.row {
				class = "record-choice", selected = option == value, msg = { record = row.id, edit = key, value = option },
				ui.text { option, size = "small" },
			})
		end
		return ui.column {
			gap = "small", heading,
			value ~= nil and not table.find(field.options, value) and ui.text { preview(display(value)), tone = "muted" },
			ui.row { wrap = true, gap = "small", table.unpack(choices) },
		}
	end
	local typing = state.typing
	local number = field.kind == "number"
	local pending = number and typing and typing.key == key
	return ui.column {
		gap = "small", heading,
		ui.input {
			id = `record-{index}`, value = if pending and typing then typing.text else display(value),
			placeholder = label, multiline = field.kind == "notes",
			change = { record = row.id, edit = key }, blur = if number then { record = row.id, blur = key } else nil,
		},
		pending and typing and typing.invalid and ui.text { "Enter a number to save this change", size = "small", tone = "danger" },
	}
end

local function inspector(row: Row, fields: { Field }, state: State): Element
	local editors: { Element } = {}
	for index, field in fields do
		if field.key ~= "id" then
			table.insert(editors, editor(field, index, row, state))
		end
	end
	return ui.column {
		class = "record-inspector", grow = state.narrow == true, width = if state.narrow then nil else 274,
		shrink = false, scroll = "y",
		ui.row {
			align = "center", ui.text { row.id, tone = "muted", size = "small", truncate = true }, ui.spacer(),
			ui.button { "Close", small = true, variant = "outline", msg = "close" },
		},
		ui.column { shrink = false, style = { gap = 14 }, table.unpack(editors) },
		ui.divider(),
		if state.confirm then ui.row {
			align = "center", gap = "small",
			ui.button { "Cancel", small = true, variant = "ghost", msg = { record = row.id, confirm = false } },
			ui.button { "Delete record", variant = "danger", small = true, asks = "Delete this record?", msg = { record = row.id, delete = true } },
		} else ui.row {
			ui.button { "Delete…", icon = "trash-2", variant = "ghost", small = true, msg = { record = row.id, confirm = true } },
		},
	}
end

local function title(row: Row, fields: { Field }): string
	local text = display(row[fields[1].key])
	return if text == "" then "Untitled" else preview(text)
end

local function summary(row: Row, fields: { Field }, omit: Field?): string?
	local parts: { string } = {}
	for index, field in fields do
		if index == 1 or field == omit then
			continue
		end
		local value = preview(display(row[field.key]))
		if value ~= "" then
			table.insert(parts, if field.kind == "check" then `{field.label or field.key}: {value}` else value)
		end
	end
	return if #parts > 0 then preview(table.concat(parts, "  ·  ")) else nil
end

local function grid(rows: { Row }, fields: { Field }, state: State): Element
	local columns = {}
	for index, field in fields do
		-- The table uses id, key and msg itself. Keep its cell keys separate.
		table.insert(columns, { key = tostring(index), title = field.label or field.key })
	end
	return table_view {
		columns = columns, count = #rows, selected = state.selected, sortable = false, grow = true,
		row = function(index: number)
			local row = rows[index]
			local cells: Row = { id = row.id }
			for i, field in fields do
				cells[tostring(i)] = if i == 1 then title(row, fields) else preview(display(row[field.key]))
			end
			return cells
		end,
	}
end

local function list(rows: { Row }, fields: { Field }, state: State): Element
	return ui.list {
		id = "records", grow = true, count = #rows, row_height = 48,
		row = function(index: number)
			local row = rows[index]
			return ui.item {
				label = title(row, fields), detail = summary(row, fields, nil),
				selected = row.id == state.selected, msg = { select = row.id },
			}
		end,
	}
end

-- As in issues-board, keep a long column from building every card up front.
local PAGE = 15
local function board(rows: { Row }, props: Props, group: Field, state: State): Element
	local fields = fields_of(props)
	local buckets: { [string]: { Row } } = { [""] = {} }
	local order: { string } = {}
	for _, option in group.options or {} do
		buckets[option] = {}
		table.insert(order, option)
	end
	for _, row in rows do
		local bucket = buckets[row[group.key]] or buckets[""]
		table.insert(bucket, row)
	end
	-- Keep records reachable when an option is removed from the schema.
	if #buckets[""] > 0 then
		table.insert(order, "")
	end
	local columns: { Element } = {}
	for _, option in order do
		local bucket = buckets[option]
		local limit = state.more[option] or PAGE
		local cards: { Element } = {}
		for index = 1, math.min(limit, #bucket) do
			local row = bucket[index]
			table.insert(cards, board_card {
				title = title(row, fields), subtitle = summary(row, fields, group), key = row.id,
				msg = { select = row.id }, selected = row.id == state.selected,
				carry = { collection = props.id, record = row.id },
			})
		end
		if #bucket > limit then
			table.insert(cards, ui.button { "Show more", small = true, variant = "ghost", msg = { more = option, limit = limit + PAGE } })
		end
		table.insert(columns, kanban_column {
			title = if option == "" then "Unassigned" else option, count = #bucket, width = 228,
			accept = if option ~= "" then { column = option } else nil, over = state.over == option,
			add = if option ~= "" then { new = true, column = option } else nil, add_label = "Add record",
			table.unpack(cards),
		})
	end
	return ui.column {
		grow = true, scroll = "both",
		ui.row { shrink = false, align = "start", style = { padding = 12, gap = 12 }, table.unpack(columns) },
	}
end

local function collection(props: Props, state: State): Element
	local fields, group = fields_of(props), group_of(props)
	local rows = state.rows
	if state.query ~= "" then
		local query = string.lower(state.query)
		rows = {}
		for _, row in state.rows do
			if matches(row, fields, query) then
				table.insert(rows, row)
			end
		end
	end
	local views = { { id = "table", label = "Table" }, { id = "list", label = "List" } }
	if group then
		table.insert(views, { id = "board", label = "Board" })
	end
	local view = if state.view == "board" and not group then "table" else state.view
	local body: Element
	if #rows == 0 and state.query ~= "" then
		body = ui.column {
			align = "center", justify = "center", grow = true,
			ui.text { "No matching records", tone = "muted" },
			ui.button { "Clear filter", variant = "outline", small = true, msg = "clear" },
		}
	elseif view == "board" and group then
		body = board(rows, props, group, state)
	elseif #rows == 0 then
		body = ui.column { align = "center", justify = "center", grow = true, ui.text { "No records yet", tone = "muted" } }
	elseif view == "list" then
		body = list(rows, fields, state)
	else
		body = grid(rows, fields, state)
	end

	return ui.column {
		grow = true, gap = "none",
		ui.column {
			class = "record-head", shrink = false,
			ui.row {
				align = "center", gap = "small",
				ui.text { props.title or "Records", weight = "semibold", truncate = true },
				ui.text { if #rows == #state.rows then tostring(#rows) else `{#rows} of {#state.rows}`, tone = "muted", size = "small" },
				ui.spacer(),
				ui.button { "New", icon = "plus", small = true, variant = "primary", msg = { new = true } },
			},
			ui.row {
				align = "center", gap = "small",
				segmented { options = views, event = "view", selected = view, small = true },
				search_field {
					id = "filter", grow = true, icon = true, placeholder = "Filter records", value = state.query,
					change = { filter = true }, cancel = "clear",
				},
			},
		},
		body,
	}
end

return component {
	title = "Record Views",
	category = "Simple",
	icon = "square-kanban",
	description = "A local collection with a searchable table, list, draggable board and an inspector that saves edits as you type.",
	when = "For small trackers, inventories and directories in a Simple window. Keep the same parent and id to retain edits. No external storage or sync.",
	props = {
		["id"] = "stable instance name for this collection",
		["title"] = "collection heading",
		["fields"] = "ordered { key, label?, kind?, options? }. Unique keys except reserved id. First field names the record. Use text (default), notes, number, check or a list of unique nonempty strings in options. Defaults to title and status.",
		["rows"] = "initial flat records keyed by field, each with an optional unique string id. Missing ids are generated. Read only on first mount.",
		["group_by"] = "key of a field with options for board columns (defaults to the first such field). Without options only table and list appear.",
		["view"] = "initial table (default), list or board",
	},
	styles = {
		[".record-head"] = { gap = 10, padding = 12, border = "bottom", border_color = "border" },
		[".record-inspector"] = { gap = 16, padding = 14, background = "card", border = "left", border_color = "border" },
		[".record-choice"] = { padding = { 4, 8 }, radius = 6, border = "all", border_color = "border" },
		[".record-choice:hover"] = { background = "list-hover" },
		[".record-choice:selected"] = { color = "accent", border_color = "accent/40", background = "accent/10" },
	},
	example = {
		id = "tasks", title = "Tasks",
		rows = { { id = "art", title = "Review artwork", status = "Doing" }, { title = "Print proofs", status = "To do" } },
	},

	init = init,
	update = update,
	build = function(props: Props, state: State)
		local selected = find(state, state.selected)
		return ui.row {
			grow = true, gap = "none",
			(not selected or not state.narrow) and collection(props, state),
			selected and inspector(selected, fields_of(props), state),
			-- Measure this pane, which can be much narrower than the window.
			ui.row { float = { top = 0, left = 0, right = 0 }, height = 1, scroll = "x", scrollbar = false, measure = { measured = true } },
		}
	end,
}
