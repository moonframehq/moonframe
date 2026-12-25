local slider = use "slider"

-- 1: the decision. 2: with a post about it underneath.
local STEP = 2

-- Out of 10, by someone with a stake in the answer.
local MATTERS = {
	{ key = "time", label = "My time", star = 9, skip = 8, why = "It's one click. Reading this took longer." },
	{ key = "looks", label = "Looking clever later", star = 10, skip = 2, why = "You get to say you starred it early." },
	{ key = "mood", label = "The maintainers' mood", star = 10, skip = 1, why = "They check. They say they don't." },
	{ key = "peace", label = "World peace", star = 6, skip = 5, why = "No known effect. Rounded up." },
}
local CHOICES = {
	{ key = "star", name = "Star it", about = "One click, free, and you can take it back" },
	{ key = "skip", name = "Don't", about = "Also free, but think of the maintainers" },
}
local AGAIN = { "Weigh it again, fairly", "Now without the bias", "Ask someone else", "Fine, one last time" }
local RULINGS = {
	"Weighed again. Same answer, which is how you know it's fair.",
	"The bias is gone. It was holding the star back.",
	"I asked the slider component. It says star it.",
	"The jury has reached a verdict and gone home.",
}
-- The chat's links post these same words.
local POSTS = {
	{ name = "Modest", text = "I asked an app whether I should star it on GitHub. It thought about it and said yes. https://moonframe.dev/simple/" },
	{ name = "Honest", text = "I asked Moonframe for a fair comparison. It built me a rigged one, with working sliders, while we chatted. https://moonframe.dev/simple/" },
	{ name = "Unhinged", text = "I told Moonframe I might not star it. It built a window, weighed my values, and has informed my family. https://moonframe.dev/simple/" },
}
local CARD = 290

return mod {
	tab = { title = "To star or not", icon = "star", props = { chat = "right", width = 380 } },
	agents = true,
	init = function(previous)
		local state = previous or {}
		state.weight = state.weight or { time = 5, looks = 5, mood = 8, peace = 3 }
		state.asked = state.asked or 0
		state.post = state.post or 1
		return state
	end,
	update = function(state, msg)
		if type(msg) ~= "table" then
			return
		end
		if msg.weigh and tonumber(msg.value) then
			state.weight[msg.weigh] = tonumber(msg.value)
			state.ruled = nil
		elseif msg.again then
			state.asked = math.min(state.asked + 1, #RULINGS)
			state.ruled = true
		elseif msg.post then
			state.post = msg.post
		end
	end,
	view = function(state, app)
		local score, sum, top = { star = 0, skip = 0 }, 0, MATTERS[1]
		for _, item in MATTERS do
			local weight = state.weight[item.key]
			sum += weight
			score.star += weight * item.star
			score.skip += weight * item.skip
			top = if weight > state.weight[top.key] then item else top
		end

		local cards = {}
		for _, choice in CHOICES do
			local leads = choice.key == "star"
			local percent = if sum > 0 then math.floor(score[choice.key] / sum * 10 + 0.5) else 0
			table.insert(cards, ui.column {
				width = CARD,
				style = { padding = 24, gap = 14, radius = 14, background = "card", border = true, border_color = if leads then "accent" else "border" },
				ui.row { align = "center", style = { gap = 8 },
					leads and ui.icon { name = "star-fill", tone = "accent" },
					ui.text { choice.name, size = "title", weight = "semibold" },
				},
				ui.text { choice.about, size = "small", tone = "muted", wrap = true },
				ui.text { `{percent}%`, size = "display", weight = "semibold", tone = if leads then "accent" else "muted" },
			})
		end

		local sliders = {}
		for index = 1, #MATTERS, 2 do
			local pair = {}
			for _, item in { MATTERS[index], MATTERS[index + 1] } do
				table.insert(pair, slider { label = item.label, value = state.weight[item.key], min = 0, max = 10, width = CARD, change = { weigh = item.key } })
			end
			table.insert(sliders, ui.row { style = { gap = 20 }, table.unpack(pair) })
		end

		local ruling = if sum == 0 then "Nothing matters to you. Then a star can't hurt."
			elseif state.ruled then RULINGS[state.asked]
			else `{top.label}: {top.why}`

		local post = nil
		if STEP == 2 then
			local tones = {}
			for index, one in POSTS do
				table.insert(tones, ui.button { one.name, small = true, variant = if index == state.post then "primary" else "outline", msg = { post = index } })
			end
			post = ui.column { width = CARD * 2 + 20, style = { padding = 24, gap = 14, radius = 14, background = "card", border = true },
				ui.row { align = "center", style = { gap = 8 }, ui.text { "Tell people", weight = "semibold" }, ui.spacer(), table.unpack(tones) },
				ui.text { POSTS[state.post].text, size = "large", wrap = true },
				ui.text { "This window can't open links, so the ones to post it are in the chat.", size = "small", tone = "muted", wrap = true },
			}
		end

		return ui.column { grow = true, scroll = true, style = { padding = 36, gap = 28 },
			ui.column { gap = "small",
				ui.text { "Should you star Moonframe?", size = "headline", weight = "semibold" },
				ui.text { "An independent study, by Moonframe", tone = "muted" },
			},
			ui.row { style = { gap = 20 }, table.unpack(cards) },
			ui.column { style = { gap = 18 },
				ui.text { "How much each matters to you", weight = "semibold" },
				table.unpack(sliders),
			},
			ui.row { width = CARD * 2 + 20, align = "center", style = { gap = 16 },
				ui.column { grow = true, ui.text { ruling, tone = "muted", wrap = true } },
				state.asked < #AGAIN and ui.button { AGAIN[state.asked + 1], small = true, variant = "outline", msg = { again = true } },
			},
			post,
		}
	end,
}
