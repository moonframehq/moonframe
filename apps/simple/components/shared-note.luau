-- Temporary plain text, private to the shell. One edit waits for a reply.
-- Keep typing into draft while it travels. Never replace a newer draft with
-- an older acknowledgement, or auto-submit a conflict as a full overwrite.
local icon_button = use "icon-button"

type State = {
	open: boolean, name: string?, generation: string?, starting: boolean, owner: boolean,
	draft: string, confirmed: string, sent: string?, deferred: string?, restore: number?, revision: number, caret: number?,
	conflict: boolean, people: { any }, me: number?, notice: string?, copying: boolean,
}

local function ask(state: State, action: string, input: any?): { any }
	return { { to = "provider:chat", msg = { note = action, generation = state.generation, input = input } } }
end

local function flush(state: State, base: string): { any }?
	if state.sent or state.conflict then
		return nil
	end
	-- A remote edit may arrive while a large paste is being shortened.
	-- Remember the exact text that was on screen before that paste.
	if #state.draft > 8192 then
		state.deferred = state.deferred or base
		return nil
	end
	base = state.deferred or base
	state.deferred = nil
	if base == state.draft then
		state.draft, state.caret = state.confirmed, nil
		return nil
	end
	state.sent = state.draft
	return ask(state, "input", { kind = "edit", base = base, text = state.draft, caret = state.caret or #state.draft })
end

local function receive(state: State, frame: any): { any }?
	state.people, state.me = frame.people, frame.me
	if frame.text == nil then
		return nil
	end
	state.revision, state.confirmed = frame.revision, frame.text
	local sent = state.sent
	if frame.reply then
		state.sent = nil
		if frame.reply == "conflict" then
			state.conflict = true
		elseif sent and state.draft ~= sent then
			return flush(state, sent)
		elseif sent and (state.caret == nil or state.draft == frame.text) then
			-- Movement while the edit was in flight belongs to its new
			-- revision. Blur can always clear a cursor, even after a merge.
			for _, person in state.people do
				if person.id == state.me and person.caret ~= state.caret then
					state.draft = frame.text
					return ask(state, "input", { kind = "point", revision = state.revision, caret = state.caret })
				end
			end
		end
	end
	if not state.sent and not state.conflict and not state.deferred and state.draft ~= frame.text then
		state.draft = frame.text
		for _, person in state.people do
			if person.id == state.me then
				state.caret, state.restore = person.caret, person.caret
			end
		end
	end
	return nil
end

-- Carets are byte boundaries in the confirmed text. Keep each cursor
-- beside its name even when two people are typing at the same position.
local function roster(state: State): Element
	local rows: { any } = {}
	for _, person in state.people do
		local here = person.id == state.me
		local at = person.caret
		local line = ""
		if at and not here then
			local before = string.sub(state.confirmed, 1, at)
			local after = string.sub(state.confirmed, at + 1)
			local left = string.sub(before, utf8.offset(before, -16) or 1)
			local right = string.sub(after, 1, (utf8.offset(after, 17) or (#after + 1)) - 1)
			line = string.gsub(left .. "┃" .. right, "\n", " ")
		end
		table.insert(rows, ui.row {
			key = tostring(person.id), align = "center", gap = "small",
			ui.icon { name = "circle-user", size = "small", tone = if here then "muted" else "accent" },
			ui.text { `{person.name} · {if here then "you" elseif person.id == 0 then "host" else "#" .. tostring(person.id)}`, size = "small", weight = "semibold", truncate = true },
			ui.text { line, size = "small", tone = "muted", truncate = true },
		})
	end
	return ui.column { gap = "small", max_height = 155, scroll = true, table.unpack(rows) }
end

-- The field can be ahead of the roster. Only paint offsets that refer
-- to the exact version shown, keeping the named previews throughout.
local function cursors(state: State): { number }?
	if state.draft ~= state.confirmed then
		return nil
	end
	local positions: { number } = {}
	for _, person in state.people do
		if person.id ~= state.me and person.caret then
			table.insert(positions, person.caret)
		end
	end
	return if #positions > 0 then positions else nil
end

local function panel(state: State): Element
	local ready = state.me ~= nil
	return ui.column {
		class = "shared-note-panel", gap = "normal",
		ui.row {
			align = "center", gap = "small", ui.icon { name = "notebook-pen", size = "small" },
			ui.text { "Shared note", weight = "semibold" }, ui.spacer(),
			ready and ui.text { if state.conflict then "Review changes" elseif #state.draft > 8192 then "Too long" elseif state.sent then "Sending…" else "Live", size = "small", tone = "muted" },
			state.generation and ui.button { if not ready then "Cancel" elseif state.owner then "End for all" else "Leave", variant = "outline", small = true, msg = { stop = state.generation }, asks = "Leave this note? Copy any text you want to keep first." },
		},
		if ready then ui.column {
			gap = "small",
			roster(state),
			ui.input { id = `note-{state.generation}`, class = "shared-note-field", value = state.draft, multiline = true, rows = 7, placeholder = "Write together…", change = "type", select = "point", blur = "blur", caret = state.restore, remote_carets = cursors(state) },
			#state.draft > 8192 and ui.text { "Shorten your draft to 8 KiB to send it.", tone = "warning", size = "small" },
			state.conflict and ui.column {
				gap = "small",
				ui.text { "Another edit overlaps yours. Your draft is above. The live note now reads", size = "small", tone = "warning", wrap = true },
				ui.text { state.confirmed, lines = 3, wrap = true },
				ui.row {
					gap = "small",
					ui.button { "Use live text", small = true, msg = "accept" },
					ui.button { "Copy draft", small = true, copy = state.draft },
				},
			},
			state.owner and ui.button { if state.copying then "Making invitation…" else "Copy one-use invite", small = true, variant = "primary", disabled = state.copying, msg = { invite = state.generation }, asks = "Allow the first person with this link to read and edit this note?" },
			ui.text { "Names are unverified. The note ends when the host leaves or after 12 hours.", tone = "muted", size = "small", wrap = true },
		}
		elseif state.starting then ui.text { "Connecting securely…", tone = "muted" }
		else ui.column {
			gap = "small",
			ui.text { "Write together over an encrypted Sheprd relay. Only the note, display names and cursors are shared. Chats stay separate.", wrap = true, size = "small", tone = "muted" },
			ui.input { id = "display", class = "shared-note-field", value = state.name or "", placeholder = "Display name", change = "name" },
			ui.button { "Start blank note", variant = "primary", small = true, msg = "start", asks = "Start a temporary shared note with this display name?" },
			ui.divider(),
			ui.text { "Or paste an invite and press Enter to join", size = "small" },
			ui.input { id = "invite", class = "shared-note-field", secret = true, placeholder = "Private invitation", submit = "join" },
			state.draft ~= "" and ui.button { "Copy last draft", copy = state.draft, small = true },
		},
		state.notice and ui.text { state.notice, size = "small", tone = "muted", wrap = true },
	}
end

return component {
	title = "Shared Note", category = "Simple", icon = "notebook-pen", guarded = true,
	description = "Edit temporary text together with named cursors.",
	when = "Simple's shell only. No chat transcript or agent access.",
	props = {}, example = {},
	styles = {
		[".shared-note-panel"] = { padding = 10 },
		[".shared-note-field"] = { background = "background", border = true, border_color = "border", radius = 8, padding = { 8, 10 } },
	},
	init = function(): State
		return { open = false, starting = false, owner = false, draft = "", confirmed = "", revision = 0, conflict = false, people = {}, copying = false }
	end,
	update = function(state: State, msg: any): (State?, { any }?)
		if msg == "toggle" or msg == "close" then
			state.open = msg == "toggle" and not state.open
			if state.open and state.name == nil then
				return state, ask(state, "name")
			end
			if not state.open and state.me ~= nil then
				state.caret, state.restore = nil, nil
				return state, ask(state, "input", { kind = "point", revision = state.revision })
			end
		elseif type(msg) == "table" and msg.suggested and not state.name then
			state.name = msg.suggested
		elseif type(msg) == "table" and msg.msg == "name" then
			state.name = msg.value
		elseif state.open and not state.starting and not state.generation and (msg == "start" or (type(msg) == "table" and msg.msg == "join")) then
			state.owner = msg == "start"
			state.starting, state.notice = true, nil
			return state, { { to = "provider:chat", msg = { note = if state.owner then "start" else "join", name = state.name, link = if state.owner then nil else msg.value } } }
		elseif type(msg) ~= "table" then
			if msg == "accept" and state.conflict then
				state.conflict, state.draft, state.caret, state.restore = false, state.confirmed, nil, nil
			end
		elseif msg.opening and state.starting then
			state.generation = msg.opening
		elseif msg.failed and state.starting then
			state.starting, state.notice, state.generation = false, msg.failed, nil
		elseif not state.generation then
			return nil, nil
		elseif msg.stop == state.generation or (msg.generation == state.generation and msg.ended) then
			local leave = if msg.stop then ask(state, "stop") else nil
			state.generation, state.me, state.sent, state.caret = nil, nil, nil, nil
			state.people, state.copying, state.starting, state.conflict = {}, false, false, false
			state.deferred, state.restore, state.confirmed = nil, nil, ""
			state.notice = if msg.stop then "Left the note." else "The connection ended. To rejoin, ask for a new invite."
			return state, leave
		elseif msg.invite == state.generation and state.owner and not state.copying then
			state.copying, state.notice = true, nil
			return state, ask(state, "invite")
		elseif msg.generation == state.generation and msg.copied ~= nil then
			state.copying = false
			state.notice = if msg.copied then "Private invite copied. Clipboard history may keep it." else "Could not copy an invite. Check the connection or participant limit."
		elseif msg.generation == state.generation and msg.frame then
			if state.starting then
				state.starting, state.draft = false, ""
			end
			return state, receive(state, msg.frame)
		elseif state.me ~= nil and state.open and msg.msg == "type" then
			state.draft, state.caret, state.restore = msg.value, msg.caret or #msg.value, nil
			return state, flush(state, state.confirmed)
		elseif state.me ~= nil and state.open and (msg.msg == "point" or msg.msg == "blur") then
			if msg.msg == "point" and msg.value and msg.value ~= state.draft then
				return nil, nil
			end
			local pos = if msg.msg == "point" then msg.caret else nil
			if pos ~= state.caret then
				state.caret, state.restore = pos, nil
				if pos and (state.sent or state.draft ~= state.confirmed) then
					return state, nil
				end
				return state, ask(state, "input", { kind = "point", revision = state.revision, caret = pos })
			end
		end
		return state, nil
	end,
	build = function(_props: any, state: State)
		return ui.popover {
			open = state.open, dismiss = "close", side = "bottom", align = "end", width = 400, gap = 6,
			keys = { escape = "close" }, content = panel(state),
			if state.me ~= nil then ui.button { `{#state.people} here`, small = true, icon = "users", variant = "outline", msg = "toggle", tooltip = "Shared note" }
			else icon_button { icon = "users", size = "small", tooltip = "Shared note", active = state.open, msg = "toggle" },
		}
	end,
}
