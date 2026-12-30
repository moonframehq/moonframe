-- Reusable one-click dev prompts in the status line under Simple's chat.
-- Clicking a shortcut puts its prompt into the active chat's message box via
-- `app:suggest` (`chats.suggest`); only the user sends it.
--
-- Closed, the popover builds an empty content node and reads no provider state,
-- so idle frames do zero work.

local icon_button = use "icon-button"

type Shortcut = {
	id: number,
	title: string,
	body: string,
}

type Mode = "list" | "add" | "edit"

type State = {
	shortcuts: { Shortcut },
	-- Kept true once seeded so deleting every shortcut does not resurrect defaults on reload.
	seeded: boolean,
	last: number,
	open: boolean,
	mode: Mode,
	editing_id: number?,
	draft_title: string,
	draft_body: string,
	form_error: string?,
	error: string?,
	-- Active chat: `shell/panel-chat` takes precedence over `simple/chats`.
	chat: string?,
	panel: string?,
	titles: { [string]: string },
}

-- Matches `app:suggest` host limits so every saved shortcut can be inserted.
local MAX_TITLE = 60
local MAX_BODY = 500
local MAX_BODY_LINES = 8

local DEFAULTS: { { title: string, body: string } } = {
	{
		title = "Commit",
		body = "Commit, push, and create a PR if one does not exist. If signing is unavailable, commit unsigned and push over HTTPS.",
	},
	{
		title = "Fix CI",
		body = "Check failing CI checks on the current PR, fix the root causes, commit, push, and verify until CI is green.",
	},
	{
		title = "Merge main",
		body = "Fetch origin/main, merge main into this branch, resolve any conflicts carefully, verify tests pass, commit, and push.",
	},
	{
		title = "Screenshots",
		body = "Capture light and dark screenshots of the changed UI and attach them to the PR.",
	},
	{
		title = "Code review",
		body = "Review the code produced so far in this worktree for bugs, edge cases, performance regressions, and missing tests. List each finding clearly so I can pick what to fix.",
	},
	{
		title = "Security review",
		body = "Review the code produced so far in this worktree for security issues: injection, path traversal, privilege escalation, untrusted input, and leaked data.",
	},
	{
		title = "Proceed",
		body = "Proceed with anything that is left to do.",
	},
	{
		title = "PR & CI status",
		body = "Check this branch's pull request, CI checks, and review comments, and summarize what needs attention.",
	},
	{
		title = "Interactive explainer",
		body = "Build a small interactive window beside this chat so I can step through how this works, toggle cases, and see what changed.",
	},
	{
		title = "Save to memory",
		body = "Save the key decisions, gotchas, and useful commands from this session to memory so future chats can reuse them.",
	},
	{
		title = "Anything uncommitted?",
		body = "Check if anything is still uncommitted in this worktree that should be committed and pushed to a follow-up PR.",
	},
	{
		title = "Test in VM",
		body = "Test our build and changes inside a clean virtual machine and report the results.",
	},
}

-- Characters `app:suggest` refuses because the user would not see them in the box.
local UNSEEN_RANGES: { { number } } = {
	{ 0x00AD, 0x00AD },
	{ 0x034F, 0x034F },
	{ 0x061C, 0x061C },
	{ 0x115F, 0x1160 },
	{ 0x17B4, 0x17B5 },
	{ 0x180B, 0x180F },
	{ 0x200B, 0x200F },
	{ 0x2028, 0x202E },
	{ 0x2060, 0x206F },
	{ 0x2800, 0x2800 },
	{ 0x3164, 0x3164 },
	{ 0xFE00, 0xFE0D },
	{ 0xFEFF, 0xFEFF },
	{ 0xFFA0, 0xFFA0 },
	{ 0xFFF0, 0xFFFB },
	{ 0x1BCA0, 0x1BCA3 },
	{ 0x1D173, 0x1D17A },
	{ 0xE0000, 0xE0FFF },
}

local function trim(text: string): string
	return string.match(text, "^%s*(.-)%s*$") or ""
end

local function normalize_newlines(text: string): string
	local normalized = string.gsub(text, "\r\n", "\n")
	return (string.gsub(normalized, "\r", "\n"))
end

