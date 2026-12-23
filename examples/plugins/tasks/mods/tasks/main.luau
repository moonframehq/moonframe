-- The project's own commands as buttons, in the starter app's right panel:
-- `just` recipes, package.json scripts and `make` targets. A click runs one
-- in the project's folder and shows how it ends.
--
-- The app's `docs` provider reads the files, and again as they change. The
-- `shell` provider this package brings runs a task, and takes one from this
-- mod only. The mod is guarded: no other mod can press its buttons.

local empty_state = use "empty-state"
local group_header = use "group-header"
local icon_button = use "icon-button"

type Task = { name: string, about: string? }

type State = {
	-- The project, and its tasks by kind, each from the file of `paths`
	-- they were read in.
	root: string?,
	tasks: { [string]: { Task } },
	paths: { [string]: string },
	-- The runner package.json names: npm, pnpm, yarn or bun.
	manager: string,
	folded: { [string]: boolean },
	-- The task whose output shows.
	open: string?,
	error: string?,
}

type Kind = { id: string, files: { string } }

-- The names each tool looks for, the first found winning.
local KINDS: { Kind } = {
	{ id = "just", files = { "justfile", "Justfile", ".justfile" } },
	{ id = "package", files = { "package.json" } },
	{ id = "make", files = { "GNUmakefile", "makefile", "Makefile" } },
}

local MANAGERS = { npm = true, pnpm = true, yarn = true, bun = true }

-- Tasks of one kind shown.
local MOST = 60

-- Names a shell takes as they are: nothing it would read as more than one
-- word, nor as an option.
local function plain(name: string): boolean
	return string.match(name, "^[%w_.][%w_.:/-]*$") ~= nil
end

local function lines(text: string): { string }
	return string.split((string.gsub(text, "\r\n", "\n")), "\n")
end

-- A justfile's public recipes that need no argument, with their comments.
local function just_tasks(text: string): { Task }
	local out: { Task } = {}
	local about: string? = nil
	local private = false
	for _, line in lines(text) do
		local comment = string.match(line, "^#%s*(.-)%s*$")
		local attributes = string.match(line, "^%[(.*)%]%s*$")
		if comment then
			about = if string.sub(comment, 1, 1) ~= "!" and comment ~= "" then comment else nil
		elseif attributes then
			private = private or string.find(attributes, "private", 1, true) ~= nil
			about = string.match(attributes, "^doc%(['\"](.*)['\"]%)$") or about
		else
			local name, arguments, after = string.match(line, "^@?([%a_][%w_-]*)([^:]*):(.?)")
			if name and after ~= "=" and not private and string.sub(name, 1, 1) ~= "_" then
				local needs = false
				-- A default may hold spaces; what it says does not matter here.
				local bare = string.gsub(string.gsub(arguments or "", "%b\"\"", "x"), "%b''", "x")
				for argument in string.gmatch(bare, "%S+") do
					needs = needs or (string.sub(argument, 1, 1) ~= "*" and not string.find(argument, "=", 1, true))
				end
				if not needs then
					table.insert(out, { name = name, about = about })
				end
			end
			about = nil
			private = false
		end
	end
	return out
end

-- A Makefile's named targets, with what follows `##`.
local function make_tasks(text: string): { Task }
	local out: { Task } = {}
	local seen: { [string]: boolean } = {}
	for _, line in lines(text) do
		local name, after = string.match(line, "^([%w_][%w_.-]*)%s*:(.*)$")
		if name and not seen[name] and not string.match(after or "", "^:?:?=") then
			seen[name] = true
			table.insert(out, { name = name, about = string.match(after or "", "##%s*(.-)%s*$") })
		end
	end
	return out
end

-- The string of `text` that opens at `at`, and where it ends.
local function quoted(text: string, at: number): (string?, number)
	local index = at + 1
	while index <= #text do
		local char = string.sub(text, index, index)
		if char == "\\" then
			index += 2
		elseif char == '"' then
			return string.sub(text, at + 1, index - 1), index
		else
			index += 1
		end
	end
	return nil, #text
end

