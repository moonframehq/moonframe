-- What the chats' agents show over Simple (components/popup-desk keeps it):
-- toasts and cards in the corner, a question or a centered card over it all.
--
-- The line on top names the chat and is drawn here, from what the app knows:
-- an agent can neither write it nor leave it out. Only the chat in front may
-- stop the user; what another asks is a toast that leads there.

local icon_button = use "icon-button"

type Chat = { id: string, title: string, window: number? }
type Props = {
	list: { any }?,
	-- The chat in front, as its popups name it.
	shown: string?,
	chats: { [string]: Chat }?,
	height: number?,
}

local LOOKS = {
	info = { icon = "info", color = "accent" },
	done = { icon = "circle-check", color = "success" },
	warning = { icon = "triangle-alert", color = "warning" },
	working = { icon = "loader-circle", color = "accent" },
	question = { icon = "circle-help", color = "warning" },
	card = { icon = "sparkles", color = "accent" },
	muted = { icon = "bell-off", color = "muted-foreground" },
}
-- The most toasts at once, and in a window as low as the launcher.
local TOASTS, LOW = 3, 300
-- Choices a toast has room for, and the most characters in them together.
local INLINE, INLINE_TEXT = 3, 34
local TOAST, CARD, MODAL = 330, 350, 450
local CARD_HEIGHT = 420

local function from(popup: any, chat: Chat?, close: any): Element
	local title = if chat then chat.title else "A chat"
	return ui.row {
		class = "popup-from",
		align = "center",
		shrink = false,
		ui.icon { name = "message-square", size = "small", tone = "muted" },
		ui.column { grow = true, width = 0, ui.text { `From “{title}”`, size = "small", tone = "muted", truncate = true, tooltip = title } },
		popup.kind ~= "muted" and icon_button { icon = "bell-off", size = "small", tooltip = "Mute this chat's popups", to = "shell", msg = { popup = popup.n, mute = true } },
		icon_button { icon = "x", size = "small", tooltip = "Close", to = "shell", msg = close },
	}
end

local function drawn(popup: any, chat: Chat?): Element
	return ui.column {
		-- Inset: what it paints is clipped square, and the frame is round.
		class = "popup-drawn",
		max_height = CARD_HEIGHT,
		scroll = true,
		ui.luau { id = `popup-{popup.seat or popup.n}`, source = popup.source, trusted = true, send = { popup = popup.n, said = true, chat = chat and chat.id } },
	}
end

-- The buttons under a toast.
local function actions(popup: any, chat: Chat?, here: boolean): { Element }
	local out: { Element } = {}
	if popup.kind == "muted" then
		return { ui.button { "Undo", small = true, variant = "outline", to = "shell", msg = { unmute = popup.by } } }
	elseif not chat then
		return out
	end
	local length, detailed = 0, false
	for _, choice in popup.choices or {} do
		length += utf8.len(choice.label) or 0
		detailed = detailed or choice.text ~= nil or choice.note ~= nil
	end
	local inline = popup.choices and #popup.choices <= INLINE and length <= INLINE_TEXT
	if inline then
		for index, choice in popup.choices do
			table.insert(out, ui.button {
				choice.label,
				small = true,
				variant = if index == 1 then "primary" else "outline",
				tooltip = choice.text,
				to = "shell",
				msg = { popup = popup.n, choose = index, chat = chat.id },
			})
		end
	end
	-- The whole question has what the buttons leave out, such as a price. In its
	-- own chat a corner card only waits for the one before it, with none to open.
	if if inline then detailed else not here or popup.kind == "question" or popup.centered then
		table.insert(out, ui.button { "Open", small = true, variant = "outline", to = "shell", msg = { open = { chat = chat.id, window = chat.window, title = chat.title } } })
	end
	return out
end

