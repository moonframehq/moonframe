-- Temporary plain text, private to the shell. One edit waits for a reply.
-- Keep typing into draft while it travels. Never replace a newer draft with
-- an older acknowledgement, or auto-submit a conflict as a full overwrite.
local icon_button = use "icon-button"
local note_door = use "note-door"
local segmented = use "segmented"

type Props = { accounts: boolean? }

type State = {
	open: boolean, name: string?, generation: string?, starting: boolean, owner: boolean,
	draft: string, confirmed: string, sent: string?, deferred: string?, restore: number?, revision: number, caret: number?,
	conflict: boolean, people: { any }, me: number?, notice: string?, copying: boolean,
	-- A guest's way in, until the host lets them in.
	door: any,
	-- Who asks the host to be let in, and who the next invitation is for.
	knocks: { any }, login: string, anyone: boolean,
}

local function ask(state: State, action: string, input: any?): { any }
	return { { to = "provider:chat", msg = { note = action, generation = state.generation, input = input } } }
end

local function answer_door(state: State, say: any): { any }
	return { { to = "provider:chat", msg = { note = "door", generation = state.generation, ask = say } } }
end

-- One sign-in under way: a second click asks nothing more.
local function start_sign_in(state: State): { any }
	state.door = { at = "starting", host = state.door.host, account = state.door.account }
	return answer_door(state, "sign_in")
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
			person.login and ui.icon { name = "badge-check", size = "small", tone = "success", tooltip = "Checked with GitHub" },
			person.login and ui.text { `@{person.login}`, size = "small", tone = "muted", truncate = true },
			ui.text { line, size = "small", tone = "muted", truncate = true },
			ui.spacer(),
			state.owner and not here and ui.button { "Remove", small = true, variant = "ghost", msg = { remove = person.id }, asks = `Remove {person.name} from this note?` },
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

-- Someone else opened an invitation made for one account.
local function knocks(state: State): any
	if #state.knocks == 0 then
		return nil
	end
	local cards: { any } = {}
	for _, knock in state.knocks do
		table.insert(cards, ui.column {
			key = tostring(knock.id), class = "shared-note-knock", gap = "small", shrink = false,
			ui.text { `{knock.name} wants to join`, size = "small", weight = "semibold", truncate = true },
			ui.row { align = "center", gap = "small", ui.icon { name = "badge-check", size = "small", tone = "success" }, ui.text { `@{knock.login} on GitHub`, size = "small", truncate = true } },
			ui.text { `Opened the invite you made for @{knock.invited}.`, size = "small", tone = "muted", wrap = true },
			ui.row {
				gap = "small", ui.spacer(),
				ui.button { "Decline", small = true, msg = { answer = knock.id, allow = false } },
				ui.button { "Let In", small = true, variant = "primary", msg = { answer = knock.id, allow = true }, asks = `Let @{knock.login} read and edit this note?` },
			},
		})
	end
	return ui.column { gap = "small", max_height = 260, scroll = true, table.unpack(cards) }
end

local function inviting(state: State, accounts: boolean?): any
	local label = if state.copying then "Making invitation…" else "Copy one-use invite"
	if not accounts then
		return ui.button { label, small = true, variant = "primary", disabled = state.copying, msg = { invite = state.generation }, asks = "Allow the first person with this link to read and edit this note?" }
	end
	local one = not state.anyone
	local ready = not one or string.match(state.login, "[%w]") ~= nil
	return ui.column {
		gap = "small",
		segmented { grow = true, small = true, selected = if one then "one" else "anyone", event = "invitees", options = { { id = "one", label = "One GitHub account" }, { id = "anyone", label = "Anyone with the link" } } },
		one and ui.input { id = "login", class = "shared-note-field", value = state.login, placeholder = "GitHub username", change = "login", submit = { invite = state.generation } },
		ui.text { if one then "A forwarded link won’t let anyone else in without your OK." else "The first person to open it gets in.", size = "small", tone = "muted", wrap = true },
		ui.button { label, small = true, variant = "primary", disabled = state.copying or not ready, msg = { invite = state.generation }, asks = if one then `Allow @{state.login} to read and edit this note?` else "Allow the first person with this link to read and edit this note?" },
	}
end