-- package.json's `scripts`, in its order, with the command each runs. Luau
-- here reads no JSON, so this follows strings and braces alone.
local function package_tasks(text: string): { Task }
	local out: { Task } = {}
	local depth, index = 0, 1
	local key: string? = nil
	local value = false
	local inside = false
	while index <= #text do
		local char = string.sub(text, index, index)
		if char == '"' then
			local found, last = quoted(text, index)
			if value and inside and depth == 2 and key and found then
				table.insert(out, { name = key, about = (string.gsub(found, "\\(.)", "%1")) })
			elseif not value then
				key = found
			end
			index = last
		elseif char == ":" then
			value = true
		elseif char == "," then
			value = false
		elseif char == "{" or char == "[" then
			depth += 1
			inside = inside or (depth == 2 and char == "{" and key == "scripts")
			value = false
		elseif char == "}" or char == "]" then
			if inside and depth == 2 then
				return out
			end
			depth -= 1
			value = false
		end
		index += 1
	end
	return out
end

local function read(kind: string, text: string): { Task }
	local found = if kind == "just" then just_tasks(text) elseif kind == "make" then make_tasks(text) else package_tasks(text)
	local out: { Task } = {}
	for _, task in found do
		if plain(task.name) and #out < MOST then
			table.insert(out, task)
		end
	end
	return out
end

local function tool(state: State, kind: string): string
	return if kind == "package" then state.manager else kind
end

local function command(state: State, kind: string, name: string): string
	local runs = tool(state, kind)
	return if kind == "package" then `{runs} run {name}` else `{runs} {name}`
end

-- Asks for each file of the project, or only those of `one` kind. Without
-- `root`, `docs` would read a file it read before in the project before.
local function ask(root: string, one: string?): { Send }
	local out: { Send } = {}
	for _, kind in KINDS do
		if one == nil or one == kind.id then
			for _, path in kind.files do
				table.insert(out, { to = "provider:docs", msg = { read = path, root = root, id = root } })
			end
		end
	end
	return out
end

local function kind_of(path: string): Kind?
	for _, kind in KINDS do
		if table.find(kind.files, path) then
			return kind
		end
	end
	return nil
end

-- The newest run of each command in this project, by command.
local function newest(state: State, shell: any): { [string]: any }
	local out = {}
	for _, run in (shell and shell.runs) or {} do
		if run.owner == "tasks" and run.cwd == state.root and not out[run.command] then
			out[run.command] = run
		end
	end
	return out
end

local MARKS: { [string]: { icon: string, tone: string } } = {
	finished = { icon = "circle-check", tone = "success" },
	failed = { icon = "circle-x", tone = "danger" },
	stopped = { icon = "square", tone = "muted" },
}

local function row(state: State, kind: string, index: number, task: Task, run: any): Element
	local line = command(state, kind, task.name)
	local running = run ~= nil and run.status == "running"
	local mark = run and MARKS[run.status]
	local open = run ~= nil and state.open == line
	return ui.column {
		key = `{kind}-{index}`,
		gap = "none",
		shrink = false,
		ui.row {
			class = "task",
			align = "center",
			msg = if run then { open = line } else { run = task.name, kind = kind },
			tooltip = line,
			ui.column {
				grow = true,
				gap = "none",
				ui.text { task.name, truncate = true },
				task.about and ui.text { task.about, class = "task-about", truncate = true },
			},
			mark and ui.icon { name = mark.icon :: any, tone = mark.tone :: any, size = "small" },
			if running
				then icon_button { icon = "square", size = "small", tooltip = "Stop", msg = { stop = run.id } }
				else icon_button { icon = "play", size = "small", tooltip = `Run {line}`, msg = { run = task.name, kind = kind } },
		},
		open and ui.column {
			class = "task-output",
			max_height = 220,
			scroll = true,
			follow = true,
			ui.text {
				if run.text and run.text ~= "" then run.text elseif running then "Running…" else run.error or "It said nothing.",
				size = "small",
			},
		},
	}
end