local function toast(popup: any, chat: Chat?, here: boolean): Element
	local look = (LOOKS :: any)[popup.level or popup.kind] or LOOKS.info
	local buttons = actions(popup, chat, here)
	return ui.column {
		-- Not by `n`: progress moves in place.
		key = `toast-{popup.seat or popup.n}`,
		class = "popup-toast",
		width = TOAST,
		shrink = false,
		from(popup, chat, { popup = popup.n, close = true }),
		ui.row {
			class = "popup-row",
			align = "start",
			ui.row {
				width = 30,
				height = 30,
				shrink = false,
				align = "center",
				justify = "center",
				style = { background = `{look.color}/15`, radius = 9 },
				ui.icon { name = look.icon :: any, style = { color = look.color } },
			},
			ui.column {
				class = "popup-words",
				grow = true,
				width = 0,
				ui.text { popup.title, weight = "semibold", wrap = true },
				popup.text and ui.text { popup.text, size = "small", tone = "muted", wrap = true },
				popup.progress and ui.row {
					class = "popup-track",
					height = 5,
					gap = "none",
					ui.row { height = 5, width = math.floor(popup.progress * 264 + 0.5), style = { background = "accent", radius = 3 } },
				},
				#buttons > 0 and ui.row { class = "popup-actions", wrap = true, table.unpack(buttons) },
			},
		},
	}
end

local function question(popup: any, chat: Chat): (Element, Element)
	local rows: { Element } = {}
	for index, choice in popup.choices do
		local picked = popup.picked == index
		table.insert(rows, ui.row {
			class = "popup-choice",
			align = "center",
			selected = picked,
			to = "shell",
			msg = { popup = popup.n, pick = index },
			ui.icon { name = if picked then "circle-dot" else "circle", style = { color = if picked then "accent" else "muted-foreground" } },
			ui.column {
				class = "popup-words",
				grow = true,
				width = 0,
				ui.text { choice.label, weight = "medium", wrap = true },
				choice.text and ui.text { choice.text, size = "small", tone = "muted", wrap = true },
			},
			choice.note and ui.text { choice.note, weight = "semibold" },
		})
	end
	return ui.column {
		class = "popup-question",
		ui.column {
			class = "popup-asked",
			ui.text { popup.title, size = "large", weight = "semibold", wrap = true },
			popup.text and ui.text { popup.text, size = "small", tone = "muted", wrap = true },
		},
		table.unpack(rows),
	}, ui.row {
		class = "popup-foot",
		align = "center",
		ui.button { "Answer in chat", variant = "ghost", to = "shell", msg = { popup = popup.n, close = true } },
		ui.spacer(),
		ui.button { "Later", variant = "outline", to = "shell", msg = { popup = popup.n, later = true } },
		ui.button { "Choose", variant = "primary", to = "shell", msg = { popup = popup.n, choose = popup.picked, chat = chat.id } },
	}
end

