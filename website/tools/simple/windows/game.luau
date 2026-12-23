local SIZE = 116
local LINES = { { 1, 2, 3 }, { 4, 5, 6 }, { 7, 8, 9 }, { 1, 4, 7 }, { 2, 5, 8 }, { 3, 6, 9 }, { 1, 5, 9 }, { 3, 5, 7 } }
-- Where I look first: the middle, the corners, then the sides.
local ORDER = { 5, 1, 3, 7, 9, 2, 4, 6, 8 }

local function won(board, who)
	for _, line in LINES do
		if board[line[1]] == who and board[line[2]] == who and board[line[3]] == who then
			return line
		end
	end
	return nil
end

-- Win if I can, block if I must, else the best square left.
local function mine(board)
	for _, who in { "o", "x" } do
		for _, square in ORDER do
			if board[square] == "" then
				board[square] = who
				local line = won(board, who)
				board[square] = ""
				if line then
					return square
				end
			end
		end
	end
	for _, square in ORDER do
		if board[square] == "" then
			return square
		end
	end
	return nil
end

local function empty()
	return { "", "", "", "", "", "", "", "", "" }
end

return mod {
	tab = { title = "Tic-tac-toe", icon = "x", props = { chat = "right", width = 360 } },
	agents = true,
	init = function(previous)
		local state = previous or {}
		state.board = state.board or empty()
		state.you, state.me = state.you or 0, state.me or 0
		return state
	end,
	update = function(state, msg)
		if type(msg) ~= "table" then
			return
		end
		if msg.again then
			state.board = empty()
		elseif msg.play and state.board[msg.play] == "" and not won(state.board, "x") and not won(state.board, "o") then
			state.board[msg.play] = "x"
			if won(state.board, "x") then
				state.you += 1
				return
			end
			local square = mine(state.board)
			if square then
				state.board[square] = "o"
				state.me += if won(state.board, "o") then 1 else 0
			end
		end
	end,
	view = function(state, app)
		local you, me = won(state.board, "x"), won(state.board, "o")
		local line, full = you or me, not table.find(state.board, "")
		local rows = {}
		for row = 0, 2 do
			local cells = {}
			for column = 1, 3 do
				local square = row * 3 + column
				local mark = state.board[square]
				table.insert(cells, ui.row {
					width = SIZE, height = SIZE, align = "center", justify = "center",
					msg = if mark == "" and not line then { play = square } else nil,
					aria = `Square {square}`,
					style = { radius = 16, background = if line and table.find(line, square) then "accent/25" else "secondary" },
					ui.text { string.upper(mark), size = "display", weight = "bold", tone = if mark == "x" then "accent" else nil },
				})
			end
			table.insert(rows, ui.row { style = { gap = 10 }, table.unpack(cells) })
		end
		return ui.column { grow = true, align = "center", justify = "center", style = { gap = 26, padding = 32 },
			ui.text { if you then "You win" elseif me then "I win" elseif full then "A draw" else "Your turn", size = "headline", weight = "semibold" },
			ui.column { style = { gap = 10 }, table.unpack(rows) },
			ui.text { `You {state.you} · Me {state.me}`, tone = "muted" },
			ui.button { "Play again", msg = { again = true }, variant = "primary" },
		}
	end,
}
