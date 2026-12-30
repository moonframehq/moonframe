-- A release desk for three sleeve proofs. Recording cards are local sample
-- metadata. The only things passed between panes are values owned here.
local desktop = use "desktop-workspace"
local model: any = use "desktop-workspace-model" {}

local papers = {
	{ name = "Dusk", sky = "#182948", haze = "#a46668", sun = "#ffb364", sea = "#172e48", foam = "#ef9861", ink = "#fff1d8" },
	{ name = "Mist", sky = "#e3f0e5", haze = "#82bcb5", sun = "#fff9d0", sea = "#26575a", foam = "#9bd5be", ink = "#133b40" },
	{ name = "Noon", sky = "#f5e2b7", haze = "#ee9867", sun = "#b73832", sea = "#722f36", foam = "#f7be81", ink = "#52242f" },
}
local takes = {
	{ name = "Jetty", time = "05:18", length = "2m 34s", detail = "Harbor ropes and the first ferry", code = "01" },
	{ name = "Gulls", time = "06:42", length = "1m 09s", detail = "Colony above the eastern cliffs", code = "02" },
	{ name = "Storm", time = "18:20", length = "3m 12s", detail = "Wind against the sea wall", code = "03" },
}

local function choices(rows: { any }, selected: number, field: string): Element
	local buttons: { Element } = {}
	for i, row in rows do
		table.insert(buttons, ui.button {
			row.name, small = true, variant = if i == selected then "primary" else "outline",
			msg = { choose = field, index = i },
		})
	end
	return ui.row { wrap = true, gap = "small", table.unpack(buttons) }
end

local function printCover(proof: any, colors: any): Element
	local lines: { Element } = {}
	for i = 1, 13 do
		table.insert(lines, ui.row {
			area = { left = 0.48 + 0.09 * math.sin(i * 1.7) - i * 0.009, top = i / 19, width = i * 0.021 + 0.05 },
			height = if i % 3 == 0 then 3 else 1, style = { background = colors.foam, radius = 2 },
		})
	end
	return ui.column {
		height = 292, gap = "none", style = { radius = 9, clip = true, gradient = { from = colors.sky, to = colors.haze, angle = 180 } },
		ui.column { padding = "normal", gap = "small",
			ui.text { "SHORE STUDIES    /    VOL. 01", style = { color = colors.ink, size = 11, font = "mono" } },
			ui.text { proof.title, truncate = true, style = { color = colors.ink, size = 32, weight = "bold" } },
		},
		ui.column { float = { top = 92, left = 0, right = 0 }, align = "center",
			ui.column { width = 136, height = 136, style = { radius = 68, background = colors.sun } },
		},
		ui.column { float = { bottom = 0, left = 0, right = 0 }, height = 117, style = { background = colors.sea },
			table.unpack(lines),
		},
		ui.row { float = { bottom = 12, left = 14, right = 14 }, align = "center",
			ui.text { `{proof.take.code}   {string.upper(proof.take.name)}`, style = { color = "#fff4dc", font = "mono", size = 12 } },
			ui.spacer(), ui.text { proof.take.length, style = { color = "#fff4dc", font = "mono", size = 12 } },
		},
	}
end

local function artwork(state: any, ctx: any): Element
	local proof = ctx.objects.proof
	return ui.column { grow = true, scroll = true, padding = "normal", gap = "normal",
		choices(papers, state.paper, "paper"),
		printCover(proof, papers[state.paper]),
		ui.input {
			id = "release", placeholder = "Release title", value = state.title, change = { edit = "title" },
			keys = ctx.keys, focus = ctx.focused and state.layout.focus == "art",
		},
		ui.row { wrap = true, align = "center", gap = "small",
			ui.button { "Send proof to notes", small = true, icon = "notebook-pen", msg = ctx.actions.proof },
			ui.text { `{proof.paper} · {proof.take.name}`, tone = "muted", size = "small", truncate = true },
		},
	}
end

local function recording(state: any, ctx: any): Element
	local take = ctx.objects.take
	return ui.column { grow = true, scroll = true, padding = "normal", gap = "normal",
		choices(takes, state.take, "take"),
		ui.column { gap = "small", style = { background = "secondary", radius = 8, padding = 12 },
			ui.row { align = "center",
				ui.icon { name = "cassette-tape", tone = "muted" },
				ui.text { `Take {take.code} · {take.name}`, weight = "semibold" },
				ui.spacer(), ui.text { take.length, size = "small", tone = "muted" },
			},
			ui.text { `{take.time}  /  {take.detail}`, wrap = true },
			ui.text { "Sample log · Stereo · 48 kHz", size = "small", tone = "muted" },
		},
		ui.input {
			id = `take-{take.code}`, placeholder = "Take annotation", value = state.annotations[take.code] or "",
			change = { edit = "take", code = take.code }, keys = ctx.keys, focus = ctx.focused,
		},
		ui.row { wrap = true, gap = "small",
			ui.button { "Use on cover", small = true, icon = "image", msg = ctx.actions.pair },
			ui.button { "Add to notes", small = true, icon = "notebook-pen", msg = ctx.actions.cite },
		},
	}
