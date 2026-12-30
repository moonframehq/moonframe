-- A supplied mailbox belongs to this window. A connected mailbox belongs
-- entirely to account-mail: only mount it while the user is looking at it.
local account_mail = use "account-mail"
local empty_state = use "empty-state"
local icon_button = use "icon-button"
local mail_folders = use "mail-folders"
local mail_reader = use "mail-reader"
local mail_threads = use "mail-threads"
local search_field = use "search-field"
local segmented = use "segmented"
local mail: any = use "mail-index" {}

type Props = {
	id: string, accounts: { any }?, threads: { any }?, account: any, layout: string?,
	fastmail: boolean?, search: any, pick: string?, limit: number?,
}
type Draft = { id: number, owner: string, to: string, cc: string, subject: string, body: string, reply: boolean }
type State = { drafts: { Draft }, next_id: number, layout: string }
type Account = { id: string, name: string?, email: string?, threads: { any }?, live: boolean? }
local NAMES = { inbox = "Inbox", starred = "Starred", drafts = "Drafts", all = "All mail", archive = "Archive", sent = "Sent" }
local LIVE: Account = { id = "fastmail", name = "Fastmail", live = true }
local EMPTY = {}
local LAYOUTS = {
	{ id = "split", icon = "columns-2", tooltip = "Side by side" },
	{ id = "top", icon = "rows-2", tooltip = "List above" },
	{ id = "rows", icon = "list", tooltip = "Compact list" },
}

-- Each mounted component has its own VM. Search terms, snapshots and reading
-- position live only here. The only persisted text is the user's local drafts.
local active: Account
local selected: string? = nil
local folder, query, unread = "inbox", "", false
local width, side, drawer = 1080, true, false
local sequence, more, changes = 0, 0, 0
local reveal: any = nil
local opened: string? = nil
local auto = true
local editor: number? = nil
local confirming = false
local overrides: { [string]: any } = {}
local shown: any = nil
local connected: any = nil
local typed = ""

local function accounts(props: Props): ({ Account }, string?)
	local list: { Account } = {}
	local known = {}
	for _, item in props.accounts or {} do
		if type(item.id) ~= "string" or item.id == "" or known[item.id] or item.id == LIVE.id then
			return {}, "Use unique account ids. Fastmail has its own reserved id."
		end
		known[item.id] = true
		table.insert(list, { id = item.id, name = item.name, email = item.email, threads = item.threads })
	end
	if #list == 0 and (props.threads or props.account ~= "fastmail") then
		local info: any = if type(props.account) == "table" then props.account else {}
		table.insert(list, { id = "local", name = info.workspace or info.name or "Local", email = info.email, threads = props.threads })
	end
	if props.account == "fastmail" or props.fastmail == true then
		table.insert(list, LIVE)
	end
	return list, nil
end

local function reset()
	opened, editor, more, confirming, auto = nil, nil, 0, false, true
	sequence += 1
	reveal = { row = 1, seq = sequence }
end

local function choose(id: string)
	folder, query, unread, drawer = id, "", false, false
	connected, typed = if active.live then "" else nil, ""
	reset()
end

local function drafts(state: State): ({ Draft }, Draft?)
	local list: { Draft } = {}
	local current: Draft? = nil
	for _, draft in state.drafts do
		if draft.owner == active.id then
			table.insert(list, draft)
			if draft.id == editor then
				current = draft
			end
		end
	end
	return list, current
end

local function compose(state: State, row: any?, index: number?)
	local to, subject = "", ""
	if row and index then
		local m = row.messages[index]
		to = m.email or (if not m.from or m.from == row.from then row.original.email else nil) or m.from or row.from
		subject = if string.match(row.subject, "^[Rr][Ee]:") then row.subject else `Re: {row.subject}`
	end
	state.next_id += 1
	editor, confirming = state.next_id, false
	table.insert(state.drafts, 1, {
		id = state.next_id, owner = active.id, to = to, cc = "", subject = subject, body = "", reply = row ~= nil,
	})
