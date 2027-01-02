-- "Export Mac App": makes a saved UI a Mac app to send, as a disk image. The
-- provider takes one version of the UI, checks it and opens a preview; only
-- what that preview showed can be saved. Any change here closes it.

local app_face = use "app-face"
local checkbox = use "checkbox"
local dialog = use "dialog"
local notice = use "notice"
local progress = use "progress"
local radio_group = use "radio-group"

type Props = { saved: string, name: string, updated: string, icon: string? }
type Part = { name: string, text: string, more: number? }
type State = {
	name: string,
	version: string,
	icon: any,
	color: string,
	picture: string?,
	pictured: boolean,
	symbols: boolean,
	values: string,
	-- The saved values are listed.
	reviewing: boolean,
	as_new: boolean,
	-- What is there already, and what the window had saved.
	review: any,
	-- What the provider says of the name and version it was last asked about.
	checked: any,
	-- The icon is being drawn, then the app tried.
	drawing: boolean,
	-- What the provider shows is of what is picked here now.
	tried: boolean,
	-- The save panel is open, for this preview.
	saving: string?,
	problem: string?,
	settled: string?,
}

local VALUES = {
	{ id = "built-in", label = "Use the app’s built-in values" },
	{ id = "saved", label = "Include saved values" },
}
-- The most of the sheet what is wrong takes.
local PROBLEMS = 115
-- What the notice of an export nobody saw the end of takes.
local UNSURE = 130
local PRIVATE = "Anyone with the app can read this UI’s code, which can hold names and rows written into it. Your chat and changes you have not saved stay here."
local FOUND: { [string]: string } = {
	image = "It is there: that export is done.",
	other = "The file there is not that export. It was left as it is.",
	unknown = "That place cannot be read now. Connect the disk and look again.",
}

local function chat(msg: any): any
	return { to = "provider:chat", msg = msg }
end

local function check(state: State): any
	return chat { app_title = state.name, version = state.version }
end

-- Something changed: what was previewed is not what would be saved.
local function changed(state: State, props: Props, also: any): (State, { any })
	local sends: { any } = {}
	if state.tried then
		table.insert(sends, chat { app_cancel = props.saved })
	end
	if also then
		table.insert(sends, also)
	end
	state.tried, state.drawing, state.saving, state.problem, state.settled = false, false, nil, nil, nil
	return state, sends
end

local function ready(state: State): boolean
	local checked = state.checked
	return state.review ~= nil
		and checked ~= nil
		and checked.title == state.name
		and checked.version == state.version
		and not checked.problem
		and not checked.version_problem
		and (not state.pictured or state.picture ~= nil)
end

local function file_name(name: string): string
	local clean = string.gsub(name, '[/\\:%c*?"<>|]', " ")
	local trimmed = string.match(clean, "^[%s%.]*(.-)[%s%.]*$") or ""
	return `{if trimmed == "" then "App" else trimmed}.dmg`
end

local function parts(list: { Part }, more: number?, height: number): Element
	local rows: { any } = {}
	if more then
		table.insert(rows, ui.text { `This UI has more saved values than fit here. {more} parts are not listed, and would be in the app too.`, size = "small", tone = "warning", wrap = true })
	end
	for _, part in list do
		table.insert(rows, ui.column {
			gap = "none",
			ui.text { part.name, size = "small", weight = "medium" },
			ui.text { part.text, class = "export-app-value", wrap = true },
			part.more and ui.text { `{part.more} more characters are not shown.`, size = "small", tone = "warning" },
		})
	end
	if #rows == 0 then
		rows = { ui.text { "This UI has no saved values.", size = "small", tone = "muted" } }
	end
	return ui.column { class = "export-app-values", height = height, shrink = false, scroll = true, table.unpack(rows) }
end