local function char_count(text: string): number
	return utf8.len(text) or #text
end

local function line_count(text: string): number
	if text == "" then
		return 0
	end
	local _, breaks = string.gsub(text, "\n", "")
	return breaks + 1
end

local function is_unseen(code: number, allow_newline: boolean): boolean
	if (code < 32 and (not allow_newline or code ~= 10)) or (code >= 0x7F and code <= 0x9F) then
		return true
	end
	for _, range in UNSEEN_RANGES do
		if code >= range[1] and code <= range[2] then
			return true
		end
	end
	return false
end

local function check_text(raw: string, max_chars: number, max_lines: number, label: string): (string?, string?)
	local cleaned = trim(normalize_newlines(raw))
	if cleaned == "" then
		return nil, `{label} cannot be empty.`
	end
	local count = utf8.len(cleaned)
	if not count then
		return nil, `{label} must be valid UTF-8.`
	end
	if count > max_chars then
		return nil, `{label} can be at most {max_chars} characters ({count}/{max_chars}).`
	end
	if line_count(cleaned) > max_lines then
		return nil, `{label} can be at most {max_lines} {if max_lines == 1 then "line" else "lines"}.`
	end
	local allow_newline = max_lines > 1
	for _, code in utf8.codes(cleaned) do
		if is_unseen(code, allow_newline) then
			return nil, `{label} contains a control or invisible character that the chat box rejects.`
		end
	end
	return cleaned, nil
end

local function seed_defaults(start_id: number): ({ Shortcut }, number)
	local out: { Shortcut } = {}
	local next_id = start_id
	for _, item in DEFAULTS do
		next_id += 1
		table.insert(out, { id = next_id, title = item.title, body = item.body })
	end
	return out, next_id
end

local function sanitize_shortcuts(raw: any): ({ Shortcut }, number)
	local out: { Shortcut } = {}
	local max_id = 0
	local seen: { [number]: boolean } = {}
	for _, entry in raw do
		if type(entry) ~= "table" then
			continue
		end
		local title = if type(entry.title) == "string" then trim(entry.title) else ""
		local body = if type(entry.body) == "string" then trim(normalize_newlines(entry.body)) else ""
		if title == "" or body == "" then
			continue
		end
		local id = if type(entry.id) == "number" and entry.id >= 1 and entry.id == math.floor(entry.id) then entry.id else nil
		if not id or seen[id] then
			id = max_id + 1
		end
		seen[id] = true
		if id > max_id then
			max_id = id
		end
		table.insert(out, { id = id, title = title, body = body })
	end
	return out, max_id
end

local function find_index(shortcuts: { Shortcut }, id: any): number?
	for index, item in shortcuts do
		if item.id == id then
			return index
		end
	end
	return nil
end

local function same_titles(a: { [string]: string }, b: { [string]: string }): boolean
	for key, value in a do
		if b[key] ~= value then
			return false
		end
	end
	for key, value in b do
		if a[key] ~= value then
			return false
		end
	end
	return true
end

local function copy_titles(raw: any): { [string]: string }
	local out: { [string]: string } = {}
	if type(raw) ~= "table" then
		return out
	end
	for key, value in raw do
		if type(key) == "string" and type(value) == "string" then
			out[key] = value
		end
	end
	return out
end

local function reset_form(state: State)
	state.mode = "list"
	state.editing_id = nil
	state.draft_title = ""
	state.draft_body = ""
	state.form_error = nil
end

local function friendly_suggest_error(raw: any): string
	local text = if type(raw) == "string" then raw else ""
	if string.find(text, "chats.suggest", 1, true) or string.find(text, "did not allow", 1, true) then
		return 'Permission "chats.suggest" is off. Turn it on in Settings → Plugins (or capabilities.toml) to drop prompts into the chat box.'
	end
	if string.find(text, "no message box", 1, true) then
		return "No chat message box is open in this app."
	end
	if text ~= "" then
		return text
	end
	return "Could not insert the prompt into the chat box."
end

local function preview_line(body: string): string
	return (string.gsub(body, "\n+", " "))
end

