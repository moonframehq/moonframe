-- Diagrams in tabs, for a user and an agent (or any module) to draw on
-- together: each page has layers, and the board brings the tools, undo and
-- renaming.
--
-- Two hold the pen. The pages are the parent's, plain data it may rewrite at
-- any time. What the user does is kept here, beside that data and never in a
-- copy of it: a field they changed remembers the value it replaced, and
-- stands until the parent changes that same field. So an agent can add a box
-- without putting back the ones the user moved, and can still move one of
-- those when asked to.
--
-- Drawn with `ui.diagram` where the build has it, else the Luau `diagram`.

local button_group = use "button-group"
local canvas = use "diagram"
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
}
type Props = { id: string, pages: { Page }? }
type Change = { value: any, base: any }
-- What the user did to one shape or link: drew it (`made`, the `n`th),
-- deleted it, or changed fields of the parent's.
type Record = { made: Item?, link: boolean?, n: number?, gone: boolean?, set: { [string]: Change }? }
type Records = { [string]: Record }
-- What a gesture replaced on `page`: records (false: there was none), and the
-- user's list of pages when it closed one.
type Step = { page: string, was: { [string]: any }, pages: { Page }? }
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
	hidden: { [string]: boolean },
	-- The layer new shapes go to, by page.
	active: { [string]: string },
	undo: { Step },
	redo: { Step },
	-- The last number given to something the user made.
	last: number,
	-- "Show all" asked, by page, each `seq` once.
	fits: { [string]: number },
	panel: boolean,
	-- What is being renamed: a key of `names`.
	naming: string?,
	-- The canvas is the Luau one, which is told to fit; `ui.diagram` is asked.
	luau: boolean?,
}

-- State is saved while it holds under 10,000 values: undo keeps this many
-- steps, and this many records over all of them.
local STEPS, RECORDS = 50, 400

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

-- Pages ----------------------------------------------------------------

local function pages_of(props: Props, state: State): { Page }
	local out: { Page } = table.clone(props.pages or {})
	for _, page in state.pages do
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
		table.insert(out, { id = "base", title = "Layer 1" })
	end
	for _, layer in state.layers[page.id] or {} do
		table.insert(out, layer)
	end
	return out
end

local function is_hidden(page: Page, state: State, layer: Layer): boolean
	local said = state.hidden[`{page.id}/{layer.id}`]
	return if said ~= nil then said else layer.hidden == true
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

-- The parent's shape or link `id` on this page.
local function given(page: Page, id: string): Item?
	for _, shape in page.shapes or {} do
		if shape.id == id then
			return shape
		end
	end
	for _, link in page.links or {} do
		if link_id(link) == id then
			return link
		end
	end
	return nil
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

-- Changes, and undoing them --------------------------------------------

local function remember(state: State, step: Step)
	table.insert(state.undo, step)
	state.redo = {}
	local records = 0
	for index = #state.undo, 1, -1 do
		for _ in state.undo[index].was do
			records += 1
		end
		-- The newest always stays, however much it changed.
		if index < #state.undo and (records > RECORDS or #state.undo - index >= STEPS) then
			for _ = 1, index do
				table.remove(state.undo, 1)
			end
			break
		end
	end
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
	if step.pages then
		back.pages = state.pages
		state.pages = step.pages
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
local function with(page: Page, state: State, id: string, fields: Item): Record?
	local records: Records = state.records[page.id] or {}
	local record: Record? = records[id]
	local item = given(page, id)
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

local function fresh(state: State, prefix: string): string
	state.last += 1
	return `{prefix}{state.last}`
end

local function drew(state: State, item: Item, link: boolean?): Record
	item.id = fresh(state, "u")
	return { made = item, link = link, n = state.last }
end

