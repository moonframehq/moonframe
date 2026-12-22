-- The command palette (⌘K), Help > Keyboard Shortcuts (⌘/) and the question
-- a torrent action picked in the palette asks, for the shell (main.luau),
-- from its one list of actions: the same list makes its menus.
--
-- A pick reaches the shell's `update`, which another mod can also send to,
-- so a pick never changes torrents itself: it asks, and only the button
-- here sends to the torrent provider, as the toolbar's buttons do. The
-- menus' keys (shown in both lists) act at once.

local command_palette = use "command-palette"
local dialog = use "dialog"
local kbd = use "kbd"
local shortcuts = use "shortcuts"

type Action = {
	id: string,
	label: string,
	icon: string?,
	group: string,
	shortcut: string?,
	msg: any,
	to: string?,
}

type Props = {
	-- The actions with an id, in menu order, each with its menu as `group`.
	actions: { Action },
	palette: boolean?,
	keys: boolean?,
	-- The torrent action picked in the palette, asked about.
	confirm: Action?,
	torrent: any,
}

local PROVIDER = "provider:torrent"
-- The most torrents listed by name, from the list as it is filtered.
local MOST_TORRENTS = 500

local FILTERS = {
	{ key = "status", kind = "status", title = "Status" },
	{ key = "categories", kind = "category", title = "Category" },
	{ key = "tags", kind = "tag", title = "Tag" },
	{ key = "trackers", kind = "tracker", title = "Tracker" },
}

-- What each torrent action asked about does, in a line.
local SAYS: { [string]: string } = {
	["pause-all"] = "Stops every running torrent and remembers which. Resume What Ran starts exactly those again.",
	["resume-all"] = "Starts the torrents Pause Everything stopped, and only those.",
	["leak-check"] = "Compares the address trackers see with this computer's own.",
}

-- The palette's rows: the actions, each filter, then the torrents by name.
local function commands(actions: { Action }, torrent: any): { any }
	local rows: { any } = {}
	local paused = torrent and torrent.paused or 0
	for _, action in actions do
		local row: any = { id = action.id, label = action.label, icon = action.icon, group = action.group, shortcut = action.shortcut }
		if action.id == "resume-all" then
			row.disabled = paused == 0
			row.disabled_reason = "Nothing was paused"
			row.detail = if paused > 0 then `{paused} paused` else nil
		end
		table.insert(rows, row)
	end
	local filters = torrent and torrent.filters
	for _, group in FILTERS do
		for _, item in (filters and filters[group.key]) or {} do
			if item.id ~= "" or item.count > 0 then
				table.insert(rows, {
					id = `filter:{group.kind}:{item.id}`,
					label = `{group.title}: {item.label}`,
					detail = tostring(item.count),
					icon = "list-filter",
					group = "Filter",
				})
			end
		end
	end
	local list = torrent and torrent.rows
	for index = 1, math.min(list and #list or 0, MOST_TORRENTS) do
		local row = list[index]
		table.insert(rows, { id = `torrent:{row.id}`, label = row.name, detail = row.status, icon = row.icon or "file", group = "Torrents" })
	end
	return rows
end

-- The shortcuts sheet: every action with a key, by menu.
local function key_groups(actions: { Action }): { any }
	local groups: { any } = {}
	local by_title: { [string]: any } = {}
	for _, action in actions do
		if action.shortcut then
			local group = by_title[action.group]
			if not group then
				group = { title = action.group, items = {} }
				by_title[action.group] = group
				table.insert(groups, group)
			end
			table.insert(group.items, { keys = action.shortcut, label = action.label })
		end
	end
	return groups
end

local function question(action: Action, torrent: any): Element
	local selection = torrent and torrent.selection
	local says = SAYS[action.id]
		or if selection and selection.name and selection.name ~= ""
			then `On {selection.name}.`
			else "On the checked torrents, else the selected one."
	return dialog {
		open = true,
		dismiss = "confirm-close",
		title = `{action.label}?`,
		icon = action.icon,
		size = "small",
		plain = true,
		actions = {
			ui.button { "Cancel", msg = "confirm-close", variant = "ghost" },
			ui.button { action.label, msg = action.msg, to = PROVIDER, variant = "primary" },
		},
		ui.text { says },
		action.shortcut and ui.row {
			gap = "small",
			align = "center",
			ui.text { "Next time, press", tone = "muted", size = "small" },
			kbd { keys = action.shortcut, small = true },
			ui.text { "to do it at once.", tone = "muted", size = "small" },
		},
	}
end

return component {
	title = "Riptide palette",
	category = "Riptide",
	icon = "command",
	description = "Riptide's command palette, keyboard shortcuts sheet, and the question a torrent action picked in the palette asks.",
	when = "Riptide's shell only.",
	props = {
		["actions"] = "the shell's actions with an id: { id, label, icon, group, shortcut, msg, to }",
		["palette"] = "show the palette; picks arrive as { run = id }, Esc as \"palette-close\"",
		["keys"] = "show the shortcuts; Esc sends \"keys-close\"",
		["confirm"] = "the torrent action to ask about; its button sends to the provider, Cancel sends \"confirm-close\"",
		["torrent"] = "app.torrent",
	},

	example = {
		palette = true,
		actions = {
			{ id = "start", label = "Start", icon = "play", group = "Torrent", shortcut = "secondary-shift-s", msg = { start = true }, to = PROVIDER },
			{ id = "find", label = "Find", icon = "search", group = "Torrent", shortcut = "secondary-f", msg = "find", to = "toolbar" },
		},
	},

	build = function(given: Props?)
		local props: Props = given or { actions = {} }
		return ui.column {
			gap = "none",
			shrink = false,
			-- Built only while it shows: the torrents' names cost nothing
			-- while it is closed.
			props.palette and command_palette {
				open = true,
				dismiss = "palette-close",
				commands = commands(props.actions, props.torrent),
				placeholder = "Run a command, pick a filter or find a torrent…",
			},
			props.keys and shortcuts {
				open = true,
				dismiss = "keys-close",
				groups = key_groups(props.actions),
				subtitle = "Torrent actions work on the checked torrents, else the selected one.",
			},
			props.confirm and question(props.confirm :: Action, props.torrent),
		}
	end,
}
