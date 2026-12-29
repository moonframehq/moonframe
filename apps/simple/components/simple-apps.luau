-- What the activity bar holds (components/app-rail): the apps the user keeps,
-- then what chats' agents just made. An app is a mod drawn over the whole
-- window: a package's of the region `activity`, or a chat's window whose
-- `tab.props.app` says so, or one the user kept. It returns a list and draws
-- nothing, so the shell knows whether there is a bar before it lays out.
-- What is kept, and what was taken off, is the chat provider's
-- (crates/moonframe-chat/src/bar.rs): every window of Simple has the same.

type Props = {
	-- The shell's `app`; without it, as in a preview, it draws an empty row.
	app: any,
	-- The app that shows over the chats.
	open: string?,
	-- Every chat there is, each `{ window, chat }`.
	chats: { any }?,
}

-- How many apps just made show under the line. An older one is still its
-- chat's window, to keep from there.
local RECENT = 3

-- Simple's own apps start off the bar: opened from the View menu, each is there
-- while it shows, and stays if the user keeps it.
local OWN = { agents = true }

return component {
	title = "Simple Apps",
	category = "Simple",
	icon = "layout-grid",
	description = "Which apps Simple's activity bar holds: those kept, the plugins', and those chats just made.",
	when = "Simple's shell only.",
	props = {
		["app"] = "the shell's `app`",
		["chats"] = "every chat there is, each `{ window, chat }`",
		["open"] = "the app that shows over the chats",
	},
	example = {},

	build = function(props: Props): any
		local app = props.app
		if not app then
			return ui.row {}
		end
		local bar = (app.chat and app.chat.bar) or {}
		local kinds: { [string]: any } = {}
		for _, kind in app.kinds do
			local name = string.match(kind.kind, "^mod:(.+)$")
			if name then
				kinds[name] = kind
			end
		end
		local hidden: { [string]: boolean } = {}
		for _, name in bar.hidden or {} do
			hidden[name] = true
		end
		-- The chat whose window each is, while there is one.
		local of: { [string]: any } = {}
		for _, chat in props.chats or {} do
			of[`window-{chat.window}`] = chat
		end
		local listed: { [string]: boolean } = {}
		local all: { [string]: any } = {}
		local function add(list: { any }, name: string, kept: boolean)
			if listed[name] or table.find(app.mods, name) == nil then
				return
			end
			listed[name] = true
			local kind = kinds[name]
			local props_table = if kind and type(kind.props) == "table" then kind.props else nil
			local found = {
				id = name,
				title = if kind then kind.title else name,
				icon = (kind and kind.icon) or "layout-grid",
				kept = kept,
				chat = of[name],
				agents = if props_table and type(props_table.agents) == "table" then props_table.agents else nil,
				topbar = props_table ~= nil and (props_table.topbar == "own" or props_table.topbar == true),
				dot = name == "schedules" and app.chat and app.chat.scheduler and (app.chat.scheduler.pending > 0 or app.chat.scheduler.attention or app.chat.scheduler.unread),
			}
			all[name] = found
			table.insert(list, found)
		end
		local kept: { any }, recent: { any } = {}, {}
		for _, name in bar.kept or {} do
			add(kept, name, true)
		end
		-- A plugin was installed to be used, so it starts above the line. One
		-- taken off is offered again from the bar.
		local removed: { any } = {}
		for _, name in (app.regions and app.regions.activity) or {} do
			if name == "schedules" and props.open ~= name and not (app.chat and app.chat.scheduler and app.chat.scheduler.enabled) then
				continue
			end
			if OWN[name] then
				if props.open == name then add(recent, name, false) end
				continue
			end
			if not hidden[name] or (name == "schedules" and props.open == name) then
				add(kept, name, true)
			else
				local kind = kinds[name]
				table.insert(removed, { id = name, title = if kind then kind.title else name })
			end
		end
		local made: { any } = table.clone(props.chats or {})
		table.sort(made, function(a: any, b: any)
			return a.window > b.window
		end)
		for _, chat in made do
			local name = `window-{chat.window}`
			local kind = kinds[name]
			local declares = kind and type(kind.props) == "table" and kind.props.app == true
			if #recent < RECENT and declares and not hidden[name] then
				add(recent, name, false)
			end
		end
		return { kept = kept, recent = recent, removed = removed, all = all, any = #kept + #recent + #removed > 0 }
	end,
}
