-- Build, check, and screenshot Simple from a moonframe checkout, in a tab of
-- Simple's right panel.
--
-- Detects the active moonframe worktree from `simple/chats`, `app.chat`, and
-- `app.projects` (or lets you pick any discovered moonframe checkout). Never
-- runs commands automatically: every action is triggered by an explicit click.
-- Guarded so no other mod can press its buttons.

local dropdown = use "dropdown"
local icon_button = use "icon-button"
local loading = use "loading"

type Shell = { current: string?, folder: string? }

type State = {
	shell: Shell,
	-- User-selected moonframe checkout path, or nil to follow the active chat.
	picked: string?,
	picker_open: boolean,
	-- Which check's log drawer is expanded ("luau" | "size_sort" | "simple_tests").
	open_check: string?,
	dev_log_open: boolean,
	component: string,
	note: string?,
}

type Checkout = {
	path: string,
	branch: string,
	primary: boolean,
	active: boolean,
}

type CheckSpec = {
	id: "luau" | "size_sort" | "simple_tests",
	title: string,
	command: string,
}

local CLONE_COMMAND = "git clone https://github.com/moonframehq/moonframe ~/code/moonframe"
local AUTO_ID = "__auto__"

local CHECKS: { CheckSpec } = {
	{ id = "luau", title = "Check Luau", command = "just types apps/simple" },
	{ id = "size_sort", title = "Check Sizes & Sorting", command = "just check-file-size && just check-sorted" },
	{ id = "simple_tests", title = "Run Simple Tests", command = "Simple --check & just test-plugins" },
}

local function last_part(path: string): string
	return string.match(path, "([^/]+)/*$") or path
end

local function is_moonframe_name(name: string): boolean
	return string.lower(name) == "moonframe"
end

local function has_moonframe_segment(path: string): boolean
	local lower = string.lower(path)
	return string.find(lower, "/moonframe/", 1, true) ~= nil or string.match(lower, "/moonframe/*$") ~= nil
end

local function short_path(path: string): string
	local home = string.match(path, "^/Users/[^/]+(.*)$") or string.match(path, "^/home/[^/]+(.*)$")
	return if home then `~{home}` else path
end

local function valid_component(name: string): string?
	local trimmed = string.match(name, "^%s*(.-)%s*$") or ""
	if trimmed == "" or #trimmed > 64 or string.find(trimmed, "..", 1, true) ~= nil then
		return nil
	end
	if not string.match(trimmed, "^[%w][%w._-]*$") then
		return nil
	end
	return trimmed
end

local function format_duration(ms: number?): string?
	if ms == nil then
		return nil
	end
	if ms < 1000 then
		return `{math.floor(ms + 0.5)}ms`
	end
	local seconds = ms / 1000
	if seconds < 60 then
		return string.format("%.1fs", seconds)
	end
	local mins = math.floor(seconds / 60)
	local rem = math.floor(seconds % 60)
	return `{mins}m {rem}s`
end

-- Active chat's working folder, if known from `simple/chats` or `app.chat`.
local function active_folder(state: State, app: App): string?
	if state.shell.folder and state.shell.folder ~= "" then
		return state.shell.folder
	end
	local current = state.shell.current
	if not current then
		return nil
	end
	local chats: { any } = (app.chat and app.chat.chats) or {}
	for _, chat in chats do
		if chat.id == current and type(chat.cwd) == "string" and chat.cwd ~= "" then
			return chat.cwd
		end
	end
	return nil
end

-- Matches `cwd` to a checkout by exact path or nearest ancestor.
local function match_checkout(by_path: { [string]: Checkout }, cwd: string?): Checkout?
	if not cwd or cwd == "" then
		return nil
	end
	local path: string = cwd
	while path ~= "" do
		if by_path[path] then
			return by_path[path]
		end
		path = string.match(path, "^(.*)/[^/]*$") or ""
	end
	return nil
end

