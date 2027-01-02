-- Which navigation shows on the left of Simple, and which there are. It
-- returns data and draws nothing: components/simple-frame draws the one picked.
--
--   icons      the activity bar (components/app-rail), Simple's own
--   none       nothing
--   <mod>      a package's mod of the region `navigation`
--   window-3   the one a chat's agent wrote for its window, once the user
--              agreed to have it everywhere
--
-- A chat's window says which goes with it in its `tab.props.navigation`: one of
-- those, or `own`, which it draws itself as `props.navigation` is true. That
-- counts only while the chat, or the app it is, shows, and not once the user
-- went back to their usual one there (`usual`). Theirs is `app.chat.interface`
-- (crates/moonframe-chat/src/interface.rs), picked in Settings. One that is
-- not there gives way to the next, and at last to the icons.

local chat_lookup = use "chat-lookup"
local look: any = chat_lookup {}
local entry = look.entry

type Style = { id: string, title: string, about: string? }
type Props = {
	-- The shell's `app`; without it, as in a preview, it draws an empty row.
	app: any,
	-- The shell's `state`, whose chat or app may bring one, and `usual`: the
	-- mods for which the user went back to theirs. Without it, only theirs.
	state: any?,
	-- Changes `usual` for the one that shows, and returns nothing.
	toggle: boolean?,
}

local RAIL = 48 -- how wide components/app-rail is
local WIDTH, LEAST, MOST = 240, 48, 400

local STYLES: { Style } = {
	{ id = "icons", title = "Icons", about = "Your chats, the Apps page and each app you keep." },
	{ id = "none", title = "None", about = "Nothing on the left." },
}

local function props_of(kind: any): any
	return if kind and type(kind.props) == "table" then kind.props else {}
end

-- The mod of the app, chat or saved UI that shows. None over Home and Earlier
-- Chats, nor for what someone sent, an example or a chat on another computer.
-- Without `app`, as in the shell's `update`, whatever is named is there.
local function showing(app: any, state: any): string?
	local service = (app and app.chat) or {}
	local function there(mod: string?): boolean
		return mod ~= nil and (app == nil or table.find(app.mods or {}, mod) ~= nil)
	end
	if there(state.app) then
		return state.app
	elseif state.home or state.history then
		return nil
	elseif state.example then
		local examples = if app then look.examples(service, app) else service.examples
		if entry(examples and examples.list, state.example) then
			return nil
		end
	end
	local copy = entry(service.copies, state.copy)
	if copy and copy.window then
		return nil
	end
	for _, chat in if state.current then state.chats else {} do
		if chat.n == state.current then
			local live = entry(service.chats, chat.chat)
			local mod = `window-{chat.window}`
			return if not (live and live.host) and there(mod) then mod else nil
		end
	end
	local saved = copy == nil and (app == nil or entry(service.saved, state.opened) ~= nil)
	return if saved and there(state.opened) then state.opened else nil
end

return component {
	title = "Simple Navigation",
	category = "Simple",
	icon = "panel-left",
	description = "Which navigation Simple shows on the left: the user's, or the one that goes with the chat shown.",
	when = "Simple's shell and its page of Settings only.",
	props = {
		["app"] = "the caller's `app`",
		["state"] = "the shell's `state`: what shows, which may ask for one",
		["toggle"] = "goes back to the user's usual one, or again to the one asked for, instead",
	},
	example = {},

	build = function(props: Props): any
		local app, state = props.app, props.state
		local mod = if state then showing(app, state) else nil
		if props.toggle then
			if mod then
				state.usual[mod] = not state.usual[mod] or nil
			end
			return ui.row {}
		end
		if not app then
			return ui.row {}
		end
		-- This runs with each word of an answer, so it looks up only the mods
		-- it needs, not every one there is.
		local function kind_of(name: string): any
			return look.kind_of(app, name)
		end
		local mods = app.mods or {}
		local styles: { Style } = table.clone(STYLES)
		local plugins = (app.regions and app.regions.navigation) or {}
		for _, name in plugins do
			local kind = kind_of(name)
			table.insert(styles, { id = name, title = if kind then kind.title else name, about = props_of(kind).about })
		end

		-- What draws the style `id`, or nil when it is not there. A saved UI
		-- draws its own only while it is the one that shows.
		local function found(id: any): any
			if id == "icons" then
				return { id = id, width = RAIL }
			elseif id == "none" then
				return { id = id, width = 0 }
			elseif type(id) ~= "string" or not table.find(mods, id) then
				return nil
			end
			local own = props_of(kind_of(id))
			if table.find(plugins, id) then
				return { id = id, mod = id, width = math.clamp(tonumber(own.width) or WIDTH, LEAST, MOST) }
			elseif
				own.navigation == "own"
				and (
					string.match(id, "^window%-%d+$")
					or (
						id == mod
						and (
							string.match(id, "^saved%-%d+$")
							or table.find((app.regions and app.regions.activity) or {}, id) ~= nil
						)
					)
				)
			then
				return { id = id, mod = id, own = true, width = math.clamp(tonumber(own.navigation_width) or WIDTH, LEAST, MOST) }
			end
			return nil
		end

		local picked = app.chat and app.chat.interface and app.chat.interface.navigation
		local usual = found(picked) or found "icons"
		if usual.own then
			local kind = kind_of(usual.id)
			table.insert(styles, { id = usual.id, title = if kind then kind.title else usual.id, about = "Made in one of your chats." })
		end

		local wanted = if mod then props_of(kind_of(mod)).navigation else nil
		local asked: any = nil
		if wanted == "own" then
			asked = found(mod)
		elseif wanted ~= nil and not (type(wanted) == "string" and (string.match(wanted, "^window%-") or string.match(wanted, "^saved%-"))) then
			-- Another chat's or saved UI's is not its to bring.
			asked = found(wanted)
		end
		if asked and asked.id == usual.id then
			asked = nil
		end
		local back = asked ~= nil and mod ~= nil and state.usual[mod] == true
		return {
			shown = if asked and not back then asked else usual,
			usual = usual.id,
			usual_width = usual.width,
			-- The chat brings another than the user's: whether it shows.
			brought = if asked then not back else nil,
			styles = styles,
		}
	end,
}
