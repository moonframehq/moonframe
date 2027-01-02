-- A per-bookmark editor. Keep the Markdown in memory only, outside the
-- serialized state of the shell. Never render it as links or rich content.
type Editor = {
	chat: string, request: number, phase: string, base: string?,
	original: string, draft: string, problem: string?, discard: boolean?,
}

local function send(msg: any): { any }
	return { { to = "provider:chat", msg = msg } }
end

local function panel(editor: Editor, busy: boolean): Element
	local ready = editor.phase == "edit"
	local saving = editor.phase == "snapshot" or editor.phase == "save"
	local dirty = editor.draft ~= editor.original
	local long = #editor.draft > 32768
	return ui.column {
		gap = "normal",
		ui.row {
			align = "center", gap = "small",
			ui.text { "App Requirements", weight = "semibold" }, ui.spacer(),
			ui.text { "APP.md", tone = "muted", size = "small" },
		},
		ui.text { "Describe what this window should do. Your agent can read and update this file. Shared copies leave it out.", wrap = true, size = "small", tone = "muted" },
		if editor.base then ui.input {
			id = "requirements-" .. tostring(editor.request), class = "ui-bookmark-name",
			multiline = true, rows = 10, private = true, mono = true, focus = true,
			disabled = saving, value = editor.draft, change = "spec-text",
			placeholder = "Who uses this window? What should they be able to do?",
		} elseif not editor.problem then ui.text { "Opening…", tone = "muted" } else nil,
		long and ui.text { "Shorten the requirements to 32 KiB to save.", tone = "warning", size = "small", wrap = true },
		editor.problem and ui.text { editor.problem, tone = "danger", size = "small", wrap = true },
		if editor.discard then ui.row {
			ui.button { "Keep Editing", small = true, msg = "spec-keep" }, ui.spacer(),
			ui.button { "Discard Changes", small = true, variant = "danger", msg = "spec-discard" },
		} else ui.row {
			align = "center",
			ui.button { if dirty then "Cancel" else "Back", small = true, variant = "ghost", disabled = saving, msg = "spec-back" },
			ui.spacer(),
			ui.button {
				if saving then "Saving…" else "Save Requirements", small = true, variant = "primary", msg = "spec-save",
				disabled = not ready or busy or not dirty or long or not string.find(editor.draft, "%S"),
			},
		},
	}
end

local function session(): any
	local current: Editor? = nil
	local request = 0
	local function update(msg: any, props: any, open: boolean): { any }?
		if msg == "spec-open" and open and props.version and props.mod and not props.busy and not current then
			request += 1
			current = { chat = props.chat :: string, request = request, phase = "read", draft = "", original = "" }
			return send { read_app_spec = props.chat, id = request }
		end
		local editor = current
		if type(msg) == "table" and (msg.action == "read_app_spec" or msg.action == "write_app_spec") then
			if not editor or editor.chat ~= props.chat or msg.reply ~= editor.request then return {} end
			local reading = msg.action == "read_app_spec"
			if editor.phase ~= (if reading then "read" else "save") then return {} end
			if not msg.ok then
				editor.phase = if reading then "failed" else "edit"
				editor.problem = msg.error or "Could not access APP.md."
			elseif reading then
				editor.phase, editor.base = "edit", msg.base
				editor.draft, editor.original = msg.spec, msg.spec
			else
				current = nil
				return send { versions_of = props.chat }
			end
			return {}
		end
		if not editor or editor.chat ~= props.chat then return nil end
		if msg == "cancel" or msg == "close" or msg == "toggle" or msg == "spec-back" then
			if editor.phase == "save" or editor.phase == "snapshot" then return {} end
			if editor.draft ~= editor.original then
				editor.discard = true
				return {}
			end
			current = nil
			return if msg == "close" or msg == "toggle" then nil else {}
		elseif msg == "spec-discard" and editor.discard then
			current = nil
		elseif msg == "spec-keep" then
			editor.discard = false
		elseif type(msg) == "table" and msg.msg == "spec-text" and editor.phase == "edit" then
			editor.draft, editor.discard = msg.value or "", false
		elseif msg == "spec-save" and editor.phase == "edit" and not props.busy and editor.draft ~= editor.original then
			editor.phase, editor.problem = "snapshot", nil
			return { { to = "app:window-state", msg = {
				mod = props.mod, id = "shown", sketch = true, reply = { spec_snapshot = editor.request },
			} } }
		elseif type(msg) == "table" and msg.spec_snapshot == editor.request and editor.phase == "snapshot" then
			editor.phase = "save"
			return send {
				write_app_spec = props.chat, id = editor.request, base = editor.base, spec = editor.draft,
				state = msg.state, sketch = msg.sketch,
			}
		else
			return nil
		end
		return {}
	end
	return {
		update = update,
		view = function(props: any): Element?
			local editor = current
			if not editor or editor.chat ~= props.chat then return nil end
			return panel(editor, props.busy == true)
		end,
	}
end

return component {
	title = "App Requirements",
	category = "Simple",
	icon = "file-text",
	description = "Edit the requirements kept with each local window version.",
	when = "Simple's chat title menu only.",
	props = {},
	example = { shows = true },
	build = function(props: any): any
		if not props.shows then return session() end
		return panel({ chat = "a", request = 1, phase = "edit", base = "v1", original = "", draft = "# Trips\n\nCompare routes and remember stops." }, false)
	end,
}