-- Collects all moonframe checkouts from `app.projects` and the active chat.
local function collect_checkouts(state: State, app: App): ({ Checkout }, Checkout?)
	local projects_data: any = app.projects
	local projects: { any } = (projects_data and projects_data.projects) or {}
	local list: { Checkout } = {}
	local by_path: { [string]: Checkout } = {}
	local listed_roots: { [string]: boolean } = {}

	local function add(path: string?, branch: string?, primary: boolean)
		if type(path) ~= "string" or path == "" or by_path[path] then
			return
		end
		local label = if type(branch) == "string" and branch ~= "" and branch ~= "HEAD"
			then branch
			else last_part(path)
		local entry: Checkout = { path = path, branch = label, primary = primary, active = false }
		by_path[path] = entry
		table.insert(list, entry)
	end

	for _, project in projects do
		local worktrees: { any } = project.worktrees or {}
		local root: string = if worktrees[1] and type(worktrees[1].path) == "string"
			then worktrees[1].path
			else project.path
		if type(root) ~= "string" or not is_moonframe_name(last_part(root)) then
			continue
		end
		add(project.path, project.branch, project.path == root)
		if listed_roots[root] then
			continue
		end
		listed_roots[root] = true
		for _, tree in worktrees do
			add(tree.path, tree.branch, tree.path == root)
		end
	end

	local cwd = active_folder(state, app)
	local active = match_checkout(by_path, cwd)
	if not active and cwd and has_moonframe_segment(cwd) then
		add(cwd, last_part(cwd), false)
		active = by_path[cwd]
	end
	if active then
		active.active = true
	end
	return list, active
end

local function status_badge(status: string?): Element?
	if status == "running" then
		return ui.badge { text = "Running", tone = "warning" }
	elseif status == "building" then
		return ui.badge { text = "Building…", tone = "warning" }
	elseif status == "passed" or status == "done" then
		return ui.badge { text = if status == "done" then "Captured" else "Passed", tone = "success" }
	elseif status == "failed" then
		return ui.badge { text = "Failed", tone = "danger" }
	elseif status == "stopped" then
		return ui.badge { text = "Stopped", tone = "muted" }
	end
	return nil
end

local function dev_badge(status: string?): Element
	if status == "running" then
		return ui.badge { text = "Running", tone = "success" }
	elseif status == "building" then
		return ui.badge { text = "Building…", tone = "warning" }
	elseif status == "failed" then
		return ui.badge { text = "Failed", tone = "danger" }
	end
	return ui.badge { text = "Stopped", tone = "muted" }
end

local function draw_empty(): Element
	return ui.column {
		class = "simple-dev-empty",
		grow = true,
		align = "center",
		justify = "center",
		gap = "normal",
		ui.icon { name = "hammer", size = "large", tone = "muted" },
		ui.text { "No moonframe checkout found", weight = "semibold" },
		ui.text {
			"Clone moonframe into ~/code/moonframe to launch an isolated dev Simple, run checks, and capture screenshots.",
			size = "small",
			tone = "muted",
			wrap = true,
		},
		ui.column {
			class = "simple-dev-clone",
			gap = "small",
			ui.text { CLONE_COMMAND, size = "small", class = "simple-dev-mono", wrap = true },
			ui.row {
				justify = "end",
				ui.button { "Copy git clone", icon = "copy", small = true, variant = "outline", copy = CLONE_COMMAND },
			},
		},
	}
end

local function draw_dev_section(state: State, selected: Checkout, provider: any, available: boolean): Element
	local dev = provider and provider.dev
	local same_cwd = dev ~= nil and dev.cwd == selected.path
	local active_dev = dev ~= nil and (dev.status == "running" or dev.status == "building")
	local busy_elsewhere = active_dev and not same_cwd
	local dev_status = if dev then dev.status else "stopped"
	local has_log = dev ~= nil and type(dev.log) == "string" and dev.log ~= ""
	local show_log = has_log and (state.dev_log_open or dev_status == "building" or dev_status == "failed")
	local subtitle = if dev_status == "running" and dev and dev.pid
		then `PID {dev.pid} · isolated profile (--dev)`
		elseif dev_status == "building" then "Building moonframe-app (release)…"
		else "Isolated profile & state · --dev"

	return ui.column {
		class = "simple-dev-card",
		gap = "small",
		shrink = false,
		ui.row {
			align = "center",
			gap = "small",
			ui.text { "Dev Simple", weight = "semibold" },
			ui.spacer(),
			dev_badge(dev_status),
		},
		ui.text { subtitle, size = "small", tone = "muted", truncate = true },
		busy_elsewhere and dev and ui.text {
			`Running for {last_part(dev.cwd)}`,
			size = "small",
			tone = "warning",
			truncate = true,
		},
		dev and dev.error and ui.text { dev.error, size = "small", tone = "danger", wrap = true },
		ui.row {
			gap = "small",
			align = "center",
			if active_dev
				then ui.button {
					"Stop Dev Simple",
					icon = "square",
					variant = "outline",
					small = true,
					msg = { stop_dev = true },
				}
				else ui.button {
					"Launch Dev Simple",
					icon = "play",
					variant = "primary",
					small = true,
					disabled = not available,
					msg = { launch_dev = selected.path },
				},
			ui.spacer(),
			has_log and ui.button {
				if show_log then "Hide Log" else "Log",
				icon = "terminal",
				variant = "ghost",
				small = true,
				msg = { toggle_dev_log = true },
			},
		},
		show_log and dev and ui.column {
			class = "simple-dev-log",
			max_height = 160,
			scroll = true,
			follow = true,
			ui.text { dev.log, size = "small", class = "simple-dev-mono", wrap = true },
		},
	}
