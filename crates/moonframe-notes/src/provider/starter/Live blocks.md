Each `commonplace` fence below is a live block: a small Luau program that reads the vault and changes as it does. Obsidian shows it as code; `AGENTS.md` says how to write one.

## Books

```commonplace
-- The 25 books (notes with `type: book`) changed last, as a table; a click
-- on a status moves it on.
local NEXT = { ["to read"] = "reading", reading = "read", read = "to read" }

return mod {
	init = function()
		return { rows = {} }, { send "parent" { watch = { books = { kind = "query", type = "book", limit = 25 } } } }
	end,
	update = function(state, msg)
		if msg.view == "books" then
			state.rows = msg.data.rows or {}
			state.error = msg.data.error
		elseif msg.status then
			local next = NEXT[msg.status.from] or "to read"
			return state, { send "parent" { set_prop = { path = msg.status.path, key = "status", value = next } } }
		elseif msg.open then
			return state, { send "parent" { open = msg.open } }
		end
		return state
	end,
	view = function(state)
		-- A cell of a column `width` wide (nil: the rest of the row).
		local function cell(width, child, msg)
			return ui.row { width = width, grow = width == nil, msg = msg, child }
		end
		local rows = {
			ui.row {
				gap = "normal",
				cell(nil, ui.text { "Title", size = "small", tone = "muted" }),
				cell(110, ui.text { "Author", size = "small", tone = "muted" }),
				cell(64, ui.text { "Rating", size = "small", tone = "muted" }),
				cell(72, ui.text { "Status", size = "small", tone = "muted" }),
			},
		}
		for _, row in state.rows do
			local props = row.props or {}
			local status = tostring(props.status or "to read")
			table.insert(rows, ui.row {
				gap = "normal",
				align = "center",
				cell(nil, ui.text { row.title, weight = "medium", truncate = true }, { open = row.path }),
				cell(110, ui.text { tostring(props.author or ""), truncate = true }),
				cell(64, ui.text { string.rep("★", tonumber(props.rating) or 0), tone = "accent" }),
				cell(72, ui.button { status, small = true, variant = "ghost", msg = { status = { path = row.path, from = status } } }),
			})
		end
		if state.error then
			table.insert(rows, ui.text { state.error, tone = "danger", size = "small" })
		elseif #state.rows == 0 then
			table.insert(rows, ui.text { "No notes with type: book yet.", tone = "muted", size = "small" })
		end
		return ui.column { gap = "small", table.unpack(rows) }
	end,
}
```

## Open tasks

```commonplace
-- Open tasks across the vault; a click ticks one in its note.
return mod {
	init = function()
		return { rows = {} }, { send "parent" { watch = { open = { kind = "tasks", limit = 20 } } } }
	end,
	update = function(state, msg)
		if msg.view == "open" then
			state.rows = msg.data.rows or {}
		elseif msg.tick then
			local task = msg.tick
			return state, { send "parent" { task = { path = task.path, line = task.line, text = task.text, done = true } } }
		elseif msg.open then
			return state, { send "parent" { open = msg.open } }
		end
		return state
	end,
	view = function(state)
		local rows = {}
		for _, task in state.rows do
			table.insert(rows, ui.row {
				gap = "normal",
				align = "center",
				ui.row { msg = { tick = { path = task.path, line = task.line, text = task.text } }, ui.icon { "square", size = "small" } },
				ui.row { grow = true, ui.text { task.text, truncate = true } },
				ui.row { msg = { open = task.path }, ui.text { task.title, size = "small", tone = "muted", truncate = true } },
			})
		end
		if #rows == 0 then
			table.insert(rows, ui.text { "Nothing open.", tone = "muted", size = "small" })
		end
		return ui.column { gap = "small", table.unpack(rows) }
	end,
}
```

## Tags

```commonplace
-- The most used tags, as bars.
return mod {
	init = function()
		return { rows = {} }, { send "parent" { watch = { tags = { kind = "tags", limit = 12 } } } }
	end,
	update = function(state, msg)
		if msg.view == "tags" then
			state.rows = msg.data.rows or {}
		end
		return state
	end,
	view = function(state)
		local most = 1
		for _, row in state.rows do
			most = math.max(most, row.count)
		end
		local rows = {}
		for _, row in state.rows do
			table.insert(rows, ui.row {
				gap = "normal",
				align = "center",
				ui.text { "#" .. row.tag, style = { width = 120 }, truncate = true },
				ui.row { width = math.max(4, math.floor(240 * row.count / most)), height = 10, style = { background = "accent", radius = 3 } },
				ui.text { tostring(row.count), size = "small", tone = "muted" },
			})
		end
		if #rows == 0 then
			table.insert(rows, ui.text { "No tags yet.", tone = "muted", size = "small" })
		end
		return ui.column { gap = "small", table.unpack(rows) }
	end,
}
```

- [ ] Tick this task in the Open tasks block above
