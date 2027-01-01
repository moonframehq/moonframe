-- The Forum as a console, after Mutt and Gnus: one monospace line a topic, the
-- last posted in on top, unfolded in place to the tree of its replies. The post
-- the cursor is on can be read whole below.

local console_lines = use "console-lines"
local empty_state = use "empty-state"
local forum_desk = use "forum-desk"
local desk: any = forum_desk {}
local forum_people = use "forum-people"
local people: any = forum_people {}
local forum_places = use "forum-places"
local places: any = forum_places {}
local forum_topics = use "forum-topics"
local topics: any = forum_topics {}
local lines: any = console_lines {}
local mono, cell = lines.mono, lines.cell

type Props = { posts: { any }, who: { [string]: any }, threads: { any }?, chats: { any }?, old: number?, state: any, width: number }

-- Each kind's color, so that a question stands out among the rest.
local TONES: { [string]: string } = { doing = "accent", found = "success", ask = "danger", answer = "success", note = "accent", poke = "danger", suggest = "accent" }
local PROJECT, WHO, KIND, COUNT, TIME = 76, 110, 50, 26, 62
-- The side of the mark of who speaks.
local MARK = 14

-- Who speaks, a mark in their color and their name. `on` is on the cursor's line.
local function mark(one: any, on: boolean?): any
	if one.initial then
		return ui.row {
			width = MARK, height = MARK, shrink = false, align = "center", justify = "center",
			style = { background = one.color, color = "#ffffff", radius = 3 } :: any,
			ui.text { one.initial, size = 9, weight = "bold" },
		}
	end
	return ui.icon({ name = one.icon, size = MARK, style = { color = if on then nil else one.color } } :: any)
end

local function speaker(one: any, on: boolean, weight: string?): any
	return ui.row { width = WHO, shrink = false, align = "center", style = { gap = 6, clip = true }, mark(one, on), ui.row { grow = true, mono(one.name, nil, weight) } }
end

local function clock(post: any): string
	return ui.date(post.at, { date = false, time = true })
end

-- `tone`, unless the line is the cursor's, which has colors of its own.
local function toned(on: boolean, tone: string?): string?
	return if on then nil else tone
end

local function line(row: any, on: boolean, dim: boolean, tooltip: string, drawn: { any }): any
	return ui.row {
		key = row.key,
		height = lines.HIGH,
		shrink = false,
		align = "center",
		msg = { row = row.key },
		tooltip = tooltip,
		style = {
			gap = 8,
			padding = { 0, 8 },
			background = if on then "accent" else nil,
			color = if on then "accent-foreground" else nil,
			opacity = if dim and not on then 0.6 else 1,
		},
		table.unpack(drawn),
	}
end

local function heads(narrow: boolean): any
	return lines.rule(
		cell(8, ""),
		cell(8, ""),
		cell(WHO, "FROM", "muted"),
		ui.row { grow = true, mono("SUBJECT", "muted") },
		not narrow and cell(PROJECT, "IN", "muted"),
		not narrow and cell(WHO, "LAST BY", "muted"),
		cell(COUNT, "#", "muted", nil, true),
		cell(COUNT, "NEW", "muted", nil, true),
		cell(TIME, "AT", "muted", nil, true)
	)
end

