-- Only the shell's mounted activity can ask. Keep all private replies,
-- draft text and per-control keys out of state, topics and child props.
local presence = use "downloads-presence"
local progress = use "progress"

type State = { hidden: boolean?, covered: boolean?, narrow: boolean? }

local function key(): string
	return string.format("%08x%08x", math.random(0, 0x7fffffff), math.random(0, 0x7fffffff))
end

local server: any
local page: any
local problem: string?
local waiting: string?
local pending: string?
local click, form = key(), key()
local draft, query, limit = "", "", ""
local confirm: string?

local function clear()
	server, page, waiting, pending, problem, confirm = nil, nil, nil, nil, nil, nil
	draft, query, limit, click, form = "", "", "", key(), key()
end

-- Guarded mods can still receive provider messages. Only a current local
-- control has this key. The separate reply key never authorizes a click.
local function press(action: string, value: any?): any
	return { click = click, action = action, value = value }
end

local function ask(state: State, action: string, value: any?, hash: string?): (State, { any })
	click, waiting, pending, problem, confirm = key(), key(), action, nil, nil
	return state, { { to = "provider:torrent", msg = {
		action = action, request = waiting, value = value, hash = hash,
	} } }
end

local function update(state: State, msg: any, props: any): ...any
	if not (props and props.shown) then return end
	local event: any = if type(msg) == "table" then msg else {}
	if event.topic == "app/window" then
		state.hidden = event.value.hidden
		if state.hidden then clear() end
		return
	elseif event.topic == "simple/app-chat-shown" then
		if type(event.value) == "table" and event.value.app == "downloads" then
			state.covered = event.value.show == "full"
			if state.covered then clear() end
		end
		return
	end
	if state.hidden or state.covered then return end
	if msg == "downloads-shown" and not waiting and not server then
		return ask(state, "describe")
	elseif event.measured and type(event.width) == "number" then
		state.narrow = event.width < 620
		return
	elseif waiting and event.request == waiting then
		if event.error then
			if pending == "connect" then form = key() end
			problem = event.error
		elseif pending == "describe" and event.server then
			server = event
		elseif server and event.page then
			page = event.page
			limit = ""
			if pending == "query" then query = draft end
		end
		waiting, pending, click = nil, nil, key()
		return
	end
	if event.click ~= click then return end
	local action = event.action
	if action == "disconnect" then
		local configuration = server
		clear()
		server = configuration
		return state, { { to = "provider:torrent", msg = "disconnect" } }
	elseif action == "describe" and not server then
		return ask(state, action)
	elseif waiting or not server then
		return
	elseif not page then
		if action == "connect" then return ask(state, action) end
		return
	end

	local selected = page.selected
	if action == "cancel" then
		confirm, problem, click = nil, nil, key()
		return
	elseif action == "refresh" or action == "back" or action == "server" or action == "rules"
		or action == "more" or action == "less" then
		return ask(state, action)
	elseif selected then
		local hash = selected.row.id
		if action == "overview" or action == "trackers" or action == "peers" or action == "files" then
			return ask(state, action, nil, hash)
		end
		if not server.writable then return end
		if action == "limit" then
			limit, problem, confirm = event.value, nil, nil
			return
		end
		local amount: number?
		if action == "download-limit" or action == "upload-limit" then
			amount = tonumber(limit)
			if not string.match(limit, "^%d+$") or not amount or amount > 2000000 then
				problem = "Enter a whole number from 0 to 2,000,000 KiB/s."
				return
			end
		elseif action ~= selected.control or (action ~= "pause" and action ~= "resume") then
			return
		end
		if confirm ~= action then
			confirm, click, problem = action, key(), nil
			return
		end
		return ask(state, action, amount, hash)
	elseif action == "edit" then
		draft = event.value
	elseif action == "query" or action == "clear" then
		draft = if action == "clear" then "" else event.value or draft
		if #draft > 512 then
			problem = "Shorten the search to 512 bytes."
			return
		end
		return ask(state, "query", draft)
	elseif action == "filter" or action == "sort" or action == "select" or action == "next" or action == "previous" then
		return ask(state, action, event.value)
	end
end

local function muted(label: string): Element
	return ui.text { label, size = "small", tone = "muted", wrap = true }