return mod<<State>> {
	region = "right",
	title = "Tasks",
	order = 50,
	guarded = true,
	subscribe = { "provider/docs" },

	styles = {
		[".task"] = { padding = { 5, 6, 5, 12 }, gap = 8, radius = 6 },
		[".task:hover"] = { background = "list-hover" },
		[".task-about"] = { size = "small", color = "muted-foreground" },
		[".task-output"] = { background = "muted", radius = 6, padding = 8, margin = { 2, 8, 6, 8 }, font = "mono" },
	},

	init = function(previous: any)
		local state = previous or {}
		state.folded = state.folded or {}
		state.manager = state.manager or "npm"
		-- Read again: the files may have changed since.
		state.root = nil
		state.tasks = {}
		state.paths = {}
		state.open = nil
		state.error = nil
		return state
	end,

	update = function(state, msg)
		if type(msg) ~= "table" then
			return
		elseif msg.topic == "provider/docs" then
			local root = msg.value and msg.value.root
			if root == state.root then
				return
			end
			state.root = root
			state.tasks = {}
			state.paths = {}
			state.open = nil
			state.error = nil
			return state, if root then ask(root) else {}
		elseif msg.changed then
			local kind = kind_of(msg.changed)
			if state.root and kind then
				local held = state.paths[kind.id]
				local same = held == msg.changed
				local higher = not msg.missing
					and (held == nil or (table.find(kind.files, msg.changed) or 0) < (table.find(kind.files, held) or 0))
				if same or higher then
					state.tasks[kind.id] = nil
					if msg.missing or higher then
						state.paths[kind.id] = nil
					end
					return state, ask(state.root, kind.id)
				end
			end
		elseif msg.action == "read" then
			-- Asked for the project before this one.
			if msg.reply ~= state.root then
				return
			end
			local kind = kind_of(msg.path or "")
			if not kind then
				return
			end
			if not (msg.ok and type(msg.text) == "string") then
				if state.paths[kind.id] == msg.path then
					state.paths[kind.id] = nil
					state.tasks[kind.id] = nil
				end
				return
			end
			-- Two names can be one file, where case does not count.
			local held = state.paths[kind.id]
			if held and (table.find(kind.files, held) or 0) < (table.find(kind.files, msg.path) or 0) then
				return
			end
			state.paths[kind.id] = msg.path
			state.tasks[kind.id] = read(kind.id, msg.text)
			if kind.id == "package" then
				local named = string.match(msg.text, '"packageManager"%s*:%s*"(%a+)')
				state.manager = if named and MANAGERS[named] then named else "npm"
			end
		elseif msg.action == "run" then
			state.error = if msg.ok then nil else msg.error
		elseif msg.run then
			for _, task in state.tasks[msg.kind] or {} do
				if task.name == msg.run and state.root then
					local line = command(state, msg.kind, task.name)
					state.open = line
					state.error = nil
					return state, { { to = "provider:shell", msg = { run = line, cwd = state.root, id = line } } }
				end
			end
		elseif msg.stop then
			return state, { { to = "provider:shell", msg = { stop = msg.stop } } }
		elseif msg.open then
			state.open = if state.open == msg.open then nil else msg.open
		elseif msg.fold then
			state.folded[msg.fold] = not state.folded[msg.fold]
		end
	end,

	view = function(state, app)
		-- Read, so the providers run while this shows.
		local docs, runs = app.docs, newest(state, app.shell)
		local rows: { Element } = {}
		for _, kind in KINDS do
			local tasks = state.tasks[kind.id] or {}
			if #tasks > 0 then
				local folded = state.folded[kind.id] == true
				table.insert(rows, group_header { title = tool(state, kind.id), count = #tasks, collapsed = folded, toggle = { fold = kind.id } })
				if not folded then
					for index, task in tasks do
						table.insert(rows, row(state, kind.id, index, task, runs[command(state, kind.id, task.name)]))
					end
				end
			end
		end
		return ui.panel {
			title = "Tasks",
			grow = true,
			state.error and ui.text { state.error, tone = "danger", size = "small" },
			if #rows > 0
				then ui.column { grow = true, scroll = true, gap = "none", table.unpack(rows) }
				else empty_state {
					icon = "terminal",
					title = "No tasks",
					message = if docs and docs.root
						then "This project has no justfile, package.json scripts or Makefile."
						else "Open a project to see its commands.",
				},
		}
	end,
}
