-- Riptide's settings window (File > Settings), in a window of its own:
-- one page per group of the engine's settings, searchable, and Changed by
-- you, which lists every setting that differs from its default with a way
-- back. components/riptide-settings draws it; each change goes to the
-- provider as it is made, straight from the control (never from `update`),
-- and the footer undoes the last. The provider reads the values from
-- `app/preferences` while the window is open, on either engine.

local riptide_settings = use "riptide-settings"

local PROVIDER = "provider:torrent"

type State = { page: string, query: string, draft: { [string]: string } }

return mod<<State>> {
	title = "Settings",
	window = { size = { width = 920, height = 680 }, min_size = { width = 760, height = 520 } },
	subscribe = { "provider/torrent" },

	init = function(previous)
		local state = previous or {} :: any
		state.page = state.page or "connection"
		state.query = ""
		state.draft = state.draft or {}
		return state
	end,

	update = function(state, msg)
		if msg == "open" or (type(msg) == "table" and msg.open_page) then
			if type(msg) == "table" then
				state.page = msg.open_page
			end
			state.query = ""
			-- Reading only: the window shows what the engine has.
			return state, {
				{ to = "app:window", msg = { open = "settings", closed = "closed" } },
				{ to = PROVIDER, msg = { settings = "read" } },
			}
		elseif msg == "closed" then
			return state, { { to = PROVIDER, msg = { settings = "close" } } }
		elseif type(msg) == "table" then
			if msg.select then
				state.page = msg.select
				state.query = ""
			elseif msg.msg == "search" then
				state.query = msg.value or ""
			elseif msg.edit then
				state.draft[msg.edit] = msg.value or ""
			end
		elseif msg == "clear-search" then
			state.query = ""
		end
		return state
	end,

	view = function(state, app)
		return riptide_settings { data = app.torrent, page = state.page, query = state.query, draft = state.draft }
	end,
}