-- Destination chat title for the popover footer; only called while the popover
-- is open. `app:suggest` always targets Simple's main chat (closing any app
-- panel over it), so show `state.chat` rather than `state.panel`.
local function active_chat_label(state: State, app: App): (string?, boolean)
	local active_id = state.chat
	if not active_id then
		return nil, false
	end
	local known = state.titles[active_id]
	if known and known ~= "" then
		return known, true
	end
	local chats = app.chat and app.chat.chats
	for _, chat in chats or {} do
		if chat.id == active_id then
			local title = chat.view and chat.view.title
			if type(title) == "string" and title ~= "" then
				return title, true
			end
			return nil, true
		end
	end
	return nil, true
end

local function shortcut_row(item: Shortcut): Element
	return ui.row {
		class = "prompt-shortcuts-row",
		key = `shortcut-{item.id}`,
		align = "center",
		shrink = false,
		ui.column {
			grow = true,
			gap = "none",
			msg = { pick = item.id },
			tooltip = item.body,
			ui.text { item.title, size = "small", weight = "medium", truncate = true },
			ui.text { preview_line(item.body), size = "small", tone = "muted", truncate = true },
		},
		ui.row {
			class = "prompt-shortcuts-actions",
			gap = "none",
			shrink = false,
			icon_button { icon = "pencil", size = "small", tooltip = `Edit {item.title}`, msg = { start_edit = item.id } },
			icon_button { icon = "trash-2", size = "small", tooltip = `Delete {item.title}`, msg = { delete = item.id } },
		},
	}
end

local function form_view(state: State): Element
	local is_edit = state.mode == "edit"
	local cleaned_body = trim(normalize_newlines(state.draft_body))
	local count = char_count(cleaned_body)
	local lines = line_count(cleaned_body)
	local over = count > MAX_BODY or lines > MAX_BODY_LINES
	local can_save = trim(state.draft_title) ~= "" and cleaned_body ~= "" and not over
	return ui.column {
		class = "prompt-shortcuts-panel",
		ui.row {
			align = "center",
			ui.row { grow = true, ui.text { if is_edit then "Edit shortcut" else "New shortcut", weight = "medium" } },
			icon_button { icon = "x", size = "small", tooltip = "Cancel", msg = "cancel_form" },
		},
		ui.input {
			id = "shortcut-title",
			value = state.draft_title,
			placeholder = "Title (e.g. Commit & PR)",
			focus = true,
			change = { field = "title" },
			keys = { escape = "cancel_form" },
		},
		ui.input {
			id = "shortcut-body",
			value = state.draft_body,
			placeholder = "Prompt text to drop into the chat box…",
			multiline = true,
			rows = 3,
			max_rows = 6,
			change = { field = "body" },
			submit = "save_form",
			keys = { escape = "cancel_form" },
		},
		ui.row {
			align = "center",
			gap = "small",
			ui.column {
				grow = true,
				ui.text {
					state.form_error or `Up to {MAX_BODY} chars, {MAX_BODY_LINES} lines`,
					size = "small",
					tone = if state.form_error then "danger" else "muted",
					wrap = true,
				},
			},
			ui.row {
				shrink = false,
				ui.text {
					`{count}/{MAX_BODY}`,
					size = "small",
					tone = if over then "danger" else "muted",
				},
			},
		},
		ui.row {
			justify = "end",
			gap = "small",
			ui.button { "Cancel", small = true, variant = "ghost", msg = "cancel_form" },
			ui.button {
				if is_edit then "Save" else "Add shortcut",
				small = true,
				variant = "primary",
				disabled = not can_save,
				msg = "save_form",
			},
		},
	}
end

