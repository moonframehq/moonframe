-- One of the user's chats in Earlier Chats, or one a search found: a dot
-- while it is unread, its window's icon, its name, its folder and when it was
-- last at work, over how its last answer begins or the words around the match.

local checkbox = use "checkbox"
local icon_button = use "icon-button"
local menu = use "menu"

type Props = {
	chat: any,
	icon: string?,
	window: boolean?,
	folder: string?,
	selected: boolean?,
	found: boolean?,
	picked: boolean?,
	menu: { any }?,
	expanded: string?,
}

return component {
	title = "History Row",
	category = "Simple",
	icon = "message-square",
	description = "A chat as a row of Earlier Chats, which opens it, drags onto a folder, and has a menu.",
	when = "Simple's `chat-history` only: it hears `{ open = <chat id> }` with the keys held, `{ menu = <chat id> }`, `close-menu`, `{ expand = id }` and `{ pick = id }`.",
	props = {
		["chat"] = "a row as the chat provider gives it: { chat, title, reply?, favorite, unread, working, time, before?, found?, after? }",
		["icon"] = "its window's",
		["window"] = "it has a window",
		["folder"] = "the name of the folder it is in",
		["selected"] = "the one shown, or the one the arrows are on",
		["found"] = "a search found it: no gutter for the dot, and the words around the match",
		["picked"] = "whether it is ticked, while the user picks chats; nil otherwise. It then has no menu and does not drag",
		["menu"] = "the items of its menu, while that is open",
		["expanded"] = "the item of it whose submenu is open",
	},
	styles = {
		[".history-menu"] = { padding = 4, radius = 10 },
		[".history-row"] = { padding = { 8, 10 }, radius = 8, gap = 8 },
		[".history-row:hover"] = { background = "list-hover" },
		[".history-row:selected"] = { background = "secondary" },
		[".history-dot"] = { background = "accent", radius = 4 },
		[".history-tag"] = { background = "secondary", radius = 5, padding = { 1, 6 } },
		-- The button takes the place of the time while the pointer is there.
		[".history-more"] = { opacity = 0 },
		[".history-row:hover .history-more"] = { opacity = 1 },
		[".history-row:hover .history-time"] = { opacity = 0 },
		["text-mark"] = { background = "warning/30", color = "foreground", weight = "semibold" },
	},
	example = {
		chat = { chat = "a", title = "Three days in Lisbon", reply = "Your hotel is in Alfama, so day one stays on foot.", favorite = true, unread = true, working = false, time = "09:12" },
		icon = "map",
		window = true,
		folder = "Travel",
	},

	build = function(props: Props)
		local chat = props.chat
		local id = chat.chat
		local picking = props.picked ~= nil
		local more = icon_button { icon = "ellipsis", size = "small", tooltip = "More", active = props.menu ~= nil, msg = if props.menu then "close-menu" else { menu = id } }
		local under: any
		if props.found and chat.found then
			local before = chat.before or ""
			local start = utf8.len(before) or 0
			under = ui.text {
				`{before}{chat.found}{chat.after or ""}`,
				size = "small",
				tone = "muted",
				truncate = true,
				marks = { { start + 1, start + math.max(1, utf8.len(chat.found) or 1) } },
			}
		else
			under = chat.reply and ui.text { chat.reply, size = "small", tone = "muted", truncate = true }
		end
		local bold = chat.unread and not props.found
		return ui.row {
			class = "history-row",
			align = "start",
			shrink = false,
			selected = props.selected == true or props.menu ~= nil,
			msg = { open = id },
			held = true,
			context = if picking then nil else { menu = id },
			carry = if picking then nil else { chat = id },
			carry_label = if picking then nil else chat.title,
			picking and ui.row { width = 16, height = 24, shrink = false, align = "center", checkbox { checked = props.picked } },
			not picking and not props.found and ui.row { width = 8, height = 24, shrink = false, align = "center", chat.unread and ui.row { class = "history-dot", width = 8, height = 8, shrink = false } },
			ui.row { width = 22, height = 24, shrink = false, justify = "center", align = "center", ui.icon { name = (props.icon or "message-square") :: any, tone = if props.window then "accent" else "muted" } },
			ui.column {
				grow = true,
				gap = "none",
				ui.row {
					height = 24,
					align = "center",
					gap = "small",
					ui.text { chat.title, truncate = true, weight = if bold then "semibold" else nil },
					chat.favorite and ui.icon { name = "star-fill", size = "small", tone = "accent" },
					ui.spacer(),
					chat.working and ui.icon { name = "loader-circle", size = "small", spin = true },
					props.folder and ui.text { props.folder, class = "history-tag", size = "small", tone = "muted" },
					ui.row {
						width = 62,
						height = 24,
						shrink = false,
						justify = "end",
						align = "center",
						props.menu == nil and ui.row { class = if picking then nil else "history-time", hug = true, ui.text { chat.time or "", size = "small", tone = "muted" } },
						not picking and ui.row {
							class = if props.menu then nil else "history-more",
							float = { top = -1, right = -4 },
							if props.menu
								then ui.popover {
									open = true,
									dismiss = "close-menu",
									side = "bottom",
									align = "end",
									gap = 4,
									width = 200,
									class = "history-menu",
									content = menu { items = props.menu, expanded = props.expanded, submenu_width = 180 },
									more,
								}
								else more,
						},
					},
				},
				under,
			},
		}
	end,
}
