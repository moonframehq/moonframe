-- The actions taken most as bars, by what the user would call them.

local MOST = 5

type Action = { module: string, name: string, count: number }
type Row = { text: string, count: number }
type Props = { actions: { Action }, width: number, color: string }

-- Those Simple's own controls send. Others are named after their message.
local NAMES: { [string]: string } = {
	["shell/app-rail:pick"] = "Switch app",
	["shell:activity"] = "Switch app",
	["shell:find"] = "Search chats",
	["shell:history"] = "Earlier chats",
	["shell:home"] = "Go home",
	["shell:new"] = "New chat",
	["shell:send-draft"] = "Send a message",
}

-- "metrics", "range" reads "Metrics: range"; a component and an instance say
-- no more than their mod.
local function named(action: Action): string
	local known = NAMES[`{action.module}:{action.name}`]
	if known then
		return known
	end
	local mod_name = string.match(action.module, "^[^/#]+") or action.module
	local what = string.gsub(action.name, "[-_]", " ")
	local text = if mod_name == "shell" then what else `{string.gsub(mod_name, "[-_]", " ")}: {what}`
	return string.upper(string.sub(text, 1, 1)) .. string.sub(text, 2)
end

return component {
	title = "Metrics Actions",
	category = "Data",
	icon = "chart-column",
	description = "The five most used actions as bars, each with its count.",
	when = "Only in the Metrics plugin's page.",
	props = {
		["actions"] = "list of { module, name, count }, every one",
		["width"] = "pixels for a whole row",
		["color"] = "the bars' colour",
	},
	example = { width = 400, color = "#257de0", actions = { { module = "shell", name = "new", count = 12 }, { module = "shell", name = "find", count = 5 } } },
	build = function(props: Props): Element
		-- Two messages may do the same: they are one row, before the most used
		-- are picked.
		local rows: { Row } = {}
		local at: { [string]: number } = {}
		for _, action in props.actions do
			local text = named(action)
			if at[text] then
				rows[at[text]].count += action.count
			else
				table.insert(rows, { text = text, count = action.count })
				at[text] = #rows
			end
		end
		table.sort(rows, function(a: Row, b: Row): boolean
			return if a.count == b.count then a.text < b.text else a.count > b.count
		end)
		local most = if rows[1] then rows[1].count else 1
		local out: { Element } = {}
		for index, row in rows do
			if index > MOST then
				break
			end
			table.insert(out, ui.row {
				align = "center", height = 32, shrink = false, style = { gap = 10 },
				ui.row { width = 130, shrink = false, ui.text { row.text, size = "small", truncate = true } },
				ui.row { width = math.max(math.round((props.width - 200) * row.count / most), 2), height = 10, shrink = false, style = { background = props.color, radius = 3 } },
				ui.text { tostring(row.count), size = "small", tone = "muted", wrap = false },
			})
		end
		return ui.column { gap = "none", table.unpack(out) }
	end,
}