local function list_view(state: State, app: App): Element
	local rows: { Element } = {}
	for _, item in state.shortcuts do
		table.insert(rows, shortcut_row(item))
	end
	local title, has_chat = active_chat_label(state, app)
	local leaving_app = state.panel ~= nil
	local foot = if has_chat and title
		then (if leaving_app then `Inserts into "{title}" (switches to chat) — you send` else `Inserts into "{title}" — you send`)
		elseif has_chat then (if leaving_app then "Inserts into main chat (switches to chat) — you send" else "Inserts into the active chat — you send")
		else (if leaving_app then "Switches to a new chat box — you send" else "No chat open — inserts into a new chat box")
	return ui.column {
		class = "prompt-shortcuts-panel",
		ui.row {
			align = "center",
			gap = "small",
			ui.row { grow = true, ui.text { "Prompt Shortcuts", weight = "medium" } },
			ui.button { "New", icon = "plus", small = true, variant = "ghost", msg = "start_add" },
		},
		state.error and ui.row {
			class = "prompt-shortcuts-error",
			align = "start",
			gap = "small",
			ui.column { grow = true, ui.text { state.error, size = "small", tone = "danger", wrap = true } },
			icon_button { icon = "x", size = "small", tooltip = "Dismiss", msg = "clear_error" },
		},
		if #rows == 0
			then ui.column {
				class = "prompt-shortcuts-empty",
				align = "center",
				gap = "small",
				ui.text { "No shortcuts yet.", size = "small", tone = "muted" },
				ui.row {
					gap = "small",
					ui.button { "Restore defaults", icon = "rotate-ccw", small = true, variant = "ghost", msg = "restore_defaults" },
					ui.button { "New shortcut", icon = "plus", small = true, variant = "primary", msg = "start_add" },
				},
			}
			else ui.column {
				gap = "none",
				max_height = 280,
				scroll = true,
				table.unpack(rows),
			},
		ui.text { foot, size = "small", tone = "muted", truncate = true },
	}
end

local function panel(state: State, app: App): Element
	if state.mode == "add" or state.mode == "edit" then
		return form_view(state)
	end
	return list_view(state, app)
end

