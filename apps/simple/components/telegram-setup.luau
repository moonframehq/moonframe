-- Connecting Telegram, in three steps: a bot's token, its link opened on the
-- phone, then the user's yes to who opened it. The `telegram` provider does
-- each and says how it stands (`stands`); this draws it.
--
-- The token stays in this module's memory until it is sent: never in the
-- state, which Moonframe saves to disk.

local avatar = use "avatar"
local loading = use "loading"
local qr_code = use "qr-code"

type Props = { stands: any?, leave: any }

type State = {
	-- Whether a token is typed; it is in `token`.
	typed: boolean,
	-- Part of the field's id: a new one empties it.
	form: number,
}

local PROVIDER = "provider:telegram"
local STEPS = { "Bot", "Your phone", "Confirm" }
local AT = { bot = 1, pair = 2, confirm = 3, done = 4 }

local token = ""

local function say(text: string): any
	return ui.text { text, size = "small", tone = "muted", wrap = true }
end

local function steps(now: number): any
	local parts: { any } = {}
	for index, label in STEPS do
		local state = if index < now then "done" elseif index == now then "now" else nil
		table.insert(parts, ui.row {
			align = "center",
			gap = "small",
			hug = true,
			shrink = false,
			ui.row {
				class = "telegram-step",
				state = state,
				align = "center",
				justify = "center",
				shrink = false,
				if index < now then ui.icon { name = "check", size = "small" } else ui.text { tostring(index), size = "small", weight = "semibold" },
			},
			ui.text { label, size = "small", weight = if index == now then "semibold" else "normal", tone = if index == now then nil else "muted" },
		})
		if index < #STEPS then
			table.insert(parts, ui.row { grow = true, height = 1, class = "telegram-line" })
		end
	end
	return ui.row { align = "center", gap = "small", shrink = false, table.unpack(parts) }
end

local function heading(title: string, about: string): any
	return ui.column { gap = "small", shrink = false, ui.text { title, size = "title", weight = "semibold", wrap = true }, say(about) }
end

local function numbered(index: number, ...: any): any
	return ui.row { gap = "small", shrink = false, ui.text { `{index}.`, tone = "muted" }, ui.column { grow = true, gap = "small", ... } }
end

local function may(yes: boolean, text: string): any
	return ui.row {
		gap = "small",
		align = "center",
		shrink = false,
		ui.icon { name = if yes then "check" else "x", size = "small", tone = if yes then "success" else "muted" },
		ui.text { text, size = "small", tone = if yes then nil else "muted", wrap = true },
	}
end

local function bot(props: Props, state: State, stands: any): { any }
	local ready = state.typed and not stands.busy
	return {
		heading("Make a bot of your own", "Telegram gives you one for free, in about a minute. Only you will be able to use it."),
		numbered(1,
			ui.text { "In Telegram, open @BotFather and send /newbot", wrap = true },
			ui.row { ui.button { "Open BotFather", icon = "external-link", small = true, variant = "outline", to = "app:open", msg = "https://t.me/BotFather" } }
		),
		numbered(2,
			ui.text { "Paste the token it gives you", wrap = true },
			ui.input {
				id = `token-{state.form}`,
				value = "",
				placeholder = "123456789:AAH…",
				secret = true,
				change = "token",
				submit = if ready then "connect" else nil,
			},
			say("It is kept with your other sign-ins on this computer. Chats never see it.")
		),
		ui.row {
			class = "telegram-note",
			gap = "small",
			shrink = false,
			ui.icon { name = "info", size = "small", tone = "muted" },
			ui.column { grow = true, say("Bot chats are not end-to-end encrypted: Telegram can read what you send and what Simple answers.") },
		},
		ui.row {
			align = "center",
			gap = "small",
			shrink = false,
			ui.button { "Cancel", variant = "ghost", msg = "leave" },
			ui.spacer(),
			stands.busy and loading { text = "Checking the token…" },
			ui.button { "Continue", variant = "primary", disabled = not ready, msg = "connect" },
		},
	}
end

-- What the last launch saved is there and can't be read: nothing is written
-- over it unless the user says so.
local function unread(): { any }
	return {
		heading("Your bot can't be read", "It is saved on this computer, but Simple can't open it. If your Keychain is locked, unlock it and try again. Or remove it, and connect a bot anew."),
		ui.row {
			align = "center",
			gap = "small",
			shrink = false,
			ui.button { "Cancel", variant = "ghost", msg = "leave" },
			ui.spacer(),
			ui.button { "Remove", variant = "outline", to = PROVIDER, msg = { forget = true } },
			ui.button { "Try again", variant = "primary", to = PROVIDER, msg = { read = true } },
		},
	}
end

local function pair(stands: any): { any }
	local link = stands.link
	return {
		heading("Open your bot on your phone", "Scan this with your phone's camera, then press Start in Telegram."),
		ui.column {
			class = "telegram-card",
			align = "center",
			shrink = false,
			if link
				then ui.row { shrink = false, ui.spacer(), qr_code { text = link, size = 176, tooltip = "The link that connects your phone" }, ui.spacer() }
				else ui.column {
					align = "center",
					justify = "center",
					gap = "normal",
					height = 176,
					ui.text { if stands.expired then "This link ran out" else "There is no link yet", tone = "muted" },
					ui.button { "New link", icon = "refresh-cw", small = true, variant = "outline", to = PROVIDER, msg = { pair = true } },
				},
			ui.text { stands.bot or "", weight = "medium" },
		},
		link and ui.row {
			justify = "center",
			gap = "small",
			shrink = false,
			ui.button { "Copy link", icon = "copy", small = true, variant = "outline", copy = link },
			ui.button { "Open on this computer", icon = "external-link", small = true, variant = "outline", to = "app:open", msg = link },
		},
		ui.row {
			align = "center",
			gap = "small",
			shrink = false,
			ui.button { "Back", variant = "ghost", to = PROVIDER, msg = { forget = true } },
			ui.spacer(),
			link and loading { text = "Waiting for you to press Start" },
		},
		link and say("The link works once, for 10 minutes."),
	}
