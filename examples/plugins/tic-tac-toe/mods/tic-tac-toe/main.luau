-- Tic-tac-toe for two, as an app of Simple's activity bar: `region =
-- "activity"` gives it an icon there, and it draws over the whole window.
-- The board stays in this mod's own state, so a game goes on where it was.

type State = { cells: { string }, turn: string }

-- The rows, columns and diagonals, by cell.
local LINES = { { 1, 2, 3 }, { 4, 5, 6 }, { 7, 8, 9 }, { 1, 4, 7 }, { 2, 5, 8 }, { 3, 6, 9 }, { 1, 5, 9 }, { 3, 5, 7 } }

local function new(): State
	local cells = {}
	for index = 1, 9 do
		cells[index] = ""
	end
	return { cells = cells, turn = "X" }
end

local function winner(cells: { string }): string?
	for _, line in LINES do
		local first = cells[line[1]]
		if first ~= "" and cells[line[2]] == first and cells[line[3]] == first then
			return first
		end
	end
	return nil
end

return mod {
	region = "activity",
	tab = { title = "Tic-tac-toe", icon = "grid-3x3" },

	init = function(previous: State?): State
		return previous or new()
	end,

	update = function(state: State, msg: any): State?
		if msg == "again" then
			return new()
		elseif type(msg) == "table" and msg.play and state.cells[msg.play] == "" and not winner(state.cells) then
			state.cells[msg.play] = state.turn
			state.turn = if state.turn == "X" then "O" else "X"
		end
		return state
	end,

	view = function(state: State)
		local won = winner(state.cells)
		local full = not table.find(state.cells, "")
		local rows = { gap = "small" } :: { [any]: any }
		for row = 0, 2 do
			local cells = { gap = "small" } :: { [any]: any }
			for column = 1, 3 do
				local index = row * 3 + column
				table.insert(cells, ui.row {
					width = 88,
					height = 88,
					align = "center",
					justify = "center",
					msg = { play = index },
					style = { background = "secondary", radius = 12 },
					ui.text { state.cells[index], size = "display", weight = "semibold" },
				})
			end
			table.insert(rows, ui.row(cells))
		end
		return ui.column {
			grow = true,
			align = "center",
			justify = "center",
			gap = "normal",
			ui.text { if won then `{won} wins` elseif full then "A draw" else `{state.turn} to play`, size = "title" },
			ui.column(rows),
			ui.button { "New game", icon = "rotate-ccw", variant = "outline", msg = "again" },
		}
	end,
}
