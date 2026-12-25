-- Developer mode: git status, branch and worktrees, a bounded diff, ignored
-- files, dependency sizes and explicit Open actions for the folder Cabinet is
-- showing. Opt in: the shell mounts this mod (ui.mount "developer") only when
-- the user turns developer mode on, and sends it { view = "developer", path }
-- (or "close"). Until then no provider work happens; nothing polls.

local icon_button = use "icon-button"
local python_missing = use "cabinet-python-missing"

type State = {
	path: string,
	open: boolean,
	ignored: boolean,
	sizes: boolean,
}

local function letter_tone(letter: string): "warning" | "success" | "danger" | "muted"
	if letter == "M" then
		return "warning"
	elseif letter == "A" or letter == "R" or letter == "C" then
		return "success"
	elseif letter == "D" or letter == "U" then
		return "danger"
	end
	return "muted"
end

local function target(path: any): string?
	if type(path) == "string" and string.sub(path, 1, 1) == "/" then
		return path
	end
	return nil
end

local function inspect(path: string): any
	return { to = "provider:developer", msg = { inspect = path } }
end

local function line_tone(text: string): ("success" | "danger" | "accent")?
	local first = string.sub(text, 1, 1)
	if first == "+" then
		return "success"
	elseif first == "-" then
		return "danger"
	elseif first == "@" then
		return "accent"
	end
	return nil
end

local function diff_lines(text: string): { any }
	local rows = {}
	for line in string.gmatch(text .. "\n", "([^\n]*)\n") do
		if #rows >= 800 then
			break
		end
		table.insert(rows, ui.text { line, size = 11, tone = line_tone(line), style = { font = "mono" } })
	end
	return rows
end

local function section(title: string, ...: any)
	return ui.column {
		gap = "none",
		ui.row {
			style = { padding = { 10, 12, 4, 12 } },
			ui.text { title, size = 11, weight = "semibold", tone = "muted" },
		},
		...,
	}
end

local function file_row(file: any, selected: boolean)
	return ui.row {
		height = 26,
		align = "center",
		msg = { diff = file.path },
		to = "developer",
		style = { gap = 8, padding = { 0, 12 }, background = if selected then "secondary" else nil },
		ui.row { width = 14, ui.text { file.letter, size = 12, weight = "semibold", tone = letter_tone(file.letter) } },
		ui.row { grow = true, ui.text { file.path, size = 12, truncate = true } },
	}
end

local function open_row(path: string?): any
	if not path then
		return nil
	end
	return ui.row {
		gap = "small",
		padding = "small",
		ui.button { "Editor", icon = "square-pen", small = true, variant = "outline", msg = { open = { path = path, ["with"] = "editor" } } },
		ui.button { "Terminal", icon = "terminal", small = true, variant = "outline", msg = { open = { path = path, ["with"] = "terminal" } } },
		ui.button { "Reveal", icon = "folder-search", small = true, variant = "outline", msg = { open = { path = path, ["with"] = "reveal" } } },
	}
end

