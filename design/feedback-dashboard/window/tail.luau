
local SOURCES = { "Hacker News", "GitHub" }
-- Cards a column shows before "Show more".
local PAGE = 12
local MONTHS = { "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec" }

local function day(at: string): string
	return `{tonumber(string.sub(at, 9, 10))} {MONTHS[tonumber(string.sub(at, 6, 7)) or 1]}`
end

local function card(post: any): any
	return ui.column {
		style = { padding = { 12, 14 }, gap = 6, radius = 10, background = "card", border = "all", border_color = "border" },
		ui.row { gap = "small", align = "center",
			ui.column { grow = true, ui.text { post.by, weight = "medium", truncate = true } },
			ui.text { day(post.at), size = "small", tone = "muted", wrap = false },
		},
		ui.text { post.text, wrap = true, lines = 6 },
		ui.row { gap = "small", align = "center",
			ui.text { post.source, size = "small", tone = "muted" },
			(post.label == "good" or post.label == "critical") and ui.text { if post.label == "good" then "Good" else "Critical", size = "small", tone = if post.label == "good" then "success" else "danger" },
			ui.spacer(),
			ui.button { "Open", small = true, variant = "ghost", msg = { open = post.url } },
		},
	}
end

local function column(state: any, id: string, title: string, posts: { any }, extra: any): any
	local rows = {}
	for index = 1, math.min(#posts, state.shown[id] or PAGE) do
		table.insert(rows, card(posts[index]))
	end
	return ui.column { grow = true, style = { gap = 12 },
		ui.row { gap = "small", align = "center", style = { padding = { 0, 0, 8, 0 }, border = "bottom", border_color = "border" },
			ui.text { title, size = "large", weight = "semibold" },
			ui.text { tostring(#posts), size = "large", tone = "muted" },
		},
		extra,
		#posts == 0 and ui.text { "Nothing yet.", tone = "muted" },
		ui.column { style = { gap = 10 }, table.unpack(rows) },
		#posts > #rows and ui.button { `Show {math.min(PAGE, #posts - #rows)} more`, small = true, variant = "ghost", msg = { more = id } },
	}
end

-- Good and critical added up, a point a day with a post.
local function trend(posts: { any }): any
	local good, critical, titles, labels = {}, {}, {}, {}
	local g, c = 0, 0
	for index = #posts, 1, -1 do
		local post = posts[index]
		if post.label == "good" then g += 1 else c += 1 end
		local at = day(post.at)
		if titles[#titles] ~= at then table.insert(titles, at) end
		good[#titles], critical[#titles] = g, c
	end
	if #titles < 2 then return nil end
	labels = { { index = 1, text = titles[1] }, { index = #titles, text = titles[#titles] } }
	local top = math.max(g, c, 1)
	return series_chart {
		width = 172, height = 90, max = top, unit = "", ticks = { tostring(top), "0" }, titles = titles, labels = labels,
		series = { { name = "Good", color = "#2f9e5b", points = good }, { name = "Critical", color = "#e0584f", points = critical } },
	}
end

return mod {
	tab = { title = "Feedback", icon = "message-square", props = { chat = "right", width = 360, app = true } },
	agents = true,
	init = function(previous)
		local state = previous or {}
		state.off = state.off or {}
		state.shown = state.shown or {}
		state.opinion = state.opinion or "all"
		return state
	end,
	update = function(state, msg)
		if type(msg) ~= "table" then return end
		if msg.source then
			state.off[msg.source] = not state.off[msg.source] or nil
		elseif msg.more then
			state.shown[msg.more] = (state.shown[msg.more] or PAGE) + PAGE
		elseif msg.select then
			state.opinion = msg.select
		elseif msg.open then
			return state, { { to = "app:open", msg = msg.open } }
		end
		return state
	end,
	view = function(state, app)
		local built, bugs, opinions, picked = {}, {}, {}, {}
		local others = 0
		for _, post in POSTS do
			if state.off[post.source] then continue end
			if post.label == "built" then
				table.insert(built, post)
			elseif post.label == "bug" then
				table.insert(bugs, post)
			elseif post.label == "other" then
				others += 1
			else
				table.insert(opinions, post)
				if state.opinion == "all" or state.opinion == post.label then table.insert(picked, post) end
			end
		end
		local sources = {}
		for _, source in SOURCES do
			table.insert(sources, checkbox { label = source, checked = not state.off[source], msg = { source = source } })
		end
		return ui.column { grow = true, scroll = true, style = { padding = 24, gap = 18 },
			ui.column { gap = "small",
				ui.text { "What people say about Pi Roam", size = "headline", weight = "semibold" },
				ui.text { `{#built + #bugs + #opinions} posts, newest first, and {others} that fit no column. A model sorted them, so some will be in the wrong place.`, tone = "muted", wrap = true },
			},
			ui.row { style = { gap = 18 }, table.unpack(sources) },
			ui.row { align = "start", style = { gap = 20 },
				column(state, "built", "Built", built),
				column(state, "bugs", "Bugs", bugs),
				column(state, "opinions", "Opinions", picked, ui.column { style = { gap = 12 },
					segmented { small = true, selected = state.opinion, options = { { id = "all", label = "All" }, { id = "good", label = "Good" }, { id = "critical", label = "Critical" } } },
					trend(opinions),
				}),
			},
		}
	end,
}
