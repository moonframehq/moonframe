-- The line under the chat, for what packages say there. Each mod starts at the
-- end its `region` names; the user drags them into the order, and to the end,
-- they want.

type Props = { id: string?, height: number, left: { string }, right: { string } }

type State = {
	-- The mods as the user dragged them. One in neither is where it asks to be.
	left: { string },
	right: { string },
	-- Where the one being dragged would land: beside this mod, or in the
	-- `SPACE` between the ends.
	over: { mod: string, after: boolean }?,
}

-- No mod has this name.
local SPACE = "/"

-- The mods at each end, with those that aren't there now, such as one turned
-- off, so it comes back where it was.
local function ends(props: Props, state: State): ({ string }, { string })
	local left, right = table.clone(state.left), table.clone(state.right)
	for _, side in { { from = props.left, to = left }, { from = props.right, to = right } } do
		for _, name in side.from do
			if not table.find(left, name) and not table.find(right, name) then
				table.insert(side.to, name)
			end
		end
	end
	return left, right
end

local function dragged(state: State, msg: any, props: Props)
	local target: string = msg.widget_drop
	if msg.phase == "leave" then
		-- The next one may have been told first.
		if state.over and state.over.mod == target then
			state.over = nil
		end
		return
	end
	state.over = nil
	local name = type(msg.carry) == "table" and msg.carry.widget
	local left, right = ends(props, state)
	local from = if table.find(left, name) then left else right
	local at = table.find(from, name)
	if not at or name == target then
		return
	end
	local after = (msg.x or 0) >= 0.5
	if msg.phase == "over" then
		state.over = { mod = target, after = after }
		return
	end
	table.remove(from, at)
	if target == SPACE then
		-- By the end that is nearer.
		table.insert(if after then right else left, if after then 1 else #left + 1, name)
	else
		local to = if table.find(left, target) then left else right
		local beside = table.find(to, target)
		if not beside then
			return
		end
		table.insert(to, beside + (if after then 1 else 0), name)
	end
	state.left, state.right = left, right
end

return component {
	title = "Status Line",
	category = "Simple",
	icon = "panel-bottom",
	description = "The mods packages add to the regions `status` and `status-right`, in a line the user can drag them along.",
	when = "Simple's shell only.",
	props = {
		["height"] = "how high it is",
		["left"] = "the mods of the region `status`",
		["right"] = "the mods of the region `status-right`",
	},
	styles = {
		-- The room between two is theirs, so a drag is always over one.
		[".status-widget"] = { padding = { 0, 8 } },
		[".status-drop-line"] = { background = "accent", radius = 1 },
	},
	example = { id = "example", height = 28, left = {}, right = {} },

	init = function(previous: any): State
		local state = previous or {}
		return { left = state.left or {}, right = state.right or {}, over = nil }
	end,

	update = function(state: State, msg: any, props: Props): State?
		if type(msg) == "table" and msg.widget_drop then
			dragged(state, msg, props)
		end
		return state
	end,

	build = function(props: Props, state: State)
		local left, right = ends(props, state)
		local over = state.over

		local function line(mod: string): any
			return over
				and over.mod == mod
				and ui.row {
					class = "status-drop-line",
					float = if over.after then { top = 4, bottom = 4, right = 0 } else { top = 4, bottom = 4, left = 0 },
					width = 2,
				}
		end

		-- One end. Those that don't fit wrap below the line and are cut off.
		local function group(names: { string }, justify: "start" | "end"): Element
			local widgets: { any } = {}
			for _, name in names do
				if table.find(props.left, name) or table.find(props.right, name) then
					table.insert(widgets, ui.row {
						class = "status-widget",
						align = "center",
						gap = "none",
						carry = { widget = name },
						carry_label = string.gsub(name, "[-_]", " "),
						accept = { widget_drop = name },
						-- As high as the line, so a second row never shows.
						ui.row { width = 0, height = props.height - 1 },
						ui.mount(name),
						line(name),
					})
				end
			end
			return ui.row { wrap = true, align = "center", justify = justify, gap = "none", style = { clip = true }, table.unpack(widgets) }
		end

		return ui.row {
			class = "simple-status",
			height = props.height,
			shrink = false,
			gap = "none",
			group(left, "start"),
			ui.row { grow = true, accept = { widget_drop = SPACE }, line(SPACE) },
			group(right, "end"),
		}
	end,
}
