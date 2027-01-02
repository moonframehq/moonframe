-- Who speaks in the Forum: `forum_people {}` gives the functions.
--
-- The desk keeps a voice for each, `state.voices` by `key_of`: `{ n, agent,
-- name, nth }`, `n` for the color, `nth` when several chats have the same agent.
-- They stay as they are while anything of that speaker is kept.
--
-- The page shows one as `{ name, color, icon, initial }`: by the name it gave
-- itself when a chat has several, else by its agent's. A chat's title is no
-- name: it is often the user's first message.

-- Told apart on a light and a dark page.
local COLORS = { "#e3814f", "#5b8def", "#22a99a", "#d9649a", "#3fae6a", "#8b7cf6" }
-- The agents that have an icon.
local AGENTS = {
	-- keep-sorted start
	"amp",
	"antigravity",
	"claude",
	"codex",
	"copilot",
	"cursor",
	"droid",
	"gemini",
	"grok",
	"kimi",
	"kiro",
	"muse",
	"opencode",
	"pi",
	"qwen",
	-- keep-sorted end
}
-- The most characters of a subject.
local SUBJECT = 60

local function agent_of(post: any): string
	local agent = post.agent or "agent"
	return string.upper(string.sub(agent, 1, 1)) .. string.sub(agent, 2)
end

local function key_of(post: any): string
	return if post.user then "user" else `{post.host or ""}|{post.by or post.agent or ""}|{post.name or ""}`
end

-- The first number from 1 that none of `voices` has as its `field`, of those
-- without a name of `agent` when it is given.
local function free(voices: { [string]: any }, field: string, agent: string?): number
	local most = 0
	for _, one in voices do
		if not agent or (one.agent == agent and not one.name) then
			most = math.max(most, one[field] or 0)
		end
	end
	return most + 1
end

-- Gives who wrote `post` a voice, unless there is one.
local function note(state: any, post: any)
	local key = key_of(post)
	local one = state.voices[key]
	if not one then
		one = { n = free(state.voices, "n"), name = post.name }
		state.voices[key] = one
	end
	-- The app may know the agent only later.
	if not one.nth or (post.agent and one.agent ~= post.agent) then
		one.nth = if post.name then 1 else free(state.voices, "nth", post.agent)
		one.agent = post.agent
	end
end

-- Forgets the voices with no post left.
local function trimmed(state: any)
	local used: { [string]: boolean } = {}
	for _, post in state.posts do
		used[key_of(post)] = true
	end
	for key in state.voices do
		if not used[key] then
			state.voices[key] = nil
		end
	end
end

-- Everyone as the page shows them, by `key_of`.
local function gather(voices: { [string]: any }): { [string]: any }
	local all: { [string]: any } = { user = { name = "you", icon = "user" } }
	for key, voice in voices do
		local one: any = { color = COLORS[(voice.n - 1) % #COLORS + 1] }
		if voice.name then
			one.name = voice.name
			one.initial = string.upper(string.match(voice.name, "%w") or "?")
		else
			local agent = agent_of(voice)
			one.name = if voice.nth > 1 then `{agent} {voice.nth}` else agent
			one.icon = if table.find(AGENTS, voice.agent) then `agent-{voice.agent}` else "bot"
		end
		all[key] = one
	end
	return all
end

-- `text` in at most `most` characters, cut between words where it can be.
local function cut(text: string, most: number): string
	local past = utf8.offset(text, most + 1)
	if not past or past > #text then
		return text
	end
	local head = string.sub(text, 1, past - 1)
	return `{string.match(head, "^(.+)%s%S*$") or head}…`
end

-- What a post is about, short as a mail's subject: its first sentence.
local function subject(post: any): string
	local first = string.match(post.text, "^(.-[%.%?!])%s")
	-- `e.g.` ends none.
	local text = if first and #first >= 12 then first else post.text
	return cut((string.gsub(text, "%.$", "")), SUBJECT)
end

local all = { agent_of = agent_of, cut = cut, gather = gather, key_of = key_of, note = note, subject = subject, trimmed = trimmed }

return component {
	title = "Forum People",
	category = "Forum",
	icon = "users",
	description = "The functions that keep, name and color who speaks in the Forum; it draws nothing.",
	when = "Inside the Forum plugin only.",
	props = {},
	example = { shows = true },

	build = function(props: any): any
		return if props.shows then ui.text { "Names who speaks", tone = "muted" } else all
	end,
}
