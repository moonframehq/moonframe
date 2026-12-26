-- The chats that work on the items of a `work-list`, for Simple's shell: a
-- list in any window asks on the topic `work/ask`, `{ key, title, text }`, and
-- this puts the words in a new chat's box, or shows the chat the item has
-- already. Only the user sends them: a window can't start an agent. Which item
-- has which chat goes out on `work/chats`, `{ [key] = chat id }`.
--
-- `work_chats { data = true }` gives the functions; each takes the shell's
-- state, whose `work` they keep, oldest first.

type Kept = { key: string, chat: string, window: number }

-- How many items are remembered, and the most of one that is handed over.
local MOST = 200
local MAX_KEY, MAX_TEXT, MAX_LINES = 300, 2000, 40
-- Characters that show as nothing or turn what is around them: taken out, so
-- the user reads all that an agent would.
local UNSEEN = { { 0x00AD, 0x00AD }, { 0x034F, 0x034F }, { 0x061C, 0x061C }, { 0x180E, 0x180E }, { 0x200B, 0x200F }, { 0x2028, 0x202E }, { 0x2060, 0x206F }, { 0xFE00, 0xFE0F }, { 0xFEFF, 0xFEFF }, { 0xE0000, 0xE01EF } }

local function readable(text: string): string?
	if not utf8.len(text) then
		return nil
	end
	local kept: { string } = {}
	local lines = 1
	for _, code in utf8.codes(text) do
		local plain = code >= 32 and not (code >= 127 and code < 160) or code == 10
		for _, range in UNSEEN do
			plain = plain and not (code >= range[1] and code <= range[2])
		end
		lines += if code == 10 then 1 else 0
		if #kept >= MAX_TEXT or lines > MAX_LINES then
			break
		elseif plain then
			table.insert(kept, utf8.char(code))
		end
	end
	local whole = table.concat(kept)
	return if string.match(whole, "%S") then whole else nil
end

local function find(state: any, key: string): Kept?
	for _, kept in state.work or {} do
		if kept.key == key then
			return kept
		end
	end
	return nil
end

-- What a list asks for: the chat there is, or the words for a new one.
local function ask(state: any, value: any): (Kept?, string?)
	if type(value) ~= "table" or type(value.key) ~= "string" or #value.key > MAX_KEY or type(value.text) ~= "string" then
		return nil, nil
	end
	local kept = find(state, value.key)
	return kept, if kept then nil else readable(value.text)
end

-- Does what a list asks, with the shell's own ways to show a chat or a new
-- one: what the shell is to send.
local function hear(state: any, value: any, shell: { open: any, fresh: any, size: any }): { any }?
	local kept, text = ask(state, value)
	if not kept and not text then
		return nil
	end
	local sends: { any }
	if kept then
		sends = shell.open(state, { window = kept.window, chat = kept.chat }, true)
	else
		sends = { { to = "app:grow", msg = shell.size } }
		shell.fresh(state)
		state.history, state.roomy = false, true
		state.suggested = { n = (if state.suggested then state.suggested.n else 0) + 1, seat = state.last + 1, text = text, by = "your list", key = value.key }
	end
	-- A topic is kept, so it is cleared.
	table.insert(sends, { to = "topic:work/ask", msg = false })
	return sends
end

-- What tells the lists which items have a chat.
local function told(state: any): any
	local chats: { [string]: string } = {}
	for _, kept in state.work or {} do
		chats[kept.key] = kept.chat
	end
	return { to = "topic:work/chats", msg = chats }
end

-- A chat started with `prompt` in the seat the words were for: it is the
-- item's, unless the user wrote something else instead.
local function started(state: any, seat: number, chat: string, window: number, prompt: string): boolean
	local words = state.suggested
	if not words or not words.key or words.seat ~= seat then
		return false
	end
	local first = string.match(words.text, "[^\n]+") or words.text
	if not string.find(prompt, first, 1, true) then
		return false
	end
	state.work = state.work or {}
	table.insert(state.work, { key = words.key, chat = chat, window = window })
	if #state.work > MOST then
		table.remove(state.work, 1)
	end
	return true
end

-- A chat that is gone works on nothing.
local function forget(state: any, chat: string): boolean
	for index, kept in state.work or {} do
		if kept.chat == chat then
			table.remove(state.work, index)
			return true
		end
	end
	return false
end

local all = { hear = hear, told = told, started = started, forget = forget }

return component {
	title = "Work Chats",
	category = "Simple",
	icon = "list-checks",
	description = "Remembers which chat works on which item of a `work-list`; it draws nothing.",
	when = "Simple's shell only.",
	props = { ["data"] = "gives the functions" },
	example = {},

	build = function(props: any): any
		return if props.data then all else ui.text { "Which chat works on what", tone = "muted" }
	end,
}
