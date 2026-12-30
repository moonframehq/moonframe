local channel_header = use "channel-header"
local composer = use "composer"
local message_row = use "message-row"
local reaction_bar = use "reaction-bar"
local search_field = use "search-field"
local thread_panel = use "thread-panel"
local model: any = use "messaging-model" {}

local PAGE = 12

local function controls(ctx: any, state: any, row: any, count: number, bubble: boolean): Element
	local canReact = model.allowed(ctx, "react")
	local picker = canReact and state.picking == row.id
	local reactions: { any } = {}
	local choices: { Element } = {}
	local labels: { Element } = {}
	for _, emoji in model.emoji do
		local value = row.reactions[emoji]
		local toggle = { epoch = state.epoch, message = row.id, emoji = emoji }
		if value and not canReact then
			table.insert(labels, ui.text { `{emoji} {math.abs(value)}`, size = "small" })
		elseif value then
			table.insert(reactions, {
				emoji = emoji, count = math.abs(value), mine = value < 0, msg = toggle,
				tooltip = if value < 0 then `Remove reaction {emoji}` else `React {emoji}`,
			})
		end
		if picker then
			table.insert(choices, ui.button { emoji, small = true, variant = "ghost", msg = toggle })
		end
	end
	local label = if count == 1 then "1 reply" elseif count > 1 then `{count} replies` else "Reply"
	local right = ctx.room.kind == "dm" and row.mine
	local drafts = state.drafts[ctx.room.id]
	return ui.row {
		align = "center", wrap = true, gap = "small", justify = if right then "end" else "start",
		row.mine and not (bubble and (row.state == "failed" or row.state == "pending")) and ui.text {
			if ctx.connected then model.delivery[row.state] or "Status unknown" else "Local only",
			tone = if row.state == "failed" then "danger" else "muted", size = "small",
		},
		if canReact then reaction_bar {
			reactions = reactions, size = "small",
			add_reaction = { epoch = state.epoch, message = row.id, pick = true }, picker_open = picker,
		} elseif #labels > 0 then ui.row { gap = "small", table.unpack(labels) } else nil,
		picker and ui.row { gap = "none", table.unpack(choices) },
		not state.root and drafts and drafts[row.id] and ui.text { "Reply draft", size = "small", tone = "muted" },
		not state.root and (count > 0 or model.allowed(ctx, "send") or row.reply_to ~= nil) and ui.button {
			if row.reply_to then "View thread" else label, icon = "reply", small = true, variant = "ghost",
			msg = { epoch = state.epoch, message = row.id, thread = true },
		},
	}
end

local function message(ctx: any, state: any, row: any, count: number): Element
	-- Both kit components split double newlines into nodes. Keep paste-heavy
	-- messages bounded even when every line is its own paragraph.
	local _, paragraphs = string.gsub(row.text, "\n\n", "")
	local bubble = ctx.kit == true and ctx.room.kind == "dm" and paragraphs <= 24
	local actions = controls(ctx, state, row, count, bubble)
	if bubble then
		local bubbles = use "message-thread"
		return ui.column {
			shrink = false, gap = "none", class = "messaging-direct",
			bubbles {
				messages = { { id = "bubble", mine = row.mine, text = row.text, time = row.time, state = row.state } },
				pending = "Pending with provider",
			},
			actions,
		}
	end
	return message_row {
		author = row.author, time = row.time, markdown = false,
		body = if paragraphs <= 24 then row.text else nil,
		paragraphs > 24 and ui.text { row.text, wrap = true },
		actions,
	}
end

local function matches(row: any, query: string): boolean
	return query == "" or string.find(string.lower(row.text), query, 1, true) ~= nil
		or string.find(string.lower(row.author), query, 1, true) ~= nil
end

-- Page backwards from the latest message. Searches include individual
-- replies, even those whose parent is on another page.
local function history(ctx: any, state: any): any
	local query = if state.root then "" else string.lower(state.find)
	local visible: { any } = {}
	local counts: { [string]: number } = {}
	for _, row in ctx.room.messages do
		if row.reply_to then counts[row.reply_to] = (counts[row.reply_to] or 0) + 1 end
		if state.root and row.reply_to ~= state.root then continue end
		if not state.root and query == "" and row.reply_to then continue end
		if matches(row, query) then table.insert(visible, row) end
	end
	local total = #visible
	local last = total - math.min(math.max(0, math.ceil(total / PAGE) - 1), state.page) * PAGE
	local first = math.max(1, last - PAGE + 1)
	local rows: { Element } = {}
	for i = first, last do
		local row = visible[i]
		table.insert(rows, message(ctx, state, row, counts[row.id] or 0))
	end
	local pager = total > PAGE and ui.row {
		align = "center", gap = "small", shrink = false,
		ui.button { "Older", small = true, variant = "ghost", disabled = first == 1, msg = { epoch = state.epoch, page = 1 } },
		ui.text { `{first}–{last} of {total}`, size = "small", tone = "muted" },
		ui.button { "Newer", small = true, variant = "ghost", disabled = last == total, msg = { epoch = state.epoch, page = -1 } },
	}
	return { rows = rows, total = total, pager = pager }
