-- One project to work on: its files, an editor for the one picked, and a
-- shell in its folder. The `project-window` component mounts it, an instance
-- for each project, in the windows agents write.
--
-- It is a mod of Simple's own because it saves files: the `projects` provider
-- takes saves from it alone (providers/projects), and Moonframe lets only its
-- own controls drive it, so a window that places it can't write through it.
--
-- A file is saved with ⌘S and as the user leaves it (the chat, the shell,
-- another file), so what they typed is there for `cargo run` and the agent.
-- What the agent writes shows by itself; if both changed the file, the user
-- picks which one stays.

local file_tree = use "file-tree"
local code = use "code"
local icon_button = use "icon-button"

type Props = { path: string, file: string?, terminal: boolean? }

-- What the user typed in a file and is not saved yet, and the version of the
-- file it was made from.
type Draft = { text: string, base: string, sent: string?, error: string? }

type State = {
	path: string?,
	-- Its own part of `app.projects.views`: other windows have theirs.
	viewing: string?,
	file: string?,
	open: { [string]: boolean },
	shell: boolean,
	drafts: { [string]: Draft },
	-- Each file's own number, for the id of its field.
	fields: { [string]: number },
	last: number,
}

local PROJECTS = "provider:projects"

-- The grammar that colours a file, by its extension or its whole name.
local LANGUAGES: { [string]: string } = {
	bash = "bash",
	c = "c",
	cc = "cpp",
	cjs = "javascript",
	cpp = "cpp",
	css = "css",
	diff = "diff",
	go = "go",
	h = "c",
	hpp = "cpp",
	html = "html",
	java = "java",
	js = "javascript",
	json = "json",
	jsx = "tsx",
	lock = "toml",
	lua = "luau",
	luau = "luau",
	mjs = "javascript",
	patch = "diff",
	py = "python",
	rb = "ruby",
	rs = "rust",
	sh = "bash",
	sql = "sql",
	swift = "swift",
	toml = "toml",
	ts = "typescript",
	tsx = "tsx",
	yaml = "yaml",
	yml = "yaml",
	zsh = "bash",
}

local function language(path: string): string
	local extension = string.match(path, "%.([%w]+)$")
	return extension and LANGUAGES[string.lower(extension)] or "text"
end

local function open_list(open: { [string]: boolean }): string
	local paths = { "" }
	for path, shown in open do
		if shown then
			table.insert(paths, path)
		end
	end
	table.sort(paths)
	return table.concat(paths, "\n")
end

local function show(state: State, file: string?)
	state.file = file
	if file and not state.fields[file] then
		state.last += 1
		state.fields[file] = state.last
	end
end

local function look(state: State): { any }
	return { { to = PROJECTS, msg = { view = state.path, open = open_list(state.open), read = state.file or false, whole = true } } }
end

-- Sends the draft of `path`, if there is one, `over` whatever is there.
local function save(state: State, path: string?, over: boolean?): { any }
	local draft = path and state.drafts[path]
	if not draft then
		return {}
	end
	draft.sent = draft.text
	return { { to = PROJECTS, msg = { save = path, project = state.path, text = draft.text, version = draft.base, over = over == true } } }
end

local function saved(state: State, msg: any)
	local draft = state.drafts[msg.saved]
	if not draft then
		return
	end
	if not msg.ok then
		-- A conflict shows by itself, once the file's new version is read.
		draft.error = if msg.conflict then nil else msg.error or "Could not save"
	elseif draft.text == draft.sent then
		state.drafts[msg.saved] = nil
	else
		-- Typed on while it was being saved.
		draft.base = msg.version
		draft.error = nil
	end
end

local function bar(path: string, draft: Draft?, conflict: boolean): Element
	return ui.column {
		gap = "none",
		shrink = false,
		ui.row {
			class = "editor-bar",
			height = 34,
			align = "center",
			gap = "small",
			ui.text { path, size = "small", tone = "muted", truncate = true },
			ui.spacer(),
			if draft and draft.error
				then ui.text { draft.error, size = "small", tone = "danger", truncate = true, tooltip = draft.error }
				elseif draft and not conflict then ui.text { "Edited", size = "small", tone = "muted", tooltip = "⌘S saves; so does leaving the file" }
				else nil,
		},
		conflict and ui.row {
			class = "editor-conflict",
			align = "center",
			gap = "small",
			ui.text { "This file changed while you were editing it", size = "small", truncate = true },
			ui.spacer(),
			ui.button { "Use Theirs", small = true, variant = "ghost", msg = { theirs = path } },
			ui.button { "Keep Mine", small = true, variant = "outline", msg = { keep = path } },
		},
	}
end

local function editor(state: State, path: string, file: any): Element
	local draft = state.drafts[path] :: Draft?
	local reading = file ~= nil and file.path == path
	local conflict = draft ~= nil and reading and file.version ~= nil and file.version ~= draft.base
	local body: any
	if draft or (reading and file.text) then
		local text = if draft then draft.text else file.text
		body = ui.input {
			-- One field for each file, so undo never brings back another's text.
			id = `file-{state.fields[path] or 0}`,
			class = "editor",
			value = text,
			multiline = true,
			code = language(path),
			mono = true,
			grow = true,
			change = { edit = path, base = if draft then draft.base else file.version },
			blur = { leave = path },
			keys = { ["secondary-s"] = { save = path } },
		}
	elseif not reading then
		body = ui.column { grow = true }
	elseif file.missing or file.binary then
		body = ui.column {
			grow = true,
			align = "center",
			justify = "center",
			ui.text { if file.missing then "This file is gone" else "Not a text file", tone = "muted" },
		}
	else
		-- Too large, or not plain UTF-8: only to read.
		body = ui.column { grow = true, scroll = true, gap = "none", code { lines = file.lines, path = path, total = file.total } }
	end
	return ui.column { grow = true, gap = "none", bar(path, draft, conflict), body }
