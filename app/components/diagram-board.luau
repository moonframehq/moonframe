-- Diagrams in tabs, for a user and an agent (or any module) to draw on
-- together: each page has layers, and the board brings the tools, undo and
-- renaming.
--
-- Two hold the pen. The pages are the parent's, plain data it may rewrite at
-- any time. What the user does is kept here, beside that data and never in a
-- copy of it: a field they changed remembers the value it replaced, and
-- stands until the parent changes that same field, then is let go. So an agent can add a box
-- without putting back the ones the user moved, and can still move one of
-- those when asked to.
--
-- Or the pages are a shared board's, which other chats and apps draw on too
-- (`board`, kept by the `boards` provider): then what the user does is a change
-- to it, sent as they make it, and undo is the provider's.
--
-- Drawn with `ui.diagram` where the build has it, else the Luau `diagram`.

local board_data = use "board-data"
local board_follow = use "board-follow"
local button_group = use "button-group"
local canvas = use "diagram"
local diagram_export = use "diagram-export"
local icon_button = use "icon-button"
local tabs = use "tabs"

type Item = { [string]: any }
type Layer = { id: string, title: string?, hidden: boolean? }
type Page = {
	id: string,
	title: string?,
	shapes: { Item }?,
	links: { Item }?,
	layers: { Layer }?,
	remove: { string }?,
	mermaid: string?,
	dot: string?,
	-- What the layer of a page without any is called, on a board.
	base: string?,
}
type Props = { id: string, pages: { Page }?, board: string? }
type Change = { value: any, base: any }
-- What the user did to one shape or link: drew it (`made`, the `n`th),
-- deleted it, or changed fields of the parent's.
type Record = { made: Item?, link: boolean?, n: number?, gone: boolean?, set: { [string]: Change }? }
type Records = { [string]: Record }
type Given = { [string]: Item }
-- A tab of the user's to put back as the `at`th, or to close again.
type Tab = { page: Page, at: number, open: boolean }
-- What a gesture replaced on `page`: records (false: there was none), and the
-- tab when it closed one.
type Step = { page: string, was: { [string]: any }, tab: Tab? }
type State = {
	page: string?,
	-- The parent's pages the user has had on screen or passed over: one that
	-- is not here yet comes to the front.
	seen: { [string]: boolean },
	tool: string,
	selected: { string },
	records: { [string]: Records },
	-- Pages the user added, and layers, by page.
	pages: { Page },
	layers: { [string]: { Layer } },
	-- By `page` or `page/layer`: names the user gave, layers they hid or showed.
	names: { [string]: Change },
	hidden: { [string]: Change },
	-- The layer new shapes go to, by page.
	active: { [string]: string },
	undo: { Step },
	redo: { Step },
	-- The last number given to something the user made.
	last: number,
	-- "Show all" asked, by page, each `seq` once.
	fits: { [string]: number },
	-- Pages of a board that others changed since, and how often they did.
	keeping: { [string]: boolean },
	others: number?,
	panel: boolean,
	-- What is being renamed: a key of `names`.
	naming: string?,
	-- The canvas is the Luau one, which is told to fit; `ui.diagram` is asked.
	luau: boolean?,
	-- With a `board`: `board-data` says what of it is here.
	board: string?,
	held: string?,
	problem: string?,
	-- What is handed out of it: `diagram-export` says.
	export: any,
}

-- State is saved only while it holds under 10,000 values, so undo and redo
-- give way before all of it comes to SAVED. Each keeps STEPS steps at most,
-- and stops at the one that takes it past HISTORY values.
local SAVED, STEPS, HISTORY = 9500, 50, 3000

local shared: any = board_data {}
local exports: any = diagram_export {}

local TOOLS = {
	{ id = "select", icon = "mouse-pointer-2", tooltip = "Select" },
	{ id = "box", icon = "square", tooltip = "Box" },
	{ id = "pill", icon = "rectangle-horizontal", tooltip = "Rounded box" },
	{ id = "diamond", icon = "diamond", tooltip = "Decision" },
	{ id = "ellipse", icon = "circle", tooltip = "Ellipse" },
	{ id = "text", icon = "type", tooltip = "Text" },
	{ id = "sticky", icon = "sticky-note", tooltip = "Note" },
	{ id = "connector", icon = "spline", tooltip = "Connect two shapes" },
}
local LABELS: { [string]: string } = { box = "Box", pill = "Step", diamond = "Decision?", ellipse = "Ellipse", text = "Text", sticky = "Note" }
local FILLS: { [string]: string } = { sticky = "#fde68a", diamond = "#ddd6fe", pill = "#ddd6fe", ellipse = "#bbf7d0", box = "#e2e8f0" }

