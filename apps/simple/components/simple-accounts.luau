-- The accounts Simple is signed in to, shown as a page of Settings (`page`),
-- and in the shell the questions about them: may this chat use one, and may
-- it make this one change. The `accounts`
-- provider keeps the tokens and makes the requests; here the user signs in,
-- answers, and takes a yes back.
--
-- What a change would send stays in this module's memory, for as long as the
-- question is open: it can be a whole letter, and state is saved to disk.

local account_row = use "account-row"
local dialog = use "dialog"
local icon_button = use "icon-button"
local sign_in = use "sign-in"

type Ask = { id: number, party: string, account: string, kind: string }

type Props = { accounts: any, chats: { [string]: string }?, page: boolean? }

type State = {
	-- The service open in the list.
	service: string?,
	-- The question put off; it comes back with the button.
	later: number?,
	-- One was just allowed: the next waits for a click of its own, so a
	-- double click never answers a question nobody read.
	pause: boolean,
	-- Redraws as details come in.
	heard: number,
}

local details: { [number]: { what: string, text: string } } = {}

local ROOM = { width = 680, height = 560 }

local function find(accounts: any, id: string): any
	for _, service in accounts.services or {} do
		if service.id == id then
			return service
		end
	end
	return nil
end

local function form(service: any, id: string, about: string?): any
	return sign_in {
		id = id,
		name = service.name,
		icon = service.icon,
		about = about,
		auth = service.auth,
		methods = service.methods,
		to = "provider:accounts",
		account = service.id,
	}
end

local function name_of(props: Props, party: string): string
	local title = (props.chats or {})[party]
	if title then
		return `“{title}”`
	end
	-- Any mod can ask, a package's too: it is never taken for a chat.
	return if string.match(party, "^window%-%d+$") then `a chat no longer in the list ({party})` else `the add-on “{party}”, not a chat`
end

-- The chats that may use an account, or were told no, with the way back.
local function allowed(props: Props): { any }
	local rows: { any } = {}
	for _, kind in { "grants", "denied" } do
		for _, one in props.accounts[kind] or {} do
			local service = find(props.accounts, one.account)
			if service then
				local yes = kind == "grants"
				table.insert(rows, ui.row {
					key = `{kind}-{one.party}-{one.account}`,
					class = "simple-accounts-chat",
					align = "center",
					gap = "normal",
					ui.column {
						grow = true,
						gap = "none",
						ui.text { (string.gsub(name_of(props, one.party), "^%l", string.upper)), truncate = true },
						ui.text { if yes then `Can use {service.name}` else `Not allowed to use {service.name}`, size = "small", tone = "muted" },
					},
					ui.button {
						if yes then "Take back" else "Allow",
						small = true,
						variant = "outline",
						to = "provider:accounts",
						msg = if yes then { revoke = one.party, account = one.account } else { allow = one.party, account = one.account },
					},
				})
			end
		end
	end
	return rows
end

local function list(props: Props, state: State): any
	local rows: { any } = {}
	for _, service in props.accounts.services or {} do
		local open = state.service == service.id
		table.insert(rows, account_row {
			name = service.name,
			icon = service.icon,
			about = service.about,
			auth = service.auth,
			open = open,
			msg = { service = service.id },
			open and form(service, service.id),
		})
	end
	local chats = allowed(props)
	if #chats > 0 then
		table.insert(rows, ui.text { "Chats", class = "simple-accounts-label" })
		for _, row in chats do
			table.insert(rows, row)
		end
	end
	local unsaved = props.accounts.unsaved
	if unsaved then
		table.insert(rows, 1, ui.row {
			class = "simple-accounts-chat",
			align = "center",
			gap = "normal",
			ui.column {
				grow = true,
				gap = "none",
				ui.text { "Your last change is not saved", tone = "warning" },
				ui.text { `It holds until Simple quits, then the chats can use what they could before: {unsaved}`, size = "small", tone = "muted", wrap = true },
			},
			ui.button { "Try again", small = true, variant = "outline", to = "provider:accounts", msg = { save = true } },
		})
	end
	return ui.column {
		gap = "small",
		ui.text { "Simple keeps these. Chats ask you before they use one, and never see a password or key.", size = "small", tone = "muted", wrap = true },
		table.unpack(rows),
	}
end