end

return mod<<State>> {
	title = "Project",
	-- It saves files: a window that places it may not message it.
	guarded = true,

	styles = {
		[".editor-bar"] = { padding = { 0, 14 }, border = "bottom", border_color = "border" },
		[".editor-conflict"] = { padding = { 6, 8, 6, 14 }, background = "warning/12", border = "bottom", border_color = "border" },
		[".editor"] = { border = "none", radius = 0, background = "background", shadow = "none", padding = 0 },
	},

	init = function(previous: any, props: Props?)
		local state = previous or {}
		state.open = state.open or {}
		state.drafts = state.drafts or {}
		state.fields = state.fields or {}
		state.last = state.last or 0
		state.shell = state.shell ~= false
		state.viewing = nil
		-- Loaded, not mounted: nothing to show.
		if props == nil or props.path == nil then
			return state
		end
		if state.path ~= props.path then
			state.path = props.path
			state.open = {}
			state.drafts = {}
			state.fields = {}
			show(state, props.file)
			-- Show where the first file is.
			local folder = string.match(props.file or "", "^(.+)/[^/]+$")
			while folder do
				state.open[folder] = true
				folder = string.match(folder, "^(.+)/[^/]+$")
			end
		end
		return state, look(state)
	end,

	update = function(state, msg)
		if msg == "look" then
			return state, look(state)
		elseif msg == "shell" then
			state.shell = not state.shell
		elseif type(msg) ~= "table" then
			return
		elseif msg.edit then
			local draft = state.drafts[msg.edit]
			if draft then
				draft.text = msg.value
				draft.error = nil
			else
				state.drafts[msg.edit] = ({ text = msg.value, base = msg.base } :: any) :: Draft
			end
		elseif msg.viewing then
			state.viewing = msg.viewing
		elseif msg.saved then
			saved(state, msg)
		elseif msg.save or msg.leave then
			return state, save(state, msg.save or msg.leave)
		elseif msg.keep then
			return state, save(state, msg.keep, true)
		elseif msg.theirs then
			state.drafts[msg.theirs] = nil
		elseif msg.toggle then
			state.open[msg.toggle] = not state.open[msg.toggle] or nil
			return state, look(state)
		elseif msg.pick and msg.pick ~= state.file then
			local sends = save(state, state.file)
			show(state, msg.pick)
			table.insert(sends, look(state)[1])
			return state, sends
		end
	end,

	view = function(state, app, props: Props?)
		local path = state.path
		if props == nil or path == nil then
			return ui.column { grow = true }
		end
		local views = app.projects and app.projects.views
		local current = views and state.viewing and views[state.viewing]
		if current and current.path ~= path then
			current = nil
		end
		-- Not a repository in a project folder, or not there yet.
		if current and current.unknown then
			return ui.column {
				grow = true,
				align = "center",
				justify = "center",
				ui.text { `{path} is not among your projects yet`, tone = "muted", wrap = true },
				ui.button { "Look Again", small = true, variant = "outline", msg = "look" },
			}
		end
		local marks = {}
		for _, line in (current and current.files) or {} do
			local status, changed = string.match(line, "^(%a)\t[^\t]*\t[^\t]*\t(.+)$")
			if status and changed then
				marks[changed] = status
			end
		end
		local terminal = props.terminal ~= false
		return ui.hsplit {
			id = "project",
			ui.pane {
				size = 210,
				min = 150,
				max = 420,
				fixed = true,
				gap = "none",
				ui.row {
					height = 34,
					shrink = false,
					align = "center",
					style = { padding = { 0, 6, 0, 14 } },
					ui.text { string.match(path, "([^/]+)/*$") or path, size = "small", weight = "semibold", truncate = true },
					ui.spacer(),
					terminal and icon_button { icon = "square-terminal", size = "small", tooltip = "Show or hide the shell", active = state.shell, msg = "shell" },
				},
				ui.column {
					grow = true,
					scroll = true,
					gap = "none",
					style = { padding = { 0, 6 } },
					current and file_tree { dirs = current.dirs, open = state.open, selected = state.file, marks = marks },
				},
			},
			ui.pane {
				min = 260,
				gap = "none",
				ui.vsplit {
					id = "work",
					ui.pane {
						min = 120,
						gap = "none",
						if state.file
							then editor(state, state.file, current and current.file)
							else ui.column { grow = true, align = "center", justify = "center", ui.text { "Pick a file", tone = "muted" } },
					},
					ui.pane {
						size = 220,
						min = 90,
						fixed = true,
						visible = terminal and state.shell,
						terminal and ui.terminal { id = "shell", cwd = path },
					},
				},
			},
		}
	end,
}
