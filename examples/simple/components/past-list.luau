-- Earlier Chats: the list of started chats and received copies, with its search field.

local copy_row = use "copy-row"
local past_row = use "past-row"

type Props = {
	chats: { any }?,
	marked: number?,
	live: { [string]: any }?,
	kinds: { any }?,
	copies: { any }?,
	current: number?,
	copy: string?,
	query: string?,
}

local function title_of(live: any, chat: any): string
	local view = live and live.view
	return (view and view.title) or chat.title or "New chat"
end

return component {
	title = "Past List",
	category = "Simple",
	icon = "history",
	description = "The list of earlier chats and received copies, with the search field beneath it.",
	when = "Simple's shell only.",
	props = {
		["chats"] = "chats to list, favorites first",
		["marked"] = "how many leading entries are favorites",
		["live"] = "chat provider records keyed by chat id",
		["kinds"] = "`app.kinds`, for each chat window's title and icon",
		["copies"] = "received copies from `app.chat.copies`",
		["current"] = "selected chat number",
		["copy"] = "selected received copy id",
		["query"] = "current search query",
	},
	example = {
		chats = { { n = 1, window = 1, chat = "a", title = "Three days in Lisbon" } },
		marked = 0,
		live = {},
		kinds = {},
		copies = {},
		query = "",
	},

	build = function(props: Props)
		local rows: { any } = {}
		local query = string.lower(props.query or "")
		local by_id = props.live or {}
		local marked = props.marked or 0
		local windows = {}
		for _, kind in props.kinds or {} do
			windows[kind.kind] = kind
		end
		for index, chat in props.chats or {} do
			local live = by_id[chat.chat]
			local title = title_of(live, chat)
			local shown = windows[`mod:window-{chat.window}`]
			local kind = if shown then shown.title else "Chat"
			-- The opening of the agent's last answer, kept by an ended chat too.
			local reply = live and live.view and live.view.reply
			if query == "" or string.find(string.lower(`{title} {kind} {reply or ""}`), query, 1, true) then
				table.insert(rows, past_row { chat = chat, live = live, title = title, kind = kind, reply = reply, icon = shown and shown.icon, window = shown ~= nil, favorite = index <= marked, selected = chat.n ~= nil and chat.n == props.current })
			end
		end
		for _, copy in props.copies or {} do
			if query == "" or string.find(string.lower(`{copy.title} {copy.from or ""}`), query, 1, true) then
				table.insert(rows, copy_row { copy = copy, selected = copy.id == props.copy })
			end
		end
		return ui.column {
			grow = true,
			gap = "none",
			ui.column {
				grow = true,
				scroll = true,
				gap = "none",
				style = { padding = { 6, 10 } },
				#rows == 0 and ui.row {
					justify = "center",
					style = { padding = { 40, 0 } },
					ui.text { if query == "" then "No chats yet" else "No chat matches", tone = "muted" },
				},
				table.unpack(rows),
			},
			ui.row {
				shrink = false,
				style = { padding = { 8, 16, 16, 16 } },
				ui.input { id = "past", class = "past-search", grow = true, focus = true, value = props.query or "", placeholder = "Search chats", change = "query", keys = { escape = "history" } },
			},
		}
	end,
}