end

local function button(label: string, action: string, active: boolean?, disabled: boolean?): Element
	return ui.button {
		label, msg = press(action), variant = if active then "primary" else "outline", small = true,
		disabled = disabled or (waiting ~= nil and action ~= "disconnect" and action ~= "describe"),
	}
end

local function pair(label: string, value: string): Element
	return ui.row {
		class = "dl-line", align = "start",
		ui.column { width = 132, shrink = false, muted(label) },
		ui.column { grow = true, ui.text { if value == "" then "—" else value, wrap = true, size = "small" } },
	}
end

local function pairsView(rows: any): Element
	local items: { Element } = {}
	for _, row in rows do
		table.insert(items, pair(row[1], row[2]))
	end
	return ui.column { gap = "none", table.unpack(items) }
end

local function pager(info: any, count: number, detail: boolean): Element
	local n = #info.rows
	return ui.row {
		align = "center", gap = "small", shrink = false,
		muted(if n == 0 then "0 results" else `{info.offset + 1}–{info.offset + n} of {count}`),
		ui.spacer(),
		if count > n then button("Previous", if detail then "less" else "previous", false, info.offset == 0) else nil,
		if count > n then button("Next", if detail then "more" else "next", false, info.offset + n >= count) else nil,
	}
end

local function transfer(row: any, narrow: boolean?, selectable: boolean): Element
	return ui.column {
		class = if selectable then "dl-transfer" else "dl-selected",
		msg = if selectable then press("select", row.id) else nil,
		shrink = false, gap = "small",
		ui.row {
			align = "center", gap = "small",
			ui.icon { row.icon, tone = row.tone, size = "small" },
			ui.column { grow = true, ui.text { row.name, weight = "medium", truncate = selectable, wrap = not selectable, tooltip = row.name } },
			muted(row.size),
			selectable and ui.icon { "chevron-right", size = "small", tone = "muted" },
		},
		ui.row {
			align = "center", gap = "small", wrap = true,
			progress { value = row.progress, width = if narrow then 80 else 120, tone = row.tone, percent = false },
			ui.text { row.percent, size = "small", style = { font = "mono" } },
			ui.text { row.status, size = "small", tone = row.tone },
			row.eta ~= "" and muted(`ETA {row.eta}`),
			not narrow and ui.spacer(),
			muted(`↓ {row.down}    ↑ {row.up}`),
		},
	}
end

local function strip(options: { { string } }, action: string, current: string): Element
	local items: { Element } = {}
	for _, item in options do
		local active = current == item[1]
		local order = if action == "sort" and active then (if page.descending then " ↓" else " ↑") else ""
		table.insert(items, ui.row {
			class = "dl-choice", msg = press(action, item[1]), selected = active, shrink = false,
			ui.text { item[2] .. order, size = "small", weight = if active then "semibold" else "normal" },
		})
	end
	return ui.row { scroll = "x", gap = "none", shrink = false, table.unpack(items) }
end

local function transfers(narrow: boolean?): Element
	local rows: { Element } = {}
	for _, row in page.rows do
		table.insert(rows, transfer(row, narrow, true))
	end
	return ui.column {
		grow = true, gap = "small",
		ui.row {
			gap = "small", align = "center",
			ui.input {
				id = "dl-query", value = draft, grow = true, placeholder = "Name, tag:work, size:>1gb…",
				change = press("edit"), submit = press("query"),
			},
			button("Search", "query"), (draft ~= "" or query ~= "") and button("Clear", "clear"),
		},
		strip({
			{ "all", `All {page.total}` }, { "downloading", "Downloading" }, { "seeding", "Seeding" },
			{ "stopped", "Paused" }, { "active", "Active" }, { "queued", "Queued" }, { "completed", "Complete" },
			{ "stalled", "Stalled" }, { "errored", "Errors" }, { "tracker-error", "Tracker errors" },
		}, "filter", page.filter),
		strip({
			{ "name", "Name" }, { "progress", "Progress" }, { "size", "Size" }, { "down", "Down" },
			{ "up", "Up" }, { "eta", "ETA" }, { "added", "Added" }, { "ratio", "Ratio" },
		}, "sort", page.sort),
		if #rows > 0 then ui.column { grow = true, scroll = "y", gap = "none", table.unpack(rows) }
		else ui.column {
			grow = true, align = "center", justify = "center",
			ui.icon { "download", tone = "muted", size = 28 },
			ui.text { if page.total == 0 then "No transfers on this server" else "No matching transfers", weight = "medium" },
			muted(if page.total == 0 then "Add a transfer in qBittorrent, then refresh." else "Try another filter or search."),
		},
		pager(page, page.count, false),
	}
