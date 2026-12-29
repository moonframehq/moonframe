-- How the open chats of Simple show together, and which ways there are. It
-- returns data and draws nothing: components/chat-sheets draws them.
--
--   single     the current chat alone, Simple's own
--   <mod>      a package's mod of the region `layout`, which says where each
--              goes (components/layout-asks)
--
-- The current chat's holds: what the user picked for it, else what its agent
-- asked for in its window's `tab.props.layout`, else the layout it was picked
-- in, else theirs everywhere (`app.chat.interface`, picked in Settings). One
-- that is not there gives way to the next, and at last to `single`.

local chat_lookup = use "chat-lookup"
local layout_asks = use "layout-asks"
local look: any = chat_lookup {}
local asks: any = layout_asks { data = true }

type Style = { id: string, title: string, icon: string?, about: string? }
type Props = {
	-- The shell's `app`; without it, as in a preview, it draws an empty row.
	app: any,
	-- The shell's `state`. Without it, only the user's own.
	state: any?,
	-- The current chat's window shows, or would with room: it is told.
	window: boolean?,
	-- Something else than a chat shows, or there is no room: only `single`.
	alone: boolean?,
	-- What is taken from the app's window, by what shows around the chats.
	taken: { width: number, height: number }?,
}

local SINGLE = "single"

-- A short name for `text`, for the id of what tells the shell of it.
local function stamp(text: string): string
	local sum = 7
	for index = 1, #text do
		sum = (sum * 31 + string.byte(text, index)) % 999983
	end
	return `layout-{sum}`
end

return component {
	title = "Simple Layout",
	category = "Simple",
	icon = "columns-2",
	description = "Which layout Simple shows the open chats in: the user's, or the one that goes with the current chat.",
	when = "Simple's shell and its page of Settings only.",
	props = {
		["app"] = "the caller's `app`",
		["state"] = "the shell's `state`: the open chats, and what was picked for each",
		["window"] = "the current chat has a window that shows",
		["alone"] = "there is no chat to show, or no room for two",
		["taken"] = "what shows around the chats takes from the app's window",
	},
	example = {},

	build = function(props: Props): any
		local app, state = props.app, props.state
		if not app then
			return ui.row {}
		end
		local styles: { Style } = { { id = SINGLE, title = "One Chat", icon = "square", about = "The current chat alone." } }
		local there = { [SINGLE] = true }
		for _, name in (app.regions and app.regions.layout) or {} do
			-- A chat's own window or a saved one is no plugin of the user's.
			if string.match(name, "^window%-") or string.match(name, "^saved%-") then
				continue
			end
			local kind = look.kind_of(app, name)
			local own = if kind and type(kind.props) == "table" then kind.props else {}
			there[name] = true
			table.insert(styles, { id = name, title = if kind then kind.title else name, icon = kind and kind.icon, about = if type(own.about) == "string" then own.about else nil })
		end
		local picked = app.chat and app.chat.interface and app.chat.interface.layout
		local usual: string = if there[picked] then picked else SINGLE
		if not state then
			return { usual = usual, styles = styles }
		end

		local kept = state.layout or {}
		local current = state.current or state.last + 1
		local asked: any = nil
		for _, chat in if state.current then state.chats else {} do
			if chat.n == current then
				local kind = look.kind_of(app, `window-{chat.window}`)
				asked = if kind and type(kind.props) == "table" then kind.props.layout else nil
			end
		end
		local shown = usual
		for _, one in { (kept.picked or {})[tostring(current)] or false, asked or false, kept.held or false } :: { any } do
			if there[one] then
				shown = one
				break
			end
		end
		local out: any = { usual = usual, styles = styles, shown = shown, asked = if there[asked] then asked else nil }
		if #styles == 1 then
			-- With no plugin there is nothing to ask, nor to look up. What the
			-- last one placed goes.
			if kept.ask and kept.ask.layout ~= SINGLE then
				out.ask = { id = "layout-gone", msg = { arrange = { layout = SINGLE, chats = {}, width = 0, height = 0 } } }
			end
			return out
		end

		-- The open chats, as they were opened, and a new one last.
		local sheets: { any } = {}
		local records = look.records(app)
		local by_n = {}
		for _, chat in state.chats do
			by_n[chat.n] = chat
		end
		for _, n in kept.open or {} do
			local chat = by_n[n]
			local live = chat and records[chat.chat]
			-- One not loaded has nothing to show yet.
			if chat and (live or n == current) then
				local kind = look.kind_of(app, `window-{chat.window}`)
				table.insert(sheets, { n = n, chat = chat, live = live, title = look.title_of(live, chat), icon = if chat.window == 0 then "git-branch" else (kind and kind.icon) or "message-square", current = n == current, busy = live ~= nil and live.view ~= nil and live.view.status == "working", waiting = live ~= nil and live.waiting == true })
			end
		end
		if not state.current then
			table.insert(sheets, { n = current, title = "New chat", icon = "square-pen", current = true })
		end
		out.sheets = sheets
		-- By name over them, also while there is room for one alone.
		out.tabs = if shown ~= SINGLE and not props.alone and #sheets > 1 then sheets else nil

		-- What the plugin is told, and never more: which there are, not what
		-- they are called or say.
		local told: { any } = {}
		local mark = shown
		for _, sheet in sheets do
			local window = sheet.current and props.window == true
			table.insert(told, { chat = sheet.n, current = sheet.current, window = window })
			mark ..= ` {sheet.n}{if sheet.current then "c" else ""}{if window then "w" else ""}`
		end
		local taken = props.taken or { width = 0, height = 0 }
		local on = shown ~= SINGLE and not props.alone
		-- Another than the user's own, which goes on in a chat clicked in it.
		local other = shown ~= usual
		-- Their tabs are open also while something else shows.
		local several = shown ~= SINGLE
		mark ..= ` {taken.width} {taken.height} {on} {other} {several}`
		out.ask = { id = stamp(mark), msg = { arrange = { layout = if on then shown else SINGLE, chats = told, other = other, several = several, width = taken.width, height = taken.height } } }

		if on and kept.ask and kept.ask.layout == shown then
			out.columns = asks.shown(state)
		end
		return out
	end,
}