end

local function draw_check_row(state: State, spec: CheckSpec, selected: Checkout, run: any, available: boolean): Element
	local for_here = run ~= nil and run.cwd == selected.path
	local shown = if for_here then run else nil
	local running = run ~= nil and run.status == "running"
	local open = shown ~= nil and state.open_check == spec.id
	local duration = if shown then format_duration(shown.duration_ms) else nil

	return ui.column {
		key = `check-{spec.id}`,
		gap = "none",
		shrink = false,
		ui.row {
			class = "simple-dev-check-row",
			align = "center",
			gap = "small",
			tooltip = spec.command,
			msg = if shown then { toggle_check = spec.id } else nil,
			ui.column {
				grow = true,
				gap = "none",
				ui.row {
					align = "center",
					gap = "small",
					ui.text { spec.title, weight = "medium", truncate = true },
					duration and ui.text { duration, size = "small", tone = "muted" },
				},
				ui.text { spec.command, size = "small", tone = "muted", truncate = true },
			},
			shown and status_badge(shown.status),
			if running
				then icon_button {
					icon = "square",
					size = "small",
					tooltip = `Stop {spec.title}`,
					msg = { stop_check = spec.id },
				}
				else icon_button {
					icon = "play",
					size = "small",
					tooltip = `Run {spec.command}`,
					disabled = not available,
					msg = { run_check = spec.id, cwd = selected.path },
				},
		},
		open and shown and ui.column {
			class = "simple-dev-log",
			max_height = 200,
			scroll = true,
			follow = true,
			ui.text {
				if shown.output and shown.output ~= ""
					then shown.output
					elseif running then "Running…"
					else "(no output)",
				size = "small",
				class = "simple-dev-mono",
				wrap = true,
			},
		},
	}
end

local function draw_checks_section(state: State, selected: Checkout, provider: any, available: boolean): Element
	local runs: { [string]: any } = (provider and provider.checks) or {}
	local rows: { Element } = {}
	for _, spec in CHECKS do
		table.insert(rows, draw_check_row(state, spec, selected, runs[spec.id], available))
	end
	return ui.column {
		class = "simple-dev-card",
		gap = "small",
		shrink = false,
		ui.text { "Checks", weight = "semibold" },
		ui.column { gap = "none", table.unpack(rows) },
	}
end