end

local function detailList(detail: any): Element
	local items: { Element } = {}
	for _, r in detail.rows do
		local title, description
		if detail.tab == "files" then
			title, description = r.name, `{r.percent} of {r.size}   ·   {r.priority} priority`
		elseif detail.tab == "peers" then
			title = `{r.address}   {r.client}`
			description = `{r.percent}   ·   {r.connection}   ·   {r.encryption}   ·   ↓ {r.down}   ↑ {r.up}`
		elseif detail.tab == "trackers" then
			title = `{r.host}   ·   {r.status}`
			description = `Seeds {r.seeds}   ·   Leechers {r.leeches}` .. (if r.next ~= "" then `   ·   Next {r.next}` else "")
		else
			title = r.name
			description = (if r.enabled then "Enabled" else "Disabled") .. `   ·   {r.feeds} feeds   ·   {r.category}`
		end
		table.insert(items, ui.column {
			class = "dl-line", gap = "small", shrink = false,
			ui.text { title, wrap = true, weight = "medium" }, muted(description),
		})
	end
	return ui.column {
		grow = true,
		if #items == 0 then ui.column { grow = true, align = "center", justify = "center", muted(`No {detail.tab} reported`) }
		else ui.column { grow = true, scroll = "y", gap = "none", table.unpack(items) },
		pager(detail, detail.total, true),
	}
end

local function controls(t: any): Element
	if not server.writable then return muted("Read-only connection") end
	if confirm then
		local question = if confirm == "resume" then "Resume this transfer? It may download or seed immediately."
			elseif confirm == "pause" then "Pause this transfer? Check any seeding requirements first."
			else (if confirm == "download-limit" then "Set download limit to " else "Set upload limit to ")
				.. (if tonumber(limit) == 0 then "unlimited?" else `{limit} KiB/s?`)
		return ui.row {
			wrap = true, align = "center", gap = "small",
			ui.text { question, wrap = true }, button("Cancel", "cancel"), button("Confirm", confirm, true),
		}
	end
	return ui.row {
		wrap = true, align = "center", gap = "small",
		t.control and button(if t.control == "resume" then "Resume" else "Pause", t.control, true),
		ui.input { id = "dl-limit", width = 110, value = limit, placeholder = "KiB/s", change = press("limit") },
		button("Limit down", "download-limit"), button("Limit up", "upload-limit"),
	}
end

local function inspector(t: any, narrow: boolean?): Element
	local detail = page.detail
	return ui.column {
		grow = true, gap = "small",
		transfer(t.row, narrow, false),
		controls(t),
		ui.row {
			scroll = "x", gap = "small", shrink = false,
			button("Overview", "overview", not detail), button("Trackers", "trackers", detail and detail.tab == "trackers"),
			button("Peers", "peers", detail and detail.tab == "peers"), button("Files", "files", detail and detail.tab == "files"),
		},
		if detail then detailList(detail) else ui.column {
			grow = true, scroll = "y", gap = "none",
			pair("Rate limits", `↓ {t.download}   ↑ {t.upload}`),
			server.writable and muted("Enter a whole KiB/s value above. Use 0 to remove one limit."),
			pair("Sharing rules", `Ratio {t.ratio}   ·   Minutes {t.minutes}   ·   Inactive {t.inactive}`),
			pair("Swarm", `{t.seeds} seeds   ·   {t.peers} peers`), pair("Tags", t.tags),
			pairsView(t.general),
		},
	}
end