local function question(props: Props, ask: Ask, service: any): any
	local signed_in = service.auth.status == "signed_in"
	local detail = details[ask.id]
	local change = ask.kind == "change"
	local chat = string.match(ask.party, "^window%-%d+$") ~= nil
	local body: { any } = {}
	if not signed_in then
		table.insert(body, ui.text { `First sign in to {service.name}. Then you decide whether {if chat then "this chat" else "it"} may use it.`, wrap = true })
		table.insert(body, form(service, `ask-{service.id}`))
	elseif change then
		table.insert(body, ui.text { if detail then `It wants to {detail.what}. This is all it sends:` else "Loading what it sends…", wrap = true })
		if detail then
			table.insert(body, ui.column {
				class = "simple-accounts-sends",
				scroll = true,
				max_height = 240,
				ui.text { detail.text, class = "simple-accounts-text", wrap = true },
			})
		end
	else
		table.insert(body, ui.text { service.access, wrap = true })
		table.insert(body, ui.text { "This lasts until you take it back in Settings, under Accounts.", size = "small", tone = "muted", wrap = true })
	end
	local function answer(allow: boolean): any
		return { answer = ask.id, allow = allow }
	end
	local buttons: { any } = { { label = "Don't allow", msg = answer(false), variant = "ghost" } }
	if signed_in then
		table.insert(buttons, { label = if change then "Allow once" else "Allow", msg = answer(true), variant = "primary", disabled = change and detail == nil })
	end
	return dialog {
		open = true,
		dismiss = { later = ask.id },
		title = if change then `Change something in {service.name}?` else `Use your {service.name} account?`,
		subtitle = `Asked by {name_of(props, ask.party)}`,
		icon = service.icon,
		tone = if change then "warning" else nil,
		buttons = buttons,
		ui.column { gap = "normal", table.unpack(body) },
	}
end

-- The first question not put off.
local function next_ask(props: Props, state: State): Ask?
	for _, ask in props.accounts.asks or {} do
		if ask.id > (state.later or 0) then
			return ask
		end
	end
	return nil
end

return component {
	title = "Simple Accounts",
	category = "Simple",
	icon = "key-round",
	description = "The services Simple is signed in to and which chats may use them, as a Settings page; in the shell, the question before a chat does.",
	when = "Simple's shell and its Settings page only: the `accounts` provider takes sign-ins and answers from no other mod.",
	props = {
		["accounts"] = "the mod's `app.accounts`",
		["chats"] = "each chat's title, by its window's mod",
		["page"] = "the list, for Settings, in place of the questions",
	},
	styles = {
		[".simple-accounts-chat"] = { padding = { 6, 12 } },
		[".simple-accounts-label"] = { size = "small", weight = "medium", color = "muted-foreground", padding = { 10, 12, 2, 12 } },
		[".simple-accounts-sends"] = { background = "secondary", radius = 8, padding = { 10, 12 } },
		[".simple-accounts-text"] = { font = "mono", size = "small" },
	},
	example = {
		page = true,
		accounts = {
			services = { { id = "fastmail", name = "Fastmail", icon = "mail", about = "Let windows read your mail", access = "It can read your mail.", methods = { { kind = "token" } }, auth = { status = "signed_out" } } },
			asks = {},
			grants = {},
			denied = {},
		},
	},

	init = function(previous: State?, props: Props): (State, { any })
		local state: State = previous or { pause = false, heard = 0 }
		state.pause = false
		state.later = nil
		if props.page then
			return state, {}
		end
		-- What it was told went with the last load of this file.
		return state, { { to = "provider:accounts", msg = { details = true } } }
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		if msg == "open" then
			-- The question put off comes back.
			state.later = nil
			state.pause = false
			return state, { { to = "app:grow", msg = ROOM } }
		elseif msg == "resume" then
			state.pause = false
		elseif type(msg) ~= "table" then
			return nil, nil
		elseif msg.service then
			state.service = if state.service == msg.service then nil else msg.service
		elseif msg.later then
			state.later = msg.later
		elseif msg.ask then
			-- The page asks nothing: the shell, which has the chat, does.
			if props.page then
				return nil, nil
			end
			-- Any question needs room; a launcher has none.
			if msg.text then
				details[msg.ask] = { what = tostring(msg.what), text = msg.text }
				state.heard += 1
			end
			return state, { { to = "app:grow", msg = ROOM } }
		elseif msg.answer then
			details[msg.answer] = nil
			state.pause = msg.allow == true
			return state, { { to = "provider:accounts", msg = { answer = msg.answer, allow = msg.allow } } }
		else
			return nil, nil
		end
		return state, nil
	end,

	build = function(props: Props, state: State)
		if props.page then
			return list(props, state)
		end
		local asks = props.accounts.asks or {}
		local ask = next_ask(props, state)
		local service = ask and find(props.accounts, ask.account)
		local over: any = nil
		if ask and service and state.pause then
			over = dialog {
				open = true,
				dismiss = { later = ask.id },
				title = "One more question",
				subtitle = `Asked by {name_of(props, ask.party)}`,
				icon = service.icon,
				ui.row { ui.button { "Show it", variant = "primary", msg = "resume" }, ui.spacer() },
			}
		elseif ask and service then
			over = question(props, ask, service)
		end
		-- Only while there is something to say: a question put off, or a change
		-- that is not saved, which Settings shows with a way to try again.
		local button: any = nil
		if #asks > 0 then
			button = icon_button { icon = "key-round", size = "small", tooltip = "A chat asks for an account", active = true, msg = "open" }
		elseif props.accounts.unsaved then
			button = icon_button { icon = "key-round", size = "small", tooltip = "An account change is not saved", tone = "danger", to = "app:window", msg = { open = "settings-accounts" } }
		end
		-- With no button it takes no place, nor the gap beside one.
		return ui.row { float = if button then nil else "top-left", shrink = false, button, over }
	end,
}
