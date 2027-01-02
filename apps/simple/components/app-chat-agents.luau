-- Validation and session helpers for `app-chat`: text vetting (`unfit`),
-- pinned context chips (`valid_pin`), declared app personas (`valid_agents`),
-- and live chat status lookup (`standing`). `app_chat_agents {}` returns the
-- helper table; it draws nothing.

export type Pin = { id: string, icon: string?, label: string, text: string, by: string }
export type Starter = { label: string, prompt: string }
export type Persona = { id: string, name: string, icon: string, about: string?, brief: string?, starters: { Starter } }
export type Session = { window: number, chat: string, title: string? }
export type Bucket = { active: string?, list: { Session }, seat: number }

-- Limits on text an app may hand the box, pin over it, or give a persona.
-- Pinned text and persona briefs stay within the same 500-char / 8-line limit
-- as `app:suggest` so every word renders visibly on screen before the user sends.
local MAX_TEXT, MAX_LINES, MAX_TITLE = 2000, 40, 60
local MAX_PIN_TEXT, MAX_PIN_LINES = 500, 8
local MAX_LABEL, MAX_ID, MAX_ICON = 80, 64, 32
local MAX_AGENTS, MAX_NAME, MAX_ABOUT, MAX_STARTERS, MAX_PROMPT = 12, 40, 140, 6, 500
local MAX_SESSIONS = 30

-- Characters that show as nothing or turn what is around them: an agent
-- would read what the user can't see.
local UNSEEN = {
	{ 0x00AD, 0x00AD },
	{ 0x034F, 0x034F },
	{ 0x061C, 0x061C },
	{ 0x180E, 0x180E },
	{ 0x200B, 0x200F },
	{ 0x202A, 0x202E },
	{ 0x2060, 0x206F },
	{ 0xFE00, 0xFE0F },
	{ 0xFEFF, 0xFEFF },
	{ 0xE0000, 0xE007F },
}

-- What is wrong with `text`, if anything.
local function unfit(text: any, most: number, lines: number): string?
	if type(text) ~= "string" or string.match(text, "^%s*$") then
		return "is empty"
	end
	local count = utf8.len(text)
	if not count then
		return "is not UTF-8"
	end
	local _, breaks = string.gsub(text, "\n", "")
	if count > most or breaks >= lines then
		return `can be {most} characters on {lines} lines at most`
	end
	for _, code in utf8.codes(text) do
		if code < 32 and code ~= 10 and code ~= 9 or code == 127 then
			return "holds a control character"
		end
		if code < 0x00AD then
			continue
		end
		for _, range in UNSEEN do
			if code >= range[1] and code <= range[2] then
				return `holds U+{string.format("%04X", code)}, which the user would not see`
			end
		end
	end
	return nil
end

local function valid_icon(icon: any): boolean
	return type(icon) == "string" and #icon > 0 and #icon <= MAX_ICON and string.match(icon, "^[a-z0-9%-]+$") ~= nil
end

local function valid_slug(id: any): boolean
	return type(id) == "string" and #id > 0 and #id <= 32 and string.match(id, "^[a-z0-9][a-z0-9_%-]*$") ~= nil
end

-- Validates an app's pinned context chip, returning it or what is wrong.
local function valid_pin(pin: any, app_title: string): (Pin?, string?)
	if type(pin) ~= "table" then
		return nil, "is not { id?, icon?, label, text? }"
	end
	local problem = unfit(pin.label, MAX_LABEL, 1)
	if problem then
		return nil, `label {problem}`
	end
	if pin.text ~= nil then
		problem = unfit(pin.text, MAX_PIN_TEXT, MAX_PIN_LINES)
		if problem then
			return nil, `text {problem}`
		end
	end
	if pin.id ~= nil then
		problem = unfit(pin.id, MAX_ID, 1)
		if problem then
			return nil, `id {problem}`
		end
	end
	if pin.icon ~= nil and not valid_icon(pin.icon) then
		return nil, "icon is not an icon name"
	end
	return { id = pin.id or pin.label, icon = pin.icon, label = pin.label, text = pin.text or pin.label, by = app_title }, nil
end

-- Validates the starter prompts of a persona, leaving invalid ones out.
local function valid_starters(raw: any): { Starter }
	if type(raw) ~= "table" then
		return {}
	end
	local out: { Starter } = {}
	for _, item in raw do
		if #out >= MAX_STARTERS then
			break
		end
		local label = if type(item) == "string" then item elseif type(item) == "table" then item.label else nil
		local prompt = if type(item) == "string" then item elseif type(item) == "table" then (item.prompt or item.label) else nil
		if not unfit(label, MAX_LABEL, 1) and not unfit(prompt, MAX_PROMPT, 8) then
			table.insert(out, { label = label, prompt = prompt })
		end
	end
	return out