local function draw_screenshot_section(state: State, selected: Checkout, provider: any, available: boolean): Element
	local shot: any = provider and provider.shot
	local dev: any = provider and provider.dev
	local dev_here = dev ~= nil and dev.status == "running" and dev.cwd == selected.path and dev.pid ~= nil
	local capturing = shot ~= nil and shot.status == "running"
	local valid_comp = valid_component(state.component)
	local duration = if shot then format_duration(shot.duration_ms) else nil
	local shot_error: string? = if shot and type(shot.error) == "string" then shot.error else nil
	local shot_preview: string? = if shot and type(shot.preview) == "string" then shot.preview else nil
	local shot_path: string? = if shot and type(shot.path) == "string" then shot.path else nil

	return ui.column {
		class = "simple-dev-card",
		gap = "small",
		shrink = false,
		ui.row {
			align = "center",
			gap = "small",
			ui.text { "Screenshot", weight = "semibold" },
			duration and ui.text { duration, size = "small", tone = "muted" },
			ui.spacer(),
			shot and status_badge(shot.status),
		},
		ui.row {
			gap = "small",
			align = "center",
			ui.button {
				"Capture Window",
				icon = "camera",
				variant = "outline",
				small = true,
				disabled = not available or capturing,
				tooltip = if dev_here and dev
					then `just screenshot (Dev Simple PID {dev.pid})`
					else "just screenshot target/screenshot.png",
				msg = { shot_window = selected.path },
			},
		},
		ui.row {
			gap = "small",
			align = "center",
			ui.input {
				id = "simple-dev-component",
				grow = true,
				value = state.component,
				placeholder = "Component name (e.g. card)",
				change = { component_input = true },
				submit = { shot_component = selected.path },
			},
			ui.button {
				"Shot",
				icon = "camera",
				variant = "outline",
				small = true,
				disabled = not available or capturing or valid_comp == nil,
				tooltip = "just component-shot <name>",
				msg = { shot_component = selected.path },
			},
		},
		shot_error and ui.text { shot_error, size = "small", tone = "danger", wrap = true },
		shot_preview and ui.image {
			src = shot_preview,
			fit = "contain",
			height = 150,
			style = { radius = 6, background = "muted" },
		},
		shot_path and ui.row {
			class = "simple-dev-shot-path",
			align = "center",
			gap = "small",
			ui.text { short_path(shot_path), size = "small", tone = "muted", truncate = true, tooltip = shot_path },
			ui.spacer(),
			ui.button { "Copy Path", icon = "copy", small = true, variant = "ghost", copy = shot_path },
		},
	}
end