-- An edit as either canvas tells it.
local function edit(state: State, page: Page, msg: any)
	local changed: { [string]: any } = {}
	if msg.moved then
		for _, to in msg.moved do
			changed[to.id] = with(page, state, to.id, { x = to.x, y = to.y })
		end
	elseif msg.resized then
		local to = msg.resized
		changed[to.id] = with(page, state, to.id, { x = to.x, y = to.y, w = to.w, h = to.h })
	elseif msg.edited then
		changed[msg.edited.id] = with(page, state, msg.edited.id, { label = msg.edited.label })
	elseif msg.move_to then
		local shapes = document(page, state)
		for _, shape in shapes do
			if table.find(state.selected, shape.id) then
				changed[shape.id] = with(page, state, shape.id, { layer = msg.move_to })
			end
		end
		state.hidden[`{page.id}/{msg.move_to}`] = false
	elseif msg.created then
		local shape = table.clone(msg.created)
		local layer = active_layer(page, state)
		-- What is drawn must show.
		state.hidden[`{page.id}/{layer.id}`] = false
		shape.layer = layer.id
		shape.label = LABELS[shape.kind] or ""
		shape.fill = FILLS[shape.kind]
		local record = drew(state, shape)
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
		local record = drew(state, link, true)
		changed[link.id] = record
		state.tool = "select"
	elseif msg.deleted then
		for _, id in msg.deleted do
			-- The user's own just goes; the parent's has to be known as gone.
			changed[id] = if given(page, id) then { gone = true } else false
		end
		-- Their own links to what went go too, or they would come back with it.
		local _, links = document(page, state)
		for _, link in links do
			if not given(page, link.id) and (table.find(msg.deleted, link.from) or table.find(msg.deleted, link.to)) then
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
				local record = drew(state, twin)
				changed[twin.id] = record
				twins[shape.id] = twin.id
				table.insert(picked, twin.id)
			end
		end
		for _, link in links do
			if twins[link.from] and twins[link.to] then
				local twin = table.clone(link)
				twin.from, twin.to = twins[link.from], twins[link.to]
				local record = drew(state, twin, true)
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
	for _, layer in state.layers[page.id] or {} do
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
		table.insert(strip, { id = each.id, label = page_title(state, each), closable = false })
	end
	for _, each in state.pages do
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

