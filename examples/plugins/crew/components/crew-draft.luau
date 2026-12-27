-- What an agent proposes for the crew, as the JSON it wrote: read, checked,
-- and turned into the short texts `crew-face` draws. It draws nothing itself.

type Draft = { [string]: any }
type Props = { how: boolean?, text: string?, chat: string?, window: number? }

-- The square the round and line looks are drawn in, and the pixels in a row.
local SIDE, CELLS = 48, 12
-- The longest proposal, and how deep it goes.
local MOST, DEEP = 8000, 4
local COLORS = { "amber", "blue", "green", "orange", "pink", "red", "teal", "violet" }
local FIELDS = { "name", "about", "color", "round", "pixel", "line", "eyes" }

local HOW = [=[
The value is this chat's `id` from `chats` in what the app itself tells (`shown` is true), a space, and JSON on one line. You draw the thing the chat looks after, as an object with a face, three times, and the user picks the look:
3:ab12 {"name":"Garden","about":"Tells you each morning whether to water.","color":"teal","round":[[22,3,4,12,2],[11,1,13,8,4],[25,4,13,8,4]],"pixel":["..dd....dd..","..ddd..ddd..","....dddd....",".....dd.....","############","############",".##e####e##.",".##e####e##.",".##########.","..########..","..########..","............"],"line":[[9,22,39,22,35,44,13,44,9,22],[24,22,24,10],[24,14,12,12,12,4,24,8],[24,10,36,10,36,3,25,5]],"eyes":[18,30,28]}
- `name`: one word they would call it by. `about`: a short line on what it does. `color`: amber, blue, green, orange, pink, red, teal or violet, one no other of the crew has if you can.
- `line`: the object in 1 to 8 lines on a square of 48 by 48, each through its points [x1, y1, x2, y2, ...], few and bold; end a shape where it began. Leave its middle free: `eyes` is [left, right, top] of the two eyes there, 11 high, at least 9 apart.
- `round`: 1 to 6 parts [x, y, width, height, corner] that show around a round head at 4 to 44 across and 11 to 46 down, so mostly above 11: a leaf, ears, a roof.
- `pixel`: 12 rows of 12: `.` nothing, `#` the colour, `d` darker, and two eyes of two `e` each, one over the other, on the same two rows. No teeth or claws by accident: look at the shape under the eyes.
The app draws the eyes: they shut when it rests and widen when it asks. After it, `problem` says what to fix, if anything. A card then asks the user, and only they add it. One in the crew proposed again is changed.]=]

local ESCAPES: { [string]: string } = { b = "\b", f = "\f", n = "\n", r = "\r", t = "\t" }