local function ids_of<T>(list: { T }?): { [string]: boolean }
	local out: { [string]: boolean } = {}
	for _, each: any in list or {} do
		out[each.id] = true
	end
	return out
end

-- Pages ----------------------------------------------------------------

-- The user's own pages. As with shapes, the parent takes one over by listing
-- its id.
local function own_pages(props: Props, state: State): { Page }
	local theirs = ids_of(props.pages)
	local out: { Page } = {}
	for _, page in state.pages do
		if not theirs[page.id] then
			table.insert(out, page)
		end
	end
	return out
end

local function pages_of(props: Props, state: State): { Page }
	local out: { Page } = table.clone(props.pages or {})
	for _, page in own_pages(props, state) do
		table.insert(out, page)
	end
	if #out == 0 then
		table.insert(out, { id = "page", title = "Page 1" })
	end
	return out
end

-- The page on show: the parent's newest one not seen yet, else the user's
-- pick, else the first.
local function current(props: Props, state: State): Page
	local pages = pages_of(props, state)
	local given = props.pages or {}
	for index = #given, 1, -1 do
		if not state.seen[given[index].id] then
			return given[index]
		end
	end
	for _, page in pages do
		if page.id == state.page then
			return page
		end
	end
	return pages[1]
end

local function named(state: State, key: string, title: string): string
	local name = state.names[key]
	return if name and name.base == title then name.value else title
end

local function page_title(state: State, page: Page): string
	return named(state, page.id, page.title or page.id)
end

-- The canvas's id: a page's own, so each keeps its pan and zoom.
local function canvas_id(props: Props, page: Page): string
	return (string.gsub(`{props.id}-{page.id}`, "[^%w_-]", "-"))
end

-- Layers ---------------------------------------------------------------

-- Bottom first; always one at least.
local function layers_of(page: Page, state: State): { Layer }
	local out: { Layer } = table.clone(page.layers or {})
	if #out == 0 then
		table.insert(out, { id = page.base or "base", title = "Layer 1" })
	end
	local theirs = ids_of(out)
	for _, layer in state.layers[page.id] or {} do
		if not theirs[layer.id] then
			table.insert(out, layer)
		end
	end
	return out
end

local function is_hidden(page: Page, state: State, layer: Layer): boolean
	local base = layer.hidden == true
	local said = state.hidden[`{page.id}/{layer.id}`]
	return if said and said.base == base then said.value else base
end

local function set_hidden(page: Page, state: State, id: string, hidden: boolean)
	for _, layer in layers_of(page, state) do
		if layer.id == id then
			state.hidden[`{page.id}/{id}`] = { value = hidden, base = layer.hidden == true }
		end
	end
end

