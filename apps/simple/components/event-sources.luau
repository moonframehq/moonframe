-- The services whose builds, alerts and messages Simple hears: a row each,
-- whose form connects one, then shows where to send from. What is typed goes
-- to the `events` provider once, which keeps it in the keyring. Nothing of it,
-- and no address it answers with, is in this component's state, which the app
-- saves.

local account_row = use "account-row"
local copy_field = use "copy-field"
local event_kinds = use "event-kinds"
local segmented = use "segmented"
local settings_row = use "settings-row"

type Props = { query: string? }

type State = {
	-- The kind whose form is open.
	kind: string?,
	via: string,
	-- Counts forms, so that a sent one's fields are empty again.
	form: number,
	-- The source whose token is typed anew.
	token_for: string?,
	busy: boolean,
	error: string?,
	-- Counts what was heard, so each draws.
	heard: number,
}

-- What the provider last said, which has addresses and secrets in it.
local connect: any = {}
local typed: { [string]: string } = {}
-- A source on its way to the provider, until the app lets it reach its host.
local waiting: any = nil

local function send(msg: any): any
	return { to = "provider:events", msg = msg }
end

local function kind_of(id: string?): any
	local found: any = if id then event_kinds { id = id } else {}
	return (found :: { any })[1]
end

local function cleared(state: State)
	typed = {}
	waiting = nil
	state.form += 1
	state.error = nil
	state.token_for = nil
end

-- The host a source needs leave for, past those the provider names itself: a
-- name, or an address whose name the app takes.
local function asks_for(kind: string): string?
	local base: string, server: string = typed.base or "", typed.server or ""
	if kind == "grafana" and base ~= "" then
		return base
	elseif kind == "ntfy" and server ~= "" and server ~= "ntfy.sh" then
		return server
	end
	return nil
end

local function add(state: State): { any }?
	local kind = kind_of(state.kind)
	if not kind or state.busy then
		return nil
	end
	local wanted: any = { kind = kind.id, via = if kind.ways then state.via else nil }
	for _, field in kind.fields do
		local value = typed[field.id] or ""
		if field.needed and value == "" then
			state.error = `{field.title} is needed.`
			return nil
		elseif value ~= "" then
			wanted[field.id] = value
		end
	end
	state.busy = true
	state.error = nil
	local host = asks_for(kind.id)
	if not host then
		return { send { add = wanted } }
	end
	-- A new host is reached only once the app said so.
	waiting = wanted
	return { { to = "app:allow-http", msg = { provider = "events", host = host, reply = { granted = true } } } }
end

local function form(state: State, kind: any): any
	local fields: { any } = {}
	for _, field in kind.fields do
		table.insert(fields, settings_row {
			title = field.title,
			description = field.about,
			stacked = true,
			ui.input {
				id = `event-{kind.id}-{field.id}-{state.form}`,
				value = typed[field.id] or "",
				placeholder = field.hint,
				secret = field.secret,
				width = 380,
				change = { field = field.id },
				submit = "add",
			},
		})
	end
	return ui.column {
		gap = "small",
		shrink = false,
		ui.column { gap = "none", shrink = false, table.unpack(fields) },
		kind.ways and settings_row {
			title = "Comes through",
			description = "ntfy.sh keeps messages for 12 hours, for when this computer is off. The Sheprd relay keeps nothing, and nobody in between can read them later.",
			stacked = true,
			segmented { small = true, options = { { id = "ntfy", label = "ntfy" }, { id = "relay", label = "Relay" } }, selected = state.via, event = "via" },
		},
		kind.id == "github" and ui.text {
			if connect.github then "Runs are read back with your GitHub account after a time away." else "Sign in to GitHub under Services to read private repositories back after a time away. Public ones need no account.",
			class = "event-note",
			wrap = true,
		},
		ui.row { shrink = false, ui.button { `Connect {kind.name}`, small = true, variant = "primary", disabled = state.busy, msg = "add" } },
	}
end

local WORDS: { [string]: string } = { live = "Listening", waiting = "Listening; nothing has come yet", connecting = "Connecting…" }