return component {
	title = "Agent Popups",
	category = "Simple",
	icon = "bell",
	description = "The toasts, questions and cards the chats' agents show, over Simple's window, each under the name of its chat.",
	when = "Simple's shell only: `popup-desk` keeps them and hears what is pressed. For a mod's own use `toasts`, `dialog` or `confirm`.",
	props = {
		["list"] = "the popups, oldest first",
		["shown"] = "the window of the chat in front, such as `window-3`: only its popups may stop the user",
		["chats"] = "the chats that have one, by their window: { id, title, window }",
		["height"] = "the app's window's",
	},
	styles = {
		[".popups"] = { background = "#00000000", border = "none", shadow = "none", padding = { 48, 14, 14, 14 }, radius = 0 },
		[".popups-low"] = { padding = { 14, 20, 78, 14 } },
		[".popups-stack"] = { gap = 10 },
		[".popup-toast"] = { background = "card", border = "all", border_color = "border", radius = 14, padding = { 8, 12, 12, 12 }, gap = 6, shadow = "0 6px 16px -4px #00000030, 0 1px 3px #0000001a" },
		[".popup-card"] = { background = "card", border = "all", border_color = "border", radius = 16, padding = 0, clip = true, shadow = "0 6px 16px -4px #00000030, 0 1px 3px #0000001a" },
		[".popup-modal"] = { background = "card", border = "all", border_color = "border", radius = 16, padding = 0, clip = true },
		[".popup-drawn"] = { padding = { 0, 10, 10, 10 } },
		[".popup-top"] = { padding = { 6, 10, 6, 14 } },
		[".popup-from"] = { gap = 6 },
		[".popup-row"] = { gap = 10 },
		[".popup-words"] = { gap = 3 },
		[".popup-track"] = { background = "secondary", radius = 3, margin = { top = 6 } },
		[".popup-actions"] = { gap = 6, margin = { top = 6 } },
		[".popup-question"] = { gap = 8, padding = { 4, 20, 0, 20 } },
		[".popup-asked"] = { gap = 4, margin = { bottom = 6 } },
		[".popup-choice"] = { gap = 12, padding = { 10, 14 }, radius = 11, border = "all", border_color = "border" },
		[".popup-choice:hover"] = { background = "list-hover" },
		[".popup-choice:selected"] = { border_color = "accent", background = "accent/10" },
		[".popup-foot"] = { gap = 8, padding = { 14, 20, 16, 12 } },
	},
	example = {
		shown = "window-1",
		height = 600,
		chats = { ["window-2"] = { id = "b", title = "Three days in Lisbon" }, ["window-3"] = { id = "c", title = "Tax folder" } },
		list = {
			{ n = 1, by = "window-2", key = "walk", kind = "question", title = "Tram 28 or the food walk?", text = "Both only fit on Saturday morning.", choices = { { label = "Tram 28" }, { label = "Food walk" } } },
			{ n = 2, by = "window-3", key = "sort", kind = "toast", level = "working", title = "Sorting receipts", text = "64 of 180", progress = 0.35 },
		},
	},

	build = function(props: Props)
		local chats, low = props.chats or {}, (props.height or 600) < LOW
		local toasts: { Element } = {}
		local more = 0
		local modal: any, corner: any = nil, nil
		local list = props.list or {}
		for index = #list, 1, -1 do
			local popup = list[index]
			local here = popup.by == props.shown and not low
			local stops = popup.kind == "question" or popup.centered
			if stops and here and not popup.later and chats[popup.by] then
				-- The oldest first; the others wait behind it.
				modal = popup
			elseif popup.kind == "card" and not popup.centered and not low and not corner then
				corner = popup
			elseif #toasts < (if low then 1 else TOASTS) then
				table.insert(toasts, toast(popup, chats[popup.by], here))
			else
				more += 1
			end
		end
		local over: any = false
		if modal then
			local chat = chats[modal.by]
			local later = { popup = modal.n, later = true }
			local asks, foot
			if modal.kind == "question" then
				asks, foot = question(modal, chat)
			else
				asks = drawn(modal, chat)
			end
			over = ui.overlay {
				open = true,
				place = "center",
				backdrop = true,
				width = MODAL,
				class = "popup-modal",
				to = "shell",
				dismiss = later,
				content = ui.column { key = `modal-{modal.n}`, gap = "none", ui.column { class = "popup-top", shrink = false, from(modal, chat, later) }, asks, foot },
			}
		end
		return ui.column {
			shrink = false,
			gap = "none",
			ui.overlay {
				open = #toasts > 0,
				place = "top-end",
				class = "popups",
				content = ui.column { class = "popups-stack", align = "end", more > 0 and ui.text { `and {more} more`, size = "small", tone = "muted" }, table.unpack(toasts) },
			},
			ui.overlay {
				open = corner ~= nil,
				place = "bottom-end",
				class = "popups popups-low",
				content = if corner
					then ui.column { class = "popup-card", key = `card-{corner.n}`, width = CARD, gap = "none", ui.column { class = "popup-top", shrink = false, from(corner, chats[corner.by], { popup = corner.n, close = true }) }, drawn(corner, chats[corner.by]) }
					else ui.row {},
			},
			over,
		}
	end,
}
