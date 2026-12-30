local search = use "search-field"
local chat = use "chat-message"
local progress = use "progress"

local runs = {
	{ name = "Release notes", agent = "Writer", task = "Summarize the latest changes.", steps = { "Read project log", "Group by feature", "Draft the announcement" }, reply = "I grouped the updates into editor, billing and export." },
	{ name = "Check links", agent = "Reviewer", task = "Check the new docs.", steps = { "Read site index", "Check internal links", "Report broken links" }, reply = "One broken link in the setup guide." },
	{ name = "Triage", agent = "Support", task = "Sort customer questions.", steps = { "Group by account", "Tag urgent items" }, reply = "Two accounts need replies today." },
}

return mod<<any>> {
	tab = { title = "Agent runs", icon = "workflow", props = { chat = "right", width = 340 } },
	agents = true,
	init = function(previous) return previous or { query = "", pick = 2, done = { 3, 1, 0 } } end,
	update = function(state, msg)
		if msg.pick then state.pick = msg.pick
		elseif msg.msg == "query" then state.query = msg.value
		elseif msg.step then
			local n = state.done[state.pick]
			state.done[state.pick] = if n == #runs[state.pick].steps then 0 else n + 1
		end
	end,
	view = function(state)
		local rows: { any } = {}
		for i, run in runs do
			local text = table.concat({ run.name, run.agent, run.task, if state.done[i] == #run.steps then run.reply else "" }, " ")
			if not string.find(string.lower(text), string.lower(state.query), 1, true) then continue end
			table.insert(rows, ui.button { `{run.name} · {run.agent} · {state.done[i]}/{#run.steps}`,
				variant = if i == state.pick then "outline" else "ghost", msg = { pick = i } })
		end
		local run, n = runs[state.pick], state.done[state.pick]
		return ui.column { grow = true, scroll = true, padding = "large", gap = "normal",
			ui.text { "Agent runs · Scripted demo", size = "title", weight = "semibold" },
			search { id = "find", value = state.query, placeholder = "Find a run or transcript", change = "query" },
			if #rows == 0 then ui.text { "No matching runs", tone = "muted" } else ui.column { table.unpack(rows) },
			ui.divider(), ui.text { run.name, weight = "semibold" },
			progress { value = n / #run.steps, label = run.steps[n + 1] or "Finished" },
			chat { from = "user", text = run.task },
			n == #run.steps and chat { author = run.agent, text = run.reply },
			ui.button { if n == #run.steps then "Replay" else "Advance demo", msg = { step = true } },
		}
	end,
}
