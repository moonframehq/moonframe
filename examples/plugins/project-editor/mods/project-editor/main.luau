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

type Props = { path: string, file: string?, terminal: boolean? }

-- What the user typed in a file and is not saved yet, and the version of the
-- file it was made from.
-- `sent` is what the save under way holds, `saving` its number. A file has
-- one save under way at a time; `again` asks for another after it, `over`
-- whatever is there.
type Draft = { text: string, base: string, sent: string?, saving: number?, again: boolean?, over: boolean?, error: string? }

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
	-- Saves sent.
	saves: number,
}

local PROJECTS = "provider:projects"

local BRIEF = [==[- `use "project-window"`: { id, path = "/abs/folder", file? = "src/main.rs", terminal? }. Files, a code editor and a shell. They can type in the files, which are saved as they leave one, so read a file again before you change it. Your own changes to the files show by themselves. The folder must be a git repository directly in one of ~/code, ~/dev, ~/src, ~/Projects or ~/work: put new projects in the first that exists (else make ~/code), and create it before you write the window. Use `tab = { title = "Code", icon = "code", props = { chat = "right", width = 380 } }`. To put the shell in a pane of its own, pass `terminal = false` and `ui.terminal { id = "shell", cwd = "/abs/folder" }` in a pane.]==]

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
	if draft.saving then
		-- Its version is not known before that one's answer.
		draft.again = true
		draft.over = draft.over or over == true
		return {}
	end
	state.saves += 1
	draft.saving = state.saves
	draft.sent = draft.text
	draft.again = nil
	draft.over = nil
	return { { to = PROJECTS, msg = { save = path, id = draft.saving, project = state.path, text = draft.text, version = draft.base, over = over == true } } }
end

-- What came of a save, and the one asked for meanwhile.
local function saved(state: State, msg: any): { any }
	local draft = state.drafts[msg.saved]
	if not draft or draft.saving ~= msg.id then
		return {}
	end
	draft.saving = nil
	draft.error = nil
	if msg.ok then
		if draft.text == draft.sent then
			state.drafts[msg.saved] = nil
			return {}
		end
		-- Typed on while it was being saved.
		draft.base = msg.version
	elseif not msg.conflict then
		draft.error = msg.error or "Could not save"
	end
	-- A conflict shows by itself, once the file's new version is read: only
	-- the user saves over it.
	if draft.again and (msg.ok or draft.over) then
		return save(state, msg.saved, draft.over)
	end
	draft.again = nil
	return {}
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
		local code = use "code"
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
		state.saves = state.saves or 0
		for _, draft in state.drafts do
			-- Whoever was to answer may be gone.
			draft.saving = nil
			draft.again = nil
		end
		state.shell = state.shell ~= false
		state.viewing = nil
		-- Loaded, not mounted: nothing to show; tell new chats how to place it.
		if props == nil then
			return state, { { to = "app:brief", msg = { text = BRIEF, window = true } } }
		end
		if props.path == nil then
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
			return state, saved(state, msg)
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
		-- Too many projects shown since, or the provider started again.
		if app.projects and state.viewing and not (views and views[state.viewing]) then
			return ui.column {
				grow = true,
				align = "center",
				justify = "center",
				ui.text { "This project was not looked at for a while", tone = "muted", wrap = true },
				ui.button { "Show It Again", small = true, variant = "outline", msg = "look" },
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
		local file_tree = use "file-tree"
		local icon_button = use "icon-button"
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