end

local function edit(state: State, msg: any)
	local _, draft = drafts(state)
	if not draft then
		return
	end
	if msg == "delete" and confirming then
		table.remove(state.drafts, table.find(state.drafts, draft) :: number)
		choose("drafts")
	elseif msg == "done" then
		choose("drafts")
	elseif msg == "discard" or msg == "keep" then
		confirming = msg == "discard"
	elseif type(msg) == "table" and msg.draft == draft.id and type(msg.value) == "string" then
		confirming = false
		if msg.edit == "to" then
			draft.to = msg.value
		elseif msg.edit == "cc" then
			draft.cc = msg.value
		elseif msg.edit == "subject" then
			draft.subject = msg.value
		elseif msg.edit == "body" then
			draft.body = msg.value
		end
	end
end

local function flag(row: any, key: string, value: any)
	local flags = overrides[active.id]
	flags[row.id] = flags[row.id] or {}
	flags[row.id][key] = value
	changes += 1
end

local function open(at: number?)
	local row = at and shown.rows[at]
	if not row then
		return
	end
	opened, auto, more = row.id, false, 0
	sequence += 1
	reveal = { row = at, seq = sequence }
	if row.unread and not unread then
		flag(row, "unread", false)
	end
end

local function local_action(state: State, msg: any)
	if editor then
		edit(state, msg)
		return
	end
	if msg == "compose" then
		compose(state, nil, nil)
		return
	end
	if folder == "drafts" then
		if type(msg) == "table" and msg.resume then
			editor = msg.resume
		end
		return
	end
	local at = opened and shown.positions[opened]
	local row = at and shown.rows[at]
	if msg == "back" then
		opened, auto = nil, false
	elseif msg == "more" then
		more += 4
	elseif msg == "archive" and row then
		flag(row, "folder", if row.folder == "archive" then "inbox" else "archive")
		reset()
	elseif msg == "read" and row then
		flag(row, "unread", not row.unread)
	elseif msg == "clear" or msg == "unread" then
		unread = msg == "unread" and not unread
		query = if msg == "clear" then "" else query
		reset()
	elseif type(msg) ~= "table" then
		return
	elseif msg.msg == "search" then
		query = msg.value
		reset()
	elseif msg.step then
		open(if at then at + msg.step else 1)
	elseif msg.open then
		open(shown.positions[msg.open])
	elseif msg.star then
		local item = shown.rows[shown.positions[msg.star]]
		if item then
			flag(item, "starred", not item.starred)
		end
	elseif msg.reply and row and row.messages[msg.reply] then
		compose(state, row, msg.reply)
	elseif msg.person and row and row.messages[msg.person] then
		local person = row.messages[msg.person]
		choose("all")
		query = person.email or person.from or row.from
	elseif msg.layout then
		state.layout = msg.layout
		reset()
	end
end

local function update(state: State, msg: any): State
	if msg == "folders" then
		if width < 900 then
			drawer = not drawer
		else
			side = not side
		end
	elseif type(msg) == "table" and msg.measured then
		width = msg.width
		drawer = false
	elseif type(msg) == "table" and msg.account then
		selected, drawer = msg.account, false
	elseif type(msg) == "table" and msg.folder then
		choose(msg.folder)
	elseif active.live then
		if msg == "inbox" then
			choose("inbox")
		elseif type(msg) == "table" and msg.msg == "live-search" then
			typed = msg.value
			connected = typed
		end
	elseif shown then
		local_action(state, msg)
	end
	return state
end

local function toggle(): Element
	return icon_button { icon = "panel-left", size = "small", tooltip = "Accounts and folders", msg = "folders" }
end

