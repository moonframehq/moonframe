-- Layout is independent of the snapshot. The drag label carries only card
-- identity, so a refresh between picking up and dropping a card is harmless.
type Layout = { order: { string }, wide: { [string]: boolean } }
type Card = { title: string, body: Element }

local function initial(): Layout
	return { order = { "summary", "groups", "compare", "rows" }, wide = { summary = true, rows = true } }
end

local function update(state: any, msg: any, id: string)
	if msg == "undo" and state.undo then
		state.layout, state.undo = state.undo, nil
		return
	end
	if type(msg) ~= "table" then
		return
	end
	local old: Layout = state.layout
	if msg.resize and table.find(old.order, msg.resize) then
		local wide = table.clone(old.wide)
		wide[msg.resize] = not wide[msg.resize]
		state.undo, state.layout = old, { order = old.order, wide = wide }
		return
	end
	local source, target = msg.move, msg.target
	if target then
		local carry = msg.carry
		if msg.other_window or type(carry) ~= "table" or carry.dashboard ~= id then
			return
		end
		state.over = if msg.phase == "over" and carry.card ~= target then target else nil
		if msg.phase ~= "drop" then
			return
		end
		source = carry.card
	elseif not source then
		return
	end
	local from = table.find(old.order, source)
	local to = table.find(old.order, target or msg.neighbor)
	if not from or not to or from == to then
		return
	end
	local order = table.clone(old.order)
	table.remove(order, from)
	table.insert(order, to, source)
	state.undo, state.layout = old, { order = order, wide = old.wide }
end

local function draw(id: string, state: any, cards: { [string]: Card }): Element
	local layout: Layout = state.layout
	local visible = {}
	for _, name in layout.order do
		if cards[name] then
			table.insert(visible, name)
		end
	end
	local rows: { Element } = {}
	local pair: { Element } = {}
	local function flush()
		if #pair == 0 then
			return
		end
		table.insert(rows, ui.row { align = "stretch", shrink = false, style = { gap = 12 }, table.unpack(pair) })
		pair = {}
	end
	for i, name in visible do
		local card = cards[name]
		local wide = layout.wide[name]
		if wide or state.narrow then
			flush()
		end
		table.insert(pair, ui.column {
			class = "dashboard-panel", width = 0, grow = true, key = name,
			accept = { target = name }, state = if state.over == name then "over" else nil,
			ui.row {
				align = "center", gap = "small",
				ui.row {
					grow = true, align = "center", gap = "small", cursor = "pointer",
					carry = { dashboard = id, card = name }, carry_label = card.title,
					tooltip = "Drag to move this card",
					ui.icon { name = "grip-vertical", tone = "muted", size = "small" },
					ui.text { card.title, weight = "semibold", truncate = true },
				},
				ui.button {
					icon = "arrow-up", small = true, variant = "ghost", disabled = i == 1,
					tooltip = `Move {card.title} earlier`, msg = { move = name, neighbor = visible[i - 1] },
				},
				ui.button {
					icon = "arrow-down", small = true, variant = "ghost", disabled = i == #visible,
					tooltip = `Move {card.title} later`, msg = { move = name, neighbor = visible[i + 1] },
				},
				not state.narrow and ui.button {
					icon = if wide then "minimize-2" else "maximize-2", small = true, variant = "ghost",
					tooltip = if wide then `Half width · {card.title}` else `Full width · {card.title}`,
					msg = { resize = name },
				},
			},
			card.body,
		})
		if wide or state.narrow or #pair == 2 then
			flush()
		elseif not visible[i + 1] or layout.wide[visible[i + 1]] then
			-- A half-width card keeps its width until another moves beside it.
			table.insert(pair, ui.column { width = 0, grow = true })
			flush()
		end
	end
	return ui.column { shrink = false, style = { gap = 12 }, table.unpack(rows) }
end

local grid = { initial = initial, update = update, draw = draw }

return component {
	title = "Dashboard Grid",
	category = "Simple",
	icon = "layout-dashboard",
	description = "Card order, width, drag targets and layout undo for data-dashboard.",
	when = "Internal to data-dashboard.",
	props = {},
	styles = {
		[".dashboard-panel"] = { background = "card", border = "all", border_color = "border", radius = 12, gap = 10, padding = 12 },
		[".dashboard-panel:over"] = { border_color = "accent", background = "accent/8" },
	},
	example = { preview = true },
	build = function(props: any): any
		return if props.preview then ui.text "Dashboard layout" else grid
	end,
}
