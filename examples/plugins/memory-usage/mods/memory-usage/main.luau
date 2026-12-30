-- The memory Simple uses, in the line under the chat, and a sheet with what it
-- is made of: the app, each chat's agent, and the app's helpers. The figures
-- come from the plugin's `footprint` provider, which looks often only while
-- the sheet is open.

local WIDTH = 320
-- The sheet's padding on each side, from the `popover` rule in style.luau.
local INNER = WIDTH - 2 * 16
local CHATS_HEIGHT = 240

type State = {
	open: boolean,
	-- The chats' titles the shell knows, by their id.
	titles: { [string]: string },
}

local function amount(megabytes: number): string
	if megabytes < 1000 then
		return `{megabytes} MB`
	end
	return string.format("%.1f GB", megabytes / 1024)
end

-- The chats' titles, by the folder each works in.
local function by_folder(state: State, service: any): { [string]: string }
	local titles: { [string]: string } = {}
	for _, chat in (service and service.chats) or {} do
		if chat.cwd then
			-- Simple asks an agent for Home's ideas in a chat no list shows.
			local ideas = if string.match(chat.cwd, "/ideas$") then "Finding ideas for Home" else nil
			local title = state.titles[chat.id] or ideas or (chat.view and chat.view.title) or "Untitled chat"
			-- Of several in one folder nothing says which is which.
			titles[chat.cwd] = if titles[chat.cwd] then `A chat in {string.match(chat.cwd, "([^/]+)/*$") or chat.cwd}` else title
		end
	end
	return titles
end

local function row(label: string, megabytes: number, total: number, note: string?): Element
	return ui.column {
		gap = "small",
		shrink = false,
		tooltip = note,
		ui.row {
			align = "center",
			gap = "normal",
			ui.row { grow = true, ui.text { label, truncate = true } },
			ui.text { amount(megabytes), class = "muted" },
		},
		ui.row {
			class = "track",
			width = INNER,
			height = 4,
			gap = "none",
			ui.row { class = "fill", height = 4, width = INNER * math.clamp(megabytes / math.max(total, 1), 0, 1) },
		},
	}
end

local function programs(count: number): string
	return if count == 1 then "1 program" else `{count} programs`
end

local function sheet(state: State, footprint: any, service: any): Element
	local total = footprint.total
	local titles = by_folder(state, service)
	local chats = table.clone(footprint.chats)
	table.sort(chats, function(a: any, b: any)
		if a.memory ~= b.memory then
			return a.memory > b.memory
		end
		return a.cwd < b.cwd
	end)
	local rows: { Element } = {}
	for index, chat in chats do
		-- An agent is started ahead of the next chat, before there is one.
		rows[index] = row(titles[chat.cwd] or "Ready for a new chat", chat.memory, total, `Its agent, {programs(chat.processes)}`)
	end
	return ui.column {
		class = "memory-usage-sheet",
		gap = "normal",
		ui.row {
			align = "center",
			ui.text { "Memory", class = "sheet-title" },
			ui.spacer(),
			ui.text { amount(total), weight = "semibold" },
		},
		ui.divider(),
		row("Simple", footprint.app, total, "The app itself"),
		footprint.helper_count > 0
			and row("Helpers", footprint.helpers, total, `What plugins and connections run, {programs(footprint.helper_count)}`),
		#rows > 0 and ui.divider(),
		#rows > 0 and ui.text { "Chats", class = "muted" },
		#rows > 0 and ui.column { gap = "normal", max_height = CHATS_HEIGHT, scroll = true, table.unpack(rows) },
	}
end

return mod<<State>> {
	region = "status-right",
	title = "Memory Usage",
	order = 60,
	subscribe = { "simple/chats", "provider/footprint" },

	styles = {
		[".memory-usage"] = { padding = { 2, 6 }, gap = 5, radius = 6, color = "muted-foreground" },
		[".memory-usage:hover"] = { background = "list-hover" },
		-- Not the status line's own color.
		[".memory-usage-sheet"] = { color = "foreground" },
	},

	init = function(previous: any)
		-- The sheet is closed after a reload, when the provider may still
		-- look often for it.
		return { open = false, titles = (previous and previous.titles) or {} }, { send "provider:footprint" "rest" }
	end,

	update = function(state, msg)
		if type(msg) == "table" and msg.topic == "simple/chats" then
			state.titles = (msg.value and msg.value.titles) or {}
			return
		elseif type(msg) == "table" and msg.topic == "provider/footprint" then
			-- Another window opened, or closed its sheet, while this one shows.
			if state.open and msg.value and msg.value.watching == false then
				return state, { send "provider:footprint" "watch" }
			end
			return
		elseif msg ~= "toggle" and msg ~= "close" then
			return
		end
		local open = msg == "toggle" and not state.open
		if open == state.open then
			return
		end
		state.open = open
		return state, { send "provider:footprint" (if open then "watch" else "rest") }
	end,

	view = function(state, app)
		local footprint = app.footprint
		local total = footprint and footprint.total
		if total == nil then
			return ui.row {}
		end
		return ui.popover {
			open = state.open,
			dismiss = "close",
			side = "top",
			align = "end",
			width = WIDTH,
			ui.row {
				class = "memory-usage",
				align = "center",
				msg = "toggle",
				tooltip = if state.open then nil else "Memory used by Simple and its agents",
				accessibility_label = `Memory used: {amount(total)}`,
				ui.icon { name = "memory-stick", size = "small" },
				ui.text { amount(total), size = "small" },
			},
			-- `app.chat` changes with every word an agent writes: read only
			-- while the sheet shows its titles.
			content = if state.open then sheet(state, footprint, app.chat) else ui.row {},
		}
	end,
}
