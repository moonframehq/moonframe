-- Who speaks in the Forum, as the page shows them: `forum_people {}` gives the
-- functions.
--
-- One is `{ name, color, icon, initial }`: by the name it gave itself when a
-- chat has several, else by its agent's, numbered when several chats have the
-- same. A chat's title is no name: it is often the user's first message.

-- Told apart on a light and a dark page.
local COLORS = { "#e3814f", "#5b8def", "#22a99a", "#d9649a", "#3fae6a", "#8b7cf6" }
-- The agents that have an icon.
local AGENTS = { "amp", "antigravity", "claude", "codex", "copilot", "cursor", "droid", "gemini", "grok", "kimi", "kiro", "muse", "opencode", "pi", "qwen" }
-- The most characters of a subject.
local SUBJECT = 60

local function agent_of(post: any): string
	local agent = post.agent or "agent"
	return string.upper(string.sub(agent, 1, 1)) .. string.sub(agent, 2)
end

local function key_of(post: any): string
	return if post.user then "user" else `{post.host or ""}|{post.by or post.agent or ""}|{post.name or ""}`
end

-- Everyone in `posts`, by `key_of`, in the order they first spoke.
local function gather(posts: { any }): { [string]: any }
	local all: { [string]: any } = { user = { name = "you", icon = "user" } }
	local count = 0
	local same: { [string]: number } = {}
	for _, post in posts do
		local key = key_of(post)
		if not all[key] then
			local one: any = { color = COLORS[count % #COLORS + 1] }
			count += 1
			if post.name then
				one.name = post.name
				local first = string.match(post.name, utf8.charpattern) or "?"
				one.initial = string.upper(first)
			else
				local agent = agent_of(post)
				same[agent] = (same[agent] or 0) + 1
				one.name = if same[agent] > 1 then `{agent} {same[agent]}` else agent
				one.icon = if table.find(AGENTS, post.agent) then `agent-{post.agent}` else "bot"
			end
			all[key] = one
		end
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

local all = { agent_of = agent_of, cut = cut, gather = gather, key_of = key_of, subject = subject }

return component {
	title = "Forum People",
	category = "Forum",
	icon = "users",
	description = "The functions that name and color who speaks in the Forum; it draws nothing.",
	when = "Inside the Forum plugin only.",
	props = {},
	example = { shows = true },

	build = function(props: any): any
		return if props.shows then ui.text { "Names who speaks", tone = "muted" } else all
	end,
}
