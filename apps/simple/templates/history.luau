local graph = use "commit-graph"
local diff = use "diff-view"

local commits = {
	{ sha = "ed3c102", parents = { "2baf918" }, subject = "Double the proof limit", author = "Ava", refs = { "main" } },
	{ sha = "ac16ec9", parents = { "2baf918" }, subject = "Try a wider page", author = "Sam", refs = { "wide" } },
	{ sha = "2baf918", parents = {}, subject = "Reduce default margin", author = "Ava" },
}
local edits: { [string]: { string } } = {
	ed3c102 = { "limit = 4", "limit = 8" },
	ac16ec9 = { "width = 540", "width = 620" },
	["2baf918"] = { "margin = 32", "margin = 28" },
}

return mod<<any>> {
	tab = { title = "Review changes", icon = "git-branch", props = { chat = "right", width = 340 } },
	agents = true,
	init = function(previous) return previous or { sha = commits[1].sha, reviewed = {} } end,
	update = function(state, msg)
		if msg.sha then state.sha, state.fold = msg.sha, false
		elseif msg.toggle then state.fold = not state.fold
		elseif msg.layout then state.split = msg.layout == "split"
		elseif msg.review then state.reviewed[state.sha] = not state.reviewed[state.sha] end
	end,
	view = function(state)
		local pair = edits[state.sha]
		local count = 0
		for _, commit in commits do
			if state.reviewed[commit.sha] then count += 1 end
		end
		return ui.column { grow = true, padding = "normal", gap = "normal",
			ui.row { align = "center", ui.text { `Demo history · {count}/{#commits} reviewed`, weight = "semibold" }, ui.spacer(),
				ui.button { if state.reviewed[state.sha] then "Reopen" else "Mark reviewed", msg = { review = true } } },
			graph { commits = commits, selected = state.sha, select = "pick", compact = true },
			diff { path = "layout.luau", status = "M", split = state.split, switch = "layout", grow = true, collapsed = state.fold,
				hunks = { { header = "@@ -1 +1 @@", lines = {
					{ kind = "del", old = 1, text = pair[1] }, { kind = "add", new = 1, text = pair[2] },
				} } } },
		}
	end,
}