end

-- Validates an app's declared personas (`tab.props.agents`), leaving invalid
-- or duplicate entries out so one broken entry never hides the rest.
local function valid_agents(raw: any): { Persona }
	if type(raw) ~= "table" then
		return {}
	end
	local out: { Persona } = {}
	local seen: { [string]: boolean } = {}
	for _, item in raw do
		if #out >= MAX_AGENTS then
			break
		end
		if type(item) ~= "table" or not valid_slug(item.id) or seen[item.id] then
			continue
		end
		if unfit(item.name, MAX_NAME, 1) then
			continue
		end
		if item.icon ~= nil and not valid_icon(item.icon) then
			continue
		end
		if item.about ~= nil and unfit(item.about, MAX_ABOUT, 1) then
			continue
		end
		if item.brief ~= nil and unfit(item.brief, MAX_PIN_TEXT, MAX_PIN_LINES) then
			continue
		end
		seen[item.id] = true
		table.insert(out, {
			id = item.id,
			name = item.name,
			icon = item.icon or "bot",
			about = item.about,
			brief = item.brief,
			starters = valid_starters(item.starters),
		})
	end
	return out
end

local function find_persona(personas: { Persona }, id: string?): Persona?
	if not id then
		return nil
	end
	for _, persona in personas do
		if persona.id == id then
			return persona
		end
	end
	return nil
end

local function bucket_key(app_id: string, persona_id: string?): string
	return if persona_id then `{app_id}/{persona_id}` else app_id
end

local function first_line(text: string?): string?
	if type(text) ~= "string" then
		return nil
	end
	local line = string.match(text, "^%s*([^\r\n]+)")
	if not line then
		return nil
	end
	line = string.gsub(line, "%s+$", "")
	local count = utf8.len(line)
	if count and count > MAX_TITLE then
		local stop = utf8.offset(line, MAX_TITLE)
		if stop then
			line = string.sub(line, 1, stop - 1) .. "…"
		end
	end
	return if line ~= "" then line else nil
end

-- Live standing (and optional titles) only for the chat ids in `wanted`.
local function chat_meta(chats: { any }?, wanted: { [string]: boolean }, need_titles: boolean): ({ [string]: string }, { [string]: string })
	local out: { [string]: string } = {}
	local titles: { [string]: string } = {}
	if not next(wanted) then
		return out, titles
	end
	for _, chat in chats or {} do
		local id = chat.id
		if type(id) ~= "string" or not wanted[id] then
			continue
		end
		if chat.waiting then
			out[id] = "asks"
		elseif chat.status == "live" and chat.view and chat.view.status == "working" then
			out[id] = "working"
		elseif chat.unread then
			out[id] = "unread"
		end
		if need_titles and chat.view and type(chat.view.title) == "string" and chat.view.title ~= "" then
			titles[id] = chat.view.title
		end
	end
	return out, titles
end

-- Highest-priority live standing across a persona's sessions.
local function persona_standing(sessions: { Session }?, states: { [string]: string }): string?
	local best: string? = nil
	for _, session in sessions or {} do
		local s = states[session.chat]
		if s == "asks" then
			return "asks"
		elseif s == "working" then
			best = "working"
		elseif s == "unread" and best == nil then
			best = "unread"
		end
	end
	return best
end

-- Records a newly started session at the front of `bucket.list`, capped at
-- MAX_SESSIONS; activates it only when `activate` is true.
local function record_session(bucket: Bucket, session: Session, activate: boolean)
	for index, existing in bucket.list do
		if existing.chat == session.chat then
			table.remove(bucket.list, index)
			break
		end
	end
	table.insert(bucket.list, 1, session)
	while #bucket.list > MAX_SESSIONS do
		table.remove(bucket.list)
	end
	if activate then
		bucket.active = session.chat
	end
end

local all = {
	MAX_TEXT = MAX_TEXT,
	MAX_LINES = MAX_LINES,
	MAX_TITLE = MAX_TITLE,
	bucket_key = bucket_key,
	chat_meta = chat_meta,
	find_persona = find_persona,
	first_line = first_line,
	persona_standing = persona_standing,
	record_session = record_session,
	unfit = unfit,
	valid_agents = valid_agents,
	valid_pin = valid_pin,
}

return component {
	title = "App Chat Agents",
	category = "Simple",
	icon = "users",
	description = "Validation, persona lookup and session helpers for `app-chat`; draws nothing.",
	when = "Inside Simple's `app-chat` only.",
	props = {},
	example = { shows = true },

	build = function(props: any): any
		return if props.shows then ui.text { "Validates app-chat personas and pins", tone = "muted" } else all
	end,
}