local function live(props: Props): Element
	local search = if connected ~= nil then connected else props.search
	return ui.column {
		grow = true, gap = "none",
		ui.row {
			class = "mail-toolbar", align = "center",
			toggle(),
			width >= 550 and ui.text { "Fastmail", weight = "semibold" },
			search_field {
				id = "server-search", icon = true, grow = true, value = typed,
				placeholder = "Search Fastmail · Enter to run", submit = "live-search", cancel = "inbox",
			},
			search and search ~= "" and ui.button { "Inbox", small = true, variant = "ghost", msg = "inbox" },
			ui.text { "Read only", tone = "muted", size = "small" },
		},
		account_mail {
			id = "connected", account = "fastmail", search = search,
			pick = if connected == nil then props.pick else nil, limit = props.limit,
			look = if props.layout == "split" then "comfortable" elseif props.layout then "console" else nil,
		},
	}
end

local function toolbar(state: State, count: number, editing: boolean): Element
	local small = width < 540
	return ui.row {
		class = "mail-toolbar", align = "center",
		toggle(),
		ui.text { if editing then "Drafts" else NAMES[folder] or folder, weight = "bold", size = "large", truncate = true },
		not editing and ui.text { tostring(count), size = "small", tone = "muted" },
		ui.spacer(),
		width < 900 and not small and ui.text { active.name or active.id, tone = "muted", truncate = true },
		not editing and folder ~= "drafts" and not small and segmented { options = LAYOUTS, event = "layout", selected = state.layout, small = true },
		not editing and ui.button { "Compose", icon = "square-pen", variant = "primary", msg = "compose", small = true },
	}
end