end

local function compose(ctx: any, state: any): Element
	local value = model.draft(state)
	local canSend = model.allowed(ctx, "send")
	local reason = if state.tooLong then "Shorten the message to 4096 bytes to save this draft."
		elseif not canSend then (if ctx.online then "Read-only snapshot" else "Offline · sending disabled")
		else state.notice
	local target = if state.root then "Reply to " .. ctx.parent.author
		elseif ctx.room.kind == "dm" then "Message " .. ctx.room.name else "Message #" .. ctx.room.name
	return ui.column {
		shrink = false, gap = "small", class = "messaging-compose",
		reason and ui.text { reason, wrap = true, tone = if state.tooLong then "danger" else "muted", size = "small" },
		(canSend or value ~= "") and composer {
			id = `messaging-draft-{state.epoch}`, value = value, multiline = true, disabled = not canSend,
			placeholder = target, change = { draft = true, epoch = state.epoch },
			trailing = ui.button {
				if ctx.connected then "Request send" else "Save locally", small = true, variant = "primary",
				disabled = not canSend or state.tooLong == true or string.match(value, "%S") == nil,
				msg = { post = state.draftRevision, epoch = state.epoch },
			},
		},
	}
end

local function header(ctx: any, state: any): Element
	local room = ctx.room
	local actions: { Element } = {}
	if room.unread > 0 then
		table.insert(actions, ui.text { `{room.unread} unread`, size = "small", tone = "accent" })
	end
	if not ctx.connected or (not room.unloaded and room.unread > 0 and model.allowed(ctx, "read")) then
		table.insert(actions, ui.button {
			if room.unread > 0 then "Mark read" else "Mark unread", variant = "ghost", small = true,
			msg = { read = true, epoch = state.epoch },
		})
	end
	if room.kind == "dm" and ctx.kit and (room.presence == "online" or room.presence == "offline") then
		local contact_header = use "contact-header"
		return contact_header {
			name = room.name, online = room.presence == "online",
			detail = model.presence[room.presence], actions = actions,
		}
	end
	return channel_header {
		title = room.name, kind = if room.kind == "dm" then "dm" else "public",
		topic = if room.kind == "dm" then model.presence[room.presence] or "Presence unknown" else room.topic,
		presence = room.presence, actions = actions,
	}
end

return component {
	example = { preview = true },
	build = function(props: any): any
		if props.preview then return ui.text "Conversation and replies" end
		local ctx, state = props.ctx, props.session
		if not ctx.room or ctx.room.unloaded or (state.root and not ctx.parent) then
			return ui.column {
				grow = true, align = "center", justify = "center",
				ui.text {
					if not ctx.room then "Choose a conversation" elseif ctx.room.unloaded then "Waiting for conversation data"
						else "Thread unavailable", tone = "muted",
				},
				ctx.room and state.root and ui.button { "Back", msg = { epoch = state.epoch, back = true } },
			}
		end
		local page = ui.memo("messaging-page", {
			ctx.data, state.revision, state.epoch, state.find, state.page, state.picking or "", ctx.kit,
		}, function() return history(ctx, state) end)
		if state.root then
			return thread_panel {
				channel = ctx.room.name, reply_count = page.total, parent = message(ctx, state, ctx.parent, 0),
				header_actions = {
					page.pager or false,
					ui.button { "Back", small = true, variant = "ghost", msg = { back = true, epoch = state.epoch } },
				},
				composer = compose(ctx, state), table.unpack(page.rows),
			}
		end
		return ui.column {
			grow = true, gap = "none",
			header(ctx, state),
			ui.row {
				align = "center", wrap = true, shrink = false, class = "messaging-find",
				search_field {
					id = "messaging-find", icon = true, grow = true, value = state.find, placeholder = "Find in conversation",
					change = { find = true }, cancel = { find = true },
				},
				page.pager,
			},
			ui.column {
				scroll = true, follow = true, grow = true, gap = "none",
				page.total == 0 and ui.text {
					if state.find ~= "" then "No matching messages" else "No messages yet",
					tone = "muted", style = { padding = 18 },
				},
				table.unpack(page.rows),
			},
			compose(ctx, state),
		}
	end,
}