return mod<<State>> {
	region = "right",
	title = "Simple Dev",
	tab = { title = "Simple Dev", icon = "hammer" },
	guarded = true,
	subscribe = { "simple/chats" },

	styles = {
		[".simple-dev-root"] = { padding = { 10, 12, 16, 12 }, gap = 10 },
		[".simple-dev-empty"] = { padding = 20 },
		[".simple-dev-clone"] = { background = "muted", radius = 8, padding = 10 },
		[".simple-dev-mono"] = { font = "mono" },
		[".simple-dev-card"] = { background = "card", border = "all", border_color = "border", radius = 10, padding = 10 },
		[".simple-dev-check-row"] = { padding = { 6, 4 }, radius = 6 },
		[".simple-dev-check-row:hover"] = { background = "list-hover" },
		[".simple-dev-log"] = { background = "muted", radius = 6, padding = 8, margin = { 4, 0, 2, 0 } },
		[".simple-dev-shot-path"] = { background = "muted", radius = 6, padding = { 4, 8 } },
		[".simple-dev-warn"] = { background = "secondary", radius = 8, padding = 8 },
	},

	init = function(previous: any): State
		local state: State = {
			shell = {},
			picked = if type(previous) == "table" and type(previous.picked) == "string" then previous.picked else nil,
			picker_open = false,
			open_check = nil,
			dev_log_open = false,
			component = if type(previous) == "table" and type(previous.component) == "string"
				then previous.component
				else "",
			note = nil,
		}
		return state
	end,

	update = function(state, msg)
		if type(msg) ~= "table" then
			return state
		end
		if msg.topic == "simple/chats" then
			local value = msg.value or {}
			state.shell = {
				current = if type(value.current) == "string" then value.current else nil,
				folder = if type(value.folder) == "string" then value.folder else nil,
			}
			return state
		end
		if msg.picker ~= nil then
			state.picker_open = msg.picker == true
			return state
		end
		if msg.pick ~= nil then
			state.picker_open = false
			state.picked = if msg.pick == AUTO_ID then nil elseif type(msg.pick) == "string" then msg.pick else nil
			state.note = nil
			return state
		end
		if msg.toggle_dev_log then
			state.dev_log_open = not state.dev_log_open
			return state
		end
		if msg.toggle_check and type(msg.toggle_check) == "string" then
			state.open_check = if state.open_check == msg.toggle_check then nil else msg.toggle_check
			return state
		end
		if msg.component_input and type(msg.value) == "string" then
			state.component = msg.value
			state.note = nil
			return state
		end
		if msg.clear_error then
			state.note = nil
			return state, { send "provider:simple-dev" { action = "clear_error" } }
		end
		if type(msg.launch_dev) == "string" and msg.launch_dev ~= "" then
			state.note = nil
			state.dev_log_open = true
			return state, { send "provider:simple-dev" { action = "launch_dev", cwd = msg.launch_dev } }
		end
		if msg.stop_dev then
			return state, { send "provider:simple-dev" { action = "stop_dev" } }
		end
		if type(msg.run_check) == "string" and type(msg.cwd) == "string" and msg.cwd ~= "" then
			if msg.run_check ~= "luau" and msg.run_check ~= "size_sort" and msg.run_check ~= "simple_tests" then
				return state
			end
			state.note = nil
			state.open_check = msg.run_check
			return state, {
				send "provider:simple-dev" {
					action = "run_check",
					check = msg.run_check :: "luau" | "size_sort" | "simple_tests",
					cwd = msg.cwd,
				},
			}
		end
		if type(msg.stop_check) == "string" then
			if msg.stop_check ~= "luau" and msg.stop_check ~= "size_sort" and msg.stop_check ~= "simple_tests" then
				return state
			end
			return state, {
				send "provider:simple-dev" {
					action = "stop_check",
					check = msg.stop_check :: "luau" | "size_sort" | "simple_tests",
				},
			}
		end
		if type(msg.shot_window) == "string" and msg.shot_window ~= "" then
			state.note = nil
			return state, {
				send "provider:simple-dev" { action = "screenshot", cwd = msg.shot_window, mode = "window" },
			}
		end
		if type(msg.shot_component) == "string" and msg.shot_component ~= "" then
			local component = valid_component(state.component)
			if not component then
				state.note = "Enter a valid component name (letters, digits, '.', '_' or '-')."
				return state
			end
			state.note = nil
			return state, {
				send "provider:simple-dev" {
					action = "screenshot",
					cwd = msg.shot_component,
					mode = "component",
					component = component,
				},
			}
		end
		return state
	end,

	view = function(state, app)
		local checkouts, active = collect_checkouts(state, app)
		if #checkouts == 0 then
			if app.projects == nil then
				return loading { text = "Looking for moonframe checkouts…", block = true }
			end
			return draw_empty()
		end

		local selected: Checkout = checkouts[1]
		if state.picked then
			for _, item in checkouts do
				if item.path == state.picked then
					selected = item
					break
				end
			end
		elseif active then
			selected = active
		end

		local following = state.picked == nil and active ~= nil and selected.path == active.path
		local options: { any } = {}
		if active then
			table.insert(options, { id = AUTO_ID, label = `Active chat ({active.branch})`, icon = "sparkles" })
		end
		for _, item in checkouts do
			local suffix = if item.primary then "main" else last_part(item.path)
			table.insert(options, {
				id = item.path,
				label = if item.branch == suffix then item.branch else `{item.branch} ({suffix})`,
				icon = "git-branch",
			})
		end

		local provider: any = app["simple-dev"]
		local available = provider == nil or provider.available ~= false
		local err = state.note or (provider and provider.error)

		return ui.column {
			class = "simple-dev-root",
			grow = true,
			scroll = true,
			ui.column {
				gap = "small",
				shrink = false,
				ui.row {
					align = "center",
					gap = "small",
					ui.icon { name = "hammer", size = "small", tone = "accent" },
					ui.text { "Simple Dev", weight = "semibold" },
					ui.spacer(),
					following and ui.badge { text = "Active chat", tone = "accent" },
				},
				dropdown {
					open = state.picker_open,
					selected = if following then AUTO_ID else selected.path,
					value = selected.branch,
					icon = "git-branch",
					options = options,
					width = 280,
					toggle = { picker = not state.picker_open },
					dismiss = { picker = false },
				},
				ui.row {
					align = "center",
					gap = "small",
					ui.text {
						short_path(selected.path),
						size = "small",
						tone = "muted",
						truncate = true,
						tooltip = selected.path,
					},
					ui.spacer(),
					icon_button { icon = "copy", size = "small", tooltip = "Copy worktree path", copy = selected.path },
				},
			},
			not available and ui.row {
				class = "simple-dev-warn",
				shrink = false,
				ui.text {
					(provider and provider.reason) or "The simple-dev provider is unavailable.",
					size = "small",
					tone = "warning",
					wrap = true,
				},
			},
			err and ui.row {
				class = "simple-dev-warn",
				align = "center",
				gap = "small",
				shrink = false,
				ui.text { err, size = "small", tone = "danger", wrap = true },
				ui.spacer(),
				icon_button { icon = "x", size = "small", tooltip = "Dismiss", msg = { clear_error = true } },
			},
			draw_dev_section(state, selected, provider, available),
			draw_checks_section(state, selected, provider, available),
			draw_screenshot_section(state, selected, provider, available),
		}
	end,
}
