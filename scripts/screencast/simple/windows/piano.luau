-- How far along the window is: 1 the white keys, 2 the black ones, 3 a chord, 4 all.
local STAGE = 4

-- Notes counted from the first C, twelve to an octave.
local CHORDS = {
	{ name = "Dm9", notes = { 2, 5, 9, 12, 16 }, words = "D F A C E", feel = "Where the phrase starts" },
	{ name = "G13", notes = { 7, 11, 16, 17 }, words = "G B E F", feel = "Wants to go home" },
	{ name = "Cmaj9", notes = { 0, 4, 7, 11, 14 }, words = "C E G B D", feel = "Home" },
	{ name = "A7", notes = { 9, 13, 16, 19 }, words = "A C♯ E G", feel = "Takes you back to Dm9" },
}
local WHITE = { 0, 2, 4, 5, 7, 9, 11 }
local BLACK = { [1] = 1, [3] = 2, [6] = 4, [8] = 5, [10] = 6 }
local KEY, TALL, LIT = 46, 190, "#ff9f43"

local function keys(chord)
	local on = {}
	for _, note in chord.notes do
		on[note] = STAGE >= 3
	end
	local paths = {}
	for index = 0, 13 do
		local note = WHITE[index % 7 + 1] + 12 * (index // 7)
		local x = index * KEY + KEY / 2
		table.insert(paths, { points = { x, 0, x, TALL }, stroke = KEY - 3, color = if on[note] then LIT else "#f4f1ea" })
	end
	if STAGE >= 2 then
		for octave = 0, 1 do
			for note, after in BLACK do
				local x = (after + 7 * octave) * KEY
				table.insert(paths, { points = { x, 0, x, 118 }, stroke = 30, color = "#15151a" })
				table.insert(paths, { points = { x, 0, x, 113 }, stroke = 25, color = if on[note + 12 * octave] then LIT else "#2b2b33" })
			end
		end
	end
	return ui.paths { paths = paths, width = 14 * KEY, height = TALL }
end

return mod {
	tab = { title = "Jazz chords", icon = "piano", props = { chat = "bottom", height = 160, small = true } },
	agents = true,
	init = function(previous)
		local state = previous or {}
		state.chord = state.chord or 1
		return state
	end,
	update = function(state, msg)
		if type(msg) == "table" and msg.chord then
			state.chord = msg.chord
		end
	end,
	view = function(state)
		local chord = CHORDS[state.chord]
		local names = { align = "center", style = { gap = 8 } }
		for index, it in CHORDS do
			local picked = index == state.chord
			table.insert(names, STAGE >= 4 and ui.row { msg = { chord = index }, tooltip = it.feel,
				style = { padding = { 8, 13 }, radius = 16, background = if picked then LIT else "#ffffff1c" },
				ui.text { it.name, weight = "semibold", style = { color = if picked then "#2a1500" else "#ffffff" } } })
		end
		return ui.column { grow = true, align = "center", justify = "center", style = { padding = 14, gap = 16, gradient = "180deg, #5b2a7a, #22123a" },
			ui.row { width = 14 * KEY, align = "center",
				ui.column { style = { gap = 2 },
					ui.text { if STAGE >= 3 then chord.name else "Jazz chords", size = "headline", weight = "semibold", style = { color = "#ffffff" } },
					ui.text { if STAGE >= 3 then chord.words else "Two octaves", style = { color = "#ffffffa0" } } },
				ui.spacer(),
				ui.row(names) },
			keys(chord),
		}
	end,
}