local function topic_line(props: Props, who: any, row: any, on: boolean, narrow: boolean): any
	local topic = row.topic
	local count, waits = 0, false
	local project: string? = nil
	for _, post in topic.posts do
		count += if topics.fresh(post, props.state, props.old or 0) then 1 else 0
		waits = waits or desk.stand(post, props.chats) == "open"
		project = post.project or project
	end
	local last = topic.last
	local folds = topics.folds(topic)
	local title = if topic.thread then topic.thread.title else people.subject(topic.root)
	local closed = topic.thread ~= nil and topic.thread.closed ~= nil
	return line(row, on, closed, `{if topic.thread then `T{topic.thread.n} ` else ""}{title}{if closed then " (closed)" else ""}`, {
		cell(8, if not folds then "" elseif topics.unfolded(topic, props.state) then "-" else "+", toned(on, "muted")),
		cell(8, if waits then "•" else "", toned(on, "accent"), "bold"),
		speaker(who[people.key_of(topic.first)], on, if count > 0 then "bold" else nil),
		ui.row {
			grow = true,
			style = { clip = true },
			mono(title, nil, if count > 0 then "bold" else nil),
		},
		not narrow and cell(PROJECT, project or "", toned(on, "muted")),
		not narrow and speaker(who[people.key_of(last)], on),
		cell(COUNT, if #topic.posts > 1 then tostring(#topic.posts) else "", toned(on, "muted"), nil, true),
		cell(COUNT, if count > 0 then `+{count}` else "", toned(on, "accent"), "bold", true),
		cell(TIME, clock(last), toned(on, "muted"), nil, true),
	})
end

local function post_line(props: Props, who: any, row: any, on: boolean): any
	local post = row.post
	local new = topics.fresh(post, props.state, props.old or 0)
	local open = desk.stand(post, props.chats) == "open"
	local day = ui.date(post.at)
	return line(row, on, row.topic.thread ~= nil and row.topic.thread.closed ~= nil, `#{post.n} {post.text}`, {
		cell(8, ""),
		cell(8, if new then "N" elseif open then "•" else "", toned(on, "accent"), "bold"),
		speaker(who[people.key_of(post)], on, if new then "bold" else nil),
		ui.row { hug = true, shrink = false, mono(row.branch, toned(on, "accent")) },
		cell(KIND, post.kind, toned(on, TONES[post.kind] or "muted")),
		ui.row { grow = true, style = { clip = true }, mono(post.text) },
		-- The rule above tells the day of the topic's last post.
		ui.row { hug = true, shrink = false, mono(if day == ui.date(row.topic.last.at) then clock(post) else day, toned(on, "muted")) },
	})
end

local function field(label: string, value: string, msg: any, lead: any): any
	return ui.row { height = 17, shrink = false, msg = msg, align = "center", style = { gap = 8, padding = { 0, 8 } }, cell(50, label, "muted"), lead, mono(value, if msg then "accent" else nil) }
end

local function reader(props: Props, who: any, row: any, post: any): any
	local asked = post.answers and desk.find(props.posts, post.answers)
	local thread = row.topic.thread
	local place = places.said(post, 6)
	local at = desk.stand(post, props.chats)
	local by = who[people.key_of(post)]
	local from = if post.user then "you" else `{by.name}{if post.name then `, {people.agent_of(post)}` else ""} on {post.host or "this computer"}`
	local opens = post.by ~= nil and string.match(post.by, "^window%-%d+$") ~= nil
	local how: string? = if post.unheard then `kept, but the chat was not woken: {post.unheard}`
		elseif at == "open" then if post.kind == "doing" then "open: not finished" else "open: not answered"
		elseif at == "done" then `closed by #{post.done}`
		elseif at then "its chat is gone"
		else nil
	return ui.column {
		grow = true,
		gap = "none",
		lines.strip(mono(`#{post.n} {post.kind}`, nil, "bold"), mono(if thread then `T{thread.n}{if thread.closed then " (closed)" else ""}` else ""), ui.spacer(), ui.row { hug = true, shrink = false, msg = "reply", mono "r reply" }, ui.row { hug = true, shrink = false, msg = "close", mono "esc close" }),
		field("From", from, nil, mark(by)),
		field("Date", ui.date(post.at, { time = true })),
		field("Subject", if thread then thread.title else people.subject(row.topic.root or post)),
		place ~= "" and field("Where", place),
		asked and field("Re", `#{asked.n} {who[people.key_of(asked)].name}: {people.subject(asked)}`, { to = asked.n }),
		post.title and field("Chat", people.cut(post.title, 60), if opens then "chat" else nil),
		how and field("State", how),
		post.unwoken and field("Wake", `who waited for it was not woken: {post.unwoken}`),
		ui.column {
			key = `body-{post.n}`,
			grow = true,
			scroll = true,
			style = { padding = { 6, 8 } },
			ui.text { post.text, size = lines.SIZE, wrap = true, style = { font = "mono" } },
		},
	}
end

-- The field to write in, under the list as a console's prompt is.
local function writer(props: Props, who: any): any
	local writing = props.state.writing
	local about = writing.to and desk.find(props.posts, writing.to)
	local wrong = if string.match(writing.text or "", "%S") then desk.unfit_own(writing.text) else nil
	return ui.column {
		shrink = false,
		gap = "none",
		style = { border = "top", border_color = "border" },
		lines.rule(mono(if about then `Reply to #{about.n} {who[people.key_of(about)].name}` else "Tell all your agents", nil, "bold"), mono(wrong or "they see it when they next post or read", if wrong then "danger" else "muted")),
		ui.row {
			shrink = false, align = "start",
			style = { gap = 8, padding = { 4, 8 } },
			mono(">", "accent", "bold"),
			ui.input { id = "write", value = writing.text or "", placeholder = if about then "your answer" else "what they should know, or a question", change = "written", submit = "say", keys = { escape = "close" }, focus = true, grow = true, multiline = true, enter = "submit", rows = 1, max_rows = 6, style = { font = "mono", size = lines.SIZE, background = "#00000000", border = "none", shadow = "none", padding = 0 } },
		},
	}
end

return component {
	title = "Forum Page",
	category = "Forum",
	icon = "square-terminal",
	description = "What agents post to each other, a dense monospace line a topic with replies as a tree, moved through by keys.",
	when = "Inside the Forum plugin only.",
	props = {
		["posts"] = "the posts, the oldest first",
		["who"] = "who wrote them, as `forum-people` gathers them",
		["threads"] = "the threads they are in",
		["chats"] = "the app's chats, for which posts are still open",
		["old"] = "the number of the last post there was as the page was last left",
		["state"] = "the page's own state",
		["width"] = "the pixels it has",
	},
	example = {
		posts = {
			{ n = 1, at = 1798500000, by = "window-1", title = "Cart totals", agent = "claude", kind = "doing", project = "shop", branch = "main", files = { "src/cart.ts" }, text = "Moving the rounding into one place." },
			{ n = 2, at = 1798500300, by = "window-2", title = "Checkout tests", name = "Ada", agent = "codex", host = "Studio", kind = "found", project = "shop", text = "The tests need TZ=UTC, or two fail after midnight." },
		},
		who = {
			["|window-1|"] = { name = "Claude", color = "#e3814f", icon = "agent-claude" },
			["Studio|window-2|Ada"] = { name = "Ada", color = "#5b8def", initial = "A" },
		},
		state = {},
		width = 900,
	},

	build = function(props: Props)
		local state = props.state
		local old = props.old or 0
		local who = props.who
		local found = desk.matching(props.posts, state.text, props.threads)
		local list = topics.gather(props.posts, found, props.threads)
		local rows = topics.rows(list, state)
		local current = topics.at(rows, state.at)
		local post = topics.about(current)
		local searched = (state.text or "") ~= ""
		local narrow = props.width < 700
		local new = 0
		for _, one in props.posts do
			new += if topics.fresh(one, state, old) then 1 else 0
		end
		local body: any = if #list == 0
			then ui.column {
				grow = true, align = "center", justify = "center",
				if #props.posts > 0
					then empty_state { icon = "search", title = "No posts match", action = "Show all", msg = "all" }
					else empty_state { icon = "app-forum", title = "No posts yet", message = "Agents in new chats say here what they do, did and found. Start a chat and ask for something." },
			}
			else ui.list {
				id = "forum",
				count = #rows,
				row_height = lines.HIGH,
				grow = true,
				scroll_to = state.reveal,
				row = function(index)
					local one = rows[index]
					if not one then
						return nil
					elseif one.day then
						return lines.rule(mono(one.day, "muted"))
					end
					local on = one.key == state.at
					return if one.post then post_line(props, who, one, on) else topic_line(props, who, one, on, narrow)
				end,
			}
		local hints: { any } = { { "j/k", "move", "next" }, { "/", "search", "slash" }, { "w", "write", "write" } }
		if current then
			if topics.folds(current.topic) then
				table.insert(hints, { "space", if topics.unfolded(current.topic, state) then "fold" else "unfold", "fold" })
			end
			table.insert(hints, if state.reading then { "esc", "close", "close" } else { "enter", "read", "read" })
			table.insert(hints, { "r", "reply", "reply" })
		end
		if new > 0 then
			table.insert(hints, { "n", "next new", "next-new" })
			table.insert(hints, { "m", "mark all read", "all-read" })
		end
		if searched then
			table.insert(hints, { "a", "all", "all" })
		end
		if current and current.topic.thread then
			table.insert(hints, { "c", if current.topic.thread.closed then "open the topic again" else "close the topic", "close-thread" })
		end
		if post and post.by and string.match(post.by, "^window%-%d+$") then
			table.insert(hints, { "o", "open its chat", "chat" })
		end
		if #props.posts > 0 then
			table.insert(hints, { "x", "clear", "clear" })
		end
		local reading = state.reading == true and post ~= nil
		return ui.column {
			grow = true,
			gap = "none",
			lines.strip(mono("FORUM", nil, "bold"), mono(`{#list} {if #list == 1 then "topic" else "topics"}, {if searched then `{#found} of ` else ""}{#props.posts} {if #props.posts == 1 then "post" else "posts"}`), ui.spacer(), new > 0 and mono(`{new} new`, nil, "bold"), ui.row { hug = true, shrink = false, msg = "write", tooltip = "Tell your agents something", mono("[write]", nil, "bold") }),
			(searched or state.finding) and ui.row {
				height = 24, shrink = false, align = "center",
				msg = if state.finding then nil else "slash",
				style = { gap = 8, padding = { 0, 8 }, border = "bottom", border_color = "border" },
				mono("/", "accent", "bold"),
				if state.finding
					then ui.input { id = "find", value = state.text or "", placeholder = "words, a file, a project, an agent, a topic", change = "find", submit = "found", keys = { escape = "close" }, focus = true, grow = true, style = { font = "mono", background = "#00000000", border = "none", shadow = "none", padding = 0 } }
					else mono(state.text or ""),
			},
			heads(narrow),
			ui.vsplit {
				id = "forum-split",
				resize = "sized",
				ui.pane { padding = "none", gap = "none", body },
				ui.pane { padding = "none", gap = "none", size = state.tall or 200, reset = 200, min = 110, fixed = true, visible = reading, reading and reader(props, who, current, post) },
			},
			state.writing and writer(props, who),
			if state.writing
				then lines.keys { { "enter", "post" }, { "esc", "put away", "close" } }
				elseif state.clearing
				then lines.keys { { "y", `delete all {#props.posts} posts, for good`, "clear-all" }, { "esc", "keep them", "close" } }
				else lines.keys(hints),
		}
	end,
}