-- One that is connected, under its kind: to see its address again, or to give
-- it a token. Removing it, and who may read it, are in Settings' own list.
local function source(state: State, one: any): any
	return ui.column {
		key = `source-{one.id}`,
		gap = "small",
		shrink = false,
		ui.row {
			align = "center",
			gap = "small",
			shrink = false,
			ui.column {
				grow = true,
				gap = "none",
				ui.text { if #(one.repos or {}) > 0 then table.concat(one.repos, ", ") else one.title, truncate = true },
				ui.text { one.error or WORDS[one.status] or "In trouble", size = "small", tone = if one.error then "danger" else "muted", wrap = true },
			},
			ui.button { "Address", small = true, variant = "ghost", msg = { setup = one.id } },
			one.kind ~= "webhook" and one.kind ~= "github" and ui.button { "Token", small = true, variant = "ghost", msg = { token_for = one.id } },
		},
		state.token_for == one.id and ui.input {
			id = `event-token-{one.id}-{state.form}`,
			value = "",
			focus = true,
			secret = true,
			placeholder = "Paste a new token, then Enter; empty takes it away",
			change = { field = "renewed" },
			submit = { renew = one.id },
		},
	}
end

local function setup(now: any): any
	local kind = kind_of(now.kind)
	local signs = now.kind == "github"
	for _, one in connect.sources or {} do
		if one.id == now.id and kind.signs and one.via == "relay" then
			signs = true
		end
	end
	local steps: { string } = table.clone(kind.steps)
	if signs and kind.signs then
		table.insert(steps, 3, kind.signs)
	end
	local drawn: { any } = {}
	for index, step in steps do
		table.insert(drawn, ui.text { `{index}. {step}`, wrap = true })
	end
	return ui.column {
		gap = "small",
		shrink = false,
		ui.column { gap = "small", shrink = false, table.unpack(drawn) },
		now.url and copy_field { label = "URL", text = now.url },
		signs and copy_field { label = "Secret", text = now.secret },
		ui.text { "Who has the URL can write to your events, so give it to that service alone.", class = "event-note", wrap = true },
		ui.row { shrink = false, ui.button { "Done", small = true, variant = "outline", msg = "done" } },
	}
end

return component {
	title = "Event Sources",
	category = "Simple",
	icon = "activity",
	description = "Connects the services whose builds, alerts and messages Simple hears: GitHub Actions, Grafana, Cloudflare, ntfy and any webhook.",
	when = "Inside the connection catalogue only: the `events` provider takes sources, and tells their addresses, on no other page.",
	props = { ["query"] = "only the services these words fit" },
	styles = {
		[".event-note"] = { size = "small", color = "muted-foreground" },
	},
	example = {},

	init = function(previous: State?): (State, { any })
		typed = {}
		connect = {}
		waiting = nil
		return {
			kind = previous and previous.kind, via = "ntfy", form = if previous then previous.form + 1 else 1,
			token_for = nil, busy = false, error = nil, heard = 0,
		}, { send { watch = true } }
	end,

	leave = function(): { any }
		typed = {}
		connect = {}
		return { send { watch = false } }
	end,

	update = function(state: State, msg: any): (State?, { any }?)
		if msg == "add" then
			return state, add(state)
		elseif msg == "done" then
			return state, { send { setup = false } }
		elseif type(msg) ~= "table" then
			return nil, nil
		elseif msg.field then
			typed[msg.field] = msg.value
			return nil, nil
		elseif msg.connect then
			connect = msg.connect
			state.heard += 1
		elseif msg.reply == "events" then
			state.busy = false
			if msg.ok then
				cleared(state)
			else
				state.error = msg.error or "That did not work."
			end
		elseif msg.granted then
			local wanted = waiting
			waiting = nil
			if msg.error or not wanted then
				state.busy = false
				state.error = msg.error
				return state, nil
			end
			return state, { send { add = wanted } }
		elseif msg.kind then
			state.kind = if state.kind == msg.kind then nil else msg.kind
			cleared(state)
			return state, if connect.setup then { send { setup = false } } else nil
		elseif msg.via then
			state.via = msg.via
		elseif msg.setup then
			return state, { send { setup = msg.setup } }
		elseif msg.token_for then
			state.token_for = if state.token_for == msg.token_for then nil else msg.token_for
		elseif msg.renew then
			local value = typed.renewed or ""
			typed.renewed = nil
			return state, { send { token = { id = msg.renew, value = value } } }
		else
			return nil, nil
		end
		return state, nil
	end,

	build = function(props: Props, state: State): any
		local rows: { any } = {}
		for _, kind in (event_kinds { query = props.query } :: any) :: { any } do
			local open = state.kind == kind.id
			local mine: { any } = {}
			local trouble: string? = nil
			for _, one in connect.sources or {} do
				if one.kind == kind.id then
					trouble = trouble or one.error
					table.insert(mine, (source(state, one)))
				end
			end
			local count = #mine
			local showing = open and connect.setup and connect.setup.kind == kind.id
			table.insert(rows, account_row {
				name = kind.name,
				icon = kind.icon,
				about = if count == 0 then kind.about elseif count == 1 then "1 connected" else `{count} connected`,
				auth = { status = "signed_out", error = trouble },
				open = open,
				button = if count > 0 then "Manage" else "Connect",
				msg = { kind = kind.id },
				open and ui.column {
					gap = "normal",
					shrink = false,
					if showing then setup(connect.setup) else ui.column {
						gap = "normal",
						shrink = false,
						count > 0 and ui.column { gap = "small", shrink = false, table.unpack(mine) },
						form(state, kind),
					},
					(state.error or connect.error) and ui.text { state.error or connect.error, size = "small", tone = "danger", wrap = true },
				},
			})
		end
		return #rows > 0 and ui.column {
			gap = "none",
			shrink = false,
			ui.text { "Builds, alerts and messages", class = "catalogue-group" },
			table.unpack(rows),
		} or ui.row { shrink = false }
	end,
}