-- JSON, as far as a proposal needs it. What is wrong is thrown.
local function read(text: string): any
	local at = 1

	local function fail(): never
		error("this is not JSON from character " .. at, 0)
	end
	local function skip()
		at = (string.find(text, "[^ \t\r\n]", at) or #text + 1) :: number
	end
	local function take(mark: string): boolean
		skip()
		if string.sub(text, at, at) ~= mark then
			return false
		end
		at += 1
		return true
	end
	local function words(): string
		local parts: { string } = {}
		while true do
			local stop = string.find(text, '["\\]', at)
			if not stop then
				fail()
			end
			table.insert(parts, string.sub(text, at, (stop :: number) - 1))
			at = (stop :: number) + 1
			if string.sub(text, stop :: number, stop :: number) == '"' then
				return table.concat(parts)
			end
			local mark = string.sub(text, at, at)
			at += 1
			if mark == "u" then
				local code = tonumber(string.match(text, "^%x%x%x%x", at) or "", 16)
				-- Half of a pair is no letter: such names are written as they are.
				if not code or (code >= 0xD800 and code < 0xE000) then
					fail()
				end
				table.insert(parts, utf8.char(code :: number))
				at += 4
			elseif mark ~= "" and string.find('"\\/', mark, 1, true) then
				table.insert(parts, mark)
			else
				local letter: string? = ESCAPES[mark]
				if not letter then
					fail()
				end
				table.insert(parts, letter :: string)
			end
		end
	end

	local function value(depth: number): any
		if depth > DEEP then
			fail()
		elseif take '"' then
			return words()
		elseif take "[" then
			local list: { any } = {}
			if take "]" then
				return list
			end
			repeat
				table.insert(list, value(depth + 1))
			until not take ","
			return if take "]" then list else fail()
		elseif take "{" then
			local fields: Draft = {}
			if take "}" then
				return fields
			end
			repeat
				local key = if take '"' then words() else fail()
				if not take ":" then
					fail()
				end
				fields[key] = value(depth + 1)
			until not take ","
			return if take "}" then fields else fail()
		end
		local number = string.match(text, "^%-?%d+%.?%d*", at)
		if not number then
			fail()
		end
		at += #(number :: string)
		return tonumber(number) or fail()
	end

	local all = value(1)
	skip()
	return if at > #text then all else fail()
end

local function inside(value: any): boolean
	return type(value) == "number" and value >= 0 and value <= SIDE
end

-- Whether `list` is of `least` to `most` that all pass `check`.
local function each(list: any, least: number, most: number, check: (any) -> boolean): boolean
	if type(list) ~= "table" or #list < least or #list > most then
		return false
	end
	for _, one in list do
		if not check(one) then
			return false
		end
	end
	return true
end

local function lines(list: { { number } }): string
	local out = {}
	for _, line in list do
		table.insert(out, table.concat(line, " "))
	end
	return table.concat(out, ";")
end

local function words(value: any, key: string, most: number): string
	local text = type(value) == "string" and string.match(value, "^%s*(.-)%s*$") or ""
	local letters = utf8.len(text)
	if not letters or letters < 1 or letters > most or string.find(text, "%c") then
		error(`\`{key}\` is one line of 1 to {most} letters`, 0)
	end
	return text
end

-- Two eyes, each two cells one over the other, at the same height: shut, only
-- the lower ones show.
local function has_eyes(rows: { string }): boolean
	local found: { { number } } = {}
	local first, last = 0, 0
	for y, row in rows do
		local columns = {}
		for x = 1, CELLS do
			if string.sub(row, x, x) == "e" then
				table.insert(columns, x)
			end
		end
		if #columns > 0 then
			table.insert(found, columns)
			first = if #found == 1 then y else first
			last = y
		end
	end
	local upper, lower = found[1], found[2]
	return #found == 2 and last == first + 1 and #upper == 2 and #lower == 2 and upper[1] == lower[1] and upper[2] == lower[2]
end

-- The member `draft` makes, or a throw that says what to fix.
local function checked(draft: any, chat: string, window: number): any
	if type(draft) ~= "table" then
		error("it is an object", 0)
	end
	for key in draft do
		if not table.find(FIELDS, key) then
			error(`it has no \`{key}\`; it takes {table.concat(FIELDS, ", ")}`, 0)
		end
	end
	if not table.find(COLORS, draft.color) then
		error(`\`color\` is one of {table.concat(COLORS, ", ")}`, 0)
	end
	local function part(one: any): boolean
		return each(one, 5, 5, inside)
	end
	if not each(draft.round, 1, 6, part) then
		error("`round` is 1 to 6 parts, each [x, y, width, height, corner] from 0 to 48", 0)
	end
	local function row(one: any): boolean
		return type(one) == "string" and #one == CELLS and not string.find(one, "[^.#de]")
	end
	if not each(draft.pixel, CELLS, CELLS, row) then
		error("`pixel` is 12 rows of 12 of `.`, `#`, `d` and `e`", 0)
	end
	if not has_eyes(draft.pixel) then
		error("`pixel` has two eyes, each two `e` one over the other, on the same two rows", 0)
	end
	local function drawn(one: any): boolean
		return each(one, 4, 40, inside) and #one % 2 == 0
	end
	if not each(draft.line, 1, 8, drawn) then
		error("`line` is 1 to 8 lines, each [x1, y1, x2, y2, ...] of 2 to 20 points from 0 to 48", 0)
	end
	local eyes = draft.eyes
	local fits = each(eyes, 3, 3, inside) and inside(eyes[1] - 4) and inside(eyes[2] + 4) and inside(eyes[3] - 2) and inside(eyes[3] + 11)
	if not fits or eyes[2] - eyes[1] < 9 then
		error("`eyes` is [left, right, top]: the middle of each eye, 9 or more apart, and their top, inside 48 by 48", 0)
	end
	return {
		chat = chat,
		window = window,
		name = words(draft.name, "name", 16),
		about = words(draft.about, "about", 160),
		color = draft.color,
		round = lines(draft.round),
		pixel = table.concat(draft.pixel, ";"),
		line = lines(draft.line),
		eyes = table.concat(eyes, " "),
	}
end

return component {
	title = "Crew Draft",
	category = "Crew",
	icon = "square-pen",
	description = "Reads what an agent proposes for the crew. It gives data, and draws nothing.",
	when = "The Crew plugin's own mod only.",
	props = {
		["how"] = "true: gives { how }, what to tell an agent that is to write one",
		["text"] = "the JSON the agent wrote. It gives { member } or { problem }",
		["chat"] = "the chat it is for",
		["window"] = "the number of that chat's window",
	},
	example = {},

	build = function(props: Props): any
		if props.how then
			return { how = HOW }
		elseif not props.text then
			return ui.row {}
		elseif #props.text > MOST then
			return { problem = `it is longer than {MOST} characters` }
		end
		local ok, found = pcall(function()
			return checked(read(props.text :: string), props.chat or "", props.window or 0)
		end)
		return if ok then { member = found } else { problem = tostring(found) }
	end,
}