end

local function confirm(stands: any): { any }
	local person = stands.person or {}
	return {
		heading("Is this you?", "This account pressed Start with your link."),
		ui.column {
			class = "telegram-card",
			shrink = false,
			ui.row {
				align = "center",
				gap = "normal",
				avatar { name = person.name or "?", size = "large", shape = "circle" },
				ui.column {
					grow = true,
					gap = "none",
					ui.text { person.name or "", weight = "semibold", truncate = true },
					ui.text { if person.username then `@{person.username}` else "No username", size = "small", tone = "muted", truncate = true },
				},
			},
			ui.row { ui.text { "Telegram ID", size = "small", tone = "muted" }, ui.spacer(), ui.text { person.id or "", size = "small", weight = "medium" } },
		},
		ui.column {
			gap = "small",
			shrink = false,
			ui.text { "This account will be able to", size = "small", weight = "semibold" },
			may(true, "Start chats and read their answers"),
			may(true, "Go on with the chats it started"),
		},
		ui.column {
			gap = "small",
			shrink = false,
			ui.text { "It will not be able to", size = "small", weight = "semibold" },
			may(false, "Allow what an agent asks: you do that on this computer"),
			may(false, "See your other chats"),
		},
		ui.row {
			align = "center",
			shrink = false,
			ui.button { "Not me", variant = "outline", to = PROVIDER, msg = { refuse = true } },
			ui.spacer(),
			ui.button {
				"Yes, connect",
				variant = "primary",
				-- An agent that presses it has the user asked, and told who it is.
				asks = `Let the Telegram account {person.name or "?"} ({if person.username then `@{person.username}, ` else ""}ID {person.id or "?"}) start chats here and read their answers?`,
				to = PROVIDER,
				msg = { confirm = person.id },
			},
		},
	}
end

local function done(stands: any): { any }
	return {
		heading("Telegram is connected", `Write to {stands.bot or "your bot"} to start a chat, while Simple is open and this computer awake.`),
		ui.column {
			gap = "small",
			shrink = false,
			may(true, "/new starts another chat"),
			may(true, "/stop stops the agent"),
		},
		ui.row { ui.spacer(), ui.button { "Done", variant = "primary", msg = "leave" } },
	}
end

return component {
	title = "Telegram Setup",
	category = "Simple",
	icon = "send",
	description = "The three steps that connect a Telegram bot of the user's: its token, its link on their phone, and their yes to who opened it.",
	when = "Simple's Settings only, under Connections' Add: the `telegram` provider takes them from no other page.",
	props = {
		["stands"] = "what the `telegram` provider last told, after `look`: { step, busy, unread?, error?, trouble?, bot?, link?, expired?, person? }",
		["leave"] = "message for the drawing component or mod, to close it",
	},
	styles = {
		[".telegram-setup"] = { padding = { 8, 12, 20, 12 }, gap = 20 },
		[".telegram-logo"] = { width = 40, height = 40, radius = 10, background = "#229ed9/16", color = "#229ed9" },
		[".telegram-step"] = { width = 20, height = 20, radius = 999, background = "secondary", color = "muted-foreground" },
		[".telegram-step:now"] = { background = "accent", color = "accent-foreground" },
		[".telegram-step:done"] = { background = "accent", color = "accent-foreground" },
		[".telegram-line"] = { background = "border" },
		[".telegram-card"] = { padding = 16, gap = 12, radius = 12, border = "all", border_color = "border" },
		[".telegram-note"] = { padding = 12, radius = 10, background = "secondary/60" },
	},
	example = {
		stands = { step = "pair", busy = false, bot = "@alex_simple_bot", link = "https://t.me/alex_simple_bot?start=0f1e2d3c4b5a69788796a5b4c3d2e1f0" },
		leave = "leave",
	},

	init = function(): State
		token = ""
		return { typed = false, form = 0 }
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		if type(msg) == "table" and msg.msg == "token" then
			token = msg.value or ""
			state.typed = string.match(token, "%S") ~= nil
			return state, nil
		elseif msg == "connect" or msg == "leave" then
			local typed = token
			token = ""
			state.typed = false
			state.form += 1
			if msg == "leave" then
				return state, { { to = "parent", msg = props.leave } }
			elseif string.match(typed, "%S") then
				return state, { { to = PROVIDER, msg = { connect = typed } } }
			end
			return state, nil
		end
		return nil, nil
	end,

	build = function(props: Props, state: State): any
		local stands = props.stands
		local now = AT[stands and stands.step or "bot"] or 1
		local body = if not stands
			then { loading { text = "Looking…" } }
			elseif stands.unread then unread()
			elseif now == 1 then bot(props, state, stands)
			elseif now == 2 then pair(stands)
			elseif now == 3 then confirm(stands)
			else done(stands)
		local problem = stands and (stands.error or stands.trouble)
		return ui.row {
			justify = "center",
			shrink = false,
			ui.column {
				class = "telegram-setup",
				grow = true,
				max_width = 460,
				ui.row {
					align = "center",
					gap = "normal",
					shrink = false,
					ui.row { class = "telegram-logo", align = "center", justify = "center", shrink = false, ui.icon { name = "send" } },
					ui.column { grow = true, gap = "none", ui.text { "Connect Telegram", weight = "semibold" }, say("Talk to Simple from your phone") },
				},
				steps(now),
				problem and ui.text { problem, size = "small", tone = "danger", wrap = true },
				table.unpack(body),
			},
		}
	end,
}