return mod {
	init = function(previous: State?, props: any?)
		local state: State = previous or { path = "", open = false, ignored = false, sizes = false }
		local path = target(props and props.path)
		if path then
			state.path = path
			state.open = true
			return state, inspect(path)
		end
		return state
	end,
	update = function(state: State, msg: any)
		if msg == "close" or (type(msg) == "table" and msg.view == "close") then
			state.open = false
			state.sizes = false
			return state, { { to = "provider:developer", msg = "clear" } }
		elseif type(msg) == "table" and msg.view == "developer" then
			local path = target(msg.path)
			if not path then
				return state
			end
			local changed = path ~= state.path
			state.path = path
			state.open = true
			if changed then
				state.sizes = false
			end
			return state, { inspect(path) }
		elseif not state.open then
			return state
		elseif msg == "refresh" then
			return state, { { to = "provider:developer", msg = "refresh" } }
		elseif msg == "toggle-ignored" then
			state.ignored = not state.ignored
			return state, { { to = "provider:developer", msg = { show_ignored = state.ignored } } }
		elseif msg == "sizes" then
			state.sizes = true
			return state, { { to = "provider:developer", msg = "sizes" } }
		elseif type(msg) == "table" and (msg.diff or msg.open) then
			return state, { { to = "provider:developer", msg = msg } }
		end
	end,
	view = function(state: State, app)
		local dev = app.developer
		if not state.open then
			return ui.column { height = 0 }
		end
		-- An optional provider: without Python 3 it ends, and its data goes.
		local run = app.providers and app.providers.developer
		if run and run.why ~= nil then
			return python_missing { feature = "Developer", reason = run.reason }
		end
		if not dev or dev.path ~= state.path then
			return ui.column {
				grow = true,
				justify = "center",
				align = "center",
				ui.text { "Reading repository…", size = "small", tone = "muted" },
			}
		end

		local header = ui.row {
			gap = "small",
			align = "center",
			padding = "small",
			border = "bottom",
			ui.icon { "git-branch", size = 16, tone = "accent" },
			ui.row {
				grow = true,
				ui.text {
					if dev.repo and dev.branch then (dev.branch.head or "HEAD") else "Developer",
					weight = "semibold",
					truncate = true,
				},
			},
			icon_button { icon = "refresh-cw", tooltip = "Refresh", size = "small", msg = "refresh", to = "developer" },
			icon_button { icon = "x", tooltip = "Close developer mode", size = "small", msg = "close", to = "developer" },
		}

		local size_rows = {}
		if dev.sizes then
			for _, row in dev.sizes do
				table.insert(size_rows, ui.row {
					height = 24,
					align = "center",
					style = { gap = 8, padding = { 0, 12 } },
					ui.row { width = 96, ui.text { row.name, size = 12, truncate = true } },
					ui.text { row.label .. (if row.partial then "+" else ""), size = 12, weight = "semibold" },
					ui.row { grow = true, ui.text { row.parent, size = 11, tone = "muted", truncate = true } },
				})
			end
			if #size_rows == 0 then
				table.insert(size_rows, ui.row { padding = "small", ui.text { "No dependency folders found.", size = "small", tone = "muted" } })
			end
		end

		if not dev.repo then
			return ui.column {
				grow = true,
				gap = "none",
				header,
				ui.column {
					padding = "normal",
					gap = "small",
					ui.text { dev.error or "This folder is not in a Git repository.", size = "small", tone = "muted" },
					ui.button { "Measure dependency folders", small = true, variant = "outline", msg = "sizes", to = "developer" },
				},
				if dev.sizes then section("DEPENDENCIES AND BUILD OUTPUT (review only)", table.unpack(size_rows)) else nil,
			}
		end

		local branch = dev.branch or {}
		local sync = ""
		if branch.upstream then
			sync = tostring(branch.upstream) .. "  ↑" .. tostring(branch.ahead or 0) .. " ↓" .. tostring(branch.behind or 0)
		end

		local files = {}
		local selected = dev.diff and dev.diff.path
		for _, file in dev.files do
			table.insert(files, file_row(file, file.path == selected))
		end
		if #files == 0 then
			table.insert(files, ui.row { padding = "normal", ui.text { "Working tree clean", size = "small", tone = "muted" } })
		end
		local more = if dev.total > #dev.files then ui.text { "+" .. tostring(dev.total - #dev.files) .. " more not shown", size = 11, tone = "muted", style = { padding = { 4, 12 } } } else nil

		local trees = {}
		for _, tree in dev.worktrees do
			table.insert(trees, ui.row {
				height = 24,
				align = "center",
				style = { gap = 8, padding = { 0, 12 } },
				ui.icon { if tree.current then "check" else "git-fork", size = 13, tone = if tree.current then "accent" else "muted" },
				ui.text { tree.branch or (if tree.detached then "detached " .. (tree.head or "") else "bare"), size = 12, weight = if tree.current then "semibold" else "normal" },
				ui.row { grow = true, ui.text { tree.path, size = 11, tone = "muted", truncate = true } },
			})
		end

		local diff = dev.diff
		local diff_view = nil
		if diff then
			local body
			if diff.error then
				body = ui.text { tostring(diff.error), size = "small", tone = "muted" }
			elseif diff.binary then
				body = ui.text { "Binary file: no preview.", size = "small", tone = "muted" }
			else
				body = ui.column { gap = "none", table.unpack(diff_lines(diff.text)) }
			end
			diff_view = section(
				"DIFF  " .. tostring(diff.path),
				ui.column { padding = "small", surface = "muted", style = { radius = 6, margin = { 0, 8 } }, body },
				if diff.truncated then ui.text { "Truncated: open in an editor for the rest.", size = 11, tone = "muted", style = { padding = { 4, 12 } } } else nil
			)
		end

		return ui.column {
			grow = true,
			gap = "none",
			header,
			ui.column {
				grow = true,
				scroll = true,
				gap = "none",
				ui.row {
					style = { padding = { 6, 12 } },
					ui.row { grow = true, ui.text { sync, size = 11, tone = "muted", truncate = true } },
					ui.text { tostring(dev.total) .. " changed", size = 11, tone = "muted" },
				},
				section("CHANGES", table.unpack(files)),
				more,
				diff_view,
				section("WORKTREES", table.unpack(trees)),
				ui.row {
					gap = "small",
					padding = "small",
					ui.button {
						if state.ignored then "Hide ignored" else "Show ignored",
						icon = if state.ignored then "eye-off" else "eye",
						small = true,
						variant = "outline",
						msg = "toggle-ignored",
						to = "developer",
					},
					ui.button { "Measure dependencies", icon = "hard-drive", small = true, variant = "outline", msg = "sizes", to = "developer" },
				},
				if dev.sizes then section("DEPENDENCIES AND BUILD OUTPUT (review only)", table.unpack(size_rows)) else nil,
				section("OPEN", open_row(dev.root or dev.path)),
			},
		}
	end,
}