local function panel(state: State, accounts: boolean?): Element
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
			knocks(state),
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
			state.owner and inviting(state, accounts),
			ui.text { "Only names with a check were checked with GitHub. The note ends when the host leaves or after 12 hours.", tone = "muted", size = "small", wrap = true },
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
	props = { ["accounts"] = "the provider can check guests with GitHub" }, example = {},
	styles = {
		[".shared-note-panel"] = { padding = 10 },
		[".shared-note-field"] = { background = "background", border = true, border_color = "border", radius = 8, padding = { 8, 10 } },
		[".shared-note-knock"] = { background = "warning/10", radius = 8, padding = 10 },
	},
	init = function(): State
		return { open = false, starting = false, owner = false, draft = "", confirmed = "", revision = 0, conflict = false, people = {}, copying = false, knocks = {}, login = "", anyone = false }
	end,
	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		-- Cancelling the code leaves too: GitHub is still waiting for it.
		if msg == "door-close" or (type(msg) == "table" and msg.cancel and state.door) then
			if state.door == nil then
				return nil, nil
			end
			local leave = if state.generation then ask(state, "stop") else nil
			state.door, state.generation, state.starting = nil, nil, false
			state.notice = if leave then "You left before joining. To try again, ask for a new invite." else nil
			return state, leave
		elseif msg == "toggle" or msg == "close" then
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
		elseif state.door and msg.door and msg.generation == nil then
			if msg.door == "name" then
				local name = string.match(state.name or "", "^%s*(.-)%s*$")
				state.door = { at = "starting", host = state.door.host }
				return state, answer_door(state, { name = name })
			elseif msg.door == "knock" then
				return state, answer_door(state, "knock")
			end
			return state, start_sign_in(state)
		elseif msg.generation == state.generation and msg.door then
			local was = state.door or {}
			local told = msg.door
			if told.at == "open" then
				state.door = nil
				return state, nil
			end
			-- The host and the account invited are only said once.
			state.door = { at = told.at, host = told.host or was.host, account = told.account or was.account, code = told.code, login = told.login or was.login, why = told.why }
			if told.at == "welcome" and told.account then
				return state, start_sign_in(state)
			end
		elseif msg.generation == state.generation and msg.knock then
			table.insert(state.knocks, msg.knock)
		elseif msg.generation == state.generation and msg.knock_ended then
			for index, knock in state.knocks do
				if knock.id == msg.knock_ended then
					table.remove(state.knocks, index)
					break
				end
			end
		elseif msg.answer and state.owner then
			return state, { { to = "provider:chat", msg = { note = "admit", generation = state.generation, id = msg.answer, allow = msg.allow } } }
		elseif msg.remove and state.owner then
			return state, { { to = "provider:chat", msg = { note = "remove", generation = state.generation, id = msg.remove } } }
		elseif msg.msg == "login" then
			state.login = msg.value
		elseif msg.invitees then
			state.anyone = msg.invitees == "anyone"
		elseif msg.stop == state.generation or (msg.generation == state.generation and msg.ended) then
			local leave = if msg.stop then ask(state, "stop") else nil
			state.generation, state.me, state.sent, state.caret = nil, nil, nil, nil
			state.people, state.copying, state.starting, state.conflict = {}, false, false, false
			state.deferred, state.restore, state.confirmed = nil, nil, ""
			state.knocks = {}
			if state.door and state.door.at == "refused" then
				return state, leave
			end
			state.door = nil
			state.notice = if msg.stop then "Left the note." else "The connection ended. To rejoin, ask for a new invite."
			return state, leave
		elseif msg.invite == state.generation and state.owner and not state.copying then
			local login: string? = nil
			if props.accounts and not state.anyone then
				login = string.match(state.login, "^%s*@?(%S+)%s*$")
				if login == nil then
					state.notice = "Enter one GitHub username."
					return state, nil
				end
			end
			state.copying, state.notice = true, nil
			return state, { { to = "provider:chat", msg = { note = "invite", generation = state.generation, account = login } } }
		elseif msg.generation == state.generation and msg.copied ~= nil then
			state.copying = false
			state.notice = if msg.copied then "Private invite copied. Clipboard history may keep it." elseif msg.why then msg.why else "Could not copy an invite. Check the connection or participant limit."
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
	build = function(props: Props, state: State)
		local waiting = #state.knocks
		local popover = ui.popover {
			open = state.open and state.door == nil, dismiss = "close", side = "bottom", align = "end", width = 400, gap = 6,
			keys = { escape = "close" }, content = panel(state, props.accounts),
			if waiting > 0 then ui.button { `{waiting} waiting to join`, small = true, icon = "users", variant = "primary", msg = "toggle", tooltip = "Shared note" }
			elseif state.me ~= nil then ui.button { `{#state.people} here`, small = true, icon = "users", variant = "outline", msg = "toggle", tooltip = "Shared note" }
			else icon_button { icon = "users", size = "small", tooltip = "Shared note", active = state.open, msg = "toggle" },
		}
		return ui.row { gap = "none", align = "center", shrink = false, popover, state.door and note_door { door = state.door, name = state.name } }
	end,
}