return mod<<State>> {
	region = "status",
	title = "Prompt Shortcuts",
	order = 30,
	guarded = true,
	subscribe = { "simple/chats", "shell/panel-chat" },

	styles = {
		[".prompt-shortcuts-trigger"] = { padding = { 2, 6 }, gap = 5, radius = 6, color = "muted-foreground" },
		[".prompt-shortcuts-trigger:hover"] = { background = "list-hover", color = "foreground" },
		[".prompt-shortcuts-trigger:selected"] = { color = "foreground" },
		-- Reset from the status line's muted text color.
		[".prompt-shortcuts-panel"] = { gap = 8, padding = 2, color = "foreground" },
		[".prompt-shortcuts-row"] = { padding = { 5, 6 }, gap = 6, radius = 8 },
		[".prompt-shortcuts-row:hover"] = { background = "list-hover" },
		[".prompt-shortcuts-actions"] = { opacity = 0 },
		[".prompt-shortcuts-row:hover .prompt-shortcuts-actions"] = { opacity = 1 },
		[".prompt-shortcuts-error"] = { padding = { 8, 10 }, radius = 8, background = "danger/10", border = "all", border_color = "danger/30" },
		[".prompt-shortcuts-empty"] = { padding = { 16, 8 } },
	},

	init = function(previous: any): State
		local saved = if type(previous) == "table" then previous else {}
		local shortcuts: { Shortcut }
		local max_id = 0
		if type(saved.shortcuts) == "table" then
			shortcuts, max_id = sanitize_shortcuts(saved.shortcuts)
		elseif saved.seeded == true then
			shortcuts = {}
		else
			shortcuts, max_id = seed_defaults(0)
		end
		local last = if type(saved.last) == "number" and saved.last > max_id then math.floor(saved.last) else max_id
		local chat = if type(saved.chat) == "string" then saved.chat else nil
		local panel_chat = if type(saved.panel) == "string" then saved.panel else nil
		return {
			shortcuts = shortcuts,
			seeded = true,
			last = last,
			open = false,
			mode = "list",
			editing_id = nil,
			draft_title = "",
			draft_body = "",
			form_error = nil,
			error = nil,
			chat = chat,
			panel = panel_chat,
			titles = copy_titles(saved.titles),
		}
	end,

	update = function(state: State, msg: any): (State?, { any }?)
		if msg == "toggle" then
			state.open = not state.open
			state.error = nil
			if not state.open then
				reset_form(state)
			end
			return state, nil
		elseif msg == "close" then
			if not state.open then
				return nil, nil
			end
			state.open = false
			state.error = nil
			reset_form(state)
			return state, nil
		elseif msg == "clear_error" then
			state.error = nil
			return state, nil
		elseif msg == "start_add" then
			state.mode = "add"
			state.editing_id = nil
			state.draft_title = ""
			state.draft_body = ""
			state.form_error = nil
			state.error = nil
			return state, nil
		elseif msg == "cancel_form" then
			reset_form(state)
			return state, nil
		elseif msg == "restore_defaults" then
			local restored, next_id = seed_defaults(state.last)
			state.shortcuts = restored
			state.last = next_id
			state.error = nil
			reset_form(state)
			return state, nil
		elseif msg == "save_form" then
			local title, title_err = check_text(state.draft_title, MAX_TITLE, 1, "Title")
			if not title then
				state.form_error = title_err
				return state, nil
			end
			local body, body_err = check_text(state.draft_body, MAX_BODY, MAX_BODY_LINES, "Prompt")
			if not body then
				state.form_error = body_err
				return state, nil
			end
			if state.mode == "edit" and state.editing_id then
				local index = find_index(state.shortcuts, state.editing_id)
				if index then
					state.shortcuts[index].title = title
					state.shortcuts[index].body = body
				end
			else
				state.last += 1
				table.insert(state.shortcuts, { id = state.last, title = title, body = body })
			end
			reset_form(state)
			return state, nil
		elseif type(msg) ~= "table" then
			return nil, nil
		elseif msg.topic == "simple/chats" then
			local value = if type(msg.value) == "table" then msg.value else {}
			local chat = if type(value.current) == "string" then value.current else nil
			local titles = copy_titles(value.titles)
			if chat == state.chat and same_titles(titles, state.titles) then
				return nil, nil
			end
			state.chat = chat
			state.titles = titles
			return state, nil
		elseif msg.topic == "shell/panel-chat" then
			local panel_chat = if type(msg.value) == "string" then msg.value else nil
			if panel_chat == state.panel then
				return nil, nil
			end
			state.panel = panel_chat
			return state, nil
		elseif msg.field == "title" and type(msg.value) == "string" then
			state.draft_title = msg.value
			state.form_error = nil
			return state, nil
		elseif msg.field == "body" and type(msg.value) == "string" then
			state.draft_body = msg.value
			state.form_error = nil
			return state, nil
		elseif msg.start_edit then
			local index = find_index(state.shortcuts, msg.start_edit)
			if not index then
				return nil, nil
			end
			local item = state.shortcuts[index]
			state.mode = "edit"
			state.editing_id = item.id
			state.draft_title = item.title
			state.draft_body = item.body
			state.form_error = nil
			state.error = nil
			return state, nil
		elseif msg.delete then
			local index = find_index(state.shortcuts, msg.delete)
			if not index then
				return nil, nil
			end
			table.remove(state.shortcuts, index)
			if state.editing_id == msg.delete then
				reset_form(state)
			end
			return state, nil
		elseif msg.pick then
			local index = find_index(state.shortcuts, msg.pick)
			if not index then
				return nil, nil
			end
			local item = state.shortcuts[index]
			local body, body_err = check_text(item.body, MAX_BODY, MAX_BODY_LINES, "Prompt")
			if not body then
				state.error = body_err
				return state, nil
			end
			state.error = nil
			return state, { { to = "app:suggest", msg = { text = body, reply = { suggested = item.id } } } }
		elseif msg.suggested ~= nil then
			if msg.ok then
				state.open = false
				state.error = nil
				reset_form(state)
			else
				state.open = true
				state.error = friendly_suggest_error(msg.error)
			end
			return state, nil
		end
		return nil, nil
	end,

	view = function(state: State, app: App)
		local function trigger(...: any): Element
			return ui.row {
				class = "prompt-shortcuts-trigger",
				selected = state.open,
				align = "center",
				shrink = false,
				msg = "toggle",
				tooltip = if state.open then nil else "Prompt Shortcuts",
				accessibility_label = "Prompt Shortcuts",
				ui.icon { name = "zap", size = "small" },
				...,
			}
		end
		return ui.popover {
			open = state.open,
			dismiss = "close",
			side = "top",
			align = "start",
			width = 360,
			-- Closed, build nothing and read no providers so idle redraws stay zero.
			content = if state.open then panel(state, app) else ui.row {},
			ui.row { fit = "one", trigger(ui.text { "Shortcuts", size = "small" }), trigger() },
		}
	end,
}
