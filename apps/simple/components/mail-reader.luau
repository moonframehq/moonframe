-- Plain text only. No network images, HTML, attachment downloads or delivery.
local icon_button = use "icon-button"
local message_header = use "message-header"

-- A text label (and a copy action) takes up to 16 KiB. Keep an entire
-- long letter readable and give each piece a copy action of its own.
local LABEL = 16 * 1024
local function text(body: string): Element
	if body == "" then
		return ui.text { "No message text", tone = "muted" }
	elseif #body <= LABEL then
		return ui.text { body }
	end
	local chunks: { Element } = {}
	local start = 1
	while start <= #body do
		local after = if #body - start < LABEL then #body + 1 else utf8.offset(body, 0, start + LABEL) :: number
		local chunk = string.sub(body, start, after - 1)
		table.insert(chunks, ui.text { chunk, copy = chunk, tooltip = "Copy this section" })
		start = after
	end
	return ui.column { gap = "none", table.unpack(chunks) }
end

local function files(out: { Element }, attachments: any)
	for _, file in attachments or {} do
		local size = file.size
		if type(size) == "number" then
			size = if size >= 1000000 then string.format("%.1f MB", size / 1000000)
				elseif size >= 1000 then string.format("%.1f kB", size / 1000)
				else `{size} B`
		end
		table.insert(out, ui.row {
			align = "center", hug = true, style = { padding = { 6, 10 }, gap = 8, radius = 8, background = "secondary" },
			ui.icon { name = "paperclip", size = "small", tone = "muted" },
			ui.text { file.name or "Attachment", weight = "medium", truncate = true },
			file.type and ui.text { file.type, tone = "muted", size = "small", truncate = true },
			size and ui.text { size, tone = "muted", size = "small" },
		})
	end
end

local function letter(row: any, index: number): Element
	local m = row.messages[index]
	local last = index == #row.messages
	local attached: { Element } = {}
	files(attached, m.attachments)
	if last and m ~= row.original then
		files(attached, row.original.attachments)
	end
	local body = m.body or m.text or m.preview or (last and row.preview) or ""
	local address = m.email or (m == row.original and row.original.email or nil)
	return ui.column {
		gap = "normal", shrink = false,
		message_header {
			from = m.from or row.from, email = address, recipients = m.to, cc = m.cc,
			date = m.time or (if last then row.time else nil),
		},
		text(body),
		#attached > 0 and ui.column { align = "start", gap = "small", table.unpack(attached) },
		ui.row {
			gap = "small", align = "center",
			ui.button { "Reply", icon = "reply", variant = "outline", small = true, msg = { reply = index } },
			ui.button { "Find correspondence", icon = "mail-search", small = true, variant = "ghost", msg = { person = index } },
			ui.spacer(),
			body ~= "" and #body <= LABEL and ui.button { icon = "copy", small = true, variant = "ghost", tooltip = "Copy message", copy = body },
		},
	}
end

local function read(props: any): Element
	local row = props.row
	local count = #row.messages
	local letters: { Element } = {}
	local first = math.max(1, count - props.more - 3)
	for i = first, count do
		table.insert(letters, letter(row, i))
	end
	local archived = row.folder == "archive"
	return ui.column {
		grow = true, gap = "none",
		ui.row {
			align = "center", style = { padding = { 8, 12 }, gap = 4, border = "bottom", border_color = "border" },
			icon_button { icon = "arrow-left", tooltip = "Back to list", msg = "back", size = "small" },
			ui.text { `{props.at} of {props.total}`, size = "small", tone = "muted" },
			icon_button { icon = "chevron-up", tooltip = "Previous conversation", msg = { step = -1 }, disabled = props.at == 1, size = "small" },
			icon_button { icon = "chevron-down", tooltip = "Next conversation", msg = { step = 1 }, disabled = props.at == props.total, size = "small" },
			ui.spacer(),
			icon_button { icon = "star", tooltip = if row.starred then "Unstar" else "Star", active = row.starred, msg = { star = row.id }, size = "small" },
			icon_button { icon = if row.unread then "mail-open" else "mail", tooltip = if row.unread then "Mark read" else "Mark unread", msg = "read", size = "small" },
			icon_button { icon = if archived then "archive-restore" else "archive", tooltip = if archived then "Move to inbox" else "Archive conversation", msg = "archive", size = "small" },
		},
		ui.column {
			grow = true, scroll = "y", scroll_to = { y = 0, seq = props.sequence },
			style = { padding = 20, gap = 22 },
			ui.text { row.subject, size = "title", weight = "bold" },
			first > 1 and ui.button { `Show earlier messages ({first - 1})`, msg = "more", small = true, variant = "outline" },
			table.unpack(letters),
		},
	}
end

local function compose(draft: any, confirming: boolean, identity: string): Element
	local function field(key: string, label: string): Element
		local body = key == "body"
		return ui.input {
			id = `draft-{draft.id}-{key}`, placeholder = label, value = draft[key], change = { edit = key, draft = draft.id },
			multiline = body, rows = if body then 10 else nil, focus = (if draft.reply then body else key == "to"),
			style = { padding = 10, radius = 8 },
		}
	end
	return ui.column {
		grow = true, scroll = "y", style = { gap = 12, padding = 20 },
		ui.row {
			align = "center",
			ui.text { if draft.reply then "Reply" else "New message", size = "title", weight = "bold" },
			ui.spacer(),
			ui.button { "Save & close", icon = "check", small = true, msg = "done" },
		},
		ui.text { `From  {identity}`, tone = "muted", truncate = true },
		field("to", "To"), field("cc", "Cc"), field("subject", "Subject"), field("body", "Write a message…"),
		ui.text { "Drafts save locally as you type. Delivery is unavailable.", tone = "muted", size = "small" },
		ui.row {
			align = "center", wrap = true,
			if confirming then ui.button { "Delete draft", icon = "trash-2", small = true, msg = "delete" }
				else ui.button { "Discard", icon = "trash-2", small = true, variant = "ghost", msg = "discard" },
			confirming and ui.button { "Keep editing", small = true, variant = "outline", msg = "keep" },
			ui.spacer(),
			draft.body ~= "" and #draft.body <= LABEL and ui.button { "Copy text", icon = "copy", small = true, variant = "outline", copy = draft.body },
		},
	}
end

return component {
	title = "Mail Reader",
	category = "Simple",
	description = "Conversation reader and local draft editor for mail-workspace.",
	example = { draft = { id = 1, subject = "", body = "" }, identity = "Personal" },
	build = function(props: any)
		if props.draft then
			return compose(props.draft, props.confirming, props.identity)
		end
		return read(props)
	end,
}