local function toolbar(props: Props, page: Page, state: State, editable: boolean): any
	return ui.row {
		class = "diagram-board-tools",
		align = "center",
		editable and button_group { small = true, selected = state.tool, event = "tool", buttons = TOOLS },
		editable and icon_button { icon = "undo-2", tooltip = "Undo", msg = "undo", size = "small", disabled = #state.undo == 0 },
		editable and icon_button { icon = "redo-2", tooltip = "Redo", msg = "redo", size = "small", disabled = #state.redo == 0 },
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
		ui.button { "Show all", icon = "maximize", msg = "fit", variant = "ghost", small = true },
	}
end

return component {
	title = "Diagram board",
	category = "Data",
	icon = "workflow",
	description = "Diagrams in tabs, each with layers, drawing tools, undo and Show all, for a user and an agent to edit together: the user's changes stay when the pages given are rewritten.",
	when = "Any diagram a user may edit while an agent or a mod also changes it, and several diagrams side by side as tabs. For a canvas whose document the mod keeps itself use `ui.diagram`, or `diagram` in a build without it.",
	props = {
		["id"] = "the instance's id; what the user does is kept under it",
		["pages"] = "the tabs, a list of { id, title?, shapes?, links?, layers?, remove?, mermaid?, dot? }. `shapes` { id, kind (box pill diamond ellipse text sticky), x, y, w, h, label?, fill? (#rrggbb), layer? } and `links` { id, from, to, label?, dashed? } can be edited; `mermaid` or `dot` text is laid out and only shown. `layers` are { id, title?, hidden? }, bottom first; `remove` names shapes or links the user drew to take away. Ids are letters, digits, - and _: keep them, as the user's changes go by them. Some 1,000 shapes over all pages",
	},
	styles = {
		[".diagram-board"] = { background = "background" },
		[".diagram-board-tabs"] = { padding = { 6, 8 }, gap = 6, border = "bottom", border_color = "border" },
		[".diagram-board-tools"] = { padding = { 6, 8 }, gap = 4 },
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

	init = function(previous: State?, props: Props): State
		local state: any = if type(previous) == "table" then previous else {}
		for _, field in { "selected", "records", "pages", "layers", "names", "hidden", "active", "undo", "redo", "fits" } do
			if type(state[field]) ~= "table" then
				state[field] = {}
			end
		end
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
		return state
	end,

	update = function(state: State, msg: any, props: Props)
		local page = current(props, state)
		if state.page ~= page.id then
			state.page = page.id
			state.selected = {}
			state.naming = nil
		end
		for _, each in props.pages or {} do
			state.seen[each.id] = true
		end

		if msg == "undo" or msg == "redo" then
			local from, to = if msg == "undo" then state.undo else state.redo, if msg == "undo" then state.redo else state.undo
			local step = table.remove(from)
			if step then
				table.insert(to, swap(state, step))
			end
		elseif msg == "fit" then
			if state.luau then
				return state, { { to = `diagram#{canvas_id(props, page)}`, msg = { fit = true } } }
			end
			state.fits[page.id] = (state.fits[page.id] or 0) + 1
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
			local id = fresh(state, "layer")
			table.insert(added, { id = id, title = title })
			state.layers[page.id] = added
			state.active[page.id] = id
		elseif msg == "add-page" then
			local title = `Page {#pages_of(props, state) + 1}`
			local id = fresh(state, "page")
			table.insert(state.pages, { id = id, title = title })
			state.page = id
			state.selected = {}
		elseif type(msg) ~= "table" then
			return state
		elseif msg.page then
			state.page = msg.page
			state.selected = {}
			state.panel = false
			state.naming = nil
		elseif msg.close_page then
			local pages: { Page } = {}
			for _, each in state.pages do
				if each.id ~= msg.close_page then
					table.insert(pages, each)
				end
			end
			-- Its shapes stay in `records`, so undo brings back all of it.
			remember(state, { page = msg.close_page, was = {}, pages = state.pages })
			state.pages = pages
		elseif msg.name then
			state.naming = msg.name
		elseif msg.rename then
			-- Enter, then the field leaving, both say it: the first counts.
			if state.naming == msg.rename then
				state.naming = nil
				local text = string.match(msg.value or "", "^%s*(.-)%s*$") or ""
				if text ~= "" and text ~= msg.base then
					local before = state.names[msg.rename]
					-- Over the parent's own title, not over the last name given.
					local base = if before and before.value == msg.base then before.base else msg.base
					state.names[msg.rename] = { value = text, base = base }
				end
			end
		elseif msg.layer then
			state.active[page.id] = msg.layer
		elseif msg.hide then
			state.hidden[`{page.id}/{msg.hide}`] = msg.hidden
			-- Delete must not reach what no longer shows.
			state.selected = {}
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
		return state
	end,

	build = function(props: Props, state: State, app: any)
		local page = current(props, state)
		local editable = page.mermaid == nil and page.dot == nil
		local native = app and app.capabilities and app.capabilities.diagram
		local id = canvas_id(props, page)
		local fit = state.fits[page.id]
		local camera: any = if fit then { fit = true, seq = fit } else nil

		local body: any
		if editable then
			local shapes, links = shown(page, state)
			-- A page that just came to the front has none of the selection.
			local selected = if state.page == nil or state.page == page.id then state.selected else {}
			if native then
				body = ui.diagram { id = id, shapes = shapes, links = links, selected = selected, tool = state.tool, camera = camera }
			else
				body = canvas { id = id, shapes = shapes :: any, links = links :: any, selected = selected, tool = state.tool }
			end
		elseif native then
			body = ui.diagram { id = id, mermaid = page.mermaid, dot = page.dot, camera = camera }
		else
			body = ui.column { padding = "large", ui.text { "This build of the app can't lay out this diagram.", tone = "muted" } }
		end

		return ui.column {
			class = "diagram-board",
			grow = true,
			gap = "none",
			keys = { ["secondary-z"] = "undo", ["secondary-shift-z"] = "redo" },
			tab_strip(props, page, state),
			toolbar(props, page, state, editable),
			ui.column { grow = true, gap = "none", body },
		}
	end,
}
