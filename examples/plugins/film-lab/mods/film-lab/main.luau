-- Only the shown activity talks to the private photo worker. A remount
-- asks for the window's current preview instead of persisting file paths.
local viewer = use "image-viewer"
local editor = use "photo-editor"
local roll = use "photo-roll"
local panels: { [string]: string } = { open = "open", save = "save", folder = "folder", import = "open", card = "folder", batch = "save" }
local types = { "jpg", "jpeg", "png", "heic", "tif", "tiff", "dng", "raf", "cr2", "cr3", "arw", "nef", "rw2", "orf" }

type State = { [string]: any }

local function send(state: State, message: any): (State, { any })
	if message.action == "select" then
		state.generation = (state.generation or 0) + 1
		state.target = message.index
		message = { action = "select", index = message.index, generation = state.generation }
	end
	state.busy = message.action
	return state, { { to = "provider:photo", msg = message } }
end

type Mark = { index: number, id: string }

local function indices(state: State): { Mark }
	local selected: { Mark } = {}
	if not state.library then return selected end
	for _, entry in state.library.entries do
		if entry.id and state.marks[tostring(entry.index)] == entry.id then
			table.insert(selected, { index = entry.index, id = entry.id })
		end
	end
	return selected
end

local function updateLibrary(state: State, library: any)
	state.library = library
	local kept = {}
	for _, item in indices(state) do kept[tostring(item.index)] = item.id end
	state.marks = kept
end

local function develop(state: State): ...any
	state.original, state.error, state.loupe, state.probe = false, nil, false, nil
	if state.busy == "develop" then
		state.queued = true
		return
	end
	return send(state, { action = "develop", recipe = state.recipe, draft = state.draft or nil, zoomed = (state.draft and state.zoom ~= nil) or nil })
end

local function picked(state: State, e: any): ...any
	local pending = state.pending
	if type(pending) ~= "table" or e.token ~= pending.token or e.picked ~= pending.picked then return end
	state.pending, state.busy = nil, nil
	if e.cancelled then return end
	local path = e.path or (e.paths and e.paths[1])
	if not path then
		state.error = "Choose a photo or folder."
		return
	end
	local request: any = { action = e.picked, token = e.token, path = path }
	if e.picked == "import" then request.path, request.paths = nil, e.paths end
	if panels[e.picked] == "save" then request.metadata = state.metadata or nil end
	if e.picked == "batch" then request.indices = indices(state) end
	return send(state, request)
end

local function navigate(state: State, step: number): ...any
	local lib = state.library
	if not lib or #lib.entries == 0 then return end
	for i, entry in lib.entries do
		if entry.index == (state.target or lib.selected) then
			local nextItem = lib.entries[i + step]
			if nextItem then return send(state, { action = "select", index = nextItem.index }) end
			if state.busy then return end
			local page = lib.page + step
			if page < 1 or page > lib.pages then return end
			state.advance = step
			return send(state, { action = "page", page = page })
		end
	end
	return send(state, { action = "select", index = lib.entries[1].index })
end

