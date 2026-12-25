-- One chat to read beside the list `chats-window` shows: what was said in it,
-- a page at a time, with the words looked for marked. Nothing here can answer.

local chat_markdown = use "chat-markdown"
local chats_data = use "chats-data"
local icon_button = use "icon-button"
local chats: any = chats_data {}

type Props = { chat: any, page: any, problem: string?, stuck: string?, going: boolean?, today: string? }

local function said(chat: any, message: any, index: number): any
	local text = message.text .. (if message.cut then " …" else "")
	return ui.column {
		key = `said-{index}`,
		shrink = false,
		gap = "none",
		style = { gap = 3 },
		ui.text { if message.user then "You" else chat.name, size = "small", tone = "muted" },
		-- Only plain text can carry marks.
		if message.user or message.marks then ui.text { text, wrap = true, marks = message.marks } else chat_markdown { text = text, link = "link" },
	}
end

return component {
	title = "Chats Reader",
	category = "Simple",
	icon = "book-open",
	description = "One chat, read only, beside the list of `chats-window`.",
	when = "Inside `chats-window` only.",
	props = {
		["chat"] = "the chat, as `chats-data` holds it. Its buttons send \"close\", \"go-on\" and { page = first }",
		["page"] = "{ messages, first, count }, once read",
		["problem"] = "why it can't be read, or gone on with",
		["stuck"] = "why it can't be gone on with here",
		["going"] = "it is being opened",
		["today"] = "today's date",
	},
	styles = {
		[".chats-reader"] = { border = "left", border_color = "border" },
		[".chats-reader-head"] = { gap = 6, padding = { 10, 10, 10, 16 }, border = "bottom", border_color = "border" },
		[".chats-reader-body"] = { gap = 14, padding = { 14, 16 } },
	},
	example = {
		chat = { id = "a", app = "claude", name = "Claude Code", title = "Fix the login redirect", project = "shop", at = "2026-12-24T11:02:00", updated = 1 },
		page = { first = 0, count = 2, messages = { { user = true, text = "The redirect loops.", marks = { { 5, 12 } } }, { user = false, text = "**Fixed**, with a test." } } },
	},

	build = function(props: Props)
		local chat, page = props.chat, props.page
		if not chat then
			return ui.column {}
		end
		local own = chat.app == "simple"
		local about: { string } = { chat.name }
		if chat.project then
			table.insert(about, chat.project)
		end
		local when: string = chats.when(chat.at, props.today)
		table.insert(about, when)
		if page then
			local count: string = chats.plural(page.count, "message")
			table.insert(about, count)
		end
		local rows: { any } = {}
		local last = 0
		if page then
			last = page.first + #page.messages
			if page.first > 0 then
				table.insert(rows, ui.row { shrink = false, justify = "center", ui.button { "Earlier Messages", small = true, variant = "outline", msg = { page = math.max(page.first - 40, 0) } } })
			end
			for index, message in page.messages do
				table.insert(rows, said(chat, message, page.first + index))
			end
			if last < page.count then
				table.insert(rows, ui.row { shrink = false, justify = "center", ui.button { "Later Messages", small = true, variant = "outline", msg = { page = last } } })
			end
		end
		return ui.column {
			class = "chats-reader",
			grow = true,
			gap = "none",
			ui.column {
				class = "chats-reader-head",
				shrink = false,
				ui.row {
					align = "center",
					gap = "small",
					ui.text { chat.title, weight = "semibold", truncate = true },
					ui.spacer(),
					icon_button { icon = "x", size = "small", tooltip = "Close (Esc)", msg = "close" },
				},
				ui.row {
					align = "center",
					gap = "small",
					ui.row { width = 8, height = 8, shrink = false, style = { background = chats.color(chat.app), radius = 4 } },
					ui.text { table.concat(about, " · "), size = "small", tone = "muted", truncate = true },
				},
				ui.row {
					align = "center",
					gap = "small",
					ui.button { if own then "Open Chat" else "Carry On Here", icon = if own then "arrow-right" else "play", small = true, variant = "outline", disabled = props.stuck ~= nil or props.going, msg = "go-on" },
					ui.text { props.stuck or (if props.going then "Opening…" else "Read only until you do"), size = "small", tone = "muted", truncate = true },
				},
				props.problem and ui.text { props.problem, size = "small", tone = "warning", wrap = true },
			},
			ui.column {
				key = `{string.sub(chats.key_of(chat.id), -50)}-{page and page.first or "none"}`,
				class = "chats-reader-body",
				grow = true,
				scroll = true,
				table.unpack(rows),
			},
		}
	end,
}