-- Where a new shape goes: the layer picked while it shows, else the top one
-- that does, else the picked or top one, hidden.
local function active_layer(page: Page, state: State): Layer
	local layers = layers_of(page, state)
	local picked: Layer? = nil
	local top: Layer? = nil
	for _, layer in layers do
		if layer.id == state.active[page.id] then
			picked = layer
		end
		if not is_hidden(page, state, layer) then
			top = layer
		end
	end
	if picked and (not top or not is_hidden(page, state, picked)) then
		return picked
	end
	return top or layers[#layers]
end

-- The document ---------------------------------------------------------

local function link_id(link: Item): string
	return link.id or `{link.from}-{link.to}`
end

-- The parent's shapes and links on this page, by id.
local function given(page: Page): Given
	local out: Given = {}
	for _, link in page.links or {} do
		out[link_id(link)] = link
	end
	for _, shape in page.shapes or {} do
		out[shape.id] = shape
	end
	return out
end

-- The parent's `item` as the user left it.
local function merged(item: Item, record: Record?): Item
	if not record or not record.set then
		return item
	end
	local out = table.clone(item)
	for field, change in record.set do
		if item[field] == change.base then
			out[field] = change.value
		end
	end
	return out
end

-- Every shape and link of the page, hidden layers' too: the parent's, then
-- the user's in the order they drew them. The parent takes over one of the
-- user's by listing its id, and drops it by naming it in `remove`.
local function document(page: Page, state: State): ({ Item }, { Item })
	local records: Records = state.records[page.id] or {}
	local shapes: { Item }, links: { Item } = {}, {}
	local taken: { [string]: boolean } = {}
	for _, shape in page.shapes or {} do
		taken[shape.id] = true
		local record: Record? = records[shape.id]
		if not (record and record.gone) then
			table.insert(shapes, merged(shape, record))
		end
	end
	for _, link in page.links or {} do
		local id = link_id(link)
		taken[id] = true
		local record: Record? = records[id]
		if not (record and record.gone) then
			local out = table.clone(merged(link, record))
			out.id = id
			table.insert(links, out)
		end
	end
	for _, id in page.remove or {} do
		taken[id] = true
	end
	local made: { Record } = {}
	for id, record in records do
		if record.made and not taken[id] then
			table.insert(made, record)
		end
	end
	table.sort(made, function(a: Record, b: Record)
		return (a.n or 0) < (b.n or 0)
	end)
	for _, record in made do
		table.insert(if record.link then links else shapes, record.made :: Item)
	end
	return shapes, links
end

-- What the canvas draws: the shapes of the layers that show, bottom layer
-- first, and the links with both ends among them.
local function shown(page: Page, state: State): ({ Item }, { Item })
	local shapes, links = document(page, state)
	local layers = layers_of(page, state)
	local stacks: { [string]: { Item } } = {}
	for _, layer in layers do
		stacks[layer.id] = {}
	end
	for _, shape in shapes do
		-- One with no layer, or whose layer went, is on the bottom one.
		table.insert((shape.layer and stacks[shape.layer]) or stacks[layers[1].id], shape)
	end
	local out: { Item } = {}
	local there: { [string]: boolean } = {}
	for _, layer in layers do
		if not is_hidden(page, state, layer) then
			for _, shape in stacks[layer.id] do
				there[shape.id] = true
				table.insert(out, shape)
			end
		end
	end
	local between: { Item } = {}
	for _, link in links do
		if there[link.from] and there[link.to] then
			table.insert(between, link)
		end
	end
	return out, between
end

-- Letting go -----------------------------------------------------------

-- `record` without the changes to fields the parent has changed since, or to
-- an item it no longer lists; nil when that is all of it.
local function still(record: Record, item: Item?): Record?
	if record.made then
		return record
	elseif not item then
		return nil
	elseif not record.set then
		return record
	end
	local set: { [string]: Change } = {}
	local all = true
	for field, change in record.set do
		if item[field] == change.base then
			set[field] = change
		else
			all = false
		end
	end
	if all then
		return record
	end
	return if next(set) == nil then nil else { set = set }
end

-- Lets go of what the parent has changed since the user did. Skipping it as
-- it is drawn is not enough: it would come back with the value it replaced.
-- So this runs each time the board is drawn, which new pages always bring.
local function settle(props: Props, state: State)
	for _, page in pages_of(props, state) do
		local name = state.names[page.id]
		if name and name.base ~= (page.title or page.id) then
			state.names[page.id] = nil
		end
		for _, layer in layers_of(page, state) do
			local key = `{page.id}/{layer.id}`
			local said, called = state.hidden[key], state.names[key]
			if said and said.base ~= (layer.hidden == true) then
				state.hidden[key] = nil
			end
			if called and called.base ~= (layer.title or layer.id) then
				state.names[key] = nil
			end
		end
		local records = state.records[page.id]
		if records and next(records) ~= nil then
			local items = given(page)
			local kept: Records = {}
			for id, record in records do
				kept[id] = still(record, items[id])
			end
			state.records[page.id] = kept
		end
	end
end

-- How many values `value` is saved as.
local function size(value: any): number
	local count = 1
	if type(value) == "table" then
		for _, each in value do
			count += size(each)
		end
	end
	return count
end

-- Drops the oldest of `steps` that don't fit in `room`; returns what is left.
local function trim(steps: { Step }, room: number): number
	local spent, first = 0, #steps + 1
	for index = #steps, 1, -1 do
		local cost = size(steps[index])
		if spent + cost > room or spent > HISTORY or #steps - index >= STEPS then
			break
		end
		spent += cost
		first = index
	end
	for _ = 2, first do
		table.remove(steps, 1)
	end
	return room - spent
end

-- Keeps the state small enough to be saved: what the user made counts before
-- the way back from it.
local function fit_saved(state: State)
	local rest: any = table.clone(state)
	rest.undo, rest.redo = nil, nil
	trim(state.redo, trim(state.undo, SAVED - size(rest)))
end

-- Changes, and undoing them --------------------------------------------

local function remember(state: State, step: Step)
	table.insert(state.undo, step)
	state.redo = {}
end

-- Puts back what `step` holds; returns the step that undoes that.
local function swap(state: State, step: Step): Step
	local back: Step = { page = step.page, was = {} }
	local records = state.records[step.page] or {}
	state.records[step.page] = records
	for id, record in step.was do
		back.was[id] = records[id] or false
		records[id] = record or nil
	end
	local tab = step.tab
	if tab then
		back.tab = { page = tab.page, at = tab.at, open = not tab.open }
		local pages: { Page } = {}
		for _, page in state.pages do
			if page.id ~= tab.page.id then
				table.insert(pages, page)
			end
		end
		if tab.open then
			table.insert(pages, math.min(tab.at, #pages + 1), tab.page)
		end
		state.pages = pages
	end
	state.page = step.page
	state.selected = {}
	return back
end

-- One gesture on `page`: every record it sets, as one step.
local function write(state: State, page: Page, changed: { [string]: any })
	if next(changed) == nil then
		return
	end
	local held = shared.held(state)
	if held then
		shared.write(held, page, changed)
		return
	end
	local records: Records = state.records[page.id] or {}
	state.records[page.id] = records
	local was: { [string]: any } = {}
	for id, record in changed do
		was[id] = records[id] or false
		-- Never changed in place: undo holds the old one.
		records[id] = record or nil
	end
	remember(state, { page = page.id, was = was })
end

-- The record of `id` once `fields` are the user's; nil when nothing changes.
-- `items` are the parent's.
local function with(page: Page, state: State, items: Given, id: string, fields: Item): Record?
	local records: Records = state.records[page.id] or {}
	local record: Record? = records[id]
	local item = items[id]
	if item then
		local now = merged(item, record)
		local set = table.clone((record and record.set) or {})
		local differs = false
		for field, value in fields do
			if now[field] ~= value then
				set[field] = { value = value, base = item[field] }
				differs = true
			end
		end
		return if differs then { set = set } else nil
	elseif record and record.made then
		local made = table.clone(record.made)
		for field, value in fields do
			made[field] = value
		end
		return { made = made, link = record.link, n = record.n }
	end
	return nil
end

-- An id the user's next thing can have: none of `taken`, nor one given before.
local function fresh(state: State, prefix: string, taken: { [string]: any }): string
	-- On a board, two views may add at once: each has a number of its own.
	local held = shared.held(state)
	local own = if held then `{prefix}{held.view}-` else prefix
	repeat
		state.last += 1
	until taken[`{own}{state.last}`] == nil
	return `{own}{state.last}`
end

local function drew(state: State, item: Item, taken: { [string]: any }, link: boolean?): Record
	item.id = fresh(state, "u", taken)
	return { made = item, link = link, n = state.last }
end

-- An edit as either canvas tells it.
local function edit(state: State, page: Page, msg: any)
	local changed: { [string]: any } = {}
	local items = given(page)
	-- One named in `remove` would not show.
	local taken: { [string]: any } = table.clone(items)
	for _, id in page.remove or {} do
		taken[id] = true
	end
	if msg.moved then
		for _, to in msg.moved do
			changed[to.id] = with(page, state, items, to.id, { x = to.x, y = to.y })
		end
	elseif msg.resized then
		local to = msg.resized
		changed[to.id] = with(page, state, items, to.id, { x = to.x, y = to.y, w = to.w, h = to.h })
	elseif msg.edited then
		changed[msg.edited.id] = with(page, state, items, msg.edited.id, { label = msg.edited.label })
	elseif msg.move_to then
		local shapes = document(page, state)
		for _, shape in shapes do
			if table.find(state.selected, shape.id) then
				changed[shape.id] = with(page, state, items, shape.id, { layer = msg.move_to })
			end
		end
		set_hidden(page, state, msg.move_to, false)
	elseif msg.created then
		local shape = table.clone(msg.created)
		local layer = active_layer(page, state)
		-- What is drawn must show.
		set_hidden(page, state, layer.id, false)
		shape.layer = layer.id
		shape.label = LABELS[shape.kind] or ""
		shape.fill = FILLS[shape.kind]
		local record = drew(state, shape, taken)
		changed[shape.id] = record
		state.selected = { shape.id }
		state.tool = "select"
	elseif msg.connected then
		local _, links = document(page, state)
		for _, link in links do
			if link.from == msg.connected.from and link.to == msg.connected.to then
				return
			end
		end
		local link: Item = { from = msg.connected.from, to = msg.connected.to }
		local record = drew(state, link, taken, true)
		changed[link.id] = record
		state.tool = "select"
	elseif msg.deleted then
		for _, id in msg.deleted do
			-- The user's own just goes; the parent's has to be known as gone.
			changed[id] = if items[id] then { gone = true } else false
		end
		-- Their own links to what went go too, or they would come back with it.
		local _, links = document(page, state)
		for _, link in links do
			if not items[link.id] and (table.find(msg.deleted, link.from) or table.find(msg.deleted, link.to)) then
				changed[link.id] = false
			end
		end
		state.selected = {}
	elseif msg.duplicate then
		local shapes, links = document(page, state)
		local twins: { [string]: string } = {}
		local picked: { string } = {}
		for _, shape in shapes do
			if table.find(msg.duplicate, shape.id) then
				local twin = table.clone(shape)
				twin.x += 24
				twin.y += 24
				local record = drew(state, twin, taken)
				changed[twin.id] = record
				twins[shape.id] = twin.id
				table.insert(picked, twin.id)
			end
		end
		for _, link in links do
			if twins[link.from] and twins[link.to] then
				local twin = table.clone(link)
				twin.from, twin.to = twins[link.from], twins[link.to]
				local record = drew(state, twin, taken, true)
				changed[twin.id] = record
			end
		end
		state.selected = picked
	end
	write(state, page, changed)
end

-- Drawing --------------------------------------------------------------

local function name_field(props: Props, state: State, title: string): any
	return ui.input {
		id = `diagram-board-name-{props.id}`,
		value = title,
		focus = true,
		width = 160,
		submit = { rename = state.naming, base = title },
		blur = { rename = state.naming, base = title },
		keys = { escape = "keep-name" },
	}
end

local function layer_panel(props: Props, page: Page, state: State): any
	local rows: { any } = {}
	local layers = layers_of(page, state)
	local active = active_layer(page, state).id
	local own: { [string]: boolean } = {}
	for _, layer in (if props.board then page.layers else state.layers[page.id]) or {} do
		own[layer.id] = true
	end
	-- The top one first, as they cover each other.
	for index = #layers, 1, -1 do
		local layer = layers[index]
		local key = `{page.id}/{layer.id}`
		local hidden = is_hidden(page, state, layer)
		local title = named(state, key, layer.title or layer.id)
		table.insert(
			rows,
			ui.row {
				gap = "none",
				align = "center",
				icon_button {
					icon = if hidden then "eye-off" else "eye",
					tooltip = if hidden then `Show {title}` else `Hide {title}`,
					msg = { hide = layer.id, hidden = not hidden },
					size = "small",
				},
				if state.naming == key
					then name_field(props, state, title)
					else ui.row {
						class = "diagram-board-layer",
						grow = true,
						selected = layer.id == active,
						msg = { layer = layer.id },
						tooltip = "Draw on this layer",
						ui.text { title, truncate = true, tone = if hidden then "muted" else nil },
					},
				#state.selected > 0 and icon_button { icon = "square-arrow-right", tooltip = `Move the selection to {title}`, msg = { move_to = layer.id }, size = "small" },
				icon_button { icon = "pencil", tooltip = `Rename {title}`, msg = { name = key }, size = "small" },
				own[layer.id] and icon_button { icon = "x", tooltip = `Remove {title}, keeping its shapes`, msg = { drop_layer = layer.id }, size = "small" },
			}
		)
	end
	table.insert(rows, ui.button { "New layer", icon = "plus", msg = "add-layer", variant = "ghost", small = true })
	return ui.column { class = "diagram-board-layers", table.unpack(rows) }
end

local function tab_strip(props: Props, page: Page, state: State): any
	local strip: { any } = {}
	for _, each in props.pages or {} do
		-- One of a board goes for everyone, so only an empty one closes here.
		local closable = props.board ~= nil and #(each.shapes or {}) == 0 and #(props.pages or {}) > 1
		table.insert(strip, { id = each.id, label = page_title(state, each), closable = closable })
	end
	for _, each in own_pages(props, state) do
		table.insert(strip, { id = each.id, label = page_title(state, each) })
	end
	if #strip == 0 then
		table.insert(strip, { id = page.id, label = page_title(state, page), closable = false })
	end
	return ui.row {
		class = "diagram-board-tabs",
		align = "center",
		tabs { tabs = strip, selected = page.id, event = "page", close = "close_page", context = "name", add = "add-page", variant = "outline", in_bar = true },
		state.naming == page.id and name_field(props, state, page_title(state, page)),
		state.naming ~= page.id and icon_button { icon = "pencil", tooltip = "Rename this tab", msg = { name = page.id }, size = "small" },
	}
end

local function toolbar(props: Props, page: Page, state: State, editable: boolean, threads: any, export: any): any
	return ui.row {
		class = "diagram-board-tools",
		align = "center",
		editable and button_group { small = true, selected = state.tool, event = "tool", buttons = TOOLS },
		editable and icon_button { icon = "undo-2", tooltip = "Undo", msg = "undo", size = "small", disabled = not props.board and #state.undo == 0 },
		editable and icon_button { icon = "redo-2", tooltip = "Redo", msg = "redo", size = "small", disabled = not props.board and #state.redo == 0 },
		ui.spacer(),
		editable and ui.popover {
			open = state.panel,
			dismiss = "close-layers",
			side = "bottom",
			align = "end",
			width = 280,
			content = layer_panel(props, page, state),
			ui.button { "Layers", icon = "layers", msg = "layers", variant = "ghost", small = true },
		},
		threads,
		ui.button { "Show all", icon = "maximize", msg = "fit", variant = "ghost", small = true },
		export,
	}
end

-- What the user did, on pages of the parent's or, as `held` has them, of a
-- board; returns what to send.
local function step(state: State, msg: any, props: Props, held: any?): { any }
	settle(props, state)
	local page = current(props, state)
	if state.page ~= page.id then
		state.page = page.id
		state.selected = {}
		state.naming = nil
	end
	for _, each in props.pages or {} do
		state.seen[each.id] = true
	end

	local handed = exports.update(state, msg, page.id, page_title(state, page))
	if handed then
		return handed
	elseif msg == "undo" or msg == "redo" then
		local from, to = if msg == "undo" then state.undo else state.redo, if msg == "undo" then state.redo else state.undo
		local step = table.remove(from)
		if step then
			table.insert(to, swap(state, step))
		end
	elseif msg == "fit" then
		if state.luau then
			return { { to = `diagram#{canvas_id(props, page)}`, msg = { fit = true } } }
		end
		state.fits[page.id] = (state.fits[page.id] or 0) + 1
		state.keeping[page.id] = nil
	elseif msg == "layers" then
		state.panel = not state.panel
	elseif msg == "close-layers" then
		state.panel = false
		state.naming = nil
	elseif msg == "keep-name" then
		state.naming = nil
	elseif msg == "add-layer" then
		local title = `Layer {#layers_of(page, state) + 1}`
		local added = state.layers[page.id] or {}
		local id = fresh(state, "layer", ids_of(layers_of(page, state)))
		if held then
			shared.add_layer(held, page, layers_of(page, state), id, title)
			added = {}
		else
			table.insert(added, { id = id, title = title })
		end
		state.layers[page.id] = added
		state.active[page.id] = id
	elseif msg == "add-page" then
		local title = `Page {#pages_of(props, state) + 1}`
		local id = fresh(state, "page", ids_of(pages_of(props, state)))
		if held then
			shared.queue(held, { op = "put", id = id, kind = "page", fields = { title = title } })
		else
			table.insert(state.pages, { id = id, title = title })
		end
		state.page = id
		state.selected = {}
	elseif type(msg) ~= "table" then
		return {}
	elseif msg.page then
		state.page = msg.page
		state.selected = {}
		state.panel = false
		state.naming = nil
	elseif msg.close_page and held then
		shared.queue(held, { op = "remove", id = msg.close_page })
	elseif msg.close_page then
		for at, each in state.pages do
			if each.id == msg.close_page then
				-- Its shapes stay in `records`, so undo brings back all of it.
				remember(state, { page = each.id, was = {}, tab = { page = each, at = at, open = true } })
				table.remove(state.pages, at)
				break
			end
		end
	elseif msg.name then
		state.naming = msg.name
	elseif msg.rename then
		-- Enter, then the field leaving, both say it: the first counts.
		if state.naming == msg.rename then
			state.naming = nil
			local text = string.match(msg.value or "", "^%s*(.-)%s*$") or ""
			if text ~= "" and text ~= msg.base and held then
				local id = string.match(msg.rename, "/(.+)$")
				shared.title(held, page, id and { id = id }, text)
			elseif text ~= "" and text ~= msg.base then
				local before = state.names[msg.rename]
				-- Over the parent's own title, not over the last name given.
				local base = if before and before.value == msg.base then before.base else msg.base
				state.names[msg.rename] = { value = text, base = base }
			end
		end
	elseif msg.layer then
		state.active[page.id] = msg.layer
	elseif msg.hide then
		set_hidden(page, state, msg.hide, msg.hidden)
		-- Delete must not reach what no longer shows.
		state.selected = {}
	elseif msg.drop_layer and held then
		shared.queue(held, { op = "remove", id = msg.drop_layer })
	elseif msg.drop_layer then
		local layers: { Layer } = {}
		for _, layer in state.layers[page.id] or {} do
			if layer.id ~= msg.drop_layer then
				table.insert(layers, layer)
			end
		end
		state.layers[page.id] = layers
	elseif msg.selected then
		state.selected = msg.selected
	elseif msg.tool then
		state.tool = msg.tool
	elseif msg.zoom then
		state.luau = msg.canvas == "luau" or nil
	else
		edit(state, page, msg)
	end
	return {}
end

-- Speaks up when the parent names another board, or pages instead of one.
local function follow(props: Props, board: string?): any
	return board and board_follow { id = `{props.id}-{props.board or ""}`, board = props.board or "" }
end

return component {
	title = "Diagram board",
	category = "Data",
	icon = "workflow",
	-- What the canvas answers is copied as the user clicks: no other mod may
	-- pass its own text off as that.
	guarded = true,
	description = "Diagrams in tabs, each with layers, drawing tools, undo and Show all, for a user and an agent to edit together: the user's changes stay when the pages given are rewritten.",
	when = "Any diagram a user may edit while an agent or a mod also changes it, and several diagrams side by side as tabs. For a canvas whose document the mod keeps itself use `ui.diagram`, or `diagram` in a build without it.",
	props = {
		["id"] = "the instance's id; what the user does is kept under it",
		["pages"] = "the tabs, a list of { id, title?, shapes?, links?, layers?, remove?, mermaid?, dot? }. `shapes` { id, kind (box pill diamond ellipse text sticky), x, y, w, h, label?, fill? (#rrggbb), layer? } and `links` { id, from, to, label?, dashed? } can be edited; `mermaid` or `dot` text is laid out and only shown. `layers` are { id, title?, hidden? }, bottom first; `remove` names shapes or links the user drew to take away. Ids are letters, digits, - and _: keep them, as the user's changes go by them. Some 800 shapes over all pages",
		["board"] = "instead of `pages`, the id of a shared board: its pages show live, and what the user does here changes it for every window that shows it. Needs the `boards` provider (`app.boards`), and a mod it lets use boards: a chat's own window, or one of its `managers`",
	},
	styles = {
		[".diagram-board"] = { background = "background" },
		[".diagram-board-tabs"] = { padding = { 6, 8 }, gap = 6, border = "bottom", border_color = "border" },
		[".diagram-board-tools"] = { padding = { 6, 8 }, gap = 4 },
		[".diagram-board-note"] = { padding = { 6, 12 }, border = "bottom", border_color = "border" },
		[".diagram-board-layers"] = { padding = 6, gap = 2 },
		[".diagram-board-layer"] = { padding = { 4, 8 }, radius = 6 },
		[".diagram-board-layer:hover"] = { background = "list-hover" },
		[".diagram-board-layer:selected"] = { background = "accent/15" },
	},
	example = {
		id = "example",
		pages = {
			{
				id = "checkout",
				title = "Checkout",
				layers = { { id = "steps", title = "Steps" }, { id = "notes", title = "Notes" } },
				shapes = {
					{ id = "cart", kind = "box", x = 0, y = 0, w = 130, h = 56, label = "Cart", fill = "#e2e8f0" },
					{ id = "auth", kind = "pill", x = 210, y = 0, w = 140, h = 56, label = "Signed in?", fill = "#ddd6fe" },
					{ id = "ask", kind = "sticky", x = 210, y = 110, w = 150, h = 80, label = "Guest checkout later?", fill = "#fde68a", layer = "notes" },
				},
				links = { { id = "l1", from = "cart", to = "auth" } },
			},
			{ id = "services", title = "Services", mermaid = "flowchart LR\n  web --> api --> store" },
		},
	},

	init = function(previous: State?, given_props: Props): (State, { any }?)
		local state: any = if type(previous) == "table" then previous else {}
		for _, field in { "selected", "records", "pages", "layers", "names", "hidden", "active", "undo", "redo", "fits", "keeping" } do
			if type(state[field]) ~= "table" then
				state[field] = {}
			end
		end
		for key, said in state.hidden do
			if type(said) ~= "table" then
				state.hidden[key] = nil
			end
		end
		shared.take_sent(state)
		local props: Props = shared.sent(given_props, state) or given_props
		if type(state.seen) ~= "table" then
			-- The first time, the first page shows, not the newest.
			state.seen = {}
			for _, page in props.pages or {} do
				state.seen[page.id] = true
			end
		end
		state.last = if type(state.last) == "number" then state.last else 0
		state.tool = "select"
		state.panel = false
		state.naming = nil
		exports.init(state)
		if props.board then
			return state, shared.watch(state, props)
		end
		local sends = if given_props.board then {} else shared.apart(state, props)
		settle(props, state)
		fit_saved(state)
		return state, sends
	end,

	leave = function(state: State, props: Props): { any }
		return if (props.board or state.board) and not shared.sent(props, state) then shared.leave(state) else {}
	end,

	update = function(state: State, msg: any, given_props: Props)
		local props: Props = shared.sent(given_props, state) or given_props
		if props.board then
			return state, shared.update(state, msg, props, step)
		end
		local sends = if given_props.board then {} else shared.apart(state, props)
		if shared.of_board(msg) then
			return state, sends
		end
		for _, send in step(state, msg, props) do
			table.insert(sends, send)
		end
		fit_saved(state)
		return state, sends
	end,

	build = function(given_props: Props, state: State, app: any)
		local came = shared.sent(given_props, state)
		local props, held = shared.with(came or given_props, state)
		if props.board and not held then
			return ui.column { class = "diagram-board", grow = true, follow(props, props.board), shared.waiting(state, app) }
		end
		settle(props, state)
		local page = current(props, state)
		local editable = page.mermaid == nil and page.dot == nil
		local native = app and app.capabilities and app.capabilities.diagram
		local id = canvas_id(props, page)
		local fit = state.fits[page.id]
		local camera: any = if state.keeping[page.id] then { keep_fit = true, seq = `others-{state.others or 0}` } elseif fit then { fit = true, seq = fit } else nil

		local export: any = native and exports.asked(state, page.id)
		local blank, talk = false, {} :: any

		local body: any
		if editable then
			local shapes, links = shown(page, state)
			blank = #shapes == 0
			talk = shared.threads(props, state, held, page, shapes, native)
			-- A page that just came to the front has none of the selection.
			local selected = if state.page == nil or state.page == page.id then state.selected else {}
			if native then
				body = ui.diagram { id = id, shapes = shapes, links = links, selected = selected, tool = state.tool, camera = camera, export = export or nil, pins = talk.pins, pinned = talk.pinned, pinned_seq = talk.seq, highlight = talk.highlight }
			else
				body = canvas { id = id, shapes = shapes :: any, links = links :: any, selected = selected, tool = state.tool }
			end
		elseif native then
			body = ui.diagram { id = id, mermaid = page.mermaid, dot = page.dot, camera = camera, export = export or nil }
		else
			body = ui.column { padding = "large", ui.text { "This build of the app can't lay out this diagram.", tone = "muted" } }
		end

		return ui.column {
			class = "diagram-board",
			grow = true,
			gap = "none",
			keys = { ["secondary-z"] = "undo", ["secondary-shift-z"] = "redo" },
			-- A copy someone sent was never on a board of this app.
			follow(props, props.board or (not came and state.board or nil)),
			tab_strip(props, page, state),
			toolbar(props, page, state, editable, talk.button, native and exports.button(state, page.id, blank)),
			exports.note(state, pages_of(props, state)),
			props.board and state.problem and ui.row { class = "diagram-board-note", ui.text { state.problem, size = "small", tone = "muted", wrap = true } },
			ui.column { grow = true, gap = "none", body, talk.card },
		}
	end,
}