local function problems(list: { any }): Element
	local rows: { any } = { ui.text { "This UI cannot be an app yet", weight = "medium" } }
	for _, problem in list do
		table.insert(rows, ui.column {
			gap = "none",
			ui.text { problem.message, size = "small", tone = "danger", wrap = true },
			problem.at and ui.text { problem.at, class = "export-app-value" },
			problem.fix and ui.text { problem.fix, size = "small", tone = "muted", wrap = true },
		})
	end
	return ui.column { class = "export-app-problems", max_height = PROBLEMS, shrink = false, scroll = true, table.unpack(rows) }
end

return component {
	title = "Export App",
	category = "Simple",
	icon = "package",
	guarded = true,
	description = "A sheet that previews a saved UI as a Mac app, and saves it as a disk image.",
	when = "Saved UIs only, where `app.chat.mac_apps` is there. The parent hears `export-close`, and `exported` as one ends.",
	props = {
		["saved"] = "the saved UI's id",
		["name"] = "its name",
		["updated"] = "the revision listed as this opened",
		["icon"] = "the symbol it starts with",
	},
	styles = {
		[".export-app-choices"] = { gap = 12 },
		[".export-app-version"] = { background = "background", border = "all", border_color = "border", radius = 7, padding = { 4, 8 } },
		[".export-app-values"] = { background = "muted/40", border = "all", border_color = "border", radius = 8, padding = 10, gap = 10 },
		[".export-app-problems"] = { background = "danger/8", radius = 8, padding = 10, gap = 8 },
		[".export-app-value"] = { font = "mono", size = 11, color = "muted-foreground" },
	},
	example = { id = "example", saved = "saved-1", name = "Expenses", updated = "1", icon = "wallet" },

	init = function(_previous: State?, props: Props): (State, { any })
		local state: State = {
			name = props.name,
			version = "1.0",
			icon = props.icon or "app-window",
			color = "#2563eb",
			pictured = false,
			symbols = false,
			values = "built-in",
			reviewing = false,
			as_new = false,
			drawing = false,
			tried = false,
		} :: any
		return state, { chat { app_review = props.saved, updated = props.updated } }
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		local kind = if type(msg) == "table" then msg.msg else msg
		if type(msg) == "table" and msg.action then
			if msg.action == "app_title" then
				state.checked = msg
			elseif msg.action == "app_review" then
				if not msg.ok then
					state.problem = msg.error
					return state, nil
				end
				local first = state.review == nil
				state.review = msg
				if first then
					state.name, state.version = msg.title, msg.version
					state.pictured = msg.published ~= nil and msg.icon == nil
					state.icon, state.color = msg.icon or state.icon, msg.color or state.color
					return state, { check(state) }
				end
			elseif msg.action == "app_settle" then
				state.settled = if msg.ok then FOUND[msg.found] else msg.error
				return state, { chat { app_review = props.saved, updated = props.updated } }
			elseif not msg.ok then
				state.tried = state.tried and msg.action ~= "app_preview"
				state.problem = msg.error
			elseif msg.action == "app_export" then
				return state, {
					{ to = "parent", msg = "exported" },
					chat { app_review = props.saved, updated = props.updated },
				}
			end
			return state, nil
		elseif kind == "hide" then
			return state, { { to = "parent", msg = "export-close" } }
		elseif kind == "dismiss" then
			return state, { chat { app_cancel = props.saved }, { to = "parent", msg = "export-close" } }
		elseif kind == "stop" then
			return state, { chat { app_cancel = props.saved } }
		elseif kind == "name" then
			state.name = msg.value or ""
			return changed(state, props, check(state))
		elseif kind == "version" then
			state.version = msg.value or ""
			return changed(state, props, check(state))
		elseif kind == "symbols" then
			state.symbols = not state.symbols
		elseif kind == "picture" then
			return state, { { to = "app:pick", msg = { kind = "open", types = { "png", "jpg", "jpeg", "webp" }, prompt = "Use Picture", reply = { picture_picked = true } } } }
		elseif kind == "review" then
			state.reviewing = not state.reviewing
		elseif kind == "as-new" then
			-- The same app, but for who it is: what was previewed stands.
			state.as_new = not state.as_new
		elseif kind == "look" or kind == "retire" then
			state.settled = nil
			return state, { chat { app_settle = props.saved, retire = kind == "retire" } }
		elseif kind == "preview" then
			if state.drawing or not ready(state) then
				return nil, nil
			end
			state.drawing, state.tried, state.problem = true, false, nil
			state.reviewing, state.symbols = false, false
			local ask: any = { draw = true, reply = { drawn = true } }
			if state.picture then
				ask.picture = state.picture
			else
				ask.icon, ask.color = state.icon, state.color
			end
			return state, { { to = "app:launcher", msg = ask } }
		elseif type(msg) ~= "table" then
			return nil, nil
		elseif msg.symbol then
			state.icon, state.picture, state.pictured, state.symbols = msg.symbol, nil, false, false
			return changed(state, props)
		elseif msg.color then
			state.color, state.picture, state.pictured = msg.color, nil, false
			return changed(state, props)
		elseif msg.picture_picked then
			local path = msg.paths and msg.paths[1]
			if not path then
				return nil, nil
			end
			state.picture, state.pictured, state.symbols = path, false, false
			return changed(state, props)
		elseif msg.values then
			if msg.values == state.values then
				return nil, nil
			end
			state.values = msg.values
			return changed(state, props)
		elseif msg.drawn then
			-- Something changed while it was drawn: it is of no use.
			if not state.drawing then
				return nil, nil
			end
			state.drawing = false
			if not msg.ok then
				state.problem = msg.error or "The icon could not be drawn."
				return state, nil
			end
			state.tried = true
			return state, { chat {
				app_preview = props.saved,
				updated = props.updated,
				title = state.name,
				version = state.version,
				icon = if state.picture then nil else state.icon,
				color = if state.picture then nil else state.color,
				picture = msg.path,
				values = state.values,
			} }
		elseif msg.export then
			if state.saving then
				return nil, nil
			end
			state.saving = msg.export
			state.problem = nil
			return state, { { to = "app:pick", msg = { kind = "save", name = file_name(state.name), prompt = "Export", reply = { saving = msg.export } } } }
		elseif msg.saving then
			if state.saving ~= msg.saving then
				return nil, nil
			end
			state.saving = nil
			if not msg.path then
				return state, nil
			end
			return state, { chat { app_export = props.saved, approval = msg.saving, to = msg.path, as_new = state.as_new } }
		else
			return nil, nil
		end
		return state, nil
	end,

	build = function(props: Props, state: State, app: any)
		local all = app and app.chat and app.chat.mac_apps
		local live: any = all and all[props.saved] or {}
		local exporting = live.phase == "exporting"
		-- A preview of other choices says nothing of these.
		local phase = if state.tried or exporting or live.phase == "done" then live.phase else nil
		if live.unsure and phase ~= "done" and not exporting then
			phase = nil
		end
		local trying = state.drawing or phase == "trying"
		local there = state.review and state.review.published
		local checked: any = state.checked or {}
		local busy = exporting or state.saving ~= nil
		local below = if live.unsure then UNSURE elseif phase == "problems" then PROBLEMS + 10 elseif phase == "ready" then 90 elseif trying then 45 else 0
		local room: number = app and app.window and app.window.height or 560

		if exporting or phase == "done" then
			return dialog {
				open = true,
				title = if exporting then `Exporting “{state.name}”` else `“{state.name}” is ready to send`,
				dismiss = if exporting then "hide" else "dismiss",
				plain = true,
				hint = false,
				close = false,
				width = 460,
				buttons = {
					if exporting
						then { label = if live.stopping then "Stopping…" else "Stop", variant = "ghost", msg = "stop", disabled = live.stopping == true }
						else { label = "Done", variant = "primary", msg = "dismiss" },
				},
				if exporting
					then progress { busy = true, width = 420, label = live.step, detail = "" }
					else ui.column {
						gap = "small",
						ui.text { `Saved to {live.path}`, wrap = true },
						ui.text { `Version {state.version}, build {live.build}. To update it later, export this UI again and send the new file.`, size = "small", tone = "muted", wrap = true },
						ui.text { "It is not signed with an Apple Developer ID. On another Mac, macOS blocks it until it is allowed in System Settings > Privacy & Security.", size = "small", tone = "muted", wrap = true },
					},
			}
		end

		return dialog {
			open = true,
			title = "Export Mac App",
			dismiss = "dismiss",
			plain = true,
			hint = false,
			close = false,
			width = 460,
			buttons = {
				{ label = "Cancel", variant = "ghost", msg = "dismiss", disabled = state.saving ~= nil },
				{
					label = if trying then "Checking…" elseif phase == "ready" then "Preview Again" else "Preview",
					variant = if phase == "ready" then "outline" else "primary",
					msg = "preview",
					disabled = busy or trying or live.unsure ~= nil or not ready(state),
				},
				{
					label = "Export…",
					variant = if phase == "ready" then "primary" else "outline",
					msg = { export = live.approval or "" },
					disabled = busy or phase ~= "ready" or live.unsure ~= nil,
				},
			},
			-- The choices scroll in a short window; how it went stays in sight.
			ui.column {
				scroll = true,
				shrink = false,
				max_height = math.max(room - 210 - below, 120),
				ui.column {
					class = "export-app-choices",
					shrink = false,
					state.settled and ui.text { state.settled, size = "small", tone = "muted", wrap = true },
					app_face {
						name = state.name,
						icon = state.icon,
						color = state.color,
						picture = state.picture,
						pictured = state.pictured,
						symbols = state.symbols,
						submit = "preview",
						problem = checked.title == state.name and checked.problem or nil,
					},
					ui.row {
						align = "center",
						gap = "small",
						ui.text { "Version", size = "small", tone = "muted" },
						ui.input { id = "version", class = "export-app-version", width = 84, value = state.version, change = "version", submit = "preview", keys = { escape = "dismiss" } },
						state.review and ui.text { `Build {if state.as_new then 1 else state.review.build}`, size = "small", tone = "muted" },
					},
					checked.version == state.version and checked.version_problem and ui.text { checked.version_problem, size = "small", tone = "danger", wrap = true },
					radio_group { options = VALUES, selected = state.values, event = "values" },
					there and checkbox { checked = state.as_new, label = "Export as New App, with data of its own", msg = "as-new" },
					state.values == "saved" and ui.row { ui.button { if state.reviewing then "Hide the Saved Values" else "Look Through the Saved Values", icon = if state.reviewing then "chevron-down" else "chevron-right", small = true, variant = "ghost", msg = "review" } },
					state.values == "saved" and state.reviewing and state.review and parts(state.review.parts or {}, state.review.parts_more, math.clamp(room - 490, 70, 200)),
				},
			},
			ui.text { PRIVATE, size = "small", tone = "muted", wrap = true },
			live.unsure and notice {
				tone = "warning",
				title = "The last export may not be done",
				text = `Build {live.unsure.build}, to {live.unsure.path}. Simple cannot tell if it is there, and left any file there alone.`,
				ui.row {
					gap = "small",
					ui.button { "Look Again", small = true, variant = "outline", msg = "look" },
					ui.button { "Forget That Export", small = true, variant = "ghost", msg = "retire" },
				},
			},
			trying and progress { busy = true, width = 420, label = live.step or "Drawing the icon", detail = "" },
			phase == "problems" and problems(live.problems or {}),
			phase == "ready" and ui.text {
				if live.open
					then "The preview is open. Try it: what you change there is thrown away. Then export it."
					else "This is what will be exported. Any change here needs a new preview.",
				size = "small",
				wrap = true,
			},
			phase == "ready" and #(live.exercised or {}) > 0 and ui.text { "Simple made changes in a test copy, and they were still there when it opened again. Try the parts you care about in the preview.", size = "small", tone = "muted", wrap = true },
			phase == "ready" and #(live.left_out or {}) > 0 and ui.text { `Not in the app: {table.concat(live.left_out, ", ")}`, size = "small", tone = "warning", wrap = true },
			(state.problem or live.error) and ui.text { state.problem or live.error, size = "small", tone = "danger", wrap = true },
		}
	end,
}