local function contents(state: State, draft_list: { Draft }, draft: Draft?, space: number): Element
	if draft then
		return ui.column {
			grow = true, gap = "none",
			toolbar(state, #draft_list, true),
			mail_reader { draft = draft, confirming = confirming, identity = active.email or active.name or active.id },
		}
	end
	if folder == "drafts" then
		return ui.column {
			grow = true, gap = "none",
			toolbar(state, #draft_list, false),
			mail_threads { rows = draft_list, drafts = true },
		}
	end

	local rows = shown.rows
	local split = state.layout == "split" and space >= 670
	local top = state.layout == "top" and space >= 520
	if auto then
		opened = if (split or top) and rows[1] then rows[1].id else nil
	end
	local at = opened and shown.positions[opened]
	local reading = at and mail_reader {
		row = rows[at], at = at, total = #rows, more = more, sequence = sequence,
	}
	local list = (not reading or split or top) and ui.column {
		grow = not split and not (top and reading ~= nil),
		width = if split then math.clamp(math.floor(space * 0.42), 282, 410) else nil,
		height = if top and reading then 196 else nil, shrink = false, gap = "none",
		style = { border = if split then "right" else "bottom", border_color = "border" },
		ui.row {
			align = "center", style = { padding = 10, gap = 6 },
			search_field {
				id = "local-search", grow = true, icon = true, value = query,
				placeholder = "Search mailbox", change = "search", cancel = "clear",
				previous = { step = -1 }, next = { step = 1 },
			},
			query ~= "" and icon_button { icon = "x", tooltip = "Clear search", size = "small", msg = "clear" },
			icon_button { icon = "mail", tooltip = "Unread only", size = "small", active = unread, msg = "unread" },
		},
		mail_threads {
			rows = rows, selected = opened, filtered = query ~= "" or unread,
			compact = state.layout ~= "split", narrow = space < 620, reveal = reveal,
		},
	}
	local panes: (StackProps) -> Element = if top then ui.column else ui.row
	return ui.column {
		grow = true, gap = "none",
		toolbar(state, #rows, false),
		panes {
			grow = true, gap = "none", list, reading,
			split and not reading and ui.column {
				grow = true, align = "center", justify = "center",
				empty_state { icon = "mail-open", title = "Select a conversation", message = "Use J and K to move through the list." },
			},
		},
	}
end

local function build(props: Props, state: State): Element
	local list, problem = accounts(props)
	if problem then
		return empty_state { title = "Check the accounts", message = problem }
	end
	local current = list[1]
	for _, item in list do
		if item.id == (selected or props.account) then
			current = item
			break
		end
	end
	if not active or active.id ~= current.id then
		active = current
		choose("inbox")
		connected = nil
		typed = if active.live and type(props.search) == "string" then props.search else ""
	end
	active = current
	local narrow = width < 900
	local show_side = (narrow and drawer) or (not narrow and side)
	local only_side = narrow and drawer
	local draft_list, draft = drafts(state)
	local folders, counts = {}, {}
	local content: Element? = nil
	if active.live then
		shown = nil
		content = live(props)
	else
		local threads = active.threads or EMPTY
		local box = ui.memo("mail", { threads }, function() return mail.index(threads) end)
		if box.problem then
			shown = nil
			content = empty_state { title = "Check the mailbox", message = box.problem }
		else
			overrides[active.id] = overrides[active.id] or {}
			shown = ui.memo("filter", { box, active.id, changes, folder, query, unread }, function()
				return mail.filter(box, overrides[active.id], folder, query, unread)
			end)
			folders, counts = box.folders, shown.counts
			if not only_side then
				content = contents(state, draft_list, draft, width - (if show_side then 194 else 0))
			end
		end
	end
	local keys = if active.live or draft or only_side then nil else {
		j = { step = 1 }, k = { step = -1 }, c = "compose", u = "back", escape = "back",
	}
	return ui.row {
		grow = true, gap = "none", keys = keys,
		show_side and mail_folders {
			active = active.id, accounts = list, live = active.live, folder = if draft then "drafts" else folder, folders = folders,
			counts = counts, drafts = #draft_list, narrow = narrow,
		},
		if only_side and active.live then ui.column { width = 0, style = { clip = true }, content } elseif not only_side then content else nil,
		ui.row { float = { top = 0, left = 0, right = 0 }, height = 1, scroll = "x", scrollbar = false, measure = { measured = true } },
	}
end

return component {
	title = "Mail Workspace",
	category = "Simple",
	icon = "mails",
	description = "Browse mailboxes and correspondence, read conversations and write local drafts. Fastmail opens in a separate read-only account.",
	when = "For supplied conversations or a mail desk with consent-gated Fastmail. Only use local data for supplied messages.",
	props = {
		["id"] = "stable workspace id for local drafts",
		["accounts"] = "local mailboxes with distinct id, name, email and threads",
		["threads"] = "one local mailbox of { id, sender, subject, preview?, time?, folder?, messages = { { from, email?, to?, body, attachments? } } }",
		["account"] = "initial account id, Tidings account details or fastmail for connected mail",
		["fastmail"] = "also offer the connected Fastmail account alongside local mail",
		["layout"] = "split (default), top or rows",
		["search"] = "initial Fastmail search, a string or list",
		["pick"] = "initial Fastmail message id",
		["limit"] = "Fastmail inbox limit",
	},
	example = {
		id = "example", account = { name = "Studio", email = "me@example.org" },
		threads = {
			{ id = "print", from = "Leila Tan", email = "leila@example.org", time = "11:06", subject = "Proofs for the spring issue", unread = true,
				body = "The revised cover is ready. Could you check the ink on the fold before we sign off?", attachments = { { name = "Cover.pdf", size = 1240000 } } },
			{ id = "press", from = "Mateo Cruz", time = "Mon", subject = "Press slot confirmed", starred = true, body = "We have the press from nine on Thursday." },
		},
	},
	styles = {
		[".mail-toolbar"] = { padding = { 10, 14 }, gap = 8, border = "bottom", border_color = "border" },
	},
	guarded = "alone",
	init = function(previous: State?, props: Props)
		local layout = if props.layout == "rows" or props.layout == "top" then props.layout else "split"
		return previous or { drafts = {}, next_id = 0, layout = layout }
	end,
	update = update,
	build = build,
}