local function update(state: State, msg: any, props: any): ...any
	if not (props and props.shown) then return end
	local e = if type(msg) == "table" then msg else {}
	if e.generation then
		if state.busy ~= "select" or e.generation ~= state.generation then return end
		state.target = nil
	end
	if e.tile_problem then
		state.notice = e.tile_problem
		return
	end
	if e.credits then
		state.credits, state.busy = e.credits, nil
		return
	end
	if msg == "done-reading" then
		state.credits = nil
		return
	end
	if e.indexing then
		state.busy = "indexing"
		return
	end
	if e.measured then
		state.narrow, state.width = e.width < 910, e.width
		return
	end
	if e.msg == "view" then
		state.zoom, state.center = e.zoom, e.center
		if state.loupe and type(state.photo) == "table" and not state.photo.proposal then
			if state.busy == "inspect" then state.pan = true
			elseif not state.busy then return send(state, { action = "inspect", center = e.center or { 0.5, 0.5 } }) end
		end
		return
	elseif e.msg == "probe" then
		state.probe = `{e.x}, {e.y}    {table.concat(e.display or {}, "  ")}`
		return
	elseif e.tiles then
		updateLibrary(state, e.tiles)
		return
	elseif e.job and not e.photo and not e.empty then
		state.job = e.job
		if e.started then state.busy = nil end
		return
	elseif e.problem then
		state.busy, state.queued, state.pending, state.advance = nil, false, nil, nil
		state.error = e.problem
		state.recipe = state.photo and state.photo.recipe
		return
	elseif e.empty or e.photo then
		state.apple = e.apple
		local action = state.busy
		updateLibrary(state, e.library)
		state.photo, state.busy, state.job = e.photo, nil, e.job
		if not e.library or action == "page" or action == "search" or action == "apply" or action == "roll" or action == "indexing" or (action and panels[action]) then
			state.marks = {}
		end
		if action == "backup" then state.notice = "Catalogue backed up" end
		if action == "apply" then state.notice = "Variants saved" end
		if state.advance then
			local step = state.advance
			state.advance = nil
			local entries = e.library.entries
			local entry = entries[if step > 0 then 1 else #entries]
			if entry then return send(state, { action = "select", index = entry.index }) end
		end
		if e.empty then
			state.query = e.library and e.library.query
			return
		end
		if action == "open" or action == "select" or action == "watch" then
			state.zoom, state.center, state.original, state.loupe, state.probe = nil, nil, false, false, nil
			local notes = e.photo.notes or {}
			state.tags, state.album = notes.tags, notes.album
		end
		if state.pan and action == "inspect" then
			state.pan = nil
			return send(state, { action = "inspect", center = state.center or { 0.5, 0.5 } })
		end
		if state.queued then
			state.queued = false
			return develop(state)
		end
		state.recipe = e.photo.recipe
		return
	elseif e.panel and e.panel == state.pending and type(e.token) == "string" then
		state.pending = { picked = e.panel, token = e.token }
		local picker: any = { kind = panels[e.panel], reply = state.pending }
		if picker.kind == "open" then
			picker.types, picker.multiple = if state.apple then types else { "jpg", "jpeg", "png" }, e.panel == "import"
			picker.prompt = if picker.multiple then "Copy to library" else "Open photo"
		elseif picker.kind == "folder" then
			picker.prompt = if e.panel == "card" then "Copy entire folder" else "Browse folder"
		elseif e.panel == "batch" then
			picker.name = "Developed"
		else
			picker.name = string.gsub(state.photo.name, "%.[^.]+$", "") .. "-developed.png"
		end
		return state, { { to = "app:pick", msg = picker } }
	elseif e.picked then return picked(state, e) end

	if msg == "stop-import" and state.busy == "indexing" then
		return send(state, { action = "stopimport" })
	end
	if state.busy == "select" then
		if e.action == "select" then return send(state, e) end
		if msg == "previous" or msg == "next" then return navigate(state, if msg == "next" then 1 else -1) end
	end
	if state.busy and state.busy ~= "develop" then return end
	state.error, state.notice = nil, nil
	if e.field == "changes" or e.field == "album" or e.field == "tags" or e.field == "query" then
		state[e.field] = e.value
		return
	end
	if not state.busy then
		if type(msg) == "string" and panels[msg] then
			state.pending = msg
			return send(state, { action = "panel", kind = msg })
		elseif e.action then return send(state, e)
		elseif msg == "close" or msg == "grid" or msg == "backup" or msg == "cancel" or msg == "roll" then
			return send(state, { action = msg })
		elseif msg == "dismiss" then return send(state, { action = "dismiss" })
		elseif msg == "results" then
			state.results = not state.results
			return
		elseif msg == "metadata" then
			state.metadata = not state.metadata
			return
		elseif msg == "guides" then
			state.guides = not state.guides
			return
		elseif msg == "review" then return send(state, { action = "review", text = state.changes or "" })
		elseif msg == "apply" then return send(state, { action = "apply", indices = indices(state) })
		elseif msg == "previous" or msg == "next" then return navigate(state, if msg == "next" then 1 else -1)
		elseif msg == "search" or e.stars then
			return send(state, { action = "search", query = state.query or "", stars = e.stars or state.library.stars })
		elseif e.mark then
			for _, entry in state.library.entries do
				if entry.index == e.mark and entry.thumb then
					local key = tostring(e.mark)
					state.marks[key] = if state.marks[key] then nil else entry.id
					break
				end
			end
			return
		elseif msg == "marks" then
			if next(state.marks) then
				state.marks = {}
				return
			end
			for _, entry in state.library.entries do if entry.thumb then state.marks[tostring(entry.index)] = entry.id end end
			return
		elseif e.rating and state.photo then
			return send(state, { action = "organize", rating = e.rating, tags = state.tags or "", album = state.album or "" })
		elseif msg == "loupe" then
			state.loupe = not state.loupe
			if state.loupe then return send(state, { action = "inspect", center = state.center or { 0.5, 0.5 } }) end
			return
		end
	end
	if not state.photo then return end
	if msg == "compare" then state.original, state.split = not state.original, false
	elseif msg == "split" then state.split, state.original = not state.split, false
	elseif state.photo.readonly then return
	elseif msg == "reset" then
		state.draft = false
		state.recipe = { stock = state.recipe.stock, exposure = 0, contrast = 0, grain = 20 }
		return develop(state)
	elseif e.stock or e.adjust or e.aspect or e.anchor then
		local key = e.adjust or "stock"
		local value = e.value
		if e.stock then value = e.stock end
		if e.anchor then
			local crop = state.recipe.crop
			local x = if e.anchor == "x" then (1 - crop[3]) * value / 100 else crop[1]
			local y = if e.anchor == "y" then (1 - crop[4]) * value / 100 else crop[2]
			key, value = "crop", { x, y, crop[3], crop[4] }
		elseif e.aspect then
			local aspect = if e.aspect == 0 then 1 else e.aspect * state.photo.height / state.photo.width
			local w, h = math.min(1, aspect), math.min(1, 1 / aspect)
			key, value = "crop", { (1 - w) / 2, (1 - h) / 2, w, h }
		end
		local draft = e.phase == "down" or e.phase == "move"
		if state.recipe[key] == value and not (state.draft and not draft) then return end
		state.draft = draft
		local recipe = table.clone(state.recipe)
		recipe[key] = value
		state.recipe = recipe
		return develop(state)
	end
end

local function jobStatus(job: any, expanded: boolean?): Element?
	if not job then return nil end
	local items: { any } = {}
	local failed = 0
	for _, item in job.items do
		if item.error then failed += 1 end
		if expanded then table.insert(items, ui.text { item.name .. "  ·  " .. (item.error or "Saved"), size = "small" }) end
	end
	local status = if job.cancelled then "Cancelled" elseif job.done then "Export complete" else "Exporting…"
	return ui.column { padding = "small", shrink = false,
		ui.row { align = "center",
			ui.text { `{status}    {#job.items - failed} / {job.total} saved`, tone = if failed > 0 then "danger" else "muted" },
			ui.button { "Details", small = true, variant = "ghost", msg = "results" },
			ui.button { if job.done then "Dismiss" else "Cancel", small = true, variant = "ghost", msg = if job.done then "dismiss" else "cancel" },
		},
		if expanded then ui.column { max_height = 110, scroll = "y", table.unpack(items) } else nil,
	}
end

local keys: any = { left = "previous", right = "next", ["secondary-z"] = { action = "history", redo = false },
	["secondary-shift-z"] = { action = "history", redo = true } }
for i = 0, 5 do keys[tostring(i)] = { rating = i } end

return mod {
	region = "activity", tab = { title = "Film Lab", icon = "aperture" }, guarded = true, saved = false,
	init = function(_, props: any): (State, { any })
		if props and props.shown then return send({ marks = {} }, { action = "watch" }) end
		return {}, {}
	end,
	update = update,
	view = function(state: State, app, props: any)
		if not (props and props.shown) then return ui.icon "aperture" end
		local caps: any = app.capabilities or {}
		if caps.photo == false then
			return ui.column { grow = true, align = "center", justify = "center",
				ui.text { "Film Lab needs a build with the photo feature.", tone = "muted" } }
		end
		if state.credits then
			return ui.column { grow = true, padding = "normal", keys = { escape = "done-reading" },
				ui.row { align = "center", shrink = false,
					ui.text { "Film profile credits and license", weight = "semibold" }, ui.spacer(),
					ui.button { "Back to photo", msg = "done-reading", variant = "outline" } },
				ui.column { grow = true, scroll = "y", ui.text { state.credits, size = "small", wrap = true } },
			}
		end
		local photo, lib = state.photo, state.library
		local busy = state.busy ~= nil
		local exporting = state.job and not state.job.done
		local function button(label: string, msg: any, active: boolean?, disabled: boolean?)
			return ui.button { label, msg = msg, small = true, variant = if active then "primary" else "ghost", disabled = busy or disabled }
		end
		local status = state.error or state.notice or (photo and photo.readonly and "Newer recipe preserved read-only. Showing default development.")
			or (if busy and state.busy ~= "develop" and state.busy ~= "panel" and state.busy ~= "inspect" then "Working…" else nil)
		return ui.column {
			grow = true, gap = "none", keys = if photo and not photo.proposal then keys else nil,
			ui.row { float = { left = 0, right = 0, top = 0 }, height = 1, scroll = "x", scrollbar = false, measure = { measured = true } },
			if (photo or lib) and not (photo and photo.proposal) then ui.row { padding = "normal", gap = "small", align = "center", border = "bottom", shrink = false, scroll = "x", scrollbar = false,
				if lib and photo then button("Library", "grid") else button("Open photo", "open"),
				if not photo then button("Open folder", "folder") else nil,
				if not photo then button("Import files", "import") else nil,
				if photo and not state.narrow then ui.text { photo.name, truncate = true, weight = "medium" } else nil,
				ui.spacer(),
				photo and button("Undo", { action = "history", redo = false }, false, not photo.undo),
				photo and button("Redo", { action = "history", redo = true }, false, not photo.redo),
				photo and button(if state.original then "Show edit" else "Original", "compare", state.original),
				photo and button("Compare", "split", state.split),
				photo and button("Export PNG", "save", true, exporting or photo.readonly),
				ui.button { icon = "x", tooltip = "Close", variant = "ghost", msg = "close", small = true, disabled = busy },
			} else nil,
			status and ui.row { padding = "small", shrink = false, align = "center",
				ui.text { status, tone = if state.error then "danger" else "muted", wrap = true },
				if state.busy == "indexing" then ui.button { "Cancel", msg = "stop-import", small = true, variant = "ghost" } else nil },
			jobStatus(state.job, state.results),
			if photo and photo.proposal then ui.column {
				grow = true, padding = "normal",
				ui.text { "Review proposed edit", weight = "semibold" },
				ui.row { grow = true, gap = "small",
					viewer { id = "review-before", src = photo.preview, change = "view", zoom = state.zoom, center = state.center },
					viewer { id = "review-after", src = photo.proposal.preview, change = "view", zoom = state.zoom, center = state.center },
				},
				ui.text { photo.proposal.recipe, wrap = true, size = "small", tone = "muted" },
				ui.row { button("Discard", { action = "decide", accept = false }),
					button("Apply to this photo", { action = "decide", accept = true }, true) },
			} elseif photo then editor { changes = state.changes, guides = state.guides, photo = photo, recipe = state.recipe, narrow = state.narrow, original = state.original, split = state.split,
				locked = busy and state.busy ~= "develop", developing = state.busy == "develop", video = caps.video,
				zoom = state.zoom, center = state.center, probe = state.probe, loupe = state.loupe, album = state.album, tags = state.tags, metadata = state.metadata }
			elseif not lib then ui.column { grow = true, align = "center", justify = "center", style = { gap = 16, padding = 24 },
				ui.icon { "aperture", size = 42 }, ui.text { "Film Lab", size = 24, weight = "semibold" },
				ui.text { "Develop photographs without changing the originals.", tone = "muted" },
				ui.row { ui.button { "Open photo", icon = "image", msg = "open", disabled = busy, variant = "primary" },
					ui.button { "Open folder", icon = "folder-open", msg = "folder", disabled = busy, variant = "outline" } },
				ui.row { button("Import files", "import"), button("Copy card folder", "card"), button("View imports", "roll") },
				if state.apple then ui.row {
					button("Photos…", { action = "apple", camera = false }),
					button("Camera…", { action = "apple", camera = true }),
				} else nil,
				ui.text { "Imports copy originals into your local library.", size = "small", tone = "muted" },
			} else nil,
			if lib and not (photo and photo.proposal) then roll { library = lib, strip = photo ~= nil, width = state.width, marks = state.marks, indices = indices(state), query = state.query,
				narrow = state.narrow, maps = caps.map, exporting = exporting } else nil,
		}
	end,
}