local function settings(): Element
	local detail = page.detail
	return ui.column {
		grow = true,
		ui.row {
			wrap = true, gap = "small", align = "center",
			button("Server settings", "server", detail.tab == "server"),
			button("RSS rules", "rules", detail.tab == "rules"), muted("Read-only"),
		},
		if detail.tab == "rules" then detailList(detail) else ui.column {
			grow = true, scroll = "y", gap = "none",
			pair("Web UI", server.server), pair("Version", `{page.version}   ·   API {page.api}`),
			pair("Connection", page.connection), pair("Peers", tostring(page.peers)),
			pair("Free space", page.free), pair("Rate profile", if page.alt then "Alternative" else "Standard"),
			pairsView(detail.rows),
		},
	}
end

-- The host owns the fields. Username and password edits go straight to
-- the private provider. Replace the fields after every attempted sign-in.
local function credential(name: string, placeholder: string): Element
	return ui.input {
		id = `dl-{name}-{form}`, placeholder = placeholder, secret = name == "password",
		width = 232, disabled = waiting ~= nil, to = "provider:torrent",
		change = { credential = name, for_server = server.server },
	}
end

local function welcome(): Element
	return ui.column {
		grow = true, scroll = "y", align = "center", justify = "center", gap = "normal",
		ui.icon { "download", size = 32, tone = "accent" },
		ui.text { "qBittorrent", size = "title", weight = "semibold" },
		if server then ui.column {
			align = "center",
			ui.text { server.server, weight = "medium", wrap = true },
			credential("username", "Username"),
			credential("password", "Password · session only"),
			muted(if server.writable then "Manage individual transfers. Nothing starts on connect." else "Read-only access."),
			button(if waiting then "Connecting…" else "Connect", "connect", true),
		} else ui.column {
			align = "center", muted("Requires the native torrent provider."), button("Check configuration", "describe"),
		},
		muted("To change servers, set SIMPLE_QBITTORRENT_URL before starting Simple. Remote servers require HTTPS."),
	}
end

return mod {
	region = "activity",
	tab = { title = "Downloads", icon = "download" },
	guarded = true,
	saved = false,
	subscribe = { "app/window", "simple/app-chat-shown" },
	styles = {
		[".dl-choice"] = { padding = { 5, 9 }, radius = 6, color = "muted-foreground" },
		[".dl-choice:hover"] = { background = "list-hover" },
		[".dl-choice:selected"] = { background = "accent/12", color = "foreground" },
		[".dl-line"] = { padding = { 8, 4 }, border = "bottom", border_color = "border" },
		[".dl-transfer"] = { padding = { 10, 8 }, border = "bottom", border_color = "border" },
		[".dl-transfer:hover"] = { background = "list-hover" },
		[".dl-selected"] = { padding = 10, radius = 8, background = "accent/8" },
		[".dl-stats"] = { padding = { 8, 10 }, radius = 8, background = "muted-foreground/8" },
	},

	init = function(): State
		clear()
		return {}
	end,

	update = update,

	view = function(state: State, app, props: any)
		if not (props and props.shown) or state.covered or app.window.hidden then
			return ui.icon "download"
		end
		local inside = page and (page.selected or page.detail)
		return ui.column {
			grow = true, padding = "normal", gap = "normal",
			presence { id = "screen" },
			ui.row { float = { left = 0, right = 0, top = 0 }, height = 1, scroll = "x", scrollbar = false, measure = { measured = true } },
			ui.row {
				align = "center", wrap = true, gap = "small",
				if inside then button("Transfers", "back") else ui.text { "Downloads", weight = "semibold", size = "large" },
				ui.spacer(),
				page and button("Server", "server"), page and button("Refresh", "refresh"),
				(page or pending == "connect") and button("Disconnect", "disconnect"),
			},
			problem and ui.text { problem, tone = "warning", wrap = true },
			page and ui.row {
				class = "dl-stats", align = "center", wrap = true, gap = "normal",
				ui.icon { "arrow-down", tone = "accent" }, ui.text { page.down, weight = "medium" },
				ui.icon { "arrow-up", tone = "success" }, ui.text { page.up, weight = "medium" },
				ui.spacer(), muted(if waiting then "Updating…" elseif state.narrow then "Snapshot" else `{page.free} free   ·   Manual refresh`),
			},
			if not page then welcome() elseif page.selected then inspector(page.selected, state.narrow)
			elseif page.detail then settings() else transfers(state.narrow),
		}
	end,
}