end

local function notes(state: any, ctx: any): Element
	local proof = ctx.objects.proof
	return ui.column { grow = true, scroll = true, padding = "normal", gap = "normal",
		ui.text { `{proof.paper} · {proof.title}`, weight = "semibold", truncate = true },
		ui.input {
			id = `notes-{proof.paper}`, placeholder = "Press notes", value = state.notes[proof.paper] or "",
			multiline = true, rows = 5, caret = "end", keys = ctx.keys, focus = ctx.focused,
			change = { edit = "notes", paper = proof.paper },
		},
		ui.text { "Each colorway keeps its own draft.", tone = "muted", size = "small" },
	}
end

local panes = {
	{ id = "art", title = "Artwork", icon = "palette", read = { "proof" } },
	{ id = "takes", title = "Recordings", icon = "cassette-tape", read = { "take" } },
	{ id = "notes", title = "Notes", icon = "notebook-pen", read = { "proof" } },
}
local routes = {
	-- keep-sorted start
	cite = { from = "takes", object = "take", target = "notes" },
	pair = { from = "takes", object = "take", target = "art" },
	proof = { from = "art", object = "proof", target = "notes" },
	-- keep-sorted end
}

local function props(state: any): any
	local paper = papers[state.paper].name
	local proof = { paper = paper, title = state.title, take = takes[state.pairs[paper] or 1] }
	return {
		id = "studio", state = state.layout, panes = panes, actions = routes,
		objects = {
			proof = { revision = state.revision, value = proof },
			take = { revision = state.revision, value = takes[state.take] },
		},
	}
end

local function handoff(state: any, event: any)
	local paper = papers[state.paper].name
	local item = event.value
	if event.name == "pair" then
		state.pairs[paper] = table.find(takes, item)
		state.revision += 1
		return
	end
	local line = if event.name == "proof" then `{item.title} / {item.paper} / {item.take.name} ({item.take.length})`
		else `{item.time} · {item.name} ({item.length}) — {item.detail}`
	local annotation = state.annotations[item.code]
	if event.name == "cite" and annotation and annotation ~= "" then line ..= " · " .. annotation end
	local old = state.notes[paper] or ""
	state.notes[paper] = if old == "" then line else old .. "\n" .. line
end

return mod<<any>> {
	tab = { title = "Release desk", icon = "panels-top-left", props = { chat = "right", width = 340 } },
	agents = true,
	init = function(previous)
		if previous then
			previous.layout.narrow, previous.layout.medium, previous.layout.short = nil, nil, nil
			previous.annotations = previous.annotations or {}
			return previous
		end
		return { layout = {}, paper = 1, take = 1, title = "Estuary", pairs = {}, notes = {}, annotations = {}, revision = 0 }
	end,
	update = function(state, msg)
		if type(msg) ~= "table" then return end
		local p = props(state)
		if msg.desktop then
			local event = model.update(p, msg)
			if event then handoff(state, event) end
		elseif msg.choose == "take" and takes[msg.index] and model.focus(p, "takes") then
			state.take = msg.index
			state.revision += 1
		elseif msg.choose == "paper" and papers[msg.index] and model.focus(p, "art") then
			state.paper = msg.index
			state.revision += 1
		elseif msg.edit == "title" and type(msg.value) == "string" and model.focus(p, "art") then
			state.title = msg.value
			state.revision += 1
		elseif msg.edit == "take" and msg.code == takes[state.take].code and type(msg.value) == "string" and model.focus(p, "takes") then
			state.annotations[msg.code] = msg.value
			state.revision += 1
		elseif msg.edit == "notes" and msg.paper == papers[state.paper].name and type(msg.value) == "string" and model.focus(p, "notes") then
			state.notes[msg.paper] = msg.value
		end
	end,
	view = function(state, app)
		local p = props(state)
		p.mac = app.window and app.window.platform == "macos"
		p.render = function(ctx: any)
			if ctx.id == "art" then return artwork(state, ctx) end
			if ctx.id == "takes" then return recording(state, ctx) end
			return notes(state, ctx)
		end
		return desktop(p)
	end,
}
