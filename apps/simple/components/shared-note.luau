-- Temporary plain text, private to the shell. One edit waits for a reply.
-- Keep typing into draft while it travels. Never replace a newer draft with
-- an older acknowledgement, or auto-submit a conflict as a full overwrite.
local icon_button = use "icon-button"

type Props = { window_height: number?, alternate: boolean?, groups: boolean?, chat: string?, blocked: string?, title: string? }
type Role = "view" | "chat" | "ask"
type Person = { id: number, name: string, role: Role?, caret: number? }
type Message = { id: number, name: string, author: number, text: string, delivery: string }
type State = {
	review: { id: number, chat: string }?, messages: { Message }?, agent: boolean, alternate: boolean,
	open: boolean, name: string?, generation: string?, starting: boolean, owner: boolean,
	draft: string, confirmed: string, sent: string?, deferred: string?, restore: number?, revision: number, caret: number?,
	conflict: boolean, people: { Person }, me: number?, notice: string?, copying: boolean,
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
	state.people, state.me, state.messages = frame.people, frame.me, frame.messages
	if state.messages then
		if frame.posted ~= nil then
			if frame.posted and state.draft == state.sent then
				state.draft = ""
			elseif not frame.posted then
				state.notice = "Message refused. Check your role and remove any invite links."
			end
			state.sent = nil
		end
		for _, person in state.people do
			if person.id == state.me and person.role ~= "ask" then
				state.agent = false
			end
		end
		return nil
	end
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

local function destination(raw: string, agent: boolean): (string, string)
	local prefix, text = string.match(raw, "^%s*@(%a+)%s+(.+)$")
	if prefix and text then
		local key = string.lower(prefix)
		if key == "agent" or key == "claude" then
			return "agent", text
		elseif key == "everyone" then
			return "everyone", text
		end
	end
	return if agent then "agent" else "everyone", raw
end

local function question(state: State, id: number): Message?
	for _, message in state.messages or {} do
		if message.id == id and message.delivery == "pending" then
			return message
		end
	end
	return nil
end

local function discussion(props: Props, state: State, available: number): Element
	local review = state.review
	if state.owner and review and review.chat == props.chat then
		local m = question(state, review.id)
		if m then
			return ui.column {
				gap = "normal",
				ui.text { `Forward #{m.author}’s question to {props.title or review.chat}?`, weight = "semibold", wrap = true },
				ui.column { max_height = 180, scroll = true, ui.text { m.text, wrap = true } },
				ui.text { "This sends a quoted question as your prompt. Automatic tool approvals are paused for this turn, and the answer stays in your local chat.", tone = "warning", wrap = true, size = "small" },
				ui.row {
					gap = "small",
					ui.button { "Cancel", small = true, msg = "back" },
					ui.button { "Send as my prompt", variant = "primary", small = true, msg = { forward = state.generation, chat = review.chat, message = review.id }, asks = "Forward this question using your local agent and tool permissions?" },
				},
			}
		end
	end
	local participants: { Element } = {}
	local canAsk, canChat = false, false
	for _, person in state.people do
		local id = person.id
		if id == state.me then
			canAsk, canChat = person.role == "ask", person.role ~= "view"
		end
		local controls: { Element } = {}
		if state.owner and id == 0 then
			table.insert(controls, ui.button { if state.copying then "Making invitation…" else "Copy one-use invite", small = true, disabled = state.copying, msg = { invite = state.generation }, asks = "Allow the first person with this invite to read recent messages and chat?" })
		elseif state.owner then
			for _, role in { "view", "chat", "ask" } do
				table.insert(controls, ui.button {
					if role == "view" then "View" elseif role == "chat" then "Chat" else "Ask",
					small = true, variant = if role == person.role then "primary" else "ghost",
					msg = { manage = state.generation, input = { kind = "set_role", person = id, role = role } },
				})
			end
			table.insert(controls, ui.button { "Remove", small = true, variant = "ghost", asks = `Disconnect #{id} and cancel their requests?`, msg = { manage = state.generation, input = { kind = "remove", person = id } } })
		end
		table.insert(participants, ui.row {
			key = tostring(id), align = "center", gap = "small",
			ui.text { `#{id} {person.name}{if id == state.me then " (you)" else ""}`, size = "small", truncate = true },
			ui.spacer(), if id == 0 then ui.text { "Host", size = "small", tone = "accent" } elseif not state.owner then ui.text { person.role or "", size = "small", tone = "muted" } else nil,
			table.unpack(controls),
		})
	end
	local rows: { Element } = {}
	local messages = state.messages or {}
	for i = #messages, 1, -1 do
		local m = messages[i]
		local pending = m.delivery == "pending"
		local label = if pending then "Awaiting host" elseif m.delivery == "submitted" then "Sent to local chat" elseif m.delivery == "declined" then "Declined" elseif m.delivery == "unavailable" then "Could not send" else "Everyone"
		table.insert(rows, ui.column {
			key = tostring(m.id), gap = "small",
			ui.row {
				align = "center", gap = "small",
				ui.text { `#{m.author} {m.name}`, size = "small", weight = "semibold", truncate = true },
				ui.spacer(), ui.text { label, size = "small", tone = if pending then "accent" else "muted" },
			},
			ui.text { m.text, wrap = true },
			state.owner and pending and ui.row {
				gap = "small", align = "center",
				ui.button { "Forward to agent", small = true, variant = "primary", disabled = not props.chat,
					msg = { review = state.generation, chat = props.chat, message = m.id },
					asks = `Send #{m.author}’s question as your prompt in {props.title or props.chat or "the selected chat"}? Your normal tool permissions apply. Replies stay private.\n\n{m.text}` },
				ui.button { "Decline", small = true, msg = { manage = state.generation, input = { kind = "decline", message = m.id } } },
			},
			ui.divider(),
		})
	end
	local to, text = destination(state.draft, state.agent)
	local blocked = (to == "agent" and not canAsk) or #text > 2048 or not string.find(text, "%S") or state.sent ~= nil
	return ui.column {
		gap = "small",
		ui.column { scroll = true, max_height = 115, gap = "small", table.unpack(participants) },
		state.owner and ui.text { "Invites allow chat and show recent messages. View is read-only. Ask adds questions for your approval. Names are unverified.", size = "small", tone = "muted", wrap = true },
		ui.divider(),
		if #rows == 0 then ui.text { "No messages yet. Everyone here can read questions too.", size = "small", tone = "muted", wrap = true }
		else ui.column { scroll = true, max_height = math.clamp(available - 340, 96, 208), gap = "small", table.unpack(rows) },
		if canChat then ui.column {
			gap = "small",
			ui.input { id = `group-{state.generation}`, class = "shared-note-field", value = state.draft, placeholder = "Message the group…", change = "compose", submit = "post" },
			ui.row {
				align = "center", gap = "small",
				canAsk and ui.button { "Everyone", small = true, variant = if to == "everyone" then "outline" else "ghost", msg = { target = "everyone" } },
				canAsk and ui.button { "Agent", small = true, variant = if to == "agent" then "outline" else "ghost", msg = { target = "agent" } },
				ui.spacer(), ui.button { if state.sent then "Sending…" elseif to == "agent" then "Request" else "Send", disabled = blocked, variant = "primary", small = true, msg = { msg = "post", generation = state.generation } },
			},
			ui.text { if #text > 2048 then "Shorten to 2 KiB." elseif not canAsk and to == "agent" then "Ask the host for Ask access." elseif state.owner and props.blocked then props.blocked elseif state.owner and not props.chat then "Select a connected local chat without a Live Link to forward." elseif state.owner then "Forward only trusted questions. Paste replies here to share." else "Only the host can forward a question to their agent.", tone = "muted", size = "small", wrap = true },
		} else ui.text { "You can read this room.", size = "small", tone = "muted" },
		ui.text { "Temporary · newest first · up to 32 messages or 8 KiB", tone = "muted", size = "small" },
	}
end

local function panel(props: Props, state: State): Element
	local ready = state.me ~= nil
	-- Reserve space for the title bar, popover gap and outside padding.
	local available = math.max(120, (props.window_height or 640) - 80)
	return ui.column {
		class = "shared-note-panel", gap = "normal", scroll = true, max_height = available,
		ui.row {
			align = "center", gap = "small", ui.icon { name = "notebook-pen", size = "small" },
			ui.text { if state.messages then "Group chat" elseif ready then "Shared note" else "Collaborate", weight = "semibold" }, ui.spacer(),
			ready and ui.text { if state.conflict then "Review changes" elseif #state.draft > 8192 then "Too long" elseif state.sent then "Sending…" else "Live", size = "small", tone = "muted" },
			state.generation and ui.button { if not ready then "Cancel" elseif state.owner then "End for all" else "Leave", variant = "outline", small = true, msg = { stop = state.generation }, asks = "Leave this room? Copy any text you want to keep first." },
		},
		state.notice and ui.text { state.notice, size = "small", tone = "muted", wrap = true },
		if state.messages then discussion(props, state, available) elseif ready then ui.column {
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
			ui.text { "Choose a temporary room on an encrypted Sheprd relay. Your private transcript stays separate.", wrap = true, size = "small", tone = "muted" },
			ui.input { id = "display", class = "shared-note-field", value = state.name or "", placeholder = "Display name", change = "name" },
			props.alternate and ui.button { if state.alternate then "Relay · Amsterdam first" else "Relay · San Francisco first", small = true, variant = "ghost", msg = "relay", tooltip = "Switch the preferred public relay for a new room" },
			props.groups and ui.button { "Start group chat", variant = "primary", small = true, msg = "group", asks = "Start a group chat with this display name? Everyone in the room can see recent messages." },
			ui.button { "Start blank note", variant = "primary", small = true, msg = "start", asks = "Start a temporary shared note with this display name?" },
			ui.divider(),
			ui.text { "Or paste an invite and press Enter to join", size = "small" },
			ui.input { id = "invite", class = "shared-note-field", secret = true, placeholder = "Private invitation", submit = "join" },
			state.draft ~= "" and ui.button { "Copy last draft", copy = state.draft, small = true },
		},
	}
end

return component {
	title = "Shared Note", category = "Simple", icon = "notebook-pen", guarded = true,
	description = "Start an encrypted group chat or edit a temporary note with named cursors.",
	when = "Only the host may forward a question to their selected chat.",
	props = { window_height = "window height in points", alternate = "can prefer the other public relay", groups = "group support", chat = "eligible local chat id", blocked = "why forwarding is blocked", title = "confirmation label" }, example = {},
	styles = {
		[".shared-note-panel"] = { padding = 10 },
		[".shared-note-field"] = { background = "background", border = true, border_color = "border", radius = 8, padding = { 8, 10 } },
	},
	init = function(): State
		return { open = false, agent = false, alternate = false, starting = false, owner = false, draft = "", confirmed = "", revision = 0, conflict = false, people = {}, copying = false }
	end,
	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		if msg == "toggle" or msg == "close" then
			state.review = nil
			state.open = msg == "toggle" and not state.open
			if state.open and state.name == nil then
				return state, ask(state, "name")
			end
			if not state.open and state.me ~= nil and not state.messages then
				state.caret, state.restore = nil, nil
				return state, ask(state, "input", { kind = "point", revision = state.revision })
			end
		elseif msg == "relay" and props.alternate and not state.generation then
			state.alternate = not state.alternate
		elseif type(msg) == "table" and msg.suggested and not state.name then
			state.name = msg.suggested
		elseif type(msg) == "table" and msg.msg == "name" then
			state.name = msg.value
		elseif state.open and not state.starting and not state.generation and (msg == "start" or (msg == "group" and props.groups) or (type(msg) == "table" and msg.msg == "join")) then
			state.owner = msg == "start" or msg == "group"
			state.starting, state.notice = true, nil
			return state, { { to = "provider:chat", msg = { note = if state.owner then msg else "join", name = state.name, alternate = state.alternate, link = if state.owner then nil else msg.value } } }
		elseif type(msg) ~= "table" then
			if msg == "back" then
				state.review = nil
			elseif msg == "accept" and state.conflict then
				state.conflict, state.draft, state.caret, state.restore = false, state.confirmed, nil, nil
			end
		elseif msg.opening and state.starting then
			state.generation = msg.opening
		elseif msg.failed and state.starting then
			state.starting, state.notice, state.generation = false, msg.failed, nil
		elseif not state.generation then
			return nil, nil
		elseif msg.generation == state.generation and state.starting and msg.invalid_invite then
			state.notice = "Paste the complete invite and check that its relay is configured."
		elseif msg.generation == state.generation and state.starting and msg.full then
			local notice = if state.owner then "Relay at capacity. Try again later." else "Relay at capacity. Retry this invite later."
			if props.alternate then
				notice ..= if state.owner then " Or switch relays." else " Or ask the host to start a room on the other relay."
			end
			state.notice = notice
		elseif msg.stop == state.generation or (msg.generation == state.generation and msg.ended) then
			local leave = if msg.stop then ask(state, "stop") else nil
			if msg.stop then
				state.notice = "Left the room."
			elseif state.starting then
				state.notice = state.notice or (if state.owner then "Could not start the room. Check your relay connection." else "Could not join. Check your connection and retry. If the invite was used, ask for a new one.")
			else
				state.notice = "The connection ended. To rejoin, ask for a new invite."
			end
			state.generation, state.me, state.sent, state.caret = nil, nil, nil, nil
			state.people, state.copying, state.starting, state.conflict = {}, false, false, false
			state.deferred, state.restore, state.confirmed = nil, nil, ""
			if state.messages then
				state.draft, state.messages, state.agent, state.review = "", nil, false, nil
			end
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
		elseif state.messages and state.open then
			if msg.msg == "compose" then
				state.draft = msg.value
			elseif msg.target then
				state.agent = msg.target == "agent"
			elseif msg.msg == "post" and not state.sent and (not msg.generation or msg.generation == state.generation) then
				local raw = msg.value or state.draft
				local to, text = destination(raw, state.agent)
				for _, person in state.people do
					if person.id == state.me and (person.role == "view" or (to == "agent" and person.role ~= "ask")) then
						return nil, nil
					end
				end
				if #text <= 2048 and string.find(text, "%S") then
					state.sent, state.draft, state.notice = raw, raw, nil
					return state, ask(state, "input", { kind = "post", to = to, text = text })
				end
			elseif state.owner and msg.manage == state.generation then
				return state, ask(state, "manage", msg.input)
			elseif state.owner and props.chat and props.chat == msg.chat and question(state, msg.message) then
				if msg.review == state.generation then
					state.review = { chat = props.chat, id = msg.message }
				elseif msg.forward == state.generation and state.review and state.review.chat == msg.chat and state.review.id == msg.message then
					state.review = nil
					return state, ask(state, "forward", { chat = msg.chat, message = msg.message })
				end
			end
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
		return ui.popover {
			open = state.open, dismiss = "close", side = "bottom", align = "end", width = 400, gap = 6,
			keys = { escape = "close" }, content = panel(props, state),
			if state.me ~= nil then ui.button { `{#state.people} here`, small = true, icon = "users", variant = "outline", msg = "toggle", tooltip = if props.groups then "Group chat or shared note" else "Shared note" }
			else icon_button { icon = "users", size = "small", tooltip = if props.groups then "Group chat or shared note" else "Shared note", active = state.open, msg = "toggle" },
		}
	end,
}
