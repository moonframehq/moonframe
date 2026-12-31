-- Only the guarded activity requests the private library. No document text
-- goes through app.library, topics or the chat.
local documents_library = use "documents-library"
local documents_page = use "documents-page"
local presence = use "documents-presence"

local PROVIDER = "provider:library"

-- A fresh instance asks for a fresh snapshot. Keep private files and
-- searches out of saved mod state, including its per-keystroke copies.
local library: any = nil
local query = ""

type State = {
	section: string,
	favorite: boolean?,
	confirm: boolean?,
	dim: ("sentence" | "paragraph")?,
	typewriter: boolean,
	preview: boolean,
	mono: boolean,
	show: string,
	hidden: boolean?,
	narrow: boolean?,
	page: boolean?,
	problem: string?,
}

local function send(state: State, message: any): (State, { any })
	return state, { { to = PROVIDER, msg = message } }
end

local function snapshot(state: State, incoming: any)
	local last = library and library.current
	local current = incoming.current
	-- A snapshot can cross an edit on its way to the provider. Only a new
	-- opening may replace the editor's text. Another window's save rotates
	-- our opening token, so its new draft also replaces the host-owned field.
	if last and current and last.opened == current.opened and not current.too_large then
		current.text = last.text
	end
	library = incoming
	state.confirm = nil
	state.problem = incoming.save_error
	state.favorite = nil
	if not current then
		state.page = false
		return
	end
	for _, doc in library.documents do
		if doc.id == current.id and doc.trashed == current.trashed then
			state.favorite = doc.favorite
			break
		end
	end
end

return mod {
	region = "activity",
	tab = { title = "Documents", icon = "file-text" },
	guarded = true,

	init = function(previous: State?): (State, { any })
		library, query = nil, ""
		local state: State = {
			section = "all", preview = false,
			mono = not previous or previous.mono, typewriter = previous and previous.typewriter or false,
			dim = previous and previous.dim, show = previous and previous.show or "words",
		}
		return state, {}
	end,

	update = function(state: State, msg: any)
		local event = if type(msg) == "table" then msg else {}
		local what = event.msg or msg
		if msg == "documents-shown" then
			return send(state, { watch = true })
		elseif event.library then
			snapshot(state, event.library)
			return
		elseif event.library_error then
			state.problem = event.library_error
			return
		elseif event.measured then
			state.narrow = event.width < 660
			return
		end

		local current = library and library.current
		if event.typed then
			if not current or current.trashed or current.opened ~= event.opened or current.id ~= event.typed then
				return
			end
			current.text = event.value
			return send(state, { save = { id = current.id, opened = current.opened, text = current.text } })
		elseif event.open or what == "new" then
			state.confirm = nil
			state.page = true
			state.preview = false
			if event.open then
				return send(state, { open = event.open, trashed = event.trashed })
			end
			state.section, query = "all", ""
			return send(state, { new = true })
		elseif event.section then
			state.section, query = event.section, ""
			state.confirm = nil
		elseif what == "query" or what == "clear" then
			query = if what == "clear" then "" else event.value or ""
		elseif what == "sidebar" then
			if state.narrow then
				state.page = false
			else
				state.hidden = not state.hidden
			end
		elseif what == "cycle-dim" then
			state.dim = if not state.dim then "sentence" elseif state.dim == "sentence" then "paragraph" else nil
		elseif what == "dim-off" then
			state.dim = nil
		elseif what == "typewriter" then
			state.typewriter = not state.typewriter
		elseif what == "preview" then
			state.preview = not state.preview
		elseif what == "font" then
			state.mono = not state.mono
		elseif event.show then
			state.show = event.show
		elseif current then
			local id = current.id
			if event.favorite == id and not current.trashed then
				return send(state, { favorite = id })
			elseif event.trash == id and not current.trashed then
				state.page = false
				return send(state, { trash = id })
			elseif event.restore == id and current.trashed then
				state.section, query = "all", ""
				return send(state, { restore = id })
			elseif what == "confirm" and current.trashed then
				state.confirm = true
			elseif what == "cancel" then
				state.confirm = nil
			elseif event.purge == id and current.trashed and state.confirm then
				state.confirm, state.page = nil, false
				return send(state, { purge = id })
			end
		end
	end,

	view = function(state: State, app, props: any)
		if not (props and props.shown) or app.window.hidden then
			return ui.icon "file-text"
		end
		if not library then
			return ui.column {
				presence { id = "screen" },
				grow = true, align = "center", justify = "center",
				ui.text { state.problem or "Opening documents…", tone = "muted" },
			}
		end
		local list = if state.narrow then not state.page else not state.hidden
		return ui.column {
			presence { id = "screen" },
			grow = true, gap = "none",
			state.problem and ui.text { state.problem, tone = "danger", wrap = true },
			ui.row {
				grow = true, gap = "none",
				ui.row { float = { top = 0, left = 0, right = 0 }, height = 1, scroll = "x", scrollbar = false, measure = { measured = true } },
				list and ui.column {
					width = if state.narrow then nil else 300, grow = state.narrow, shrink = false, gap = "none",
					documents_library { library = library, section = state.section, query = query },
				},
				(not state.narrow or state.page) and documents_page { state = state, doc = library.current },
			},
		}
	end,
}
