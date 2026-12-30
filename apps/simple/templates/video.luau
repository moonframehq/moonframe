local editor = use "clip-editor"
local slider = use "slider"
local progress = use "progress"

return mod<<any>> {
	tab = { title = "Rough cut", icon = "film", props = { chat = "right", width = 340 } },
	agents = true,
	init = function(previous)
		return previous or { pick = 1, clips = {
			{ name = "Opening", length = 20, start = 0, finish = 8 },
			{ name = "Studio tour", length = 60, start = 10, finish = 46 },
			{ name = "Credits", length = 15, start = 0, finish = 6 },
		} }
	end,
	update = function(state, msg)
		if msg.title then state.title = msg.value
		elseif msg.import then
			return state, { { to = "app:pick", msg = { kind = "open", prompt = "Choose recording", reply = { recording = true } } } }
		elseif msg.recording and msg.paths and msg.paths[1] then
			state.path = msg.paths[1]
		elseif msg.plan then state.path = nil
		elseif msg.pick then state.pick = msg.pick
		elseif msg.move then
			local to = state.pick + msg.move
			if to < 1 or to > #state.clips then return end
			table.insert(state.clips, to, table.remove(state.clips, state.pick))
			state.pick = to
		elseif msg.trim then
			local clip = state.clips[state.pick]
			if msg.trim == "in" then clip.start = math.min(msg.value, clip.finish - 1)
			else clip.finish = math.max(msg.value, clip.start + 1) end
		end
	end,
	view = function(state)
		if state.path then
			return ui.column { grow = true,
				ui.row { padding = "small", ui.button { "Back to plan", msg = { plan = true } } },
				editor { id = "source", path = state.path, title = state.title or "Recording", timeline = true,
					titles = if state.title and state.title ~= "" then { { text = state.title, at = 0, length = 3 } } else {} },
			}
		end
		local rows: { any } = {}
		local total = 0
		for i, clip in state.clips do
			local duration = clip.finish - clip.start
			table.insert(rows, ui.row { msg = { pick = i }, align = "center", padding = "normal",
				style = { background = if i == state.pick then "secondary" else "background", radius = 8 },
				ui.text { `{total}s`, tone = "muted" }, ui.text { clip.name, weight = "medium" }, ui.spacer(),
				progress { value = duration / clip.length, width = 80 }, ui.text { `{duration}s` },
			})
			total += duration
		end
		local clip = state.clips[state.pick]
		return ui.column { padding = "large", grow = true, scroll = true, gap = "normal",
			ui.text { `Demo cut list · {total} seconds`, size = "title", weight = "semibold" },
			ui.input { id = "title", placeholder = "Opening title", value = state.title or "", change = { title = true } },
			ui.button { "Choose recording…", msg = { import = true } },
			ui.text { "Your title follows the recording. Use the sample clips below to practice trimming and reordering.", wrap = true, tone = "muted" },
			ui.column { table.unpack(rows) }, ui.divider(),
			ui.row { align = "center", ui.text { clip.name, weight = "medium" }, ui.spacer(),
				ui.button { "Earlier", disabled = state.pick == 1, msg = { move = -1 } },
				ui.button { "Later", disabled = state.pick == #state.clips, msg = { move = 1 } } },
			slider { label = "In", min = 0, max = clip.length, value = clip.start, step = 1, width = 300, unit = " s", change = { trim = "in" } },
			slider { label = "Out", min = 0, max = clip.length, value = clip.finish, step = 1, width = 300, unit = " s", change = { trim = "out" } },
		}
	end,
}
