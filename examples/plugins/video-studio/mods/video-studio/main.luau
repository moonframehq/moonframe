-- One guarded activity per window. Only the provider remembers the edit when
-- this view unmounts. No projects, searches or picker replies in saved state.
local dropdown = use "dropdown"
local icon_button = use "icon-button"
local search_field = use "search-field"
local segmented = use "segmented"

type State = {
	tool: "select" | "blade",
	snap: boolean,
	pps: number,
	seq: number,
	camera: { seq: number, zoom: number?, fit: boolean? }?,
	narrow: boolean?,
	monitor: boolean?,
	menu: string?,
}

local project: any
local asking: string?
local pending: any
local problem: string?
local busy: string?
local confirm: string?
local query = ""
local destination: string?
local text = ""
local jpeg: string?
local rows: { any } = {}
local clips: { [string]: any } = {}
local tracks: { any } = {}

local function send(state: State, message: any): (State, { any })
	return state, { { to = "provider:edit", msg = message } }
end

local function apply(state: State, label: string, ops: any)
	return send(state, { apply = ops, label = label })
end

local function clock(t: number): string
	return string.format("%02d:%02d:%05.2f", t // 3600, (t // 60) % 60, t % 60)
end

local function mediaName(media: any): string
	return media.name or string.match(media.path, "([^/]+)$") or media.path
end

-- Build the indexes once per edit, never while scrubbing.
local function index()
	clips, tracks, rows = {}, {}, {}
	local doc = project.document
	if not doc then return end
	local used: { [string]: number } = {}
	local found = false
	for _, track in doc.tracks do
		if track.kind == "audio" or track.kind == "video" then
			table.insert(tracks, { id = track.id, label = track.id .. "  " .. (track.name or track.kind), disabled = track.locked })
			found = found or destination == track.id
		end
		for i, clip in track.clips do
			clips[clip.id] = { clip = clip, track = track, i = i }
			if clip.media then used[clip.media] = (used[clip.media] or 0) + 1 end
		end
	end
	if not found then destination = nil end
	for id, media in doc.media or {} do
		local name = mediaName(media)
		table.insert(rows, { id = id, media = media, name = name, key = string.lower(name), used = used[id] or 0 })
	end
	table.sort(rows, function(a: any, b: any)
		return a.key < b.key or (a.key == b.key and a.id < b.id)
	end)
end

local function selected(): any
	local ids = project.selected
	return if ids and #ids == 1 then clips[ids[1]] else nil
end

local function choose(kind: string, token: string): { any }
	pending = { picked = kind, token = token }
	local picker: any = { kind = "open", reply = pending }
	if kind == "save" then
		picker.kind = "save"
		picker.name = project.filename or "Untitled.json"
	elseif kind == "open" then
		picker.types = { "json" }
		picker.prompt = "Open project"
	else
		picker.multiple = true
		picker.prompt = "Import media"
		picker.types = { "aac", "aif", "aiff", "avi", "flac", "m4a", "m4v", "mkv", "mov", "mp3", "mp4", "mxf", "ogg", "wav", "webm" }
	end
	return { { to = "app:pick", msg = picker } }
end

local function picked(state: State, event: any): ...any
	if not pending or event.picked ~= pending.picked or event.token ~= pending.token then return end
	pending = nil
	if event.cancelled then return end
	local kind = event.picked
	local value = if kind == "save" then event.path elseif kind == "import" then event.paths else event.paths and event.paths[1]
	if not value then
		problem = "No matching file selected."
		return
	end
	busy = if kind == "import" then "Importing media…" elseif kind == "save" then "Saving project…" else "Opening project…"
	if kind ~= "save" then query = "" end
	return send(state, { [kind] = value, token = event.token })
end

local function append(state: State, id: string): ...any
	local doc = project.document
	local media = doc.media[id]
	if not media then return end
	local video, audio = nil, nil
	for _, track in doc.tracks do
		if track.locked or (destination and track.id ~= destination) then continue end
		if track.kind == "video" and media.video ~= false then video = track end
		if track.kind == "audio" and media.audio and not audio then audio = track end
	end
	if not video and not audio then
		problem = "Choose an unlocked track that matches this source."
		return
	end
	local at = 0
	for _, track in { video, audio } do
		for _, clip in track.clips do
			at = math.max(at, clip.start + clip.duration)
		end
	end
	local fps = doc.fps or 25
	local length = math.floor((media.duration or 5) * fps + 0.00001) / fps
	local link = if video and audio then `studio-{project.revision}-{id}` else nil
	if link then
		-- A reopened project can have links from an earlier revision.
		local taken: { [string]: boolean } = {}
		for _, item in clips do
			if item.clip.link then taken[item.clip.link] = true end
		end
		while taken[link] do link ..= "-" end
	end
	local ops: { any } = {}
	for _, track in { video, audio } do
		table.insert(ops, { op = "insert", track = track.id, clip = {
			id = "", media = id, start = at, duration = length, ["in"] = 0, link = link,
		} })
	end
	return apply(state, "Append " .. mediaName(media), ops)
end

-- Move into free space first. The editor validates every intermediate
-- position, moves linked sound too, and undoes all three moves together.
local function swap(state: State, item: any, direction: number): ...any
	local neighbor = item.track.clips[item.i + direction]
	if not neighbor then return end
	local a, b = item.clip, neighbor
	if direction < 0 then a, b = neighbor, item.clip end
	return apply(state, "Swap shots", {
		{ op = "move", clip = a.id, start = project.duration + 1 },
		{ op = "move", clip = b.id, start = a.start },
		{ op = "move", clip = a.id, start = b.start + b.duration - a.duration },
	})
end

local function lettering(state: State, kind: string): ...any
	if text == "" then return end
	local item = selected()
	if item and item.track.kind == kind then
		return apply(state, "Change " .. kind, { op = "set", clip = item.clip.id, props = { text = text } })
	end
	for _, track in project.document.tracks do
		if track.kind == kind and not track.locked then
			return apply(state, "Add " .. kind, { op = "insert", track = track.id, clip = {
				id = "", start = project.playhead, duration = 3, text = text,
			} })
		end
	end
	problem = "Add or unlock a " .. kind .. " track first."
end

local function update(state: State, msg: any, props: any): ...any
	if not (props and props.shown) then return end
	local event = if type(msg) == "table" then msg else {}
	local what = event.msg or msg
	if event.measured then
		state.narrow = event.width < 710
		return
	elseif event.problem then
		problem, busy, asking = event.problem, nil, nil
		return
	elseif event.project then
		project, busy, problem, jpeg, confirm = event.project, nil, nil, nil, nil
		index()
		text = if selected() then selected().clip.text or "" else ""
		return
	elseif not project then
		return
	elseif event.panel then
		if asking == event.panel and type(event.token) == "string" then
			asking = nil
			return state, choose(event.panel, event.token)
		end
		return
	elseif event.picked then
		return picked(state, event)
	elseif event.selection then
		project.selected, project.selected_json = event.selection.selected, event.selection.selected_json
		text = if selected() then selected().clip.text or "" else ""
		return
	elseif event.playhead then
		project.playhead, jpeg = event.playhead, nil
		return
	elseif event.jpeg then
		busy = nil
		if event.at == project.playhead and event.revision == project.revision and string.match(event.jpeg, "^[%w+/=]+$") then
			jpeg = event.jpeg
		end
		return
	elseif event.zoom then
		state.pps = event.zoom
		return
	end
	if busy or pending or asking then return end
	problem = nil
	if event.menu then
		state.menu = if state.menu == event.menu then nil else event.menu
		return
	end
	state.menu = nil
	if what == "discard" and confirm then
		what, confirm = confirm, nil
	elseif (what == "new" or what == "open") and project.dirty then
		confirm = what
		return
	elseif confirm then
		if what == "cancel" then confirm = nil end
		return
	end
	if what == "new" then
		query, destination = "", nil
		return send(state, { new = { name = "Untitled" } })
	elseif what == "open" or what == "save" or what == "import" then
		asking = what
		return send(state, { panel = what })
	elseif what == "query" or what == "clear" then
		query = if what == "clear" then "" else event.value or ""
	elseif event.destination then
		destination = event.destination
	elseif what == "auto" then
		destination = nil
	elseif event.append then
		return append(state, event.append)
	elseif event.remove then
		return apply(state, "Remove source", { op = "remove_media", id = event.remove })
	elseif event.addTrack then
		return apply(state, "Add track", { op = "add_track", track = { id = "", kind = event.addTrack, name = event.addTrack } })
	elseif event.edit then
		return apply(state, event.edit.label, event.edit.ops)
	elseif event.selected or event.open then
		return send(state, { select = event.selected or { event.open } })
	elseif event.seek then
		return send(state, { seek = event.seek })
	elseif event.edge then
		return send(state, { seek_edit = event.edge })
	elseif event.tool == "blade" or event.tool == "select" then
		state.tool = event.tool
	elseif what == "snap" then
		state.snap = not state.snap
	elseif what == "fit" or event.scale then
		state.seq += 1
		state.camera = { seq = state.seq, fit = what == "fit", zoom = event.scale and state.pps * event.scale }
	elseif what == "undo" or what == "redo" then
		return send(state, { [what] = true })
	elseif what == "split" then
		return send(state, { split_playhead = true })
	elseif what == "delete" or what == "ripple" then
		return send(state, { delete_selected = true, ripple = what == "ripple" })
	elseif what == "mark" then
		return send(state, { mark_playhead = "" })
	elseif event.swap and selected() then
		return swap(state, selected(), event.swap)
	elseif event.trim and selected() then
		return apply(state, "Trim to playhead", { op = "trim", clip = selected().clip.id, edge = event.trim, to = project.playhead })
	elseif what == "words" then
		text = event.value or ""
	elseif event.lettering then
		return lettering(state, event.lettering)
	elseif what == "preview" then
		busy = "Reading frame…"
		return send(state, { preview = true })
	elseif event.play then
		problem = "Use the ruler to scrub. This monitor shows still frames."
	elseif what == "toggle" then
		state.monitor = not state.monitor
	end
end

local function icon(name: string, tip: string, msg: any, disabled: boolean?, active: boolean?)
	return icon_button { icon = name, tooltip = tip, msg = msg, size = "small", disabled = disabled, active = active }
end

local function mediaRow(row: any)
	local media = row.media
	local duration = if media.duration then string.format("%.2f s", media.duration) else "5 s default"
	local detail = if media.width and media.height then `{media.width}×{media.height}` elseif media.video then "Video" else "Audio"
	return ui.row {
		height = 52, align = "center", gap = "small",
		ui.column {
			width = 36, height = 34, align = "center", justify = "center", style = { background = "accent/10", radius = 6 },
			ui.icon { if media.video then "film" else "audio-lines", tone = "accent" },
		},
		ui.column {
			gap = "none", grow = true,
			ui.text { row.name, size = "small", weight = "medium", truncate = true, tooltip = media.path },
			ui.text { `{detail} · {duration}`, tone = "muted", size = "small", truncate = true },
		},
		if row.used > 0 then ui.badge(tostring(row.used)) else icon("x", "Remove from bin", { remove = row.id }),
		icon("plus", "Append " .. row.name, { append = row.id }),
	}
end

-- Visible media rows do not change when the playhead moves. A fully
-- immutable row lets the list reader reuse its checked nodes as well.
local function freeze(tree: unknown)
	if type(tree) ~= "table" or table.isfrozen(tree) then return end
	for _, child in tree do freeze(child) end
	table.freeze(tree)
end

local function bin(state: State)
	local filtered = ui.memo("studio-filter", { rows, query }, function()
		if query == "" then return rows end
		local needle, matches = string.lower(query), {}
		for _, row in rows do
			if string.find(row.key, needle, 1, true) then table.insert(matches, row) end
		end
		return matches
	end)
	return ui.column {
		width = if state.narrow then nil else 290, grow = state.narrow, shrink = false,
		padding = "normal", gap = "small", style = { background = "sidebar" },
		ui.row {
			align = "center", gap = "small",
			ui.text { "Media bin", weight = "semibold" }, ui.badge(tostring(#rows)), ui.spacer(),
			ui.button { "Import", icon = "plus", variant = "outline", small = true, msg = "import" },
		},
		ui.row {
			shrink = false,
			search_field { id = "studio-search", placeholder = "Search media", value = query, change = "query", cancel = "clear", grow = true, icon = true },
		},
		if #filtered == 0 then ui.column {
			grow = true, align = "center", justify = "center", gap = "small",
			ui.icon { "film", tone = "muted" },
			ui.text { if query ~= "" then "No matching media" else "Import video or audio to begin", tone = "muted", size = "small" },
		} else ui.list {
			id = "studio-bin", count = #filtered, row_height = 52, grow = true,
			row = function(i)
				local row = filtered[i]
				return ui.memo("studio-media-" .. row.id, { row }, function()
					local node = mediaRow(row)
					freeze(node)
					return node
				end)
			end,
		},
		ui.row {
			align = "center", gap = "small", shrink = false,
			dropdown {
				label = "Append to", selected = destination, placeholder = "Auto", options = tracks, trigger_width = 210,
				event = "destination", open = state.menu == "target", side = "top", max_height = 210,
				toggle = { menu = "target" }, dismiss = "dismiss",
			},
			destination and icon("rotate-ccw", "Restore automatic tracks", "auto"),
		},
	}
end

local function monitor(canPreview: boolean)
	local doc, at = project.document, project.playhead
	local shot, title, caption, sound = nil, nil, nil, nil
	for _, track in doc.tracks do
		if track.hidden or (track.kind == "audio" and track.muted) then continue end
		for _, clip in track.clips do
			if at < clip.start or at >= clip.start + clip.duration then continue end
			if track.kind == "video" and not shot then shot = clip
			elseif track.kind == "title" and not title then title = clip.text
			elseif track.kind == "caption" and not caption then caption = clip.text
			elseif track.kind == "audio" and not sound then sound = clip end
			break
		end
	end
	local source = shot or sound
	local media = source and source.media and doc.media[source.media]
	local name = source and (source.name or (media and mediaName(media)) or source.id)
	local offset = source and clock((source["in"] or 0) + at - source.start)
	local frame = jpeg
	return ui.column {
		grow = true, gap = "small", padding = "normal",
		ui.row {
			align = "center", gap = "small", shrink = false,
			ui.text { "Monitor", weight = "semibold" }, ui.spacer(),
			ui.text { `{doc.width}×{doc.height} · {doc.fps} fps`, tone = "muted", size = "small" },
			canPreview and icon("scan", "Preview frame", "preview", not shot),
		},
		ui.column {
			grow = true, align = "center", justify = "center", gap = "small",
			style = { background = "#121418", radius = 8, clip = true, padding = 8 },
			title and ui.text { title, weight = "semibold", style = { color = "#ffffff" }, truncate = true },
			if frame and canPreview then ui.row {
				grow = true,
				ui.document { id = "studio-still", html = '<body style="margin:0;background:#121418"><img style="object-fit:contain;width:100%;height:100%" src="data:image/jpeg;base64,' .. frame .. '"></body>' },
			} else ui.icon { if sound and not shot then "audio-lines" else "film", style = { color = "#969da9", size = 24 } },
			ui.text { name or (if project.duration == 0 then "Empty timeline" else "Gap"), style = { color = "#dee2ea" }, truncate = true },
			offset and ui.text { "Source  " .. offset, style = { font = "mono", color = "#a6adbc", size = "small" } },
			caption and ui.text { caption, style = { color = "#ffffff" }, truncate = true },
		},
		ui.row {
			align = "center", gap = "small", shrink = false, justify = "center",
			icon("skip-back", "Previous edit", { edge = "previous" }),
			ui.text { `{clock(at)} / {clock(project.duration)}`, style = { font = "mono", size = "small" } },
			icon("skip-forward", "Next edit", { edge = "next" }),
		},
	}
end

local function toolbar(state: State)
	local chosen = project.selected_json ~= nil or (project.selected and #project.selected > 0)
	return ui.row {
		align = "center", padding = "small", gap = "small", shrink = false, scroll = "x", scrollbar = false,
		segmented {
			small = true, selected = state.tool, event = "tool",
			options = {
				{ id = "select", icon = "mouse-pointer-2", tooltip = "Select and move" },
				{ id = "blade", icon = "scissors", tooltip = "Blade" },
			},
		},
		icon("magnet", "Snap to edits", "snap", false, state.snap),
		icon("split", "Split at playhead", "split"),
		icon("trash-2", "Delete selection", "delete", not chosen),
		icon("fold-horizontal", "Ripple delete", "ripple", not chosen),
		icon("flag", "Add marker", "mark"),
		dropdown {
			value = "Track", icon = "plus", open = state.menu == "tracks", toggle = { menu = "tracks" }, dismiss = "dismiss",
			event = "addTrack", width = 160,
			options = {
				{ id = "video", label = "Video" }, { id = "audio", label = "Audio" },
				{ id = "title", label = "Title" }, { id = "caption", label = "Caption" },
			},
		},
		ui.spacer(),
		icon("zoom-out", "Zoom out", { scale = 1 / 1.5 }),
		icon("zoom-in", "Zoom in", { scale = 1.5 }),
		icon("maximize-2", "Fit timeline", "fit"),
	}
end

local function inspector()
	local item = selected()
	local kind = item and item.track.kind
	return ui.row {
		shrink = false, gap = "small", padding = "small", align = "center", scroll = "x",
		if item then ui.row {
			align = "center", gap = "small",
			ui.text { string.format("%s  %.2f s", item.track.id, item.clip.duration), size = "small", weight = "medium" },
			icon("arrow-left", "Swap with previous", { swap = -1 }, item.i == 1),
			icon("arrow-right", "Swap with next", { swap = 1 }, item.i == #item.track.clips),
			ui.button { "Trim in", small = true, variant = "outline", msg = { trim = "start" } },
			ui.button { "Trim out", small = true, variant = "outline", msg = { trim = "end" } },
		} else ui.text { "Drag shots to move, edges to trim", tone = "muted", size = "small" },
		ui.spacer(),
		ui.input { id = "studio-words", width = 170, value = text, placeholder = "Text at playhead", change = "words" },
		ui.button { if kind == "title" then "Update title" else "+ Title", small = true, variant = "ghost", disabled = text == "", msg = { lettering = "title" } },
		ui.button { if kind == "caption" then "Update caption" else "+ Caption", small = true, variant = "ghost", disabled = text == "", msg = { lettering = "caption" } },
	}
end

return mod {
	region = "activity",
	tab = { title = "Video Studio", icon = "clapperboard" },
	guarded = true,
	saved = false,

	init = function(_, props: any): (State, { any })
		project, problem, busy, asking, pending, confirm, jpeg = nil, nil, nil, nil, nil, nil, nil
		destination, query, text = nil, "", ""
		local state: State = { tool = "select", snap = true, pps = 60, seq = 0 }
		if props and props.shown then return send(state, { watch = true }) end
		return state, {}
	end,

	update = update,

	view = function(state: State, app, props: any)
		if not (props and props.shown) then return ui.icon "clapperboard" end
		if not project then
			local unavailable = app.capabilities and app.capabilities.tracks == false
			return ui.column {
				grow = true, align = "center", justify = "center",
				ui.text { problem or (if unavailable then "Video Studio needs a build with tracks enabled." else "Opening Video Studio…"), tone = "muted" },
			}
		end
		local doc = project.document
		local platform = app.window and app.window.platform
		local preview = app.capabilities and app.capabilities.browser and platform == "macos"
		return ui.column {
			grow = true, gap = "none",
			ui.row { float = { top = 0, left = 0, right = 0 }, height = 1, scroll = "x", scrollbar = false, measure = { measured = true } },
			ui.row {
				align = "center", gap = "small", padding = "small", shrink = false, border = "bottom",
				icon("file-plus", "New project", "new"),
				icon("folder-open", "Open project", "open"),
				ui.text { project.filename or (doc and doc.name) or "Untitled", weight = "semibold", truncate = true },
				project.dirty and ui.badge("Unsaved"),
				ui.spacer(),
				state.narrow and icon(if state.monitor then "film" else "monitor", if state.monitor then "Show bin" else "Show monitor", "toggle"),
				icon("undo-2", "Undo " .. (project.undo_label or ""), "undo", not project.can_undo),
				icon("redo-2", "Redo " .. (project.redo_label or ""), "redo", not project.can_redo),
				ui.button { "Save", icon = "save", small = true, variant = "primary", msg = "save" },
			},
			confirm and ui.row {
				gap = "small", padding = "small", align = "center",
				ui.text { "Discard unsaved changes?", weight = "medium" },
				ui.button { "Cancel", small = true, msg = "cancel" },
				ui.button { "Discard", small = true, variant = "danger", msg = "discard" },
			},
			(problem or busy) and ui.row {
				align = "center", padding = "small", gap = "small",
				ui.text { problem or busy or "", tone = if problem then "danger" else "muted", wrap = true, size = "small" },
				problem and icon("x", "Dismiss", "dismiss"),
			},
			if doc then ui.row {
				grow = true, gap = "none", border = "bottom",
				(not state.narrow or not state.monitor) and bin(state),
				(not state.narrow or state.monitor) and monitor(preview == true),
			} else ui.text { "Large project · edit directly on the timeline. Bin and monitor unavailable.", tone = "muted" },
			toolbar(state),
			ui.column {
				grow = true,
				ui.tracks {
					id = "studio", document = project.document_json or doc, selected = project.selected_json or project.selected,
					playhead = project.playhead, tool = state.tool, snap = state.snap, camera = state.camera,
				},
			},
			doc and inspector(),
		}
	end,
}
