-- How far along the window is: 1 the board, 2 the pawns, 3 the pieces, 4 all.
local STAGE = 4

local SIDE, LIGHT, DARK, PICKED = 82, "#eef0d3", "#6f9a4e", "#f5d547"
-- Squares are numbered from the top left, 1 to 64.
local START = {
	[7 * 8 + 4] = "wrook", [7 * 8 + 7] = "wking", [5 * 8 + 6] = "wknight",
	[6 * 8 + 6] = "wpawn", [6 * 8 + 7] = "wpawn", [6 * 8 + 8] = "wpawn", [5 * 8 + 2] = "wpawn", [4 * 8 + 3] = "wpawn",
	[7] = "bking", [1 * 8 + 2] = "bbishop", [6 * 8 + 1] = "brook",
	[1 * 8 + 6] = "bpawn", [1 * 8 + 7] = "bpawn", [1 * 8 + 8] = "bpawn", [1 * 8 + 1] = "bpawn", [2 * 8 + 2] = "bpawn", [3 * 8 + 3] = "bpawn",
}
local FROM, TO = 7 * 8 + 4, 4

return mod {
	tab = { title = "Chess puzzle", icon = "chess-knight", props = { chat = "left", width = 320 } },
	agents = true,
	init = function(previous)
		local state = previous or {}
		state.moved = state.moved or false
		return state
	end,
	update = function(state, msg)
		if type(msg) ~= "table" or not msg.square then
			return
		end
		if msg.square == TO and state.picked == FROM then
			state.moved = true
		end
		state.picked = if START[msg.square] and state.picked ~= msg.square then msg.square else nil
	end,
	view = function(state)
		local board = { style = { gap = 0 } }
		for row = 0, 7 do
			local line = { style = { gap = 0 } }
			for column = 1, 8 do
				local square = row * 8 + column
				local piece = START[square]
				if state.moved then
					piece = if square == TO then START[FROM] elseif square == FROM then nil else piece
				end
				if STAGE == 1 or (STAGE == 2 and piece and string.sub(piece, 2) ~= "pawn") then
					piece = nil
				end
				local white = piece and string.sub(piece, 1, 1) == "w"
				table.insert(line, ui.row { width = SIDE, height = SIDE, align = "center", justify = "center", msg = { square = square },
					style = { background = if state.picked == square then PICKED elseif (row + column) % 2 == 1 then LIGHT else DARK },
					piece and ui.row { width = 62, height = 62, align = "center", justify = "center",
						style = { radius = 31, background = if white then "#ffffff" else "#26262b", shadow = "small" },
						ui.icon { `chess-{string.sub(piece, 2)}`, size = 40, style = { color = if white then "#26262b" else "#ffffff" } } },
				})
			end
			table.insert(board, ui.row(line))
		end
		return ui.row { grow = true, align = "center", justify = "center", style = { gap = 30, padding = 20, background = "#20301c" },
			ui.column(board),
			ui.column { width = 150, style = { gap = 10 },
				STAGE >= 4 and ui.text { if state.moved then "Checkmate" else "White to move", size = "title", weight = "semibold", wrap = true, style = { color = "#ffffff" } },
				STAGE >= 4 and ui.text { if state.moved then "The king had no way off the back row." else "Mate in one", size = "large", wrap = true, style = { color = "#c9dcb6" } } },
		}
	end,
}
